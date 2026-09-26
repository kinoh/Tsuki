use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::execution_store::{
    CallUsageRecord, ComponentCallOutcome, ExecutionMode, ExecutionRecord, ExecutionStore,
    ExecutionTerminalOutcome, NewComponentCall, NewExecution, PaidCallKind,
};
use crate::llm::{
    build_experiment_response_api_llm, LlmAdapter, LlmError, LlmProviderCall, LlmRequest,
    LlmResponse, LlmUsage, ResponseApiConfig,
};
use crate::provider_request_budget::{
    ProviderRequestBudget, ProviderRequestBudgetDeclaration, ProviderRequestBudgetSnapshot,
};

pub(crate) const COMPONENT_EXPERIMENT_EXECUTION_KIND: &str = "component_experiment";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdapterInvocationLimit {
    pub(crate) limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct AdapterInvocationAccounting {
    pub(crate) limit: usize,
    pub(crate) consumed: usize,
    pub(crate) remaining: usize,
}

impl AdapterInvocationLimit {
    pub(crate) fn initial_accounting(&self) -> AdapterInvocationAccounting {
        AdapterInvocationAccounting {
            limit: self.limit,
            consumed: 0,
            remaining: self.limit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ExperimentAdapterConfig {
    Fixture {
        response: FixtureResponse,
    },
    ResponseApi {
        model: String,
        instructions: String,
        temperature: Option<f32>,
        max_output_tokens: Option<u32>,
        paid_provider_request_limit: usize,
    },
}

impl ExperimentAdapterConfig {
    pub(crate) fn model(&self) -> Option<&str> {
        match self {
            Self::Fixture { .. } => None,
            Self::ResponseApi { model, .. } => Some(model),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentExperimentConfig {
    pub(crate) adapter: ExperimentAdapterConfig,
    pub(crate) adapter_invocation_limit: AdapterInvocationLimit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComponentExperimentState {
    Completed,
    Failed,
    BudgetStopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ComponentExperimentFailure {
    Configuration { message: String },
    Fixture { message: String },
    Adapter { message: String },
    ProviderRequestBudget { message: String },
    Output { message: String },
}

impl ComponentExperimentFailure {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Configuration { message }
            | Self::Fixture { message }
            | Self::Adapter { message }
            | Self::ProviderRequestBudget { message }
            | Self::Output { message } => message.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ComponentExperimentCall {
    pub(crate) ordinal: u32,
    pub(crate) elapsed_ms: u128,
    pub(crate) usage: Option<LlmUsage>,
    pub(crate) provider_calls: Vec<LlmProviderCall>,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentMemoryRead {
    pub(crate) kind: String,
    pub(crate) input: Value,
    pub(crate) output: Option<Value>,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentMemoryObservations {
    pub(crate) reads: Vec<ComponentMemoryRead>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ComponentMemoryChangeStatus {
    Intended,
    Applied,
    Failure { error: String },
    Unknown { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentMemoryChange {
    pub(crate) kind: String,
    pub(crate) input: Value,
    pub(crate) status: ComponentMemoryChangeStatus,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentMemoryChanges {
    pub(crate) changes: Vec<ComponentMemoryChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ComponentExperimentEnvelope<I, O> {
    pub(crate) component: String,
    pub(crate) input: I,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) configuration: Option<ComponentExperimentConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rendered_prompt: Option<String>,
    pub(crate) state: ComponentExperimentState,
    pub(crate) duration_ms: u128,
    pub(crate) adapter_invocations: AdapterInvocationAccounting,
    pub(crate) provider_request_budget: Option<ProviderRequestBudgetSnapshot>,
    pub(crate) calls: Vec<ComponentExperimentCall>,
    pub(crate) output: Option<O>,
    pub(crate) error: Option<ComponentExperimentFailure>,
    pub(crate) memory_observations: ComponentMemoryObservations,
    pub(crate) memory_changes: ComponentMemoryChanges,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixtureResponse {
    pub(crate) text: String,
    pub(crate) usage: Option<FixtureUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixtureUsage {
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) reasoning_tokens: Option<i64>,
    pub(crate) cached_input_tokens: Option<i64>,
}

struct FixtureAdapter {
    fixture: FixtureResponse,
}

#[async_trait]
impl LlmAdapter for FixtureAdapter {
    async fn respond(&self, _request: LlmRequest) -> Result<LlmResponse, LlmError> {
        Ok(LlmResponse {
            text: self.fixture.text.clone(),
            raw: json!({ "adapter": "fixture" }),
            tool_calls: Vec::new(),
            provider_calls: Vec::new(),
            usage: self.fixture.usage.as_ref().map(|usage| LlmUsage {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                total_tokens: usage.total_tokens,
                reasoning_tokens: usage.reasoning_tokens,
                cached_input_tokens: usage.cached_input_tokens,
            }),
            usage_stat_id: None,
        })
    }
}

pub(crate) fn build_experiment_adapter(
    config: &ComponentExperimentConfig,
) -> Result<(Arc<dyn LlmAdapter>, Option<ProviderRequestBudget>), ComponentExperimentFailure> {
    build_experiment_adapter_with_provider_request_budget(config, None)
}

/// Builds a tool-free adapter for an experiment. A full experiment supplies
/// one shared budget so every chargeable component reserves from the same
/// allowance; standalone component experiments retain their own budget.
pub(crate) fn build_experiment_adapter_with_provider_request_budget(
    config: &ComponentExperimentConfig,
    shared_provider_request_budget: Option<ProviderRequestBudget>,
) -> Result<(Arc<dyn LlmAdapter>, Option<ProviderRequestBudget>), ComponentExperimentFailure> {
    validate_experiment_adapter_config(config)?;
    match &config.adapter {
        ExperimentAdapterConfig::Fixture { response } => Ok((
            Arc::new(FixtureAdapter {
                fixture: response.clone(),
            }),
            None,
        )),
        ExperimentAdapterConfig::ResponseApi {
            model,
            instructions,
            temperature,
            max_output_tokens,
            paid_provider_request_limit,
        } => {
            let provider_request_budget = shared_provider_request_budget.unwrap_or_else(|| {
                ProviderRequestBudget::new(
                    ProviderRequestBudgetDeclaration::paid_provider_requests(
                        *paid_provider_request_limit,
                    ),
                )
            });
            let adapter = build_experiment_response_api_llm(
                ResponseApiConfig {
                    model: model.clone(),
                    instructions: instructions.clone(),
                    temperature: *temperature,
                    max_output_tokens: *max_output_tokens,
                    tools: Vec::new(),
                    tool_handler: None,
                    usage_recorder: None,
                    usage_context: None,
                    max_tool_rounds: 0,
                },
                provider_request_budget.clone(),
            );
            Ok((adapter, Some(provider_request_budget)))
        }
    }
}

pub(crate) fn validate_experiment_adapter_config(
    config: &ComponentExperimentConfig,
) -> Result<(), ComponentExperimentFailure> {
    if let ExperimentAdapterConfig::ResponseApi {
        model,
        instructions,
        paid_provider_request_limit,
        ..
    } = &config.adapter
    {
        if model.trim().is_empty() {
            return Err(ComponentExperimentFailure::Configuration {
                message: "component experiment response_api model must not be empty".to_string(),
            });
        }
        if instructions.trim().is_empty() {
            return Err(ComponentExperimentFailure::Configuration {
                message: "component experiment response_api instructions must not be empty"
                    .to_string(),
            });
        }
        if *paid_provider_request_limit == 0 {
            return Err(ComponentExperimentFailure::Configuration {
                message: "component experiment paid provider request limit must be positive"
                    .to_string(),
            });
        }
    }
    Ok(())
}

pub(crate) async fn execute_component_experiment<I, O, F>(
    component: impl Into<String>,
    input: I,
    rendered_prompt: String,
    configuration: ComponentExperimentConfig,
    decode: F,
) -> ComponentExperimentEnvelope<I, O>
where
    I: Clone,
    F: FnOnce(&LlmResponse) -> Result<O, String>,
{
    let (adapter, provider_request_budget) = match build_experiment_adapter(&configuration) {
        Ok(value) => value,
        Err(error) => {
            let adapter_invocations = configuration.adapter_invocation_limit.initial_accounting();
            return failed_experiment(
                component.into(),
                input,
                configuration,
                rendered_prompt,
                adapter_invocations,
                None,
                0,
                error,
            );
        }
    };
    execute_component_experiment_with_adapter(
        component,
        input,
        rendered_prompt,
        configuration,
        adapter,
        provider_request_budget,
        decode,
    )
    .await
}

pub(crate) async fn execute_component_experiment_with_adapter<I, O, F>(
    component: impl Into<String>,
    input: I,
    rendered_prompt: String,
    configuration: ComponentExperimentConfig,
    adapter: Arc<dyn LlmAdapter>,
    provider_request_budget: Option<ProviderRequestBudget>,
    decode: F,
) -> ComponentExperimentEnvelope<I, O>
where
    I: Clone,
    F: FnOnce(&LlmResponse) -> Result<O, String>,
{
    let component = component.into();
    let started = Instant::now();
    let mut adapter_invocations = configuration.adapter_invocation_limit.initial_accounting();
    let provider_request_budget_snapshot = || {
        provider_request_budget
            .as_ref()
            .map(ProviderRequestBudget::snapshot)
    };
    if adapter_invocations.remaining == 0 {
        return failed_experiment(
            component,
            input,
            configuration,
            rendered_prompt,
            adapter_invocations,
            provider_request_budget_snapshot(),
            started.elapsed().as_millis(),
            ComponentExperimentFailure::Configuration {
                message:
                    "component experiment adapter invocation limit exhausted before adapter call"
                        .to_string(),
            },
        );
    }
    adapter_invocations.consumed += 1;
    adapter_invocations.remaining -= 1;
    let call_started = Instant::now();
    let response = adapter
        .respond(LlmRequest {
            input: rendered_prompt.clone(),
        })
        .await;
    let elapsed_ms = call_started.elapsed().as_millis();
    match response {
        Ok(response) => match decode(&response) {
            Ok(output) => ComponentExperimentEnvelope {
                component,
                input,
                configuration: Some(configuration),
                rendered_prompt: Some(rendered_prompt),
                state: ComponentExperimentState::Completed,
                duration_ms: started.elapsed().as_millis(),
                adapter_invocations,
                provider_request_budget: provider_request_budget_snapshot(),
                calls: vec![ComponentExperimentCall {
                    ordinal: 1,
                    elapsed_ms,
                    usage: response.usage,
                    provider_calls: response.provider_calls,
                    error: None,
                }],
                output: Some(output),
                error: None,
                memory_observations: ComponentMemoryObservations::default(),
                memory_changes: ComponentMemoryChanges::default(),
            },
            Err(message) => ComponentExperimentEnvelope {
                component,
                input,
                configuration: Some(configuration),
                rendered_prompt: Some(rendered_prompt),
                state: ComponentExperimentState::Failed,
                duration_ms: started.elapsed().as_millis(),
                adapter_invocations,
                provider_request_budget: provider_request_budget_snapshot(),
                calls: vec![ComponentExperimentCall {
                    ordinal: 1,
                    elapsed_ms,
                    usage: response.usage,
                    provider_calls: response.provider_calls,
                    error: Some(message.clone()),
                }],
                output: None,
                error: Some(ComponentExperimentFailure::Output { message }),
                memory_observations: ComponentMemoryObservations::default(),
                memory_changes: ComponentMemoryChanges::default(),
            },
        },
        Err(error) => {
            let message = error.to_string();
            let budget_stopped =
                message.contains("provider request budget refused before transport");
            let state = if budget_stopped {
                ComponentExperimentState::BudgetStopped
            } else {
                ComponentExperimentState::Failed
            };
            let failure = if budget_stopped {
                ComponentExperimentFailure::ProviderRequestBudget {
                    message: message.clone(),
                }
            } else {
                ComponentExperimentFailure::Adapter {
                    message: message.clone(),
                }
            };
            let calls = vec![ComponentExperimentCall {
                ordinal: 1,
                elapsed_ms,
                usage: None,
                provider_calls: error.provider_calls().to_vec(),
                error: Some(message),
            }];
            ComponentExperimentEnvelope {
                component,
                input,
                configuration: Some(configuration),
                rendered_prompt: Some(rendered_prompt),
                state,
                duration_ms: started.elapsed().as_millis(),
                adapter_invocations,
                provider_request_budget: provider_request_budget_snapshot(),
                calls,
                output: None,
                error: Some(failure),
                memory_observations: ComponentMemoryObservations::default(),
                memory_changes: ComponentMemoryChanges::default(),
            }
        }
    }
}

fn failed_experiment<I, O>(
    component: String,
    input: I,
    configuration: ComponentExperimentConfig,
    rendered_prompt: String,
    adapter_invocations: AdapterInvocationAccounting,
    provider_request_budget: Option<ProviderRequestBudgetSnapshot>,
    duration_ms: u128,
    error: ComponentExperimentFailure,
) -> ComponentExperimentEnvelope<I, O> {
    ComponentExperimentEnvelope {
        component,
        input,
        configuration: Some(configuration),
        rendered_prompt: Some(rendered_prompt),
        state: ComponentExperimentState::Failed,
        duration_ms,
        adapter_invocations,
        provider_request_budget,
        calls: Vec::new(),
        output: None,
        error: Some(error),
        memory_observations: ComponentMemoryObservations::default(),
        memory_changes: ComponentMemoryChanges::default(),
    }
}

pub(crate) fn reject_component_experiment<I, O>(
    component: impl Into<String>,
    input: I,
    configuration: ComponentExperimentConfig,
    rendered_prompt: String,
    message: impl Into<String>,
) -> ComponentExperimentEnvelope<I, O> {
    let adapter_invocations = configuration.adapter_invocation_limit.initial_accounting();
    failed_experiment(
        component.into(),
        input,
        configuration,
        rendered_prompt,
        adapter_invocations,
        None,
        0,
        ComponentExperimentFailure::Configuration {
            message: message.into(),
        },
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComponentExperimentPersistenceRequest {
    pub(crate) execution_id: String,
    pub(crate) component_call_id: String,
    pub(crate) created_at_ms: i64,
}

impl ComponentExperimentPersistenceRequest {
    pub(crate) fn new_now() -> Result<Self, String> {
        let created_at_ms = system_epoch_milliseconds()?;
        Ok(Self {
            execution_id: Uuid::new_v4().to_string(),
            component_call_id: format!("component-experiment:{}", Uuid::new_v4()),
            created_at_ms,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PersistedComponentExperiment {
    pub(crate) execution_id: String,
    pub(crate) component_call_id: String,
}

#[async_trait]
pub(crate) trait ComponentExperimentPersistence: Send + Sync {
    async fn create_execution(&self, execution: NewExecution) -> Result<ExecutionRecord, String>;
    async fn start_component_call(&self, call: NewComponentCall) -> Result<(), String>;
    async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> Result<(), String>;
    async fn record_call_usage(&self, usage: CallUsageRecord) -> Result<(), String>;
    async fn finish_execution(
        &self,
        execution_id: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> Result<ExecutionRecord, String>;
}

#[async_trait]
impl ComponentExperimentPersistence for ExecutionStore {
    async fn create_execution(&self, execution: NewExecution) -> Result<ExecutionRecord, String> {
        ExecutionStore::create_execution(self, execution)
            .await
            .map_err(|error| error.to_string())
    }

    async fn start_component_call(&self, call: NewComponentCall) -> Result<(), String> {
        ExecutionStore::start_component_call(self, call)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> Result<(), String> {
        ExecutionStore::finish_component_call(
            self,
            execution_id,
            component_call_id,
            outcome,
            finished_at_ms,
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    async fn record_call_usage(&self, usage: CallUsageRecord) -> Result<(), String> {
        ExecutionStore::record_call_usage(self, usage)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn finish_execution(
        &self,
        execution_id: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> Result<ExecutionRecord, String> {
        ExecutionStore::finish_execution(self, execution_id, outcome, finished_at_ms)
            .await
            .map_err(|error| error.to_string())
    }
}

pub(crate) async fn begin_persisted_component_experiment<I>(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    component: &str,
    input: &I,
    configuration: Option<&ComponentExperimentConfig>,
    rendered_prompt: Option<&str>,
) -> Result<PersistedComponentExperiment, String>
where
    I: Serialize,
{
    let input = serde_json::to_value(input)
        .map_err(|error| format!("component experiment input serialization failed: {error}"))?;
    let config = configuration
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| format!("component experiment config serialization failed: {error}"))?
        .unwrap_or(Value::Null);
    persistence
        .create_execution(NewExecution {
            execution_id: request.execution_id.clone(),
            execution_kind: COMPONENT_EXPERIMENT_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Experiment,
            input: input.clone(),
            config,
            created_at_ms: request.created_at_ms,
        })
        .await?;
    persistence
        .start_component_call(NewComponentCall {
            component_call_id: request.component_call_id.clone(),
            execution_id: request.execution_id.clone(),
            component: component.to_string(),
            input,
            rendered_prompt: rendered_prompt.map(str::to_string),
            model: configuration
                .and_then(|config| config.adapter.model())
                .map(str::to_string),
            settings: serde_json::to_value(configuration).map_err(|error| {
                format!("component experiment settings serialization failed: {error}")
            })?,
            started_at_ms: request.created_at_ms,
        })
        .await?;
    Ok(PersistedComponentExperiment {
        execution_id: request.execution_id,
        component_call_id: request.component_call_id,
    })
}

pub(crate) async fn finish_persisted_component_experiment<I, O>(
    persistence: &dyn ComponentExperimentPersistence,
    persisted: &PersistedComponentExperiment,
    execution: &ComponentExperimentEnvelope<I, O>,
    completed_no_action: bool,
    finished_at_ms: i64,
) -> Result<ExecutionRecord, String>
where
    I: Serialize,
    O: Serialize,
{
    let execution_id = &persisted.execution_id;
    let full_output = serde_json::to_value(execution)
        .map_err(|error| format!("component experiment output serialization failed: {error}"))?;
    finish_persisted_component_call(
        persistence,
        execution_id,
        &persisted.component_call_id,
        execution,
        finished_at_ms,
    )
    .await?;
    let error = execution
        .error
        .as_ref()
        .map(ComponentExperimentFailure::message);
    let require_error = || {
        error.clone().ok_or_else(|| format!(
            "component experiment failure is missing its required error: execution_id={execution_id} component_call_id={}",
            persisted.component_call_id,
        ))
    };
    let terminal = match execution.state {
        ComponentExperimentState::Completed if completed_no_action => {
            ExecutionTerminalOutcome::CompletedNoAction {
                output: Some(full_output),
            }
        }
        ComponentExperimentState::Completed => ExecutionTerminalOutcome::Completed {
            output: full_output,
        },
        ComponentExperimentState::BudgetStopped => ExecutionTerminalOutcome::BudgetStopped {
            error: require_error()?,
        },
        ComponentExperimentState::Failed => ExecutionTerminalOutcome::Failed {
            error: require_error()?,
        },
    };
    persistence
        .finish_execution(execution_id, terminal, finished_at_ms)
        .await
}

/// Finishes one component call without changing the enclosing execution. Full
/// experiments use this to retain a single execution record across their DAG.
pub(crate) async fn finish_persisted_component_call<I, O>(
    persistence: &dyn ComponentExperimentPersistence,
    execution_id: &str,
    component_call_id: &str,
    execution: &ComponentExperimentEnvelope<I, O>,
    finished_at_ms: i64,
) -> Result<(), String>
where
    I: Serialize,
    O: Serialize,
{
    let typed_output = execution
        .output
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| {
            format!("component experiment typed output serialization failed: {error}")
        })?;
    let error = execution
        .error
        .as_ref()
        .map(ComponentExperimentFailure::message);
    let require_error = || {
        error.clone().ok_or_else(|| format!(
            "component experiment failure is missing its required error: execution_id={execution_id} component_call_id={component_call_id}",
        ))
    };
    let component_outcome = match execution.state {
        ComponentExperimentState::Completed => ComponentCallOutcome::Completed {
            output: typed_output.ok_or_else(|| {
                format!(
                "completed component experiment is missing its output: execution_id={execution_id}",
            )
            })?,
            memory_observations: Some(
                serde_json::to_value(&execution.memory_observations).map_err(|error| {
                    format!(
                        "component experiment memory observations serialization failed: {error}"
                    )
                })?,
            ),
            memory_changes: Some(serde_json::to_value(&execution.memory_changes).map_err(
                |error| {
                    format!("component experiment memory changes serialization failed: {error}")
                },
            )?),
        },
        ComponentExperimentState::BudgetStopped => ComponentCallOutcome::BudgetStopped {
            error: require_error()?,
        },
        ComponentExperimentState::Failed => ComponentCallOutcome::Failed {
            error: require_error()?,
        },
    };
    persistence
        .finish_component_call(
            execution_id,
            component_call_id,
            component_outcome,
            finished_at_ms,
        )
        .await?;
    for call in &execution.calls {
        for provider_call in &call.provider_calls {
            let usage = provider_call.usage.as_ref();
            let elapsed_ms = i64::try_from(provider_call.elapsed_ms).map_err(|_| {
                format!(
                        "component experiment provider elapsed time exceeds signed 64-bit range: component_call_id={} provider_ordinal={} elapsed_ms={}",
                    component_call_id, provider_call.ordinal, provider_call.elapsed_ms
                )
            })?;
            persistence
                .record_call_usage(CallUsageRecord {
                    call_id: format!(
                        "{}:adapter:{}:provider:{}",
                        component_call_id, call.ordinal, provider_call.ordinal
                    ),
                    execution_id: execution_id.to_string(),
                    component_call_id: Some(component_call_id.to_string()),
                    provider_call_id: provider_call.provider_response_id.clone(),
                    kind: PaidCallKind::Llm,
                    model: execution
                        .configuration
                        .as_ref()
                        .and_then(|config| config.adapter.model())
                        .map(str::to_string),
                    input_tokens: usage.and_then(|value| value.input_tokens),
                    output_tokens: usage.and_then(|value| value.output_tokens),
                    total_tokens: usage.and_then(|value| value.total_tokens),
                    reasoning_tokens: usage.and_then(|value| value.reasoning_tokens),
                    cached_input_tokens: usage.and_then(|value| value.cached_input_tokens),
                    elapsed_ms: Some(elapsed_ms),
                    error: provider_call.error.clone(),
                    created_at_ms: finished_at_ms,
                })
                .await?;
        }
    }
    Ok(())
}

fn system_epoch_milliseconds() -> Result<i64, String> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system time before Unix epoch: {error}"))?
        .as_millis();
    i64::try_from(millis)
        .map_err(|_| "system epoch milliseconds exceed signed 64-bit range".to_string())
}

pub(crate) fn current_epoch_milliseconds() -> Result<i64, String> {
    system_epoch_milliseconds()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use crate::execution_store::ExecutionStatus;

    struct StaticExperimentAdapter {
        response: LlmResponse,
    }

    #[async_trait]
    impl LlmAdapter for StaticExperimentAdapter {
        async fn respond(&self, _request: LlmRequest) -> Result<LlmResponse, LlmError> {
            Ok(self.response.clone())
        }
    }

    #[derive(Default)]
    struct PersistenceCalls {
        created: Vec<NewExecution>,
        started: Vec<NewComponentCall>,
        component_outcomes: Vec<ComponentCallOutcome>,
        usage: Vec<CallUsageRecord>,
        terminal_outcomes: Vec<ExecutionTerminalOutcome>,
    }

    #[derive(Default)]
    struct FakePersistence {
        calls: Mutex<PersistenceCalls>,
    }

    #[async_trait]
    impl ComponentExperimentPersistence for FakePersistence {
        async fn create_execution(
            &self,
            execution: NewExecution,
        ) -> Result<ExecutionRecord, String> {
            let record = execution_record(&execution, ExecutionStatus::Started);
            self.calls
                .lock()
                .expect("persistence calls lock")
                .created
                .push(execution);
            Ok(record)
        }

        async fn start_component_call(&self, call: NewComponentCall) -> Result<(), String> {
            self.calls
                .lock()
                .expect("persistence calls lock")
                .started
                .push(call);
            Ok(())
        }

        async fn finish_component_call(
            &self,
            _execution_id: &str,
            _component_call_id: &str,
            outcome: ComponentCallOutcome,
            _finished_at_ms: i64,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .expect("persistence calls lock")
                .component_outcomes
                .push(outcome);
            Ok(())
        }

        async fn record_call_usage(&self, usage: CallUsageRecord) -> Result<(), String> {
            self.calls
                .lock()
                .expect("persistence calls lock")
                .usage
                .push(usage);
            Ok(())
        }

        async fn finish_execution(
            &self,
            execution_id: &str,
            outcome: ExecutionTerminalOutcome,
            finished_at_ms: i64,
        ) -> Result<ExecutionRecord, String> {
            let mut calls = self.calls.lock().expect("persistence calls lock");
            let execution = calls
                .created
                .iter()
                .find(|execution| execution.execution_id == execution_id)
                .cloned()
                .ok_or_else(|| format!("unexpected execution id finished: {execution_id}"))?;
            let status = outcome.status();
            calls.terminal_outcomes.push(outcome);
            let mut record = execution_record(&execution, status);
            record.finished_at_ms = Some(finished_at_ms);
            Ok(record)
        }
    }

    fn execution_record(execution: &NewExecution, status: ExecutionStatus) -> ExecutionRecord {
        ExecutionRecord {
            execution_id: execution.execution_id.clone(),
            execution_kind: execution.execution_kind.clone(),
            mode: execution.mode,
            status,
            input: execution.input.clone(),
            config: execution.config.clone(),
            output: None,
            error: None,
            created_at_ms: execution.created_at_ms,
            updated_at_ms: execution.created_at_ms,
            started_at_ms: Some(execution.created_at_ms),
            finished_at_ms: None,
        }
    }

    fn fixture_configuration(text: impl Into<String>) -> ComponentExperimentConfig {
        ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::Fixture {
                response: FixtureResponse {
                    text: text.into(),
                    usage: None,
                },
            },
            adapter_invocation_limit: AdapterInvocationLimit { limit: 1 },
        }
    }

    fn response_api_configuration(provider_request_limit: usize) -> ComponentExperimentConfig {
        ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::ResponseApi {
                model: "test-model".to_string(),
                instructions: "test instructions".to_string(),
                temperature: None,
                max_output_tokens: None,
                paid_provider_request_limit: provider_request_limit,
            },
            adapter_invocation_limit: AdapterInvocationLimit { limit: 1 },
        }
    }

    #[test]
    fn persistence_request_allocates_observation_identity_without_control_fields() {
        let first = ComponentExperimentPersistenceRequest::new_now().unwrap();
        let second = ComponentExperimentPersistenceRequest::new_now().unwrap();
        assert_ne!(first.execution_id, second.execution_id);
        assert_ne!(first.component_call_id, second.component_call_id);
        assert!(first.created_at_ms > 0);
    }

    #[tokio::test]
    async fn fixture_execution_reports_usage_without_provider_budget_or_calls() {
        let mut configuration = fixture_configuration("fixture output");
        if let ExperimentAdapterConfig::Fixture { response } = &mut configuration.adapter {
            response.usage = Some(FixtureUsage {
                input_tokens: Some(3),
                output_tokens: Some(2),
                total_tokens: Some(5),
                reasoning_tokens: None,
                cached_input_tokens: None,
            });
        }
        let execution = execute_component_experiment(
            "decision",
            json!({"origin":"synthetic"}),
            "rendered prompt".to_string(),
            configuration,
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;
        assert_eq!(execution.state, ComponentExperimentState::Completed);
        assert_eq!(execution.adapter_invocations.consumed, 1);
        assert!(execution.provider_request_budget.is_none());
        assert_eq!(execution.calls.len(), 1);
        assert!(execution.calls[0].provider_calls.is_empty());
        assert_eq!(
            execution.calls[0].usage.as_ref().unwrap().total_tokens,
            Some(5)
        );
        let value = serde_json::to_value(execution).unwrap();
        assert_eq!(
            value["configuration"]["adapter"]["response"]["text"],
            "fixture output"
        );
        assert!(value["configuration"]["adapter"]
            .get("fixture_path")
            .is_none());
    }

    #[test]
    fn fixture_configuration_requires_embedded_response_and_rejects_legacy_path() {
        assert!(serde_json::from_value::<ComponentExperimentConfig>(json!({
            "adapter": {"kind":"fixture","fixture_path":"/not-read"},
            "adapter_invocation_limit":{"limit":1}
        }))
        .is_err());
        assert!(serde_json::from_value::<ComponentExperimentConfig>(json!({
            "adapter": {"kind":"fixture","response":{"usage":null}},
            "adapter_invocation_limit":{"limit":1}
        }))
        .is_err());
    }

    #[tokio::test]
    async fn response_api_zero_provider_budget_is_rejected_before_adapter_construction() {
        let execution = execute_component_experiment(
            "decision",
            json!({"origin": "synthetic"}),
            "rendered prompt".to_string(),
            response_api_configuration(0),
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Failed);
        assert_eq!(execution.adapter_invocations.consumed, 0);
        assert!(execution.calls.is_empty());
        assert!(matches!(
            execution.error,
            Some(ComponentExperimentFailure::Configuration { .. })
        ));
    }

    #[tokio::test]
    async fn exhausted_explicit_provider_budget_stops_before_transport() {
        let configuration = response_api_configuration(1);
        let (adapter, budget) = build_experiment_adapter(&configuration).unwrap();
        budget.as_ref().unwrap().reserve().unwrap();
        let execution = execute_component_experiment_with_adapter(
            "decision",
            json!({"origin":"synthetic"}),
            "rendered prompt".into(),
            configuration,
            adapter,
            budget,
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::BudgetStopped);
        assert_eq!(execution.adapter_invocations.consumed, 1);
        assert_eq!(execution.calls.len(), 1);
        assert_eq!(execution.calls[0].provider_calls.len(), 1);
        assert!(execution.calls[0].provider_calls[0]
            .error
            .as_deref()
            .is_some_and(|error| error.contains("before transport")));
        assert_eq!(
            execution.provider_request_budget,
            Some(ProviderRequestBudgetSnapshot {
                unit:
                    crate::provider_request_budget::ProviderRequestBudgetUnit::PaidProviderRequest,
                limit: 1,
                consumed: 1,
                remaining: 0,
            })
        );
    }

    #[tokio::test]
    async fn persistence_records_one_component_call_and_nullable_provider_usage() {
        let persistence = FakePersistence::default();
        let request = ComponentExperimentPersistenceRequest {
            execution_id: "experiment-1".to_string(),
            component_call_id: "component-1".to_string(),
            created_at_ms: 100,
        };
        let configuration = fixture_configuration("not-read-by-injected-adapter");
        let input = json!({"origin": "edited", "source_record_id": "saved-1"});
        let persisted = begin_persisted_component_experiment(
            &persistence,
            request,
            "deliberation:curiosity",
            &input,
            Some(&configuration),
            Some("rendered contributor prompt"),
        )
        .await
        .expect("persistence begin must succeed");

        let execution = execute_component_experiment_with_adapter(
            "deliberation:curiosity",
            input,
            "rendered contributor prompt".to_string(),
            configuration,
            Arc::new(StaticExperimentAdapter {
                response: LlmResponse {
                    text: "one contributor result".to_string(),
                    raw: json!({}),
                    tool_calls: Vec::new(),
                    provider_calls: vec![LlmProviderCall {
                        ordinal: 1,
                        provider_response_id: None,
                        elapsed_ms: 4,
                        usage: None,
                        usage_stat_id: None,
                        error: None,
                    }],
                    usage: None,
                    usage_stat_id: None,
                },
            }),
            None,
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;
        let record =
            finish_persisted_component_experiment(&persistence, &persisted, &execution, false, 300)
                .await
                .expect("persistence finish must succeed");

        let calls = persistence.calls.lock().expect("persistence calls lock");
        assert_eq!(calls.created.len(), 1);
        assert_eq!(calls.created[0].mode, ExecutionMode::Experiment);
        assert_eq!(calls.started.len(), 1);
        assert_eq!(calls.started[0].component, "deliberation:curiosity");
        assert_eq!(calls.component_outcomes.len(), 1);
        assert_eq!(calls.usage.len(), 1);
        assert!(calls.usage[0].provider_call_id.is_none());
        assert!(calls.usage[0].input_tokens.is_none());
        assert!(calls.usage[0].total_tokens.is_none());
        assert!(matches!(
            calls.terminal_outcomes.as_slice(),
            [ExecutionTerminalOutcome::Completed { .. }]
        ));
        assert_eq!(record.status, ExecutionStatus::Completed);
    }

    #[tokio::test]
    async fn output_decode_failure_retains_provider_observation_for_persistence() {
        let execution = execute_component_experiment_with_adapter(
            "decision",
            json!({"origin": "saved"}),
            "rendered prompt".to_string(),
            fixture_configuration("not-read-by-injected-adapter"),
            Arc::new(StaticExperimentAdapter {
                response: LlmResponse {
                    text: "invalid decision output".to_string(),
                    raw: json!({}),
                    tool_calls: Vec::new(),
                    provider_calls: vec![LlmProviderCall {
                        ordinal: 1,
                        provider_response_id: Some("provider-response-1".to_string()),
                        elapsed_ms: 3,
                        usage: Some(LlmUsage {
                            input_tokens: Some(2),
                            output_tokens: None,
                            total_tokens: None,
                            reasoning_tokens: None,
                            cached_input_tokens: None,
                        }),
                        usage_stat_id: None,
                        error: None,
                    }],
                    usage: None,
                    usage_stat_id: None,
                },
            }),
            None,
            |_response| Err::<String, _>("invalid output".to_string()),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Failed);
        assert!(matches!(
            execution.error,
            Some(ComponentExperimentFailure::Output { .. })
        ));
        assert_eq!(execution.calls.len(), 1);
        assert_eq!(execution.calls[0].provider_calls.len(), 1);
        assert_eq!(
            execution.calls[0].provider_calls[0]
                .usage
                .as_ref()
                .and_then(|usage| usage.input_tokens),
            Some(2)
        );
    }
}
