use std::fs;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::execution_store::{
    CallUsageRecord, ComponentCallOutcome, ExecutionClaim, ExecutionMode, ExecutionRecord,
    ExecutionStore, ExecutionTerminalOutcome, NewComponentCall, NewExecution, PaidCallKind,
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
    fn initial_accounting(&self) -> AdapterInvocationAccounting {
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
        fixture_path: String,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ComponentExperimentEnvelope<I, O> {
    pub(crate) component: String,
    pub(crate) input: I,
    pub(crate) configuration: ComponentExperimentConfig,
    pub(crate) rendered_prompt: String,
    pub(crate) state: ComponentExperimentState,
    pub(crate) duration_ms: u128,
    pub(crate) adapter_invocations: AdapterInvocationAccounting,
    pub(crate) provider_request_budget: Option<ProviderRequestBudgetSnapshot>,
    pub(crate) calls: Vec<ComponentExperimentCall>,
    pub(crate) output: Option<O>,
    pub(crate) error: Option<ComponentExperimentFailure>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureResponse {
    text: String,
    usage: Option<FixtureUsage>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureUsage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    total_tokens: Option<i64>,
    reasoning_tokens: Option<i64>,
    cached_input_tokens: Option<i64>,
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
    match &config.adapter {
        ExperimentAdapterConfig::Fixture { fixture_path } => {
            let fixture_text = fs::read_to_string(fixture_path).map_err(|error| {
                ComponentExperimentFailure::Fixture {
                    message: format!(
                        "component experiment fixture read failed path={} error={}",
                        fixture_path, error
                    ),
                }
            })?;
            let fixture =
                serde_json::from_str::<FixtureResponse>(&fixture_text).map_err(|error| {
                    ComponentExperimentFailure::Fixture {
                        message: format!(
                            "component experiment fixture parse failed path={} error={}",
                            fixture_path, error
                        ),
                    }
                })?;
            Ok((Arc::new(FixtureAdapter { fixture }), None))
        }
        ExperimentAdapterConfig::ResponseApi {
            model,
            instructions,
            temperature,
            max_output_tokens,
            paid_provider_request_limit,
        } => {
            if model.trim().is_empty() {
                return Err(ComponentExperimentFailure::Configuration {
                    message: "component experiment response_api model must not be empty"
                        .to_string(),
                });
            }
            if instructions.trim().is_empty() {
                return Err(ComponentExperimentFailure::Configuration {
                    message: "component experiment response_api instructions must not be empty"
                        .to_string(),
                });
            }
            let provider_request_budget = ProviderRequestBudget::new(
                ProviderRequestBudgetDeclaration::paid_provider_requests(
                    *paid_provider_request_limit,
                ),
            );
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
                configuration,
                rendered_prompt,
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
            },
            Err(message) => ComponentExperimentEnvelope {
                component,
                input,
                configuration,
                rendered_prompt,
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
                configuration,
                rendered_prompt,
                state,
                duration_ms: started.elapsed().as_millis(),
                adapter_invocations,
                provider_request_budget: provider_request_budget_snapshot(),
                calls,
                output: None,
                error: Some(failure),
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
        configuration,
        rendered_prompt,
        state: ComponentExperimentState::Failed,
        duration_ms,
        adapter_invocations,
        provider_request_budget,
        calls: Vec::new(),
        output: None,
        error: Some(error),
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
    pub(crate) worker_id: String,
    pub(crate) claim_token: String,
    pub(crate) created_at_ms: i64,
    pub(crate) lease_expires_at_ms: i64,
}

impl ComponentExperimentPersistenceRequest {
    pub(crate) fn new_now(
        worker_id: impl Into<String>,
        claim_lease_duration_ms: i64,
    ) -> Result<Self, String> {
        let created_at_ms = system_epoch_milliseconds()?;
        Ok(Self {
            execution_id: Uuid::new_v4().to_string(),
            component_call_id: format!("component-experiment:{}", Uuid::new_v4()),
            worker_id: worker_id.into(),
            claim_token: Uuid::new_v4().to_string(),
            created_at_ms,
            lease_expires_at_ms: lease_expires_at_ms(created_at_ms, claim_lease_duration_ms)?,
        })
    }
}

fn lease_expires_at_ms(created_at_ms: i64, claim_lease_duration_ms: i64) -> Result<i64, String> {
    if claim_lease_duration_ms <= 0 {
        return Err("component experiment claim lease duration must be positive".to_string());
    }
    created_at_ms
        .checked_add(claim_lease_duration_ms)
        .ok_or("component experiment lease expiry overflow".to_string())
}

#[derive(Debug, Clone)]
pub(crate) struct PersistedComponentExperiment {
    pub(crate) claim: ExecutionClaim,
    pub(crate) component_call_id: String,
}

#[async_trait]
pub(crate) trait ComponentExperimentPersistence: Send + Sync {
    async fn create_execution(&self, execution: NewExecution) -> Result<ExecutionRecord, String>;
    async fn claim_execution_by_id(
        &self,
        execution_id: &str,
        expected_execution_kind: &str,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<ExecutionClaim, String>;
    async fn start_component_call(
        &self,
        call: NewComponentCall,
        claim_token: &str,
    ) -> Result<(), String>;
    async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        claim_token: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> Result<(), String>;
    async fn record_call_usage(&self, usage: CallUsageRecord) -> Result<(), String>;
    async fn finish_execution(
        &self,
        execution_id: &str,
        claim_token: &str,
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

    async fn claim_execution_by_id(
        &self,
        execution_id: &str,
        expected_execution_kind: &str,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<ExecutionClaim, String> {
        ExecutionStore::claim_execution_by_id(
            self,
            execution_id,
            expected_execution_kind,
            worker_id,
            claim_token,
            now_ms,
            lease_expires_at_ms,
        )
        .await
        .map_err(|error| error.to_string())
    }

    async fn start_component_call(
        &self,
        call: NewComponentCall,
        claim_token: &str,
    ) -> Result<(), String> {
        ExecutionStore::start_component_call(self, call, claim_token)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        claim_token: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> Result<(), String> {
        ExecutionStore::finish_component_call(
            self,
            execution_id,
            component_call_id,
            claim_token,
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
        claim_token: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> Result<ExecutionRecord, String> {
        ExecutionStore::finish_execution(self, execution_id, claim_token, outcome, finished_at_ms)
            .await
            .map_err(|error| error.to_string())
    }
}

pub(crate) async fn begin_persisted_component_experiment<I>(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    component: &str,
    input: &I,
    configuration: &ComponentExperimentConfig,
    rendered_prompt: &str,
) -> Result<PersistedComponentExperiment, String>
where
    I: Serialize,
{
    let input = serde_json::to_value(input)
        .map_err(|error| format!("component experiment input serialization failed: {error}"))?;
    let config = serde_json::to_value(configuration)
        .map_err(|error| format!("component experiment config serialization failed: {error}"))?;
    persistence
        .create_execution(NewExecution {
            execution_id: request.execution_id.clone(),
            execution_kind: COMPONENT_EXPERIMENT_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Experiment,
            input: input.clone(),
            config,
            eligible_at_ms: request.created_at_ms,
            created_at_ms: request.created_at_ms,
        })
        .await?;
    let claim = persistence
        .claim_execution_by_id(
            &request.execution_id,
            COMPONENT_EXPERIMENT_EXECUTION_KIND,
            &request.worker_id,
            &request.claim_token,
            request.created_at_ms,
            request.lease_expires_at_ms,
        )
        .await?;
    persistence
        .start_component_call(
            NewComponentCall {
                component_call_id: request.component_call_id.clone(),
                execution_id: request.execution_id,
                component: component.to_string(),
                input,
                rendered_prompt: Some(rendered_prompt.to_string()),
                model: configuration.adapter.model().map(str::to_string),
                settings: serde_json::to_value(configuration).map_err(|error| {
                    format!("component experiment settings serialization failed: {error}")
                })?,
                started_at_ms: request.created_at_ms,
            },
            &claim.claim_token,
        )
        .await?;
    Ok(PersistedComponentExperiment {
        claim,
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
    let execution_id = &persisted.claim.execution.execution_id;
    let full_output = serde_json::to_value(execution)
        .map_err(|error| format!("component experiment output serialization failed: {error}"))?;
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
    let component_outcome = match execution.state {
        ComponentExperimentState::Completed => ComponentCallOutcome::Completed {
            output: typed_output.unwrap_or(Value::Null),
            memory_observations: None,
            memory_changes: None,
        },
        ComponentExperimentState::BudgetStopped => ComponentCallOutcome::BudgetStopped {
            error: error
                .clone()
                .unwrap_or_else(|| "component experiment budget stopped".to_string()),
        },
        ComponentExperimentState::Failed => ComponentCallOutcome::Failed {
            error: error
                .clone()
                .unwrap_or_else(|| "component experiment failed".to_string()),
        },
    };
    persistence
        .finish_component_call(
            execution_id,
            &persisted.component_call_id,
            &persisted.claim.claim_token,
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
                    persisted.component_call_id, provider_call.ordinal, provider_call.elapsed_ms
                )
            })?;
            persistence
                .record_call_usage(CallUsageRecord {
                    call_id: format!(
                        "{}:adapter:{}:provider:{}",
                        persisted.component_call_id, call.ordinal, provider_call.ordinal
                    ),
                    execution_id: execution_id.clone(),
                    component_call_id: Some(persisted.component_call_id.clone()),
                    provider_call_id: provider_call.provider_response_id.clone(),
                    kind: PaidCallKind::Llm,
                    model: execution.configuration.adapter.model().map(str::to_string),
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
            error: error.unwrap_or_else(|| "component experiment budget stopped".to_string()),
        },
        ComponentExperimentState::Failed => ExecutionTerminalOutcome::Failed {
            error: error.unwrap_or_else(|| "component experiment failed".to_string()),
        },
    };
    persistence
        .finish_execution(
            execution_id,
            &persisted.claim.claim_token,
            terminal,
            finished_at_ms,
        )
        .await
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

    use crate::execution_store::{ExecutionStatus, RecoverySafety};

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
        claims: Vec<(String, String)>,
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
            let record = execution_record(&execution, ExecutionStatus::Pending, None, None, None);
            self.calls
                .lock()
                .expect("persistence calls lock")
                .created
                .push(execution);
            Ok(record)
        }

        async fn claim_execution_by_id(
            &self,
            execution_id: &str,
            expected_execution_kind: &str,
            worker_id: &str,
            claim_token: &str,
            _now_ms: i64,
            lease_expires_at_ms: i64,
        ) -> Result<ExecutionClaim, String> {
            let mut calls = self.calls.lock().expect("persistence calls lock");
            let execution = calls
                .created
                .iter()
                .find(|execution| execution.execution_id == execution_id)
                .cloned()
                .ok_or_else(|| format!("unexpected execution id claimed: {execution_id}"))?;
            if execution.execution_kind != expected_execution_kind {
                return Err(format!(
                    "unexpected execution kind={} expected={expected_execution_kind}",
                    execution.execution_kind
                ));
            }
            calls.claims.push((
                execution_id.to_string(),
                expected_execution_kind.to_string(),
            ));
            Ok(ExecutionClaim {
                execution: execution_record(
                    &execution,
                    ExecutionStatus::Running,
                    Some(worker_id.to_string()),
                    Some(claim_token.to_string()),
                    Some(lease_expires_at_ms),
                ),
                claim_token: claim_token.to_string(),
            })
        }

        async fn start_component_call(
            &self,
            call: NewComponentCall,
            _claim_token: &str,
        ) -> Result<(), String> {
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
            _claim_token: &str,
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
            claim_token: &str,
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
            let mut record = execution_record(
                &execution,
                status,
                Some("test-worker".to_string()),
                Some(claim_token.to_string()),
                None,
            );
            record.finished_at_ms = Some(finished_at_ms);
            Ok(record)
        }
    }

    fn execution_record(
        execution: &NewExecution,
        status: ExecutionStatus,
        claim_owner: Option<String>,
        claim_token: Option<String>,
        lease_expires_at_ms: Option<i64>,
    ) -> ExecutionRecord {
        ExecutionRecord {
            execution_id: execution.execution_id.clone(),
            execution_kind: execution.execution_kind.clone(),
            mode: execution.mode,
            status,
            input: execution.input.clone(),
            config: execution.config.clone(),
            output: None,
            error: None,
            eligible_at_ms: execution.eligible_at_ms,
            created_at_ms: execution.created_at_ms,
            updated_at_ms: execution.created_at_ms,
            started_at_ms: (status == ExecutionStatus::Running).then_some(execution.created_at_ms),
            finished_at_ms: None,
            claim_owner,
            claim_token,
            lease_expires_at_ms,
            attempt_count: 1,
            recovery_safety: RecoverySafety::Retryable,
            completion_unknown_reason: None,
            operator_disposition: None,
            operator_disposition_reason: None,
        }
    }

    fn fixture_configuration(path: impl Into<String>) -> ComponentExperimentConfig {
        ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::Fixture {
                fixture_path: path.into(),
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

    fn temporary_fixture_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "tsuki-component-experiment-{name}-{}.json",
            Uuid::new_v4()
        ))
    }

    #[test]
    fn persistence_request_requires_explicit_positive_lease_duration() {
        assert_eq!(
            ComponentExperimentPersistenceRequest::new_now("test-worker", 0)
                .expect_err("zero lease must be rejected"),
            "component experiment claim lease duration must be positive"
        );
        assert_eq!(
            ComponentExperimentPersistenceRequest::new_now("test-worker", -1)
                .expect_err("negative lease must be rejected"),
            "component experiment claim lease duration must be positive"
        );

        let request = ComponentExperimentPersistenceRequest::new_now("test-worker", 123)
            .expect("positive explicit lease must be accepted");
        assert_eq!(request.lease_expires_at_ms - request.created_at_ms, 123);
    }

    #[test]
    fn persistence_request_rejects_lease_expiry_overflow() {
        assert_eq!(
            lease_expires_at_ms(i64::MAX, 1).expect_err("expiry overflow must be rejected"),
            "component experiment lease expiry overflow"
        );
    }

    #[tokio::test]
    async fn fixture_execution_reports_usage_without_provider_budget_or_calls() {
        let path = temporary_fixture_path("fixture");
        std::fs::write(
            &path,
            json!({
                "text": "fixture output",
                "usage": {
                    "input_tokens": 3,
                    "output_tokens": 2,
                    "total_tokens": 5,
                    "reasoning_tokens": null,
                    "cached_input_tokens": null
                }
            })
            .to_string(),
        )
        .expect("fixture must be written");

        let execution = execute_component_experiment(
            "decision",
            json!({"origin": "synthetic"}),
            "rendered prompt".to_string(),
            fixture_configuration(path.display().to_string()),
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Completed);
        assert_eq!(execution.adapter_invocations.consumed, 1);
        assert!(execution.provider_request_budget.is_none());
        assert_eq!(execution.calls.len(), 1);
        assert!(execution.calls[0].provider_calls.is_empty());
        assert_eq!(
            execution.calls[0]
                .usage
                .as_ref()
                .and_then(|usage| usage.total_tokens),
            Some(5)
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn missing_fixture_fails_without_constructing_a_provider_adapter() {
        let execution = execute_component_experiment(
            "decision",
            json!({"origin": "imported"}),
            "rendered prompt".to_string(),
            fixture_configuration(temporary_fixture_path("missing").display().to_string()),
            |response| Ok::<_, String>(response.text.clone()),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Failed);
        assert!(matches!(
            execution.error,
            Some(ComponentExperimentFailure::Fixture { .. })
        ));
        assert!(execution.calls.is_empty());
        assert!(execution.provider_request_budget.is_none());
    }

    #[tokio::test]
    async fn response_api_zero_provider_budget_stops_before_transport() {
        let execution = execute_component_experiment(
            "decision",
            json!({"origin": "synthetic"}),
            "rendered prompt".to_string(),
            response_api_configuration(0),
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
                limit: 0,
                consumed: 0,
                remaining: 0,
            })
        );
    }

    #[tokio::test]
    async fn persistence_uses_exact_claim_one_component_call_and_nullable_provider_usage() {
        let persistence = FakePersistence::default();
        let request = ComponentExperimentPersistenceRequest {
            execution_id: "experiment-1".to_string(),
            component_call_id: "component-1".to_string(),
            worker_id: "test-worker".to_string(),
            claim_token: "claim-1".to_string(),
            created_at_ms: 100,
            lease_expires_at_ms: 200,
        };
        let configuration = fixture_configuration("not-read-by-injected-adapter");
        let input = json!({"origin": "edited", "source_record_id": "saved-1"});
        let persisted = begin_persisted_component_experiment(
            &persistence,
            request,
            "deliberation:curiosity",
            &input,
            &configuration,
            "rendered contributor prompt",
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
        assert_eq!(
            calls.claims,
            vec![(
                "experiment-1".to_string(),
                COMPONENT_EXPERIMENT_EXECUTION_KIND.to_string(),
            )]
        );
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
