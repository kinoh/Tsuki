use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use uuid::Uuid;

use crate::{
    application::{
        component_experiment_service::{
            build_experiment_adapter_with_provider_request_budget, current_epoch_milliseconds,
            finish_persisted_component_call, validate_experiment_adapter_config,
            AdapterInvocationAccounting, AdapterInvocationLimit, ComponentExperimentConfig,
            ComponentExperimentEnvelope, ComponentExperimentFailure,
            ComponentExperimentPersistence, ComponentExperimentState, ExperimentAdapterConfig,
        },
        thought_process_service::{
            build_decision_instructions, compose_prompt_sections, default_available_actions,
            execute_isolated_cognition_experiment,
            execute_saved_contributor_experiment_with_adapter,
            execute_saved_decision_experiment_with_adapter, inspect_action_executor_input,
            inspect_contributor_component, inspect_isolated_cognition_experiment,
            inspect_saved_decision_experiment, ActionComponentInput, ActionComponentOutput,
            ActionEffectFixture, ActionExecutionService, BasicThoughtProcessConfig,
            CognitionComponentInput, CognitionSnapshot, ComponentInputOrigin,
            ContributorComponentInput, DecisionComponentInput, DeliberationOutput,
            ThoughtProcessRunMode,
        },
    },
    execution_store::{
        ExecutionMode, ExecutionRecord, ExecutionTerminalOutcome, NewComponentCall, NewExecution,
    },
    llm::{LlmAdapter, LlmError, LlmRequest, LlmResponse, LlmUsage},
    provider_request_budget::{
        ProviderRequestBudget, ProviderRequestBudgetDeclaration, ProviderRequestBudgetSnapshot,
    },
};

pub(crate) const FULL_EXPERIMENT_EXECUTION_KIND: &str = "full_experiment";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FullExperimentContributorConfig {
    pub(crate) name: String,
    pub(crate) context_template: String,
    pub(crate) configuration: ComponentExperimentConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FullExperimentConfig {
    pub(crate) contributors: Vec<FullExperimentContributorConfig>,
    pub(crate) decision: ComponentExperimentConfig,
    pub(crate) action_execution: ComponentExperimentConfig,
    pub(crate) paid_provider_request_limit: usize,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FullExperimentResult {
    /// Each entry is a normal serialized ComponentExperimentEnvelope. A
    /// heterogeneous Rust vector is intentionally erased only at this API
    /// boundary; no kind/result wrapper changes the public contract.
    pub(crate) components: Vec<Value>,
    pub(crate) provider_request_budget: Option<ProviderRequestBudgetSnapshot>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FullExperimentTemplate {
    pub(crate) input: CognitionComponentInput,
    pub(crate) configuration: FullExperimentConfig,
}

#[derive(Debug, Serialize)]
struct FullActionExperimentEnvelope {
    #[serde(flatten)]
    envelope: ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replay_input: Option<ActionComponentInput>,
}

#[derive(Clone)]
struct RecordingActionAdapter {
    inner: Arc<dyn LlmAdapter>,
    invocation_limit: usize,
    attempts: Arc<Mutex<Vec<ActionAdapterAttempt>>>,
}

#[derive(Clone)]
struct ActionAdapterAttempt {
    request_input: String,
    elapsed_ms: u128,
    usage: Option<LlmUsage>,
    provider_calls: Vec<crate::llm::LlmProviderCall>,
    error: Option<String>,
}

impl RecordingActionAdapter {
    fn new(inner: Arc<dyn LlmAdapter>, invocation_limit: usize) -> Self {
        Self {
            inner,
            invocation_limit,
            attempts: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn attempts(&self) -> Vec<ActionAdapterAttempt> {
        self.attempts
            .lock()
            .expect("action adapter attempt lock poisoned")
            .clone()
    }
}

#[async_trait]
impl LlmAdapter for RecordingActionAdapter {
    async fn respond(&self, request: LlmRequest) -> Result<LlmResponse, LlmError> {
        let ordinal = self
            .attempts
            .lock()
            .expect("action adapter attempt lock poisoned")
            .len();
        if ordinal >= self.invocation_limit {
            let message = format!(
                "full action experiment adapter invocation limit exhausted before adapter call: limit={} attempted={}",
                self.invocation_limit,
                ordinal + 1,
            );
            return Err(LlmError::new(message));
        }
        let request_input = request.input.clone();
        let started = Instant::now();
        let result = self.inner.respond(request).await;
        let elapsed_ms = started.elapsed().as_millis();
        let attempt = match &result {
            Ok(response) => ActionAdapterAttempt {
                request_input,
                elapsed_ms,
                usage: response.usage.clone(),
                provider_calls: response.provider_calls.clone(),
                error: None,
            },
            Err(error) => ActionAdapterAttempt {
                request_input,
                elapsed_ms,
                usage: None,
                provider_calls: error.provider_calls().to_vec(),
                error: Some(error.to_string()),
            },
        };
        self.attempts
            .lock()
            .expect("action adapter attempt lock poisoned")
            .push(attempt);
        result
    }
}

pub(crate) fn full_experiment_template(
    runtime: &BasicThoughtProcessConfig,
) -> FullExperimentTemplate {
    let component = |instructions: String| ComponentExperimentConfig {
        adapter: ExperimentAdapterConfig::ResponseApi {
            model: runtime.model.clone(),
            instructions,
            temperature: runtime.temperature,
            max_output_tokens: runtime.max_output_tokens,
            paid_provider_request_limit: 0,
        },
        adapter_invocation_limit: AdapterInvocationLimit { limit: 1 },
    };
    let contributors = runtime
        .active_deliberation_modules
        .iter()
        .map(|module| FullExperimentContributorConfig {
            name: module.name.clone(),
            context_template: runtime.deliberation_contributor_context_template.clone(),
            configuration: component(compose_prompt_sections(&[
                &runtime.base_instructions,
                &module.instructions,
                &runtime.deliberation_contributor_instructions,
            ])),
        })
        .collect();
    FullExperimentTemplate {
        input: CognitionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "Synthetic empty-memory snapshot; no production recall or memory was read.".to_string(),
            },
            event_history: Vec::new(),
            snapshot: CognitionSnapshot {
                fixed_time_context: "<time_context>\nSynthetic empty-memory snapshot; no runtime clock was read.\n</time_context>".to_string(),
                recent_event_history: "Synthetic empty-memory snapshot; no captured event history.".to_string(),
                latest_input: String::new(),
                symbolized_input: "Synthetic empty-memory snapshot; no symbolization was performed.".to_string(),
                concept_candidate_source: "synthetic_empty_memory_snapshot".to_string(),
                concept_candidates: Vec::new(),
                active_concepts_and_arousal: "Synthetic empty-memory snapshot; no active concepts.".to_string(),
                recalled_history: "Synthetic empty-memory snapshot; no recalled history.".to_string(),
                available_actions: default_available_actions(),
            },
        },
        configuration: FullExperimentConfig {
            contributors,
            decision: component(build_decision_instructions(
                &runtime.base_instructions,
                &runtime.decision_instructions,
                &runtime.decision_action_planning_instructions,
            )),
            action_execution: component(runtime.action_execution_instructions.clone()),
            paid_provider_request_limit: 0,
        },
    }
}

pub(crate) async fn execute_persisted_full_experiment(
    persistence: &dyn ComponentExperimentPersistence,
    input: CognitionComponentInput,
    configuration: FullExperimentConfig,
) -> Result<(FullExperimentResult, ExecutionRecord), String> {
    preflight_full_experiment(&input, &configuration)?;
    let created_at_ms = current_epoch_milliseconds()?;
    let execution_id = Uuid::new_v4().to_string();
    eprintln!(
        "FULL_EXPERIMENT_START execution_id={} contributors={}",
        execution_id,
        configuration.contributors.len()
    );
    persistence
        .create_execution(NewExecution {
            execution_id: execution_id.clone(),
            execution_kind: FULL_EXPERIMENT_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Experiment,
            input: json_value(&input, "full experiment input")?,
            config: json_value(&configuration, "full experiment configuration")?,
            created_at_ms,
        })
        .await
        .map_err(|error| {
            eprintln!(
                "FULL_EXPERIMENT_END execution_id={} state=failed error={}",
                execution_id, error
            );
            error
        })?;
    let shared_budget = contains_live_adapter(&configuration).then(|| {
        ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(
            configuration.paid_provider_request_limit,
        ))
    });
    let mut components = Vec::new();

    // Cognition has no provider capability, but it is still a durable DAG node.
    let cognition_call =
        start_component(persistence, &execution_id, "cognition", &input, None, None).await?;
    let cognition = execute_isolated_cognition_experiment(input.clone());
    finish_component(
        persistence,
        &execution_id,
        &cognition_call,
        "cognition",
        &cognition,
        current_epoch_milliseconds()?,
    )
    .await?;
    let cognition_failed = cognition.state != ComponentExperimentState::Completed;
    let cognition_error = envelope_error(&cognition);
    let cognition_context = cognition
        .output
        .as_ref()
        .map(|output| output.context.clone());
    components.push(json_value(&cognition, "cognition component result")?);
    if cognition_failed {
        return finish_terminal(
            persistence,
            execution_id,
            components,
            shared_budget,
            cognition.state,
            cognition_error,
        )
        .await;
    }
    let context = cognition_context.expect("completed cognition must produce a context");

    // Inputs were fully validated by preflight before this execution existed.
    let contributor_inputs = configuration
        .contributors
        .iter()
        .map(|contributor| {
            let input = ContributorComponentInput {
                origin: input.origin.clone(),
                contributor_name: contributor.name.clone(),
                context: context.clone(),
                context_template: contributor.context_template.clone(),
            };
            inspect_contributor_component(input).map_err(|error| {
                format!(
                    "full experiment contributor={} invalid: {error}",
                    contributor.name
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut contributions = DeliberationOutput::default();
    for (contributor, inspection) in configuration.contributors.iter().zip(contributor_inputs) {
        let call_id = start_component(
            persistence,
            &execution_id,
            &format!("deliberation:{}", contributor.name),
            &inspection.input,
            Some(&contributor.configuration),
            Some(&inspection.rendered_prompt),
        )
        .await?;
        let (adapter, budget) = build_experiment_adapter_with_provider_request_budget(
            &contributor.configuration,
            shared_budget.clone(),
        )
        .map_err(|error| error.message())?;
        let result = execute_saved_contributor_experiment_with_adapter(
            inspection.input,
            contributor.configuration.clone(),
            adapter,
            budget,
        )
        .await;
        finish_component(
            persistence,
            &execution_id,
            &call_id,
            &result.component,
            &result,
            current_epoch_milliseconds()?,
        )
        .await?;
        if let Some(output) = result.output.as_ref() {
            contributions.contributions.push(output.clone());
        }
        let failed = result.state != ComponentExperimentState::Completed;
        let state = result.state.clone();
        let error = envelope_error(&result);
        components.push(json_value(&result, "contributor component result")?);
        if failed {
            return finish_terminal(
                persistence,
                execution_id,
                components,
                shared_budget,
                state,
                error,
            )
            .await;
        }
    }

    let decision_input = DecisionComponentInput {
        origin: input.origin.clone(),
        context: context.clone(),
        contributions,
    };
    let inspection = inspect_saved_decision_experiment(decision_input)
        .map_err(|error| format!("full experiment decision invalid: {error}"))?;
    let decision_call = start_component(
        persistence,
        &execution_id,
        "decision",
        &inspection.input,
        Some(&configuration.decision),
        Some(&inspection.rendered_prompt),
    )
    .await?;
    let (decision_adapter, decision_budget) =
        build_experiment_adapter_with_provider_request_budget(
            &configuration.decision,
            shared_budget.clone(),
        )
        .map_err(|error| error.message())?;
    let decision = execute_saved_decision_experiment_with_adapter(
        inspection.input,
        configuration.decision.clone(),
        decision_adapter,
        decision_budget,
    )
    .await;
    finish_component(
        persistence,
        &execution_id,
        &decision_call,
        "decision",
        &decision,
        current_epoch_milliseconds()?,
    )
    .await?;
    let decision_failed = decision.state != ComponentExperimentState::Completed;
    let decision_state = decision.state.clone();
    let decision_error = envelope_error(&decision);
    let decision_output = decision.output.clone();
    components.push(json_value(&decision, "decision component result")?);
    if decision_failed {
        return finish_terminal(
            persistence,
            execution_id,
            components,
            shared_budget,
            decision_state,
            decision_error,
        )
        .await;
    }

    let (action, replay_input) = run_full_action(
        persistence,
        &execution_id,
        input.origin.clone(),
        context,
        decision_output
            .expect("completed decision must produce output")
            .actions,
        configuration.action_execution.clone(),
        shared_budget.clone(),
    )
    .await?;
    let action_failed = action.state != ComponentExperimentState::Completed;
    let action_state = action.state.clone();
    let action_error = envelope_error(&action);
    let no_action = action
        .output
        .as_ref()
        .is_some_and(|output| output.action_results.is_empty());
    components.push(json_value(
        &FullActionExperimentEnvelope {
            envelope: action.clone(),
            replay_input,
        },
        "action component result",
    )?);
    if action_failed {
        return finish_terminal(
            persistence,
            execution_id,
            components,
            shared_budget,
            action_state,
            action_error,
        )
        .await;
    }

    let result = FullExperimentResult {
        components,
        provider_request_budget: shared_budget.as_ref().map(ProviderRequestBudget::snapshot),
    };
    let record = persistence
        .finish_execution(
            &execution_id,
            if no_action {
                ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(json_value(&result, "full experiment result")?),
                }
            } else {
                ExecutionTerminalOutcome::Completed {
                    output: json_value(&result, "full experiment result")?,
                }
            },
            current_epoch_milliseconds()?,
        )
        .await
        .map_err(|error| {
            eprintln!(
                "FULL_EXPERIMENT_END execution_id={} state=failed error={}",
                execution_id, error
            );
            error
        })?;
    eprintln!(
        "FULL_EXPERIMENT_END execution_id={} state={} error=none",
        execution_id,
        if no_action {
            "completed_no_action"
        } else {
            "completed"
        }
    );
    Ok((result, record))
}

async fn run_full_action(
    persistence: &dyn ComponentExperimentPersistence,
    execution_id: &str,
    origin: ComponentInputOrigin,
    context: crate::application::thought_process_service::DecisionContext,
    selected_actions: Vec<crate::application::thought_process_service::Action>,
    configuration: ComponentExperimentConfig,
    shared_budget: Option<ProviderRequestBudget>,
) -> Result<
    (
        ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput>,
        Option<ActionComponentInput>,
    ),
    String,
> {
    // The durable start observation is truthful: effects do not exist yet.
    let initial_input = ActionComponentInput {
        origin: origin.clone(),
        available_actions: context.available_actions.clone(),
        selected_actions: selected_actions.clone(),
        action_context: context.action_context.clone(),
        fixture_effects: Vec::new(),
    };
    let call_id = start_component(
        persistence,
        execution_id,
        "action_execution",
        &initial_input,
        Some(&configuration),
        None,
    )
    .await?;
    let (adapter, budget) =
        build_experiment_adapter_with_provider_request_budget(&configuration, shared_budget)
            .map_err(|error| error.message())?;
    let adapter =
        RecordingActionAdapter::new(adapter, configuration.adapter_invocation_limit.limit);
    let run = ActionExecutionService::with_isolated_experiment_adapter(Arc::new(adapter.clone()))
        .execute(
            &context.available_actions,
            &selected_actions,
            &context.action_context,
            ThoughtProcessRunMode::DryRun,
            None,
            "full-isolated-experiment",
        )
        .await
        .map_err(|error| format!("full action experiment execution failed: {error}"))?;
    let mut failures = run
        .action_results
        .iter()
        .filter_map(|result| result.error.clone())
        .collect::<Vec<_>>();
    let replay_input = if failures.is_empty() {
        match capture_action_replay_input(&initial_input, &run.action_results) {
            Ok(input) => Some(input),
            Err(error) => {
                failures.push(format!("full action replay capture failed: {error}"));
                None
            }
        }
    } else {
        None
    };
    let budget_stopped = failures
        .iter()
        .any(|error| error.contains("provider request budget refused before transport"));
    let state = if failures.is_empty() {
        ComponentExperimentState::Completed
    } else if budget_stopped {
        ComponentExperimentState::BudgetStopped
    } else {
        ComponentExperimentState::Failed
    };
    let error = (!failures.is_empty()).then(|| {
        if budget_stopped {
            ComponentExperimentFailure::ProviderRequestBudget {
                message: failures.join("; "),
            }
        } else {
            ComponentExperimentFailure::Adapter {
                message: failures.join("; "),
            }
        }
    });
    let attempts = adapter.attempts();
    let rendered_prompt = render_recorded_action_prompts(&attempts);
    let calls = attempts
        .into_iter()
        .enumerate()
        .map(|(index, attempt)| {
            crate::application::component_experiment_service::ComponentExperimentCall {
                ordinal: u32::try_from(index + 1).expect("action attempt ordinal must fit u32"),
                elapsed_ms: attempt.elapsed_ms,
                usage: attempt.usage,
                provider_calls: attempt.provider_calls,
                error: attempt.error,
            }
        })
        .collect::<Vec<_>>();
    let adapter_invocations = calls.len();
    let result = ComponentExperimentEnvelope {
        component: "action_execution".to_string(),
        input: initial_input,
        configuration: Some(configuration.clone()),
        rendered_prompt,
        state,
        duration_ms: run.timings.iter().map(|timing| timing.elapsed_ms).sum(),
        adapter_invocations: AdapterInvocationAccounting {
            limit: configuration.adapter_invocation_limit.limit,
            consumed: adapter_invocations,
            remaining: configuration
                .adapter_invocation_limit
                .limit
                .saturating_sub(adapter_invocations),
        },
        provider_request_budget: budget.as_ref().map(ProviderRequestBudget::snapshot),
        calls,
        output: if failures.is_empty() {
            Some(ActionComponentOutput {
                action_results: run.action_results,
            })
        } else {
            None
        },
        error,
        memory_observations: Default::default(),
        memory_changes: Default::default(),
    };
    finish_component(
        persistence,
        execution_id,
        &call_id,
        "action_execution",
        &result,
        current_epoch_milliseconds()?,
    )
    .await?;
    let replay_input = (result.state == ComponentExperimentState::Completed)
        .then_some(replay_input)
        .flatten();
    Ok((result, replay_input))
}

fn capture_action_replay_input(
    initial_input: &ActionComponentInput,
    action_results: &[crate::application::thought_process_service::ActionResult],
) -> Result<ActionComponentInput, String> {
    let mut prior = Vec::new();
    let mut effects = Vec::with_capacity(initial_input.selected_actions.len());
    for (index, (action, result)) in initial_input
        .selected_actions
        .iter()
        .zip(action_results)
        .enumerate()
    {
        let (_, rendered_input) =
            inspect_action_executor_input(action, &initial_input.action_context, &prior)?;
        effects.push(ActionEffectFixture {
            action_index: index,
            action_name: action.name.clone(),
            expected_rendered_input: Some(rendered_input),
            output: result.ok.then(|| result.output.clone()),
            error: (!result.ok).then(|| {
                result
                    .error
                    .clone()
                    .unwrap_or_else(|| "action failed without an error".to_string())
            }),
        });
        prior.push(result.clone());
    }
    if effects.len() != initial_input.selected_actions.len() {
        return Err(format!(
            "action result count={} does not match selected action count={}",
            action_results.len(),
            initial_input.selected_actions.len()
        ));
    }
    Ok(ActionComponentInput {
        fixture_effects: effects,
        ..initial_input.clone()
    })
}

fn render_recorded_action_prompts(attempts: &[ActionAdapterAttempt]) -> Option<String> {
    (!attempts.is_empty()).then(|| {
        attempts
            .iter()
            .enumerate()
            .map(|(index, attempt)| {
                format!(
                    "<adapter_attempt ordinal=\"{}\">\n{}\n</adapter_attempt>",
                    index + 1,
                    attempt.request_input
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    })
}

async fn start_component<I: Serialize>(
    persistence: &dyn ComponentExperimentPersistence,
    execution_id: &str,
    component: &str,
    input: &I,
    configuration: Option<&ComponentExperimentConfig>,
    rendered_prompt: Option<&str>,
) -> Result<String, String> {
    let id = format!("full-experiment:{}", Uuid::new_v4());
    eprintln!(
        "FULL_EXPERIMENT_COMPONENT_START execution_id={} component_call_id={} component={}",
        execution_id, id, component
    );
    persistence
        .start_component_call(NewComponentCall {
            component_call_id: id.clone(),
            execution_id: execution_id.to_string(),
            component: component.to_string(),
            input: json_value(input, "full experiment component input")?,
            rendered_prompt: rendered_prompt.map(str::to_string),
            model: configuration
                .and_then(|config| config.adapter.model())
                .map(str::to_string),
            settings: json_value(&configuration, "full experiment component settings")?,
            started_at_ms: current_epoch_milliseconds()?,
        })
        .await
        .map_err(|error| {
            eprintln!(
                "FULL_EXPERIMENT_COMPONENT_START_FAILED execution_id={} component_call_id={} component={} error={}",
                execution_id, id, component, error
            );
            error
        })?;
    Ok(id)
}

async fn finish_component<I, O>(
    persistence: &dyn ComponentExperimentPersistence,
    execution_id: &str,
    component_call_id: &str,
    component: &str,
    result: &ComponentExperimentEnvelope<I, O>,
    finished_at_ms: i64,
) -> Result<(), String>
where
    I: Serialize,
    O: Serialize,
{
    let error = envelope_error(result).unwrap_or_else(|| "none".to_string());
    eprintln!(
        "FULL_EXPERIMENT_COMPONENT_END execution_id={} component_call_id={} component={} state={:?} error={}",
        execution_id, component_call_id, component, result.state, error
    );
    finish_persisted_component_call(
        persistence,
        execution_id,
        component_call_id,
        result,
        finished_at_ms,
    )
    .await
}

async fn finish_terminal(
    persistence: &dyn ComponentExperimentPersistence,
    execution_id: String,
    components: Vec<Value>,
    budget: Option<ProviderRequestBudget>,
    state: ComponentExperimentState,
    error: Option<String>,
) -> Result<(FullExperimentResult, ExecutionRecord), String> {
    let result = FullExperimentResult {
        components,
        provider_request_budget: budget.as_ref().map(ProviderRequestBudget::snapshot),
    };
    let error =
        error.unwrap_or_else(|| "full experiment component failed without an error".to_string());
    eprintln!(
        "FULL_EXPERIMENT_END execution_id={} state={:?} error={}",
        execution_id, state, error
    );
    let outcome = if state == ComponentExperimentState::BudgetStopped {
        ExecutionTerminalOutcome::BudgetStopped { error }
    } else {
        ExecutionTerminalOutcome::Failed { error }
    };
    let record = persistence
        .finish_execution(&execution_id, outcome, current_epoch_milliseconds()?)
        .await?;
    Ok((result, record))
}

/// Validates external full-experiment input without allocating persistence or
/// constructing provider adapters. HTTP uses this to classify caller errors;
/// the execution service invokes it again for non-HTTP callers.
pub(crate) fn preflight_full_experiment(
    input: &CognitionComponentInput,
    config: &FullExperimentConfig,
) -> Result<(), String> {
    if input.snapshot.latest_input.trim().is_empty() {
        return Err("full experiment input.snapshot.latest_input must not be blank".to_string());
    }
    let mut names = std::collections::HashSet::new();
    for contributor in &config.contributors {
        if contributor.name.trim().is_empty() || !names.insert(contributor.name.as_str()) {
            return Err(format!(
                "full experiment contributor name must be unique and non-empty: {}",
                contributor.name
            ));
        }
        if contributor.context_template.trim().is_empty() {
            return Err(format!(
                "full experiment contributor={} context_template must not be empty",
                contributor.name
            ));
        }
    }
    let components = config
        .contributors
        .iter()
        .map(|item| &item.configuration)
        .chain([&config.decision, &config.action_execution]);
    let live = components
        .filter(|component| {
            matches!(
                component.adapter,
                ExperimentAdapterConfig::ResponseApi { .. }
            )
        })
        .collect::<Vec<_>>();
    if !live.is_empty() && config.paid_provider_request_limit == 0 {
        return Err("full experiment paid_provider_request_limit must be positive when a live adapter is configured".to_string());
    }
    for component in live {
        if let ExperimentAdapterConfig::ResponseApi {
            paid_provider_request_limit,
            ..
        } = &component.adapter
        {
            if *paid_provider_request_limit != config.paid_provider_request_limit {
                return Err(format!("full experiment live component paid_provider_request_limit={} must equal shared paid_provider_request_limit={}", paid_provider_request_limit, config.paid_provider_request_limit));
            }
        }
        validate_experiment_adapter_config(component).map_err(|error| error.message())?;
    }
    if config.decision.adapter_invocation_limit.limit == 0 {
        return Err(
            "full experiment decision adapter invocation limit must be positive".to_string(),
        );
    }
    if config
        .contributors
        .iter()
        .any(|item| item.configuration.adapter_invocation_limit.limit == 0)
    {
        return Err(
            "full experiment contributor adapter invocation limit must be positive".to_string(),
        );
    }
    let cognition = inspect_isolated_cognition_experiment(input)
        .map_err(|error| format!("full experiment cognition input invalid: {error}"))?;
    let contributor_inputs = config
        .contributors
        .iter()
        .map(|contributor| ContributorComponentInput {
            origin: input.origin.clone(),
            contributor_name: contributor.name.clone(),
            context: cognition.context.clone(),
            context_template: contributor.context_template.clone(),
        })
        .collect::<Vec<_>>();
    for contributor in contributor_inputs {
        inspect_contributor_component(contributor)
            .map_err(|error| format!("full experiment contributor input invalid: {error}"))?;
    }
    inspect_saved_decision_experiment(DecisionComponentInput {
        origin: input.origin.clone(),
        context: cognition.context,
        contributions: DeliberationOutput::default(),
    })
    .map_err(|error| format!("full experiment decision input invalid: {error}"))?;
    Ok(())
}

fn contains_live_adapter(config: &FullExperimentConfig) -> bool {
    config.contributors.iter().any(|item| {
        matches!(
            item.configuration.adapter,
            ExperimentAdapterConfig::ResponseApi { .. }
        )
    }) || matches!(
        config.decision.adapter,
        ExperimentAdapterConfig::ResponseApi { .. }
    ) || matches!(
        config.action_execution.adapter,
        ExperimentAdapterConfig::ResponseApi { .. }
    )
}

fn envelope_error<I, O>(envelope: &ComponentExperimentEnvelope<I, O>) -> Option<String> {
    envelope
        .error
        .as_ref()
        .map(ComponentExperimentFailure::message)
}

fn json_value<T: Serialize>(value: &T, label: &str) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| format!("{label} serialization failed: {error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use serde_json::json;

    use super::*;
    use crate::{
        application::component_experiment_service::{
            ComponentExperimentPersistence, FixtureResponse,
        },
        application::thought_process_service::AvailableAction,
        execution_store::{CallUsageRecord, ComponentCallOutcome, ExecutionStatus},
    };

    #[derive(Default)]
    struct Calls {
        executions: Vec<NewExecution>,
        started: Vec<NewComponentCall>,
        finished_calls: Vec<ComponentCallOutcome>,
        terminals: Vec<ExecutionTerminalOutcome>,
    }

    #[derive(Default)]
    struct Persistence {
        calls: Mutex<Calls>,
        create_error: Option<String>,
    }

    impl Persistence {
        fn with_create_error(error: &str) -> Self {
            Self {
                calls: Mutex::new(Calls::default()),
                create_error: Some(error.to_string()),
            }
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

    #[async_trait]
    impl ComponentExperimentPersistence for Persistence {
        async fn create_execution(
            &self,
            execution: NewExecution,
        ) -> Result<ExecutionRecord, String> {
            if let Some(error) = &self.create_error {
                return Err(error.clone());
            }
            let record = execution_record(&execution, ExecutionStatus::Started);
            self.calls.lock().unwrap().executions.push(execution);
            Ok(record)
        }
        async fn start_component_call(&self, call: NewComponentCall) -> Result<(), String> {
            self.calls.lock().unwrap().started.push(call);
            Ok(())
        }
        async fn finish_component_call(
            &self,
            _execution_id: &str,
            _component_call_id: &str,
            outcome: ComponentCallOutcome,
            _finished_at_ms: i64,
        ) -> Result<(), String> {
            self.calls.lock().unwrap().finished_calls.push(outcome);
            Ok(())
        }
        async fn record_call_usage(&self, _usage: CallUsageRecord) -> Result<(), String> {
            Ok(())
        }
        async fn finish_execution(
            &self,
            execution_id: &str,
            outcome: ExecutionTerminalOutcome,
            finished_at_ms: i64,
        ) -> Result<ExecutionRecord, String> {
            let mut calls = self.calls.lock().unwrap();
            calls.terminals.push(outcome.clone());
            let execution = calls
                .executions
                .iter()
                .find(|item| item.execution_id == execution_id)
                .unwrap();
            let status = outcome.status();
            Ok(ExecutionRecord {
                execution_id: execution_id.to_string(),
                execution_kind: execution.execution_kind.clone(),
                mode: execution.mode,
                status,
                input: execution.input.clone(),
                config: execution.config.clone(),
                output: None,
                error: None,
                created_at_ms: execution.created_at_ms,
                updated_at_ms: finished_at_ms,
                started_at_ms: Some(execution.created_at_ms),
                finished_at_ms: Some(finished_at_ms),
            })
        }
    }

    fn input() -> CognitionComponentInput {
        CognitionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "fixture full experiment".to_string(),
            },
            event_history: Vec::new(),
            snapshot: CognitionSnapshot {
                fixed_time_context: "<time_context>fixture</time_context>".to_string(),
                recent_event_history: "none".to_string(),
                latest_input: "hello".to_string(),
                symbolized_input: "hello".to_string(),
                concept_candidate_source: "fixture".to_string(),
                concept_candidates: Vec::new(),
                active_concepts_and_arousal: "none".to_string(),
                recalled_history: "none".to_string(),
                available_actions: default_available_actions(),
            },
        }
    }

    fn fixture(text: &str) -> ComponentExperimentConfig {
        ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::Fixture {
                response: FixtureResponse {
                    text: text.to_string(),
                    usage: None,
                },
            },
            adapter_invocation_limit: AdapterInvocationLimit { limit: 2 },
        }
    }

    fn configuration(decision: &str) -> FullExperimentConfig {
        FullExperimentConfig {
            contributors: vec![FullExperimentContributorConfig {
                name: "curiosity".to_string(),
                context_template: "{{decision_context}}\n{{available_actions}}".to_string(),
                configuration: fixture("notice the greeting"),
            }],
            decision: fixture(decision),
            action_execution: fixture("reply fixture"),
            paid_provider_request_limit: 0,
        }
    }

    #[tokio::test]
    async fn full_fixture_graph_persists_one_execution_and_replayable_action_effect() {
        let persistence = Persistence::default();
        let decision = json!({
            "actions": [{"name":"user_reply","payload":{"operation":"add","motive":"play","target":"hello","aim":"continue"}}],
            "reason":"reply playfully"
        }).to_string();
        let (result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration(&decision))
                .await
                .unwrap();
        assert_eq!(record.execution_kind, FULL_EXPERIMENT_EXECUTION_KIND);
        assert_eq!(record.status, ExecutionStatus::Completed);
        assert_eq!(result.components.len(), 4);
        let calls = persistence.calls.lock().unwrap();
        assert_eq!(calls.executions.len(), 1);
        assert_eq!(calls.started.len(), 4);
        let action_start = calls
            .started
            .iter()
            .find(|call| call.component == "action_execution")
            .unwrap();
        assert_eq!(action_start.input["fixture_effects"], json!([]));
        let action = result.components.last().unwrap();
        assert_eq!(action["component"], "action_execution");
        assert_eq!(action["input"]["fixture_effects"], json!([]));
        assert_eq!(
            action["replay_input"]["fixture_effects"][0]["output"],
            "reply fixture"
        );
        assert!(action["rendered_prompt"]
            .as_str()
            .unwrap()
            .contains("<adapter_attempt ordinal=\"1\">"));
    }

    #[tokio::test]
    async fn decision_failure_short_circuits_before_action_and_preserves_completed_observations() {
        let persistence = Persistence::default();
        let (result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration("not json"))
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::Failed);
        assert_eq!(result.components.len(), 3);
        let calls = persistence.calls.lock().unwrap();
        assert_eq!(calls.started.len(), 3);
        assert!(calls
            .started
            .iter()
            .all(|call| call.component != "action_execution"));
    }

    #[tokio::test]
    async fn fixture_no_action_finishes_with_no_action_status() {
        let persistence = Persistence::default();
        let decision = json!({"actions":[],"reason":"nothing to send"}).to_string();
        let (_result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration(&decision))
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::CompletedNoAction);
    }

    #[tokio::test]
    async fn perform_task_inspection_uses_no_adapter_attempt() {
        let persistence = Persistence::default();
        let decision = json!({
            "actions":[{"name":"perform_task","payload":{"task":"plan only"}}],
            "reason":"inspect a task without tools"
        })
        .to_string();
        let (result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration(&decision))
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::Completed);
        let action = result.components.last().unwrap();
        assert_eq!(action["adapter_invocations"]["consumed"], 0);
        assert_eq!(action["calls"], json!([]));
        assert!(action["replay_input"]["fixture_effects"][0]["output"]
            .as_str()
            .unwrap()
            .contains("tools_available"));
    }

    #[tokio::test]
    async fn action_invocation_limit_refusal_finishes_started_call_as_failed() {
        let persistence = Persistence::default();
        let decision = json!({
            "actions":[{"name":"user_reply","payload":{"operation":"add","motive":"play","target":"hello","aim":"continue"}}],
            "reason":"reply"
        }).to_string();
        let mut configuration = configuration(&decision);
        configuration
            .action_execution
            .adapter_invocation_limit
            .limit = 0;
        let (result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration)
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::Failed);
        let action = result.components.last().unwrap();
        assert_eq!(action["state"], "failed");
        assert!(action["error"]["message"]
            .as_str()
            .unwrap()
            .contains("invocation limit exhausted"));
        assert_eq!(action["adapter_invocations"]["consumed"], 0);
        assert_eq!(action["calls"], json!([]));
        let calls = persistence.calls.lock().unwrap();
        assert_eq!(calls.started.len(), 4);
        assert_eq!(calls.started.last().unwrap().component, "action_execution");
    }

    #[tokio::test]
    async fn action_limit_after_one_actual_call_preserves_only_the_actual_attempt() {
        let persistence = Persistence::default();
        let decision = json!({
            "actions":[
                {"name":"user_reply","payload":{"operation":"add","motive":"play","target":"one","aim":"continue"}},
                {"name":"user_reply","payload":{"operation":"add","motive":"play","target":"two","aim":"continue"}}
            ],
            "reason":"two replies"
        })
        .to_string();
        let mut configuration = configuration(&decision);
        configuration
            .action_execution
            .adapter_invocation_limit
            .limit = 1;
        let (result, record) =
            execute_persisted_full_experiment(&persistence, input(), configuration)
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::Failed);
        let action = result.components.last().unwrap();
        assert_eq!(action["adapter_invocations"]["consumed"], 1);
        assert_eq!(action["calls"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn unsupported_available_action_finishes_failed_action_without_replay_capture_error() {
        let persistence = Persistence::default();
        let decision = json!({
            "actions":[{"name":"unsupported","payload":{"task":"fixture task"}}],
            "reason":"exercise missing executor"
        })
        .to_string();
        let mut full_input = input();
        full_input.snapshot.available_actions.push(AvailableAction {
            name: "unsupported".to_string(),
            description: "fixture-only unsupported action".to_string(),
            payload_description: "{\"task\":\"string\"}".to_string(),
        });
        let (result, record) =
            execute_persisted_full_experiment(&persistence, full_input, configuration(&decision))
                .await
                .unwrap();
        assert_eq!(record.status, ExecutionStatus::Failed);
        let action = result.components.last().unwrap();
        assert_eq!(action["state"], "failed");
        assert!(action.get("replay_input").is_none());
        assert!(action["error"]["message"]
            .as_str()
            .unwrap()
            .contains("missing executor"));
    }

    #[tokio::test]
    async fn invalid_complete_input_is_rejected_before_persistence() {
        let persistence = Persistence::default();
        let mut full_input = input();
        full_input
            .snapshot
            .available_actions
            .push(full_input.snapshot.available_actions[0].clone());
        let error =
            execute_persisted_full_experiment(&persistence, full_input, configuration("{}"))
                .await
                .unwrap_err();
        assert!(error.contains("duplicate action"));
        let calls = persistence.calls.lock().unwrap();
        assert!(calls.executions.is_empty());
        assert!(calls.started.is_empty());
    }

    #[tokio::test]
    async fn persistence_failure_is_propagated_after_preflight_not_reclassified_as_input_error() {
        let persistence = Persistence::with_create_error("storage unavailable");
        let error = execute_persisted_full_experiment(&persistence, input(), configuration("{}"))
            .await
            .unwrap_err();
        assert_eq!(error, "storage unavailable");
        assert!(persistence.calls.lock().unwrap().executions.is_empty());
    }

    #[tokio::test]
    async fn shared_paid_limit_rejection_happens_before_persistence_or_network() {
        let persistence = Persistence::default();
        let mut configuration = configuration("{}");
        configuration.decision = ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::ResponseApi {
                model: "fixture-model".to_string(),
                instructions: "fixture instructions".to_string(),
                temperature: None,
                max_output_tokens: None,
                paid_provider_request_limit: 0,
            },
            adapter_invocation_limit: AdapterInvocationLimit { limit: 1 },
        };
        let error = execute_persisted_full_experiment(&persistence, input(), configuration)
            .await
            .unwrap_err();
        assert!(error.contains("paid_provider_request_limit must be positive"));
        assert!(persistence.calls.lock().unwrap().executions.is_empty());
    }
}
