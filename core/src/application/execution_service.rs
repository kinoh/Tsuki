use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::application::event_service::record_event;
use crate::application::thought_process_service::{
    capture_basic_thought_process_config,
    run_basic_thought_process_with_config_event_emitter_and_embedding_scope,
    BasicThoughtProcessConfig, ThoughtProcessInput, ThoughtProcessRunMode,
};
use crate::event::Event;
use crate::execution_store::{
    CallUsageRecord, ComponentCallOutcome, EventReferenceKind, ExecutionClaim, ExecutionMode,
    ExecutionRecord, ExecutionStore, ExecutionTerminalOutcome, NewComponentCall, NewExecution,
    NewExecutionEventReference, PaidCallKind, PersistedEventExecution, RecoverySafety,
    StaleRecoveryResult,
};
use crate::input_ingress::{MediaAttachment, RouterInput};
use crate::multimodal_embedding::{
    EmbeddingProviderObservation, EmbeddingRequestReservation, EmbeddingRequestScope,
};
use crate::provider_request_budget::ProviderRequestBudget;

pub(crate) const RUNTIME_EXECUTION_KIND: &str = "event_processing";
static RUNTIME_EXECUTION_WAKEUP: Notify = Notify::const_new();

pub(crate) fn wake_runtime_execution_worker() {
    RUNTIME_EXECUTION_WAKEUP.notify_one();
}

pub(crate) async fn wait_for_runtime_execution_work() {
    RUNTIME_EXECUTION_WAKEUP.notified().await;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeInputSnapshot {
    pub(crate) kind: String,
    pub(crate) text: String,
    pub(crate) images: Vec<MediaAttachment>,
    pub(crate) audio: Vec<MediaAttachment>,
}

impl From<&RouterInput> for RuntimeInputSnapshot {
    fn from(input: &RouterInput) -> Self {
        Self {
            kind: input.kind.clone(),
            text: input.text.clone(),
            images: input.images.clone(),
            audio: input.audio.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeExecutionInput {
    pub(crate) source_event: Event,
    pub(crate) input: RuntimeInputSnapshot,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeExecutionEnqueueRequest {
    pub(crate) execution_id: String,
    pub(crate) source_reference_id: String,
    pub(crate) eligible_at_ms: i64,
    pub(crate) created_at_ms: i64,
}

impl RuntimeExecutionEnqueueRequest {
    pub(crate) fn new_now() -> Result<Self, String> {
        let now_ms = system_epoch_milliseconds()?;
        Ok(Self {
            execution_id: Uuid::new_v4().to_string(),
            source_reference_id: Uuid::new_v4().to_string(),
            eligible_at_ms: now_ms,
            created_at_ms: now_ms,
        })
    }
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

pub(crate) async fn persist_runtime_input(
    store: &ExecutionStore,
    event: &Event,
    input: &RouterInput,
    config: &RuntimeExecutionConfig,
    request: RuntimeExecutionEnqueueRequest,
) -> Result<PersistedEventExecution, String> {
    let execution_id = request.execution_id.clone();
    let event_id = event.event_id.clone();
    let execution = NewExecution {
        execution_id: execution_id.clone(),
        execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
        mode: ExecutionMode::Runtime,
        input: serde_json::to_value(RuntimeExecutionInput {
            source_event: event.clone(),
            input: RuntimeInputSnapshot::from(input),
        })
        .map_err(|err| {
            format!(
                "runtime execution input serialization failed: execution_id={execution_id} event_id={event_id} error={err}"
            )
        })?,
        config: serde_json::to_value(config).map_err(|err| {
            format!(
                "runtime execution config serialization failed: execution_id={execution_id} event_id={event_id} error={err}"
            )
        })?,
        eligible_at_ms: request.eligible_at_ms,
        created_at_ms: request.created_at_ms,
    };
    let source_reference = NewExecutionEventReference {
        reference_id: request.source_reference_id,
        execution_id,
        component_call_id: None,
        event_id,
        kind: EventReferenceKind::Source,
        position: 0,
        created_at_ms: request.created_at_ms,
    };
    store
        .persist_event_with_execution(event, execution, source_reference)
        .await
        .map_err(|err| err.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RuntimeExecutionClaimRequest {
    pub(crate) worker_id: String,
    pub(crate) claim_token: String,
    pub(crate) claimed_at_ms: i64,
    pub(crate) lease_expires_at_ms: i64,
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
    CompletionUnknown(String),
}

/// Execution-owned capability for one cognition component's paid embedding
/// requests. It carries all durable identities explicitly and is created by
/// the runtime runner, never inferred by Gemini or graph code.
pub(crate) struct RuntimeEmbeddingRequestScope {
    store: ExecutionStore,
    execution_id: String,
    component_call_id: String,
    claim_token: String,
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
        claim: &ExecutionClaim,
        component_input: Value,
        component_settings: Value,
        component_model: Option<String>,
        provider_request_budget: Option<ProviderRequestBudget>,
        clock: Arc<dyn ExecutionClock>,
    ) -> Self {
        Self {
            store,
            execution_id: claim.execution.execution_id.clone(),
            component_call_id: cognition_component_call_id(&claim.execution.execution_id),
            claim_token: claim.claim_token.clone(),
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
                &self.claim_token,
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

    fn attach_observations_to_report(
        &self,
        report: &mut RuntimeExecutionReport,
    ) -> Result<(), String> {
        let observations = self.observations()?;
        if observations.is_empty() {
            return Ok(());
        }
        let cognition = report
            .components
            .iter_mut()
            .find(|component| component.component_call_id == self.component_call_id)
            .ok_or_else(|| {
                format!(
                    "runtime cognition component observation is missing: execution_id={} component_call_id={}",
                    self.execution_id, self.component_call_id
                )
            })?;
        let ComponentCallOutcome::Completed {
            memory_observations,
            ..
        } = &mut cognition.outcome
        else {
            return Err(format!(
                "runtime cognition component cannot retain embedding observations after a non-completed outcome: execution_id={} component_call_id={}",
                self.execution_id, self.component_call_id
            ));
        };
        let embedding_observations = serde_json::to_value(observations).map_err(|error| {
            format!(
                "embedding observations serialization failed: execution_id={} component_call_id={} error={error}",
                self.execution_id, self.component_call_id
            )
        })?;
        *memory_observations = Some(json!({
            "cognition": memory_observations.take(),
            "embedding_observations": embedding_observations,
        }));
        Ok(())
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
        execution: &ExecutionRecord,
    ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure>;

    async fn execute(
        &self,
        claim: &ExecutionClaim,
        prepared: &PreparedRuntimeExecution,
    ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure>;
}

pub(crate) async fn recover_stale_runtime_executions(
    state: &AppState,
    now_ms: i64,
) -> Result<StaleRecoveryResult, String> {
    ExecutionStore::new(state.services.db.clone())
        .recover_stale_of_kind(RUNTIME_EXECUTION_KIND, now_ms)
        .await
        .map_err(|err| err.to_string())
}

pub(crate) async fn process_next_runtime_execution(
    state: &AppState,
    request: RuntimeExecutionClaimRequest,
    clock: Arc<dyn ExecutionClock>,
) -> Result<Option<ExecutionRecord>, String> {
    let store = ExecutionStore::new(state.services.db.clone());
    let runner = runtime_execution_runner(state.clone(), clock.clone());
    process_next_with_runner(&store, runner.as_ref(), request, clock.as_ref()).await
}

pub(crate) async fn claim_next_runtime_execution(
    store: &ExecutionStore,
    request: RuntimeExecutionClaimRequest,
) -> Result<Option<ExecutionClaim>, String> {
    store
        .claim_next_of_kind(
            RUNTIME_EXECUTION_KIND,
            &request.worker_id,
            &request.claim_token,
            request.claimed_at_ms,
            request.lease_expires_at_ms,
        )
        .await
        .map_err(|err| err.to_string())
}

pub(crate) async fn process_next_with_runner(
    store: &ExecutionStore,
    runner: &dyn RuntimeExecutionRunner,
    request: RuntimeExecutionClaimRequest,
    clock: &dyn ExecutionClock,
) -> Result<Option<ExecutionRecord>, String> {
    let Some(claim) = claim_next_runtime_execution(store, request).await? else {
        return Ok(None);
    };
    process_claimed_runtime_execution(store, runner, claim, clock)
        .await
        .map(Some)
}

pub(crate) async fn process_claimed_runtime_execution(
    store: &ExecutionStore,
    runner: &dyn RuntimeExecutionRunner,
    claim: ExecutionClaim,
    clock: &dyn ExecutionClock,
) -> Result<ExecutionRecord, String> {
    let execution_id = claim.execution.execution_id.clone();
    if claim.execution.execution_kind != RUNTIME_EXECUTION_KIND {
        let error = format!(
            "runtime worker claimed unsupported execution kind: execution_id={} kind={}",
            execution_id, claim.execution.execution_kind
        );
        return finish_claimed_failure(
            store,
            &claim,
            RuntimeExecutionFailure::Failed(error),
            clock,
        )
        .await;
    }

    let prepared = match runner.prepare(&claim.execution).await {
        Ok(prepared) => prepared,
        Err(failure) => return finish_claimed_failure(store, &claim, failure, clock).await,
    };
    persist_consumed_references(store, &claim, &prepared, clock.now_ms()?).await?;

    store
        .set_recovery_safety(
            &execution_id,
            &claim.claim_token,
            RecoverySafety::CompletionMayBeUnknown,
            clock.now_ms()?,
        )
        .await
        .map_err(|err| err.to_string())?;

    let report = match runner.execute(&claim, &prepared).await {
        Ok(report) => report,
        Err(failure) => return finish_claimed_failure(store, &claim, failure, clock).await,
    };
    if let Err(error) = persist_runtime_report(store, &claim, &report).await {
        eprintln!(
            "RUNTIME_EXECUTION_ARTIFACT_ERROR execution_id={} claim_token={} recovery_safety=completion_may_be_unknown error={}",
            execution_id, claim.claim_token, error
        );
        return Err(error);
    }
    store
        .finish_execution(
            &execution_id,
            &claim.claim_token,
            report.terminal,
            clock.now_ms()?,
        )
        .await
        .map_err(|err| err.to_string())
}

async fn finish_claimed_failure(
    store: &ExecutionStore,
    claim: &ExecutionClaim,
    failure: RuntimeExecutionFailure,
    clock: &dyn ExecutionClock,
) -> Result<ExecutionRecord, String> {
    let outcome = match failure {
        RuntimeExecutionFailure::Failed(error) => ExecutionTerminalOutcome::Failed { error },
        RuntimeExecutionFailure::BudgetStopped(error) => {
            ExecutionTerminalOutcome::BudgetStopped { error }
        }
        RuntimeExecutionFailure::CompletionUnknown(reason) => {
            ExecutionTerminalOutcome::CompletionUnknown { reason }
        }
    };
    store
        .finish_execution(
            &claim.execution.execution_id,
            &claim.claim_token,
            outcome,
            clock.now_ms()?,
        )
        .await
        .map_err(|err| err.to_string())
}

async fn persist_consumed_references(
    store: &ExecutionStore,
    claim: &ExecutionClaim,
    prepared: &PreparedRuntimeExecution,
    created_at_ms: i64,
) -> Result<(), String> {
    let existing = store
        .list_event_references(&claim.execution.execution_id)
        .await
        .map_err(|err| err.to_string())?;
    for (position, event) in prepared.consumed_events.iter().enumerate() {
        let position = i64::try_from(position)
            .map_err(|_| "consumed event position exceeds signed 64-bit range".to_string())?;
        let reference = NewExecutionEventReference {
            reference_id: format!("{}:consumed:{}", claim.execution.execution_id, position),
            execution_id: claim.execution.execution_id.clone(),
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
                    "existing consumed reference does not match retry: execution_id={} reference_id={}",
                    claim.execution.execution_id, reference.reference_id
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
    claim: &ExecutionClaim,
    report: &RuntimeExecutionReport,
) -> Result<(), String> {
    let existing_component_call_ids = store
        .list_component_calls(&claim.execution.execution_id)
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
                .start_component_call(
                    NewComponentCall {
                        component_call_id: component.component_call_id.clone(),
                        execution_id: claim.execution.execution_id.clone(),
                        component: component.component.clone(),
                        input: component.input.clone(),
                        rendered_prompt: component.rendered_prompt.clone(),
                        model: component.model.clone(),
                        settings: component.settings.clone(),
                        started_at_ms: component.started_at_ms,
                    },
                    &claim.claim_token,
                )
                .await
                .map_err(|err| err.to_string())?;
        }
        store
            .finish_component_call(
                &claim.execution.execution_id,
                &component.component_call_id,
                &claim.claim_token,
                component.outcome.clone(),
                component.finished_at_ms,
            )
            .await
            .map_err(|err| err.to_string())?;
        for usage in &component.usage {
            store
                .record_call_usage(CallUsageRecord {
                    call_id: usage.call_id.clone(),
                    execution_id: claim.execution.execution_id.clone(),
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
                execution_id: claim.execution.execution_id.clone(),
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
        execution: &ExecutionRecord,
    ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure> {
        let input: RuntimeExecutionInput = serde_json::from_value(execution.input.clone())
            .map_err(|err| {
                RuntimeExecutionFailure::Failed(format!(
                    "invalid persisted runtime input: execution_id={} error={err}",
                    execution.execution_id
                ))
            })?;
        let config: RuntimeExecutionConfig = serde_json::from_value(execution.config.clone())
            .map_err(|err| {
                RuntimeExecutionFailure::Failed(format!(
                    "invalid persisted runtime config: execution_id={} error={err}",
                    execution.execution_id
                ))
            })?;
        validate_runtime_capability_snapshot(&self.state, &config).map_err(|error| {
            RuntimeExecutionFailure::Failed(format!(
                "runtime capability snapshot mismatch: execution_id={} error={error}",
                execution.execution_id
            ))
        })?;
        let persisted_source = self
            .state
            .services
            .event_store
            .get_by_id(&input.source_event.event_id)
            .await
            .map_err(|err| RuntimeExecutionFailure::Failed(err.to_string()))?
            .ok_or_else(|| {
                RuntimeExecutionFailure::Failed(format!(
                    "persisted source event is missing: execution_id={} event_id={}",
                    execution.execution_id, input.source_event.event_id
                ))
            })?;
        let persisted_source_value = serde_json::to_value(&persisted_source).map_err(|err| {
            RuntimeExecutionFailure::Failed(format!(
                "persisted source event serialization failed: execution_id={} event_id={} error={err}",
                execution.execution_id, input.source_event.event_id
            ))
        })?;
        let execution_source_value = serde_json::to_value(&input.source_event).map_err(|err| {
            RuntimeExecutionFailure::Failed(format!(
                "execution source event serialization failed: execution_id={} event_id={} error={err}",
                execution.execution_id, input.source_event.event_id
            ))
        })?;
        if persisted_source_value != execution_source_value {
            return Err(RuntimeExecutionFailure::Failed(format!(
                "persisted source event differs from execution input: execution_id={} event_id={}",
                execution.execution_id, input.source_event.event_id
            )));
        }
        validate_runtime_input_snapshot(&input).map_err(|error| {
            RuntimeExecutionFailure::Failed(format!(
                "runtime input snapshot mismatch: execution_id={} event_id={} error={error}",
                execution.execution_id, input.source_event.event_id
            ))
        })?;
        let consumed_events =
            load_history_ending_at_source(&self.state, &input.source_event, config.history_limit)
                .await
                .map_err(RuntimeExecutionFailure::Failed)?;
        Ok(PreparedRuntimeExecution {
            consumed_events,
            config,
        })
    }

    async fn execute(
        &self,
        claim: &ExecutionClaim,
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
                claim.execution.execution_id
            ))
        })?;
        let cognition_settings =
            serde_json::to_value(&prepared.config.router).map_err(|error| {
                RuntimeExecutionFailure::Failed(format!(
                "runtime cognition settings serialization failed: execution_id={} error={error}",
                claim.execution.execution_id
            ))
            })?;
        let embedding_scope = Arc::new(RuntimeEmbeddingRequestScope::new(
            ExecutionStore::new(self.state.services.db.clone()),
            claim,
            cognition_input,
            cognition_settings,
            Some(prepared.config.router.multimodal_embedding_model.clone()),
            None,
            self.clock.clone(),
        ));
        let mode = match claim.execution.mode {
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
        if let Some(error) = embedding_scope.persistence_failure() {
            return Err(RuntimeExecutionFailure::CompletionUnknown(format!(
                "embedding observation persistence may be incomplete: execution_id={} error={error}",
                claim.execution.execution_id
            )));
        }
        let collected = collector
            .lock()
            .map_err(|_| {
                RuntimeExecutionFailure::CompletionUnknown(format!(
                    "execution event collector lock poisoned: execution_id={}",
                    claim.execution.execution_id
                ))
            })?
            .clone();
        if let Some(error) = collected.error {
            return Err(RuntimeExecutionFailure::CompletionUnknown(format!(
                "produced event persistence may be incomplete: execution_id={} error={error}",
                claim.execution.execution_id
            )));
        }
        let mut report = build_runtime_report(
            &claim.execution,
            result.map_err(|err| err.to_string()),
            collected.events,
            self.clock.as_ref(),
        )
        .map_err(RuntimeExecutionFailure::CompletionUnknown)?;
        embedding_scope
            .attach_observations_to_report(&mut report)
            .map_err(RuntimeExecutionFailure::CompletionUnknown)?;
        Ok(report)
    }
}

#[derive(Debug, Clone, Default)]
struct CollectedEvents {
    events: Vec<Event>,
    error: Option<String>,
}

fn execution_event_emitter(
    state: AppState,
    collector: Arc<Mutex<CollectedEvents>>,
) -> Arc<dyn Fn(Event) + Send + Sync> {
    Arc::new(move |event| {
        let event_id = event.event_id.clone();
        let state = state.clone();
        let result = tokio::task::block_in_place(|| {
            Handle::current().block_on(record_event(&state, event.clone()))
        });
        let mut collected = collector
            .lock()
            .expect("execution event collector lock poisoned");
        match result {
            Ok(_) => collected.events.push(event),
            Err(error) => {
                let message = format!("event_id={event_id} error={error}");
                eprintln!("RUNTIME_EXECUTION_EVENT_ERROR {message}");
                if collected.error.is_none() {
                    collected.error = Some(message);
                }
            }
        }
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
            components.push(component_inspection_from_event(
                execution,
                event,
                call_id.clone(),
                component,
                finished_at_ms,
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
            memory_observations: (component == "cognition")
                .then(|| event.payload.get("output").cloned())
                .flatten(),
            memory_changes: None,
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

fn validate_runtime_capability_snapshot(
    state: &AppState,
    config: &RuntimeExecutionConfig,
) -> Result<(), String> {
    let runtime_tools = serde_json::to_value(&state.runtime.modules.runtime.tools)
        .map_err(|err| format!("runtime tool configuration serialization failed: {err}"))?;
    if runtime_tools != config.runtime_tools {
        return Err("runtime tool definitions changed after enqueue".to_string());
    }
    let router = &state.config.router;
    let current_router = RuntimeRouterConfigSnapshot {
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
    };
    if current_router != config.router {
        return Err("router configuration changed after enqueue".to_string());
    }
    let recall = &state.config.conversation_recall;
    let current_recall = RuntimeConversationRecallConfigSnapshot {
        enabled: recall.enabled,
        top_k_hits: recall.top_k_hits,
        surrounding_event_window: recall.surrounding_event_window,
        semantic_weight: recall.semantic_weight,
        recency_weight: recall.recency_weight,
        recency_tau_ms: recall.recency_tau_ms,
    };
    if current_recall != config.conversation_recall {
        return Err("conversation recall configuration changed after enqueue".to_string());
    }
    Ok(())
}

fn validate_runtime_input_snapshot(input: &RuntimeExecutionInput) -> Result<(), String> {
    let router_input = RouterInput::new(
        input.input.kind.clone(),
        input.input.text.clone(),
        input.input.images.clone(),
        input.input.audio.clone(),
    );
    if router_input.kind != input.input.kind
        || router_input.text != input.input.text
        || router_input.images != input.input.images
        || router_input.audio != input.input.audio
    {
        return Err("persisted media input is not normalized".to_string());
    }
    let expected_source = if router_input.kind == "scheduler_notice" {
        "scheduler"
    } else {
        "user"
    };
    if input.source_event.source != expected_source {
        return Err(format!(
            "source must be {expected_source}, got {}",
            input.source_event.source
        ));
    }
    if !input
        .source_event
        .meta
        .tags
        .iter()
        .any(|tag| tag == "input")
        || !input
            .source_event
            .meta
            .tags
            .iter()
            .any(|tag| tag == &format!("type:{}", router_input.kind))
    {
        return Err("source event input tags do not match the typed input".to_string());
    }
    let display_text = router_input.display_text();
    let payload_matches = if router_input.kind == "scheduler_notice" {
        input
            .source_event
            .payload
            .get("text")
            .and_then(Value::as_str)
            == Some(display_text.as_str())
    } else if router_input.has_media() || router_input.kind == "sensory" {
        input.source_event.payload == router_input.event_payload()
    } else {
        input.source_event.payload == json!({"text": display_text})
    };
    let expected_modality = if router_input.has_media() || router_input.kind == "sensory" {
        "sensory"
    } else {
        "text"
    };
    if input.source_event.modality != expected_modality || !payload_matches {
        return Err("source event modality or payload differs from the typed input".to_string());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::config::DbConfig;
    use crate::db::Db;
    use crate::event::rehydrate_event;
    use crate::execution_store::ExecutionStatus;
    use tokio::sync::Notify;

    struct TestDatabase {
        db: Arc<Db>,
        store: ExecutionStore,
        directory: PathBuf,
    }

    impl TestDatabase {
        async fn new(test_name: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "tsuki-runtime-execution-{test_name}-{}",
                Uuid::new_v4()
            ));
            let config = DbConfig {
                path: directory.join("core.db").to_string_lossy().into_owned(),
                remote_url: None,
            };
            let db = Db::connect(&config).await.expect("open isolated test db");
            let store = ExecutionStore::new(db.clone());
            Self {
                db,
                store,
                directory,
            }
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.directory) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    panic!(
                        "failed to remove isolated runtime test directory {}: {error}",
                        self.directory.display()
                    );
                }
            }
        }
    }

    #[derive(Debug)]
    struct FixedClock(i64);

    impl ExecutionClock for FixedClock {
        fn now_ms(&self) -> Result<i64, String> {
            Ok(self.0)
        }
    }

    struct StubRunner {
        store: ExecutionStore,
        db: Arc<Db>,
        calls: Arc<AtomicUsize>,
        no_action: bool,
        expected_mode: ExecutionMode,
    }

    struct BlockingPaidEffectRunner {
        db: Arc<Db>,
        entered_effect: Arc<Notify>,
        release_effect: Arc<Notify>,
    }

    #[async_trait]
    impl RuntimeExecutionRunner for BlockingPaidEffectRunner {
        async fn prepare(
            &self,
            _execution: &ExecutionRecord,
        ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure> {
            let source = self
                .db
                .get_event_by_id("source-event")
                .await
                .unwrap()
                .unwrap();
            Ok(PreparedRuntimeExecution {
                consumed_events: vec![source],
                config: test_config(),
            })
        }

        async fn execute(
            &self,
            _claim: &ExecutionClaim,
            _prepared: &PreparedRuntimeExecution,
        ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure> {
            self.entered_effect.notify_one();
            self.release_effect.notified().await;
            Ok(RuntimeExecutionReport {
                terminal: ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(json!({"actions": []})),
                },
                components: Vec::new(),
                produced_events: Vec::new(),
            })
        }
    }

    #[async_trait]
    impl RuntimeExecutionRunner for StubRunner {
        async fn prepare(
            &self,
            _execution: &ExecutionRecord,
        ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure> {
            let source = self
                .db
                .get_event_by_id("source-event")
                .await
                .unwrap()
                .unwrap();
            Ok(PreparedRuntimeExecution {
                consumed_events: vec![source.clone()],
                config: test_config(),
            })
        }

        async fn execute(
            &self,
            claim: &ExecutionClaim,
            _prepared: &PreparedRuntimeExecution,
        ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(claim.execution.mode, self.expected_mode);
            assert_eq!(
                self.store
                    .get_execution(&claim.execution.execution_id)
                    .await
                    .unwrap()
                    .unwrap()
                    .recovery_safety,
                RecoverySafety::CompletionMayBeUnknown
            );
            let terminal = if self.no_action {
                ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(json!({"actions": []})),
                }
            } else {
                self.db
                    .insert_event(&event("produced-event"))
                    .await
                    .unwrap();
                ExecutionTerminalOutcome::Completed {
                    output: json!({"actions": ["user_reply"]}),
                }
            };
            let components = if self.no_action {
                Vec::new()
            } else {
                vec![RuntimeComponentInspection {
                    component_call_id: "component-call".to_string(),
                    component: "decision".to_string(),
                    input: json!({"prompt": "choose"}),
                    rendered_prompt: Some("choose".to_string()),
                    model: Some("fixture".to_string()),
                    settings: json!({"temperature": null}),
                    outcome: ComponentCallOutcome::Completed {
                        output: json!({"actions": ["user_reply"]}),
                        memory_observations: None,
                        memory_changes: None,
                    },
                    started_at_ms: 20,
                    finished_at_ms: 21,
                    usage: vec![RuntimeCallUsage {
                        call_id: "call-1".to_string(),
                        provider_call_id: Some("provider-1".to_string()),
                        kind: PaidCallKind::Llm,
                        model: Some("fixture".to_string()),
                        input_tokens: Some(3),
                        output_tokens: Some(2),
                        total_tokens: Some(5),
                        reasoning_tokens: None,
                        cached_input_tokens: None,
                        elapsed_ms: Some(1),
                        error: None,
                        created_at_ms: 21,
                    }],
                }]
            };
            let produced_events = if self.no_action {
                Vec::new()
            } else {
                vec![RuntimeProducedEvent {
                    reference_id: "produced-reference".to_string(),
                    event_id: "produced-event".to_string(),
                    component_call_id: Some("component-call".to_string()),
                    position: 0,
                    created_at_ms: 21,
                }]
            };
            Ok(RuntimeExecutionReport {
                terminal,
                components,
                produced_events,
            })
        }
    }

    fn event(event_id: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "user".to_string(),
            "text".to_string(),
            json!({"text": "hello"}),
            vec!["input".to_string(), "type:message".to_string()],
        )
    }

    #[test]
    fn scheduler_notice_snapshot_accepts_the_same_canonical_event_as_its_source() {
        let source_event = crate::event::contracts::scheduler_notice(json!({
            "schedule_id": "morning-check",
            "scheduled_at": "2026-09-12T09:00:00Z",
            "action": {"kind": "emit_message", "message": "check in"},
            "text": "scheduler notice: morning-check",
        }));
        let input = RuntimeExecutionInput {
            source_event,
            input: RuntimeInputSnapshot {
                kind: "scheduler_notice".to_string(),
                text: "scheduler notice: morning-check".to_string(),
                images: Vec::new(),
                audio: Vec::new(),
            },
        };

        validate_runtime_input_snapshot(&input).expect("scheduler input contract must validate");
    }

    fn test_config() -> RuntimeExecutionConfig {
        RuntimeExecutionConfig {
            history_limit: 8,
            thought_process: BasicThoughtProcessConfig {
                model: "fixture".to_string(),
                temperature: None,
                max_output_tokens: Some(128),
                max_tool_rounds: 0,
                base_instructions: "base".to_string(),
                decision_instructions: "decision".to_string(),
                action_execution_instructions: "action".to_string(),
                decision_action_planning_instructions: "plan".to_string(),
                deliberation_contributor_instructions: "contribute".to_string(),
                deliberation_contributor_context_template: "{{context}}".to_string(),
                perform_task_instructions: "perform".to_string(),
                active_deliberation_modules: Vec::new(),
            },
            router: RuntimeRouterConfigSnapshot {
                query_terms_max: 8,
                active_state_limit: 8,
                multimodal_embedding_enabled: false,
                multimodal_embedding_shadow_enabled: false,
                multimodal_embedding_primary_source: "text".to_string(),
                multimodal_embedding_model: "fixture".to_string(),
                multimodal_embedding_output_dimensionality: 0,
                symbolizer_model: None,
                router_model: "fixture".to_string(),
            },
            conversation_recall: RuntimeConversationRecallConfigSnapshot {
                enabled: false,
                top_k_hits: 0,
                surrounding_event_window: 0,
                semantic_weight: 0.0,
                recency_weight: 0.0,
                recency_tau_ms: 1.0,
            },
            runtime_tools: json!([]),
        }
    }

    async fn enqueue(test_db: &TestDatabase, execution_id: &str, mode: ExecutionMode) {
        let source = event("source-event");
        let execution = NewExecution {
            execution_id: execution_id.to_string(),
            execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
            mode,
            input: json!({"source": "test"}),
            config: json!({"model": "fixture"}),
            eligible_at_ms: 1,
            created_at_ms: 1,
        };
        test_db
            .store
            .persist_event_with_execution(
                &source,
                execution,
                NewExecutionEventReference {
                    reference_id: format!("source-reference-{execution_id}"),
                    execution_id: execution_id.to_string(),
                    component_call_id: None,
                    event_id: source.event_id.clone(),
                    kind: EventReferenceKind::Source,
                    position: 0,
                    created_at_ms: 1,
                },
            )
            .await
            .unwrap();
    }

    fn claim_request(token: &str) -> RuntimeExecutionClaimRequest {
        RuntimeExecutionClaimRequest {
            worker_id: "worker".to_string(),
            claim_token: token.to_string(),
            claimed_at_ms: 10,
            lease_expires_at_ms: 100,
        }
    }

    fn claimed_execution_record() -> ExecutionRecord {
        ExecutionRecord {
            execution_id: "execution-inspection".to_string(),
            execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Runtime,
            status: ExecutionStatus::Running,
            input: json!({"fixture": true}),
            config: json!({"fixture": true}),
            output: None,
            error: None,
            eligible_at_ms: 1,
            created_at_ms: 1,
            updated_at_ms: 2,
            started_at_ms: Some(2),
            finished_at_ms: None,
            claim_owner: Some("worker".to_string()),
            claim_token: Some("token".to_string()),
            lease_expires_at_ms: Some(100),
            attempt_count: 1,
            recovery_safety: RecoverySafety::CompletionMayBeUnknown,
            completion_unknown_reason: None,
            operator_disposition: None,
            operator_disposition_reason: None,
        }
    }

    #[test]
    fn component_inspection_preserves_typed_inputs_prompts_models_and_settings() {
        let execution = claimed_execution_record();
        for (ordinal, component) in ["deliberation:curiosity", "decision"]
            .into_iter()
            .enumerate()
        {
            let input = json!({
                "origin": {"kind": "runtime"},
                "component": component,
                "typed": true
            });
            let rendered_prompt = format!("rendered prompt for {component}");
            let model = format!("model-{ordinal}");
            let settings = json!({
                "adapter": {"kind": "runtime", "model": model},
                "authorization": {"kind": "runtime"}
            });
            let event = crate::event::contracts::thought_process_component(
                "run-inspection",
                component,
                serde_json::Map::from_iter([
                    ("input".to_string(), input.clone()),
                    (
                        "rendered_prompt".to_string(),
                        json!(rendered_prompt.clone()),
                    ),
                    ("model".to_string(), json!(model.clone())),
                    ("settings".to_string(), settings.clone()),
                    ("output".to_string(), json!({"ok": true})),
                    ("elapsed_ms".to_string(), json!(3)),
                ]),
                None,
            );

            let inspection = component_inspection_from_event(
                &execution,
                &event,
                format!("component-call-{ordinal}"),
                component,
                10,
            )
            .expect("component observation must map directly");

            assert_eq!(inspection.input, input);
            assert_eq!(
                inspection.rendered_prompt.as_deref(),
                Some(rendered_prompt.as_str())
            );
            assert_eq!(inspection.model.as_deref(), Some(model.as_str()));
            assert_eq!(inspection.settings, settings);
        }
    }

    #[test]
    fn provider_call_usage_preserves_each_request_and_unknown_values() {
        let usage = json!({
            "input_tokens": 11,
            "output_tokens": 7,
            "total_tokens": 18,
            "provider_calls": [
                {
                    "provider_response_id": "response-1",
                    "elapsed_ms": 7,
                    "usage": {
                        "input_tokens": 3,
                        "output_tokens": 2,
                        "total_tokens": 5,
                        "reasoning_tokens": null,
                        "cached_input_tokens": 1
                    },
                    "error": null
                },
                {
                    "provider_response_id": null,
                    "elapsed_ms": 11,
                    "usage": null,
                    "error": "timeout"
                }
            ]
        });

        let calls = runtime_usage_from_component_payload(
            Some(&usage),
            "component-call",
            Some("fixture"),
            10,
        );

        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].provider_call_id.as_deref(), Some("response-1"));
        assert_eq!(calls[0].total_tokens, Some(5));
        assert_eq!(calls[0].elapsed_ms, Some(7));
        assert_eq!(calls[0].error, None);
        assert_eq!(calls[1].provider_call_id, None);
        assert_eq!(calls[1].total_tokens, None);
        assert_eq!(calls[1].elapsed_ms, Some(11));
        assert_eq!(calls[1].error.as_deref(), Some("timeout"));
    }

    #[tokio::test]
    async fn runtime_embedding_scope_durably_records_elapsed_time_and_error() {
        let test_db = TestDatabase::new("embedding-observation-durable-row").await;
        enqueue(&test_db, "embedding-execution", ExecutionMode::Runtime).await;
        let claim = test_db
            .store
            .claim_next_of_kind(
                RUNTIME_EXECUTION_KIND,
                "embedding-worker",
                "embedding-claim",
                10,
                100,
            )
            .await
            .expect("embedding claim lookup must succeed")
            .expect("embedding execution must be claimable");
        let scope = RuntimeEmbeddingRequestScope::new(
            ExecutionStore::new(test_db.db.clone()),
            &claim,
            json!({"events": ["captured"]}),
            json!({"multimodal_embedding": true}),
            Some("fixture-embedding-model".to_string()),
            None,
            Arc::new(FixedClock(42)),
        );

        let reservation = scope
            .reserve_before_transport("fixture-embedding-model")
            .await
            .expect("component boundary must start before transport");
        scope
            .record_observation(EmbeddingProviderObservation {
                call_id: reservation.call_id.clone(),
                model: "fixture-embedding-model".to_string(),
                elapsed_ms: 17,
                provider_response_id: Some("provider-embedding-1".to_string()),
                input_tokens: None,
                output_tokens: None,
                total_tokens: None,
                error: Some("fixture transport failure".to_string()),
            })
            .await
            .expect("embedding observation must persist immediately");

        let usages = test_db
            .store
            .list_call_usage("embedding-execution")
            .await
            .expect("embedding usage must load");
        assert_eq!(usages.len(), 1);
        assert_eq!(usages[0].call_id, reservation.call_id);
        assert_eq!(usages[0].kind, PaidCallKind::Embedding);
        assert_eq!(usages[0].elapsed_ms, Some(17));
        assert_eq!(
            usages[0].error.as_deref(),
            Some("fixture transport failure")
        );
        assert_eq!(
            usages[0].component_call_id.as_deref(),
            Some("embedding-execution:component:cognition")
        );
    }

    #[tokio::test]
    async fn eligible_event_is_durable_before_publication_can_run() {
        let test_db = TestDatabase::new("enqueue-before-publication").await;
        let source = event("source-event");
        let result = persist_runtime_input(
            &test_db.store,
            &source,
            &RouterInput::from_text("message", "hello"),
            &test_config(),
            RuntimeExecutionEnqueueRequest {
                execution_id: "execution-1".to_string(),
                source_reference_id: "source-reference".to_string(),
                eligible_at_ms: 1,
                created_at_ms: 1,
            },
        )
        .await
        .expect("atomic enqueue must succeed before caller publishes");

        assert_eq!(result.execution.status, ExecutionStatus::Pending);
        assert!(test_db
            .db
            .get_event_by_id("source-event")
            .await
            .unwrap()
            .is_some());
        assert_eq!(
            test_db
                .store
                .list_event_references("execution-1")
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn repeated_inputs_create_distinct_durable_work() {
        let test_db = TestDatabase::new("repeated-input").await;
        for ordinal in 1..=2 {
            let source = event(&format!("source-event-{ordinal}"));
            persist_runtime_input(
                &test_db.store,
                &source,
                &RouterInput::from_text("sensory", "same rain"),
                &test_config(),
                RuntimeExecutionEnqueueRequest {
                    execution_id: format!("execution-{ordinal}"),
                    source_reference_id: format!("source-reference-{ordinal}"),
                    eligible_at_ms: ordinal,
                    created_at_ms: ordinal,
                },
            )
            .await
            .unwrap();
        }

        assert_eq!(test_db.store.list_executions(10).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn durable_claim_records_components_usage_and_event_references() {
        let test_db = TestDatabase::new("durable-claim").await;
        enqueue(&test_db, "execution-1", ExecutionMode::Runtime).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let runner = StubRunner {
            store: ExecutionStore::new(test_db.db.clone()),
            db: test_db.db.clone(),
            calls: calls.clone(),
            no_action: false,
            expected_mode: ExecutionMode::Runtime,
        };

        let completed = process_next_with_runner(
            &test_db.store,
            &runner,
            claim_request("claim-1"),
            &FixedClock(30),
        )
        .await
        .unwrap()
        .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(completed.status, ExecutionStatus::Completed);
        assert_eq!(
            test_db
                .store
                .list_component_calls("execution-1")
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            test_db
                .store
                .list_call_usage("execution-1")
                .await
                .unwrap()
                .len(),
            1
        );
        let references = test_db
            .store
            .list_event_references("execution-1")
            .await
            .unwrap();
        assert_eq!(
            references
                .iter()
                .filter(|reference| reference.kind == EventReferenceKind::Consumed)
                .count(),
            1
        );
        assert_eq!(
            references
                .iter()
                .filter(|reference| reference.kind == EventReferenceKind::Produced)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn runtime_processor_leaves_earlier_foreign_kind_pending() {
        let test_db = TestDatabase::new("runtime-kind-isolation").await;
        let foreign_source = event("foreign-source-event");
        test_db
            .store
            .persist_event_with_execution(
                &foreign_source,
                NewExecution {
                    execution_id: "foreign-execution".to_string(),
                    execution_kind: "component_experiment".to_string(),
                    mode: ExecutionMode::Experiment,
                    input: json!({"source": "foreign"}),
                    config: json!({"adapter": "fixture"}),
                    eligible_at_ms: 0,
                    created_at_ms: 0,
                },
                NewExecutionEventReference {
                    reference_id: "foreign-source-reference".to_string(),
                    execution_id: "foreign-execution".to_string(),
                    component_call_id: None,
                    event_id: foreign_source.event_id.clone(),
                    kind: EventReferenceKind::Source,
                    position: 0,
                    created_at_ms: 0,
                },
            )
            .await
            .expect("foreign execution must be pending first");
        enqueue(&test_db, "runtime-execution", ExecutionMode::Runtime).await;
        let runner = StubRunner {
            store: ExecutionStore::new(test_db.db.clone()),
            db: test_db.db.clone(),
            calls: Arc::new(AtomicUsize::new(0)),
            no_action: true,
            expected_mode: ExecutionMode::Runtime,
        };

        let completed = process_next_with_runner(
            &test_db.store,
            &runner,
            claim_request("runtime-claim"),
            &FixedClock(30),
        )
        .await
        .expect("runtime claim must succeed")
        .expect("runtime work must be present");

        assert_eq!(completed.execution_id, "runtime-execution");
        assert_eq!(completed.status, ExecutionStatus::CompletedNoAction);
        assert_eq!(
            test_db
                .store
                .get_execution("foreign-execution")
                .await
                .expect("foreign lookup")
                .expect("foreign execution")
                .status,
            ExecutionStatus::Pending
        );
    }

    #[tokio::test]
    async fn no_selected_action_finishes_as_completed_no_action() {
        let test_db = TestDatabase::new("no-action").await;
        enqueue(&test_db, "execution-1", ExecutionMode::Runtime).await;
        let runner = StubRunner {
            store: ExecutionStore::new(test_db.db.clone()),
            db: test_db.db.clone(),
            calls: Arc::new(AtomicUsize::new(0)),
            no_action: true,
            expected_mode: ExecutionMode::Runtime,
        };

        let completed = process_next_with_runner(
            &test_db.store,
            &runner,
            claim_request("claim-1"),
            &FixedClock(30),
        )
        .await
        .unwrap()
        .unwrap();

        assert_eq!(completed.status, ExecutionStatus::CompletedNoAction);
    }

    #[tokio::test]
    async fn restart_recovery_requeues_only_work_without_completion_risk() {
        let test_db = TestDatabase::new("restart-recovery").await;
        enqueue(&test_db, "retryable", ExecutionMode::Runtime).await;
        test_db
            .store
            .claim_next("worker", "retryable-token", 1, 10)
            .await
            .unwrap();
        let second = event("source-event-2");
        test_db
            .store
            .persist_event_with_execution(
                &second,
                NewExecution {
                    execution_id: "uncertain".to_string(),
                    execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
                    mode: ExecutionMode::Runtime,
                    input: json!({}),
                    config: json!({}),
                    eligible_at_ms: 2,
                    created_at_ms: 2,
                },
                NewExecutionEventReference {
                    reference_id: "source-reference-2".to_string(),
                    execution_id: "uncertain".to_string(),
                    component_call_id: None,
                    event_id: second.event_id.clone(),
                    kind: EventReferenceKind::Source,
                    position: 0,
                    created_at_ms: 2,
                },
            )
            .await
            .unwrap();
        test_db
            .store
            .claim_next("worker", "uncertain-token", 2, 10)
            .await
            .unwrap();
        test_db
            .store
            .set_recovery_safety(
                "uncertain",
                "uncertain-token",
                RecoverySafety::CompletionMayBeUnknown,
                3,
            )
            .await
            .unwrap();

        let recovered = test_db
            .store
            .recover_stale_of_kind(RUNTIME_EXECUTION_KIND, 10)
            .await
            .unwrap();

        assert_eq!(recovered.requeued_execution_ids, vec!["retryable"]);
        assert_eq!(
            recovered.completion_unknown_execution_ids,
            vec!["uncertain"]
        );
    }

    #[tokio::test]
    async fn lease_expiry_during_a_paid_effect_never_makes_the_execution_claimable_again() {
        let test_db = TestDatabase::new("lease-expiry-paid-effect").await;
        enqueue(&test_db, "execution-1", ExecutionMode::Runtime).await;
        let entered_effect = Arc::new(Notify::new());
        let release_effect = Arc::new(Notify::new());
        let runner = Arc::new(BlockingPaidEffectRunner {
            db: test_db.db.clone(),
            entered_effect: entered_effect.clone(),
            release_effect: release_effect.clone(),
        });
        let process_store = ExecutionStore::new(test_db.db.clone());
        let process_runner = runner.clone();
        let processing = tokio::spawn(async move {
            process_next_with_runner(
                &process_store,
                process_runner.as_ref(),
                RuntimeExecutionClaimRequest {
                    worker_id: "original-worker".to_string(),
                    claim_token: "original-token".to_string(),
                    claimed_at_ms: 10,
                    lease_expires_at_ms: 20,
                },
                &FixedClock(30),
            )
            .await
        });

        entered_effect.notified().await;
        let recovered = test_db
            .store
            .recover_stale_of_kind(RUNTIME_EXECUTION_KIND, 21)
            .await
            .unwrap();

        assert!(recovered.requeued_execution_ids.is_empty());
        assert_eq!(
            recovered.completion_unknown_execution_ids,
            vec!["execution-1"]
        );
        assert!(test_db
            .store
            .claim_next_of_kind(
                RUNTIME_EXECUTION_KIND,
                "replacement-worker",
                "replacement-token",
                21,
                40,
            )
            .await
            .unwrap()
            .is_none());

        release_effect.notify_one();
        assert!(processing.await.unwrap().is_err());
        assert_eq!(
            test_db
                .store
                .get_execution("execution-1")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::CompletionUnknown
        );
    }

    #[tokio::test]
    async fn experiment_claim_remains_isolated_from_canonical_event_emission() {
        let test_db = TestDatabase::new("experiment-isolation").await;
        enqueue(&test_db, "execution-1", ExecutionMode::Experiment).await;
        let runner = StubRunner {
            store: ExecutionStore::new(test_db.db.clone()),
            db: test_db.db.clone(),
            calls: Arc::new(AtomicUsize::new(0)),
            no_action: true,
            expected_mode: ExecutionMode::Experiment,
        };

        let completed = process_next_with_runner(
            &test_db.store,
            &runner,
            claim_request("claim-1"),
            &FixedClock(30),
        )
        .await
        .unwrap()
        .unwrap();

        assert_eq!(completed.status, ExecutionStatus::CompletedNoAction);
        assert_eq!(
            test_db.db.load_events(10, None, true).await.unwrap().len(),
            1
        );
        assert!(test_db
            .store
            .list_event_references("execution-1")
            .await
            .unwrap()
            .iter()
            .all(|reference| reference.kind != EventReferenceKind::Produced));
    }
}
