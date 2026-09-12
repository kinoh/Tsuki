use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::runtime::Handle;
use uuid::Uuid;

#[cfg(test)]
#[path = "execution_service_tests.rs"]
mod tests;

use crate::app_state::AppState;
use crate::application::event_service::record_event;
use crate::application::thought_process_service::{
    capture_basic_thought_process_config,
    run_basic_thought_process_with_config_event_emitter_and_embedding_scope,
    BasicThoughtProcessConfig, ThoughtProcessInput, ThoughtProcessRunMode,
};
use crate::event::Event;
use crate::execution_store::{
    CallUsageRecord, ComponentCallOutcome, EventReferenceKind, ExecutionMode, ExecutionRecord,
    ExecutionStore, ExecutionTerminalOutcome, NewComponentCall, NewExecution,
    NewExecutionEventReference, PaidCallKind,
};
use crate::multimodal_embedding::{
    EmbeddingProviderObservation, EmbeddingRequestReservation, EmbeddingRequestScope,
};
use crate::provider_request_budget::ProviderRequestBudget;

pub(crate) const RUNTIME_EXECUTION_KIND: &str = "event_processing";
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeExecutionInput {
    pub(crate) source_event: Event,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeRouterConfigSnapshot {
    pub(crate) query_terms_max: usize,
    pub(crate) active_state_limit: usize,
    pub(crate) multimodal_embedding_enabled: bool,
    pub(crate) multimodal_embedding_shadow_enabled: bool,
    pub(crate) multimodal_embedding_primary_source: String,
    pub(crate) multimodal_embedding_model: String,
    pub(crate) multimodal_embedding_output_dimensionality: usize,
    pub(crate) symbolizer_model: Option<String>,
    pub(crate) router_model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeConversationRecallConfigSnapshot {
    pub(crate) enabled: bool,
    pub(crate) top_k_hits: usize,
    pub(crate) surrounding_event_window: usize,
    pub(crate) semantic_weight: f64,
    pub(crate) recency_weight: f64,
    pub(crate) recency_tau_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeExecutionConfig {
    pub(crate) history_limit: usize,
    pub(crate) thought_process: BasicThoughtProcessConfig,
    pub(crate) router: RuntimeRouterConfigSnapshot,
    pub(crate) conversation_recall: RuntimeConversationRecallConfigSnapshot,
    pub(crate) runtime_tools: Value,
}

pub(crate) async fn capture_runtime_execution_config(
    state: &AppState,
) -> Result<RuntimeExecutionConfig, String> {
    if state.config.limits.decision_history == 0 {
        return Err("runtime decision history limit must be greater than zero".to_string());
    }
    let overrides = state.prompts.overrides.read().await.clone();
    let runtime = &state.runtime.modules.runtime;
    let thought_process = capture_basic_thought_process_config(
        state,
        runtime,
        &state.prompts.base_or_default(&overrides),
        &state.prompts.decision_or_default(&overrides),
        &state.prompts.action_execution_or_default(&overrides),
    )
    .await?;
    let router = &state.config.router;
    let recall = &state.config.conversation_recall;
    Ok(RuntimeExecutionConfig {
        history_limit: state.config.limits.decision_history,
        thought_process,
        router: RuntimeRouterConfigSnapshot {
            query_terms_max: router.query_terms_max,
            active_state_limit: router.active_state_limit,
            multimodal_embedding_enabled: router.multimodal_embedding.enabled,
            multimodal_embedding_shadow_enabled: router.multimodal_embedding.shadow_enabled,
            multimodal_embedding_primary_source: router.multimodal_embedding.primary_source.clone(),
            multimodal_embedding_model: router.multimodal_embedding.model.clone(),
            multimodal_embedding_output_dimensionality: router
                .multimodal_embedding
                .output_dimensionality,
            symbolizer_model: router.symbolizer_model.clone(),
            router_model: state.runtime.router_model.clone(),
        },
        conversation_recall: RuntimeConversationRecallConfigSnapshot {
            enabled: recall.enabled,
            top_k_hits: recall.top_k_hits,
            surrounding_event_window: recall.surrounding_event_window,
            semantic_weight: recall.semantic_weight,
            recency_weight: recall.recency_weight,
            recency_tau_ms: recall.recency_tau_ms,
        },
        runtime_tools: serde_json::to_value(&runtime.tools)
            .map_err(|err| format!("runtime tool configuration serialization failed: {err}"))?,
    })
}

pub(crate) trait ExecutionClock: Send + Sync {
    fn now_ms(&self) -> Result<i64, String>;
}

#[derive(Debug, Default)]
pub(crate) struct SystemExecutionClock;

impl ExecutionClock for SystemExecutionClock {
    fn now_ms(&self) -> Result<i64, String> {
        system_epoch_milliseconds()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedRuntimeExecution {
    pub(crate) consumed_events: Vec<Event>,
    pub(crate) config: RuntimeExecutionConfig,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RuntimeComponentInspection {
    pub(crate) component_call_id: String,
    pub(crate) component: String,
    pub(crate) input: Value,
    pub(crate) rendered_prompt: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) settings: Value,
    pub(crate) memory_observations: Option<Value>,
    pub(crate) memory_changes: Option<Value>,
    pub(crate) outcome: ComponentCallOutcome,
    pub(crate) started_at_ms: i64,
    pub(crate) finished_at_ms: i64,
    pub(crate) usage: Vec<RuntimeCallUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeCallUsage {
    pub(crate) call_id: String,
    pub(crate) provider_call_id: Option<String>,
    pub(crate) kind: PaidCallKind,
    pub(crate) model: Option<String>,
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) reasoning_tokens: Option<i64>,
    pub(crate) cached_input_tokens: Option<i64>,
    pub(crate) elapsed_ms: Option<i64>,
    pub(crate) error: Option<String>,
    pub(crate) created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeProducedEvent {
    pub(crate) reference_id: String,
    pub(crate) event_id: String,
    pub(crate) component_call_id: Option<String>,
    pub(crate) position: i64,
    pub(crate) created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RuntimeExecutionReport {
    pub(crate) terminal: ExecutionTerminalOutcome,
    pub(crate) components: Vec<RuntimeComponentInspection>,
    pub(crate) produced_events: Vec<RuntimeProducedEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RuntimeExecutionFailure {
    Failed(String),
    BudgetStopped(String),
}

/// Execution-owned capability for one cognition component's paid embedding
/// requests. It carries all durable identities explicitly and is created by
/// the runtime runner, never inferred by Gemini or graph code.
pub(crate) struct RuntimeEmbeddingRequestScope {
    store: ExecutionStore,
    execution_id: String,
    component_call_id: String,
    component_input: Value,
    component_settings: Value,
    component_model: Option<String>,
    provider_request_budget: Option<ProviderRequestBudget>,
    clock: Arc<dyn ExecutionClock>,
    component_started: tokio::sync::Mutex<bool>,
    next_ordinal: std::sync::atomic::AtomicUsize,
    observations: Mutex<Vec<EmbeddingProviderObservation>>,
    persistence_failure: Mutex<Option<String>>,
}

impl RuntimeEmbeddingRequestScope {
    fn new(
        store: ExecutionStore,
        execution: &ExecutionRecord,
        component_input: Value,
        component_settings: Value,
        component_model: Option<String>,
        provider_request_budget: Option<ProviderRequestBudget>,
        clock: Arc<dyn ExecutionClock>,
    ) -> Self {
        Self {
            store,
            execution_id: execution.execution_id.clone(),
            component_call_id: cognition_component_call_id(&execution.execution_id),
            component_input,
            component_settings,
            component_model,
            provider_request_budget,
            clock,
            component_started: tokio::sync::Mutex::new(false),
            next_ordinal: std::sync::atomic::AtomicUsize::new(0),
            observations: Mutex::new(Vec::new()),
            persistence_failure: Mutex::new(None),
        }
    }

    fn persistence_failure(&self) -> Option<String> {
        match self.persistence_failure.lock() {
            Ok(failure) => failure.clone(),
            Err(error) => Some(format!(
                "embedding persistence-failure state is unavailable: execution_id={} error={error}",
                self.execution_id
            )),
        }
    }

    fn observations(&self) -> Result<Vec<EmbeddingProviderObservation>, String> {
        self.observations
            .lock()
            .map(|observations| observations.clone())
            .map_err(|_| {
                format!(
                    "embedding observation lock poisoned: execution_id={}",
                    self.execution_id
                )
            })
    }

    async fn ensure_cognition_component_started(&self) -> Result<(), String> {
        let mut started = self.component_started.lock().await;
        if *started {
            return Ok(());
        }
        let started_at_ms = self.clock.now_ms()?;
        self.store
            .start_component_call(
                NewComponentCall {
                    component_call_id: self.component_call_id.clone(),
                    execution_id: self.execution_id.clone(),
                    component: "cognition".to_string(),
                    input: self.component_input.clone(),
                    rendered_prompt: None,
                    model: self.component_model.clone(),
                    settings: self.component_settings.clone(),
                    started_at_ms,
                },
            )
            .await
            .map_err(|error| {
                format!(
                    "embedding cognition component start failed: execution_id={} component_call_id={} error={}",
                    self.execution_id, self.component_call_id, error
                )
            })?;
        *started = true;
        Ok(())
    }

    async fn persist_observation(
        &self,
        observation: &EmbeddingProviderObservation,
    ) -> Result<(), String> {
        let created_at_ms = self.clock.now_ms()?;
        let elapsed_ms = i64::try_from(observation.elapsed_ms).map_err(|_| {
            format!(
                "embedding observation elapsed time exceeds signed 64-bit range: execution_id={} component_call_id={} call_id={} elapsed_ms={}",
                self.execution_id,
                self.component_call_id,
                observation.call_id,
                observation.elapsed_ms
            )
        })?;
        self.store
            .record_call_usage(CallUsageRecord {
                call_id: observation.call_id.clone(),
                execution_id: self.execution_id.clone(),
                component_call_id: Some(self.component_call_id.clone()),
                provider_call_id: observation.provider_response_id.clone(),
                kind: PaidCallKind::Embedding,
                model: Some(observation.model.clone()),
                input_tokens: observation.input_tokens,
                output_tokens: observation.output_tokens,
                total_tokens: observation.total_tokens,
                reasoning_tokens: None,
                cached_input_tokens: None,
                elapsed_ms: Some(elapsed_ms),
                error: observation.error.clone(),
                created_at_ms,
            })
            .await
            .map(|_| ())
            .map_err(|error| {
                format!(
                    "embedding observation persistence failed: execution_id={} component_call_id={} call_id={} error={}",
                    self.execution_id, self.component_call_id, observation.call_id, error
                )
            })
    }

    fn retain_observation(&self, observation: EmbeddingProviderObservation) -> Result<(), String> {
        self.observations
            .lock()
            .map_err(|_| {
                format!(
                    "embedding observation lock poisoned: execution_id={}",
                    self.execution_id
                )
            })?
            .push(observation);
        Ok(())
    }

    fn retain_persistence_failure(&self, error: String) {
        match self.persistence_failure.lock() {
            Ok(mut failure) => {
                if failure.is_none() {
                    *failure = Some(error);
                }
            }
            Err(lock_error) => {
                eprintln!(
                    "EMBEDDING_FAILURE_STATE_UNAVAILABLE execution_id={} component_call_id={} error={} lock_error={}",
                    self.execution_id, self.component_call_id, error, lock_error
                );
            }
        }
    }
}

#[async_trait]
impl EmbeddingRequestScope for RuntimeEmbeddingRequestScope {
    async fn reserve_before_transport(
        &self,
        model: &str,
    ) -> Result<EmbeddingRequestReservation, String> {
        self.ensure_cognition_component_started().await?;
        let ordinal = self
            .next_ordinal
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let call_id = format!("{}:embedding:{}", self.component_call_id, ordinal);
        if let Some(provider_request_budget) = &self.provider_request_budget {
            if let Err(exhausted) = provider_request_budget.reserve() {
                let observation = EmbeddingProviderObservation {
                    call_id,
                    model: model.to_string(),
                    elapsed_ms: 0,
                    provider_response_id: None,
                    input_tokens: None,
                    output_tokens: None,
                    total_tokens: None,
                    error: Some(format!(
                        "gemini embed provider request budget refused before transport: {exhausted}"
                    )),
                };
                self.retain_observation(observation.clone())?;
                if let Err(error) = self.persist_observation(&observation).await {
                    self.retain_persistence_failure(error.clone());
                    return Err(error);
                }
                return Err(observation
                    .error
                    .expect("refusal observation must have an error"));
            }
        }
        Ok(EmbeddingRequestReservation { call_id })
    }

    async fn record_observation(
        &self,
        observation: EmbeddingProviderObservation,
    ) -> Result<(), String> {
        self.retain_observation(observation.clone())?;
        if let Err(error) = self.persist_observation(&observation).await {
            self.retain_persistence_failure(error.clone());
            return Err(error);
        }
        Ok(())
    }
}

fn cognition_component_call_id(execution_id: &str) -> String {
    format!("{execution_id}:component:cognition")
}

#[async_trait]
pub(crate) trait RuntimeExecutionRunner: Send + Sync {
    async fn prepare(
        &self,
        input: &RuntimeExecutionInput,
        config: &RuntimeExecutionConfig,
    ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure>;

    async fn execute(
        &self,
        execution: &ExecutionRecord,
        prepared: &PreparedRuntimeExecution,
    ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure>;
}

pub(crate) async fn process_runtime_event(
    state: AppState,
    event: Event,
) -> Result<ExecutionRecord, String> {
    let config = capture_runtime_execution_config(&state).await?;
    let store = ExecutionStore::new(state.services.db.clone());
    let clock: Arc<dyn ExecutionClock> = Arc::new(SystemExecutionClock);
    let runner = runtime_execution_runner(state, clock.clone());
    observe_runtime_execution(
        &store,
        runner.as_ref(),
        RuntimeExecutionInput {
            source_event: event,
        },
        config,
        Uuid::new_v4().to_string(),
        clock.as_ref(),
    )
    .await
}

/// Runtime supplies actual input directly. No observation is selected as work to execute.
pub(crate) async fn observe_runtime_execution(
    store: &ExecutionStore,
    runner: &dyn RuntimeExecutionRunner,
    input: RuntimeExecutionInput,
    config: RuntimeExecutionConfig,
    execution_id: String,
    clock: &dyn ExecutionClock,
) -> Result<ExecutionRecord, String> {
    let started_at_ms = clock.now_ms()?;
    let execution = store
        .create_execution(NewExecution {
            execution_id: execution_id.clone(),
            execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Runtime,
            input: serde_json::to_value(&input).map_err(|err| err.to_string())?,
            config: serde_json::to_value(&config).map_err(|err| err.to_string())?,
            created_at_ms: started_at_ms,
        })
        .await
        .map_err(|err| err.to_string())?;
    store
        .add_event_reference(NewExecutionEventReference {
            reference_id: format!("{execution_id}:source"),
            execution_id: execution_id.clone(),
            component_call_id: None,
            event_id: input.source_event.event_id.clone(),
            kind: EventReferenceKind::Source,
            position: 0,
            created_at_ms: started_at_ms,
        })
        .await
        .map_err(|err| err.to_string())?;
    let prepared = match runner.prepare(&input, &config).await {
        Ok(prepared) => prepared,
        Err(error) => return finish_runtime_failure(store, &execution_id, error, clock).await,
    };
    persist_consumed_references(store, &execution, &prepared, clock.now_ms()?).await?;
    let report = match runner.execute(&execution, &prepared).await {
        Ok(report) => report,
        Err(error) => return finish_runtime_failure(store, &execution_id, error, clock).await,
    };
    persist_runtime_report(store, &execution, &report).await?;
    store
        .finish_execution(&execution_id, report.terminal, clock.now_ms()?)
        .await
        .map_err(|err| err.to_string())
}

async fn finish_runtime_failure(
    store: &ExecutionStore,
    execution_id: &str,
    failure: RuntimeExecutionFailure,
    clock: &dyn ExecutionClock,
) -> Result<ExecutionRecord, String> {
    let outcome = match failure {
        RuntimeExecutionFailure::Failed(error) => ExecutionTerminalOutcome::Failed { error },
        RuntimeExecutionFailure::BudgetStopped(error) => {
            ExecutionTerminalOutcome::BudgetStopped { error }
        }
    };
    store
        .finish_execution(execution_id, outcome, clock.now_ms()?)
        .await
        .map_err(|err| err.to_string())
}

async fn persist_consumed_references(
    store: &ExecutionStore,
    execution: &ExecutionRecord,
    prepared: &PreparedRuntimeExecution,
    created_at_ms: i64,
) -> Result<(), String> {
    let existing = store
        .list_event_references(&execution.execution_id)
        .await
        .map_err(|err| err.to_string())?;
    for (position, event) in prepared.consumed_events.iter().enumerate() {
        let position = i64::try_from(position)
            .map_err(|_| "consumed event position exceeds signed 64-bit range".to_string())?;
        let reference = NewExecutionEventReference {
            reference_id: format!("{}:consumed:{}", execution.execution_id, position),
            execution_id: execution.execution_id.clone(),
            component_call_id: None,
            event_id: event.event_id.clone(),
            kind: EventReferenceKind::Consumed,
            position,
            created_at_ms,
        };
        if let Some(prior) = existing
            .iter()
            .find(|prior| prior.reference_id == reference.reference_id)
        {
            if prior.execution_id != reference.execution_id
                || prior.component_call_id != reference.component_call_id
                || prior.event_id != reference.event_id
                || prior.kind != reference.kind
                || prior.position != reference.position
            {
                return Err(format!(
                    "existing consumed reference does not match observation: execution_id={} reference_id={}",
                    execution.execution_id, reference.reference_id
                ));
            }
            continue;
        }
        store
            .add_event_reference(reference)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

async fn persist_runtime_report(
    store: &ExecutionStore,
    execution: &ExecutionRecord,
    report: &RuntimeExecutionReport,
) -> Result<(), String> {
    let existing_component_call_ids = store
        .list_component_calls(&execution.execution_id)
        .await
        .map_err(|err| err.to_string())?
        .into_iter()
        .map(|call| call.component_call_id)
        .collect::<Vec<_>>();
    for component in &report.components {
        if !existing_component_call_ids
            .iter()
            .any(|existing| existing == &component.component_call_id)
        {
            store
                .start_component_call(NewComponentCall {
                    component_call_id: component.component_call_id.clone(),
                    execution_id: execution.execution_id.clone(),
                    component: component.component.clone(),
                    input: component.input.clone(),
                    rendered_prompt: component.rendered_prompt.clone(),
                    model: component.model.clone(),
                    settings: component.settings.clone(),
                    started_at_ms: component.started_at_ms,
                })
                .await
                .map_err(|err| err.to_string())?;
        }
        store
            .record_component_snapshot(
                NewComponentCall {
                    component_call_id: component.component_call_id.clone(),
                    execution_id: execution.execution_id.clone(),
                    component: component.component.clone(),
                    input: component.input.clone(),
                    rendered_prompt: component.rendered_prompt.clone(),
                    model: component.model.clone(),
                    settings: component.settings.clone(),
                    started_at_ms: component.started_at_ms,
                },
                component.memory_observations.clone(),
                component.memory_changes.clone(),
            )
            .await
            .map_err(|err| err.to_string())?;
        store
            .finish_component_call(
                &execution.execution_id,
                &component.component_call_id,
                component.outcome.clone(),
                component.finished_at_ms,
            )
            .await
            .map_err(|err| err.to_string())?;
        for usage in &component.usage {
            store
                .record_call_usage(CallUsageRecord {
                    call_id: usage.call_id.clone(),
                    execution_id: execution.execution_id.clone(),
                    component_call_id: Some(component.component_call_id.clone()),
                    provider_call_id: usage.provider_call_id.clone(),
                    kind: usage.kind,
                    model: usage.model.clone(),
                    input_tokens: usage.input_tokens,
                    output_tokens: usage.output_tokens,
                    total_tokens: usage.total_tokens,
                    reasoning_tokens: usage.reasoning_tokens,
                    cached_input_tokens: usage.cached_input_tokens,
                    elapsed_ms: usage.elapsed_ms,
                    error: usage.error.clone(),
                    created_at_ms: usage.created_at_ms,
                })
                .await
                .map_err(|err| err.to_string())?;
        }
    }
    for produced in &report.produced_events {
        store
            .add_event_reference(NewExecutionEventReference {
                reference_id: produced.reference_id.clone(),
                execution_id: execution.execution_id.clone(),
                component_call_id: produced.component_call_id.clone(),
                event_id: produced.event_id.clone(),
                kind: EventReferenceKind::Produced,
                position: produced.position,
                created_at_ms: produced.created_at_ms,
            })
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

struct AppRuntimeExecutionRunner {
    state: AppState,
    clock: Arc<dyn ExecutionClock>,
}

impl AppRuntimeExecutionRunner {
    fn new(state: AppState, clock: Arc<dyn ExecutionClock>) -> Self {
        Self { state, clock }
    }
}

pub(crate) fn runtime_execution_runner(
    state: AppState,
    clock: Arc<dyn ExecutionClock>,
) -> Arc<dyn RuntimeExecutionRunner> {
    Arc::new(AppRuntimeExecutionRunner::new(state, clock))
}

#[async_trait]
impl RuntimeExecutionRunner for AppRuntimeExecutionRunner {
    async fn prepare(
        &self,
        input: &RuntimeExecutionInput,
        config: &RuntimeExecutionConfig,
    ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure> {
        let persisted_source = self
            .state
            .services
            .event_store
            .get_by_id(&input.source_event.event_id)
            .await
            .map_err(|err| RuntimeExecutionFailure::Failed(err.to_string()))?
            .ok_or_else(|| {
                RuntimeExecutionFailure::Failed(format!(
                    "persisted source event is missing: event_id={}",
                    input.source_event.event_id
                ))
            })?;
        let persisted_source_value = serde_json::to_value(&persisted_source).map_err(|err| {
            RuntimeExecutionFailure::Failed(format!(
                "persisted source event serialization failed: event_id={} error={err}",
                input.source_event.event_id
            ))
        })?;
        let execution_source_value = serde_json::to_value(&input.source_event).map_err(|err| {
            RuntimeExecutionFailure::Failed(format!(
                "execution source event serialization failed: event_id={} error={err}",
                input.source_event.event_id
            ))
        })?;
        if persisted_source_value != execution_source_value {
            return Err(RuntimeExecutionFailure::Failed(format!(
                "persisted source event differs from execution input: event_id={}",
                input.source_event.event_id
            )));
        }
        let consumed_events =
            load_history_ending_at_source(&self.state, &input.source_event, config.history_limit)
                .await
                .map_err(RuntimeExecutionFailure::Failed)?;
        Ok(PreparedRuntimeExecution {
            consumed_events,
            config: config.clone(),
        })
    }

    async fn execute(
        &self,
        execution: &ExecutionRecord,
        prepared: &PreparedRuntimeExecution,
    ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure> {
        let collector = Arc::new(Mutex::new(CollectedEvents::default()));
        let emit_event = execution_event_emitter(self.state.clone(), collector.clone());
        let cognition_input = serde_json::to_value(ThoughtProcessInput {
            events: prepared.consumed_events.clone(),
        })
        .map_err(|error| {
            RuntimeExecutionFailure::Failed(format!(
                "runtime cognition input serialization failed: execution_id={} error={error}",
                execution.execution_id
            ))
        })?;
        let cognition_settings =
            serde_json::to_value(&prepared.config.router).map_err(|error| {
                RuntimeExecutionFailure::Failed(format!(
                "runtime cognition settings serialization failed: execution_id={} error={error}",
                execution.execution_id
            ))
            })?;
        let embedding_scope = Arc::new(RuntimeEmbeddingRequestScope::new(
            ExecutionStore::new(self.state.services.db.clone()),
            execution,
            cognition_input,
            cognition_settings,
            Some(prepared.config.router.multimodal_embedding_model.clone()),
            None,
            self.clock.clone(),
        ));
        let mode = match execution.mode {
            ExecutionMode::Runtime => ThoughtProcessRunMode::Commit,
            ExecutionMode::Experiment => ThoughtProcessRunMode::DryRun,
        };
        let result = run_basic_thought_process_with_config_event_emitter_and_embedding_scope(
            &self.state,
            prepared.consumed_events.clone(),
            &self.state.runtime.modules.runtime,
            &prepared.config.thought_process,
            mode,
            emit_event,
            Some(embedding_scope.clone()),
        )
        .await;
        let collected = collector
            .lock()
            .map_err(|_| {
                RuntimeExecutionFailure::Failed(format!(
                    "execution event collector lock poisoned: execution_id={}",
                    execution.execution_id
                ))
            })?
            .clone();
        let result = match embedding_scope.persistence_failure() {
            Some(error) => Err(format!(
                "embedding observation persistence may be incomplete: execution_id={} error={error}",
                execution.execution_id
            )),
            None => result.map_err(|err| err.to_string()),
        };
        // Even when a later stage fails, retain the observations and event references
        // already obtained. Provider facts belong in call_usage, not a parallel memory schema.
        let report = build_runtime_report(execution, result, collected.events, self.clock.as_ref())
            .map_err(RuntimeExecutionFailure::Failed)?;
        Ok(report)
    }
}

#[derive(Debug, Clone, Default)]
struct CollectedEvents {
    events: Vec<Event>,
}

fn execution_event_emitter(
    state: AppState,
    collector: Arc<Mutex<CollectedEvents>>,
) -> Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync> {
    Arc::new(move |event| {
        let event_id = event.event_id.clone();
        let state = state.clone();
        let result = tokio::task::block_in_place(|| {
            Handle::current().block_on(record_event(&state, event.clone()))
        });
        result.map_err(|error| {
            let message = format!("event_id={event_id} error={error}");
            eprintln!("RUNTIME_EXECUTION_EVENT_ERROR {message}");
            message
        })?;
        let mut collected = collector.lock().map_err(|error| {
            let message = format!(
                "execution event collector lock poisoned: event_id={event_id} error={error}"
            );
            eprintln!("RUNTIME_EXECUTION_EVENT_ERROR {message}");
            message
        })?;
        collected.events.push(event);
        Ok(())
    })
}

fn build_runtime_report(
    execution: &ExecutionRecord,
    result: Result<crate::application::thought_process_service::ThoughtProcessResult, String>,
    events: Vec<Event>,
    clock: &dyn ExecutionClock,
) -> Result<RuntimeExecutionReport, String> {
    let finished_at_ms = clock.now_ms()?;
    let mut components = Vec::new();
    let mut produced_events = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let position = i64::try_from(index)
            .map_err(|_| "produced event position exceeds signed 64-bit range".to_string())?;
        let component_call_id = if event.source == "thought_process"
            && event.meta.tags.iter().any(|tag| tag == "debug")
        {
            let component = event
                .payload
                .get("component")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    format!(
                        "thought-process component event lacks component: execution_id={} event_id={}",
                        execution.execution_id, event.event_id
                    )
                })?;
            let call_id = if component == "cognition" {
                cognition_component_call_id(&execution.execution_id)
            } else {
                format!("{}:component:{}", execution.execution_id, components.len())
            };
            let observed_at = time::OffsetDateTime::parse(
                &event.ts,
                &time::format_description::well_known::Rfc3339,
            )
            .map_err(|error| {
                format!(
                    "component observation has invalid timestamp: event_id={} error={error}",
                    event.event_id,
                )
            })?;
            let component_finished_at_ms =
                i64::try_from(observed_at.unix_timestamp_nanos() / 1_000_000).map_err(|_| {
                    format!(
                        "component timestamp exceeds signed 64-bit milliseconds: event_id={}",
                        event.event_id
                    )
                })?;
            components.push(component_inspection_from_event(
                execution,
                event,
                call_id.clone(),
                component,
                component_finished_at_ms,
            )?);
            Some(call_id)
        } else {
            None
        };
        produced_events.push(RuntimeProducedEvent {
            reference_id: format!("{}:produced:{position}", execution.execution_id),
            event_id: event.event_id.clone(),
            component_call_id,
            position,
            created_at_ms: finished_at_ms,
        });
    }
    let terminal = match result {
        Ok(result) => {
            let no_action = result.decision_output.actions.is_empty();
            let output = serde_json::to_value(result).map_err(|err| {
                format!(
                    "runtime output serialization failed: execution_id={} error={err}",
                    execution.execution_id
                )
            })?;
            if no_action {
                ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(output),
                }
            } else {
                ExecutionTerminalOutcome::Completed { output }
            }
        }
        Err(error) => ExecutionTerminalOutcome::Failed { error },
    };
    Ok(RuntimeExecutionReport {
        terminal,
        components,
        produced_events,
    })
}

fn component_inspection_from_event(
    execution: &ExecutionRecord,
    event: &Event,
    component_call_id: String,
    component: &str,
    finished_at_ms: i64,
) -> Result<RuntimeComponentInspection, String> {
    let input = event.payload.get("input").cloned().ok_or_else(|| {
        format!(
            "component event lacks typed input: execution_id={} event_id={}",
            execution.execution_id, event.event_id
        )
    })?;
    let output = event.payload.get("output").cloned();
    let error = event
        .payload
        .get("error")
        .and_then(Value::as_str)
        .map(str::to_string);
    let elapsed_ms = event
        .payload
        .get("elapsed_ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            format!(
                "component event lacks elapsed_ms: execution_id={} event_id={}",
                execution.execution_id, event.event_id
            )
        })?;
    let elapsed_ms = i64::try_from(elapsed_ms)
        .map_err(|_| format!("component elapsed_ms exceeds signed 64-bit range: {elapsed_ms}"))?;
    let started_at_ms = finished_at_ms.checked_sub(elapsed_ms).ok_or_else(|| {
        format!(
            "component start time underflow: execution_id={} component={component}",
            execution.execution_id
        )
    })?;
    let rendered_prompt = event
        .payload
        .get("rendered_prompt")
        .and_then(Value::as_str)
        .map(str::to_string);
    let model = event
        .payload
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string);
    let settings = event
        .payload
        .get("settings")
        .cloned()
        .unwrap_or(Value::Null);
    let outcome = match error {
        Some(error) => ComponentCallOutcome::Failed { error },
        None => ComponentCallOutcome::Completed {
            output: output.unwrap_or(Value::Null),
            memory_observations: event.payload.get("memory_observations").cloned(),
            memory_changes: event.payload.get("memory_changes").cloned(),
        },
    };
    let usage = runtime_usage_from_component_payload(
        event.payload.get("usage"),
        &component_call_id,
        model.as_deref(),
        finished_at_ms,
    );
    Ok(RuntimeComponentInspection {
        component_call_id,
        component: component.to_string(),
        input,
        rendered_prompt,
        model,
        settings,
        memory_observations: event.payload.get("memory_observations").cloned(),
        memory_changes: event.payload.get("memory_changes").cloned(),
        outcome,
        started_at_ms,
        finished_at_ms,
        usage,
    })
}

fn runtime_usage_from_component_payload(
    usage: Option<&Value>,
    component_call_id: &str,
    model: Option<&str>,
    created_at_ms: i64,
) -> Vec<RuntimeCallUsage> {
    let Some(usage) = usage else {
        return Vec::new();
    };
    if let Some(provider_calls) = usage.get("provider_calls").and_then(Value::as_array) {
        if !provider_calls.is_empty() {
            return provider_calls
                .iter()
                .enumerate()
                .map(|(index, provider_call)| {
                    let reported = provider_call.get("usage").unwrap_or(&Value::Null);
                    RuntimeCallUsage {
                        call_id: format!("{component_call_id}:provider:{index}"),
                        provider_call_id: provider_call
                            .get("provider_response_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        kind: PaidCallKind::Llm,
                        model: model.map(str::to_string),
                        input_tokens: reported.get("input_tokens").and_then(Value::as_i64),
                        output_tokens: reported.get("output_tokens").and_then(Value::as_i64),
                        total_tokens: reported.get("total_tokens").and_then(Value::as_i64),
                        reasoning_tokens: reported.get("reasoning_tokens").and_then(Value::as_i64),
                        cached_input_tokens: reported
                            .get("cached_input_tokens")
                            .and_then(Value::as_i64),
                        elapsed_ms: provider_call.get("elapsed_ms").and_then(Value::as_i64),
                        error: provider_call
                            .get("error")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        created_at_ms,
                    }
                })
                .collect();
        }
    }
    vec![RuntimeCallUsage {
        call_id: format!("{component_call_id}:usage:0"),
        provider_call_id: None,
        kind: PaidCallKind::Llm,
        model: model.map(str::to_string),
        input_tokens: usage.get("input_tokens").and_then(Value::as_i64),
        output_tokens: usage.get("output_tokens").and_then(Value::as_i64),
        total_tokens: usage.get("total_tokens").and_then(Value::as_i64),
        reasoning_tokens: usage.get("reasoning_tokens").and_then(Value::as_i64),
        cached_input_tokens: usage.get("cached_input_tokens").and_then(Value::as_i64),
        elapsed_ms: None,
        error: None,
        created_at_ms,
    }]
}

async fn load_history_ending_at_source(
    state: &AppState,
    source: &Event,
    limit: usize,
) -> Result<Vec<Event>, String> {
    if limit == 0 {
        return Err("runtime history limit must be greater than zero".to_string());
    }
    if !is_runtime_model_context_event(source) {
        return Err(format!(
            "runtime source event is not eligible model context: event_id={}",
            source.event_id
        ));
    }
    let mut newest_first = vec![source.clone()];
    let mut cursor = (source.ts.clone(), source.event_id.clone());
    while newest_first.len() < limit {
        let remaining = limit - newest_first.len();
        let batch = state
            .services
            .event_store
            .list_before_anchor(&cursor.0, &cursor.1, limit)
            .await
            .map_err(|err| {
                format!(
                    "runtime history load failed: source_event_id={} error={err}",
                    source.event_id
                )
            })?;
        if batch.is_empty() {
            break;
        }
        cursor = batch
            .last()
            .map(|event| (event.ts.clone(), event.event_id.clone()))
            .ok_or_else(|| "runtime history cursor was unexpectedly empty".to_string())?;
        newest_first.extend(
            batch
                .into_iter()
                .filter(is_runtime_model_context_event)
                .take(remaining),
        );
    }
    newest_first.reverse();
    Ok(newest_first)
}

fn is_runtime_model_context_event(event: &Event) -> bool {
    let tags = &event.meta.tags;
    if tags.iter().any(|tag| tag == "debug") {
        return false;
    }
    event.source == "user"
        || tags.iter().any(|tag| tag == "input")
        || tags.iter().any(|tag| tag == "response")
        || tags.iter().any(|tag| tag == "decision")
        || tags.iter().any(|tag| tag == "submodule")
        || event.source.starts_with("submodule:")
        || tags.iter().any(|tag| tag == "observe")
}

fn system_epoch_milliseconds() -> Result<i64, String> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|err| format!("system clock is before Unix epoch: {err}"))?;
    i64::try_from(elapsed.as_millis())
        .map_err(|_| "system clock milliseconds exceed signed 64-bit range".to_string())
}
