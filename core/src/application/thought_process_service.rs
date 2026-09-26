use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, collections::HashSet, fs, path::Path, sync::Arc, time::Instant};
use time::{format_description::well_known::Rfc3339, OffsetDateTime, UtcOffset};
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::{
    app_state::AppState,
    application::{
        component_experiment_service::{
            begin_persisted_component_experiment, current_epoch_milliseconds,
            finish_persisted_component_experiment, reject_component_experiment,
            AdapterInvocationAccounting, ComponentExperimentConfig, ComponentExperimentEnvelope,
            ComponentExperimentFailure, ComponentExperimentPersistence,
            ComponentExperimentPersistenceRequest, ComponentExperimentState,
            ComponentMemoryChanges, ComponentMemoryObservations, ComponentMemoryRead,
        },
        concept_activation_service::activate_concepts,
        concept_retrieval_service::retrieve_concepts,
        conversation_recall_service::format_recalled_event_history,
        event_service::record_event,
        history_service::format_event_lines,
        module_bootstrap::ModuleRuntime,
        router_symbolization_service::symbolize,
        usage_service::DbLlmUsageRecorder,
    },
    event::{
        contracts::{action_result, response_text, thought_process_component},
        Event,
    },
    execution_store::ExecutionRecord,
    input_ingress::{MediaAttachment, RouterInput},
    llm::{
        build_response_api_llm, LlmAdapter, LlmProviderCall, LlmRequest, LlmResponse, LlmUsage,
        LlmUsageContext, LlmUsageRecorder, ResponseApiConfig,
    },
    module_registry::ModuleRegistryReader,
    multimodal_embedding::EmbeddingRequestScope,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ThoughtProcessInput {
    pub(crate) events: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionContext {
    pub(crate) context: String,
    pub(crate) available_actions: Vec<AvailableAction>,
    pub(crate) action_context: ActionExecutionContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionExecutionContext {
    pub(crate) recent_event_history: String,
    pub(crate) recalled_history: String,
    pub(crate) latest_input: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum RuntimeActionComponentInput {
    UserReply {
        intent: FocusPragmaticIntent,
        recent_event_history: String,
        recalled_history: String,
        latest_input: String,
        prior_action_results: Vec<ActionResult>,
    },
    PerformTask {
        task: String,
        recent_event_history: String,
        recalled_history: String,
        latest_input: String,
        prior_action_results: Vec<ActionResult>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeliberationOutput {
    pub(crate) contributions: Vec<DeliberationContribution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeliberationContribution {
    pub(crate) source: String,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AvailableAction {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) payload_description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionOutput {
    pub(crate) actions: Vec<Action>,
    pub(crate) reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Action {
    pub(crate) name: String,
    pub(crate) payload: ActionPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum ActionPayload {
    UserReply(FocusPragmaticIntent),
    PerformTask(PerformTaskPayload),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FocusPragmaticIntent {
    pub(crate) operation: FocusOperation,
    pub(crate) motive: PragmaticMotive,
    pub(crate) target: String,
    pub(crate) aim: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FocusOperation {
    Paraphrase,
    Switch,
    Add,
    TopicShift,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PragmaticMotive {
    Affiliation,
    SelfInterest,
    Play,
    Epistemic,
    Meta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PerformTaskPayload {
    pub(crate) task: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ActionResult {
    pub(crate) name: String,
    pub(crate) ok: bool,
    pub(crate) output: String,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct ThoughtProcessTrace {
    #[serde(default)]
    pub(crate) deliberation: Vec<ComponentTrace>,
    #[serde(default)]
    pub(crate) timings: Vec<ComponentTiming>,
    #[serde(default)]
    pub(crate) llm_usages: Vec<ComponentLlmUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ComponentTrace {
    pub(crate) source: String,
    pub(crate) payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ComponentTiming {
    pub(crate) component_key: String,
    pub(crate) elapsed_ms: u128,
    pub(crate) ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ComponentLlmUsage {
    pub(crate) component_key: String,
    pub(crate) usage_stat_id: Option<String>,
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) reasoning_tokens: Option<i64>,
    pub(crate) cached_input_tokens: Option<i64>,
    #[serde(default, skip_deserializing)]
    pub(crate) provider_calls: Vec<LlmProviderCall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ThoughtProcessResult {
    pub(crate) decision_context: DecisionContext,
    pub(crate) deliberation_output: DeliberationOutput,
    pub(crate) decision_output: DecisionOutput,
    pub(crate) action_results: Vec<ActionResult>,
    pub(crate) trace: ThoughtProcessTrace,
}

#[derive(Debug, Clone)]
pub(crate) struct CognitionRunResult {
    pub(crate) input: CognitionComponentInput,
    pub(crate) context: DecisionContext,
    pub(crate) memory_observations: ComponentMemoryObservations,
    pub(crate) memory_changes: ComponentMemoryChanges,
    pub(crate) timings: Vec<ComponentTiming>,
}

#[derive(Debug, Clone)]
pub(crate) struct CognitionFailure {
    message: String,
    input: CognitionComponentInput,
    memory_observations: ComponentMemoryObservations,
    memory_changes: ComponentMemoryChanges,
    timings: Vec<ComponentTiming>,
}

impl CognitionFailure {
    fn new(
        message: impl Into<String>,
        input: CognitionComponentInput,
        memory_observations: ComponentMemoryObservations,
        memory_changes: ComponentMemoryChanges,
        timings: Vec<ComponentTiming>,
    ) -> Self {
        Self {
            message: message.into(),
            input,
            memory_observations,
            memory_changes,
            timings,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ThoughtProcessError {
    Cognition(String),
    Deliberation(String),
    Decision(DecisionError),
    Emission(String),
    Action(ActionExecutionError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThoughtProcessRunMode {
    DryRun,
    Commit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BasicThoughtProcessConfig {
    pub(crate) model: String,
    pub(crate) temperature: Option<f32>,
    pub(crate) max_output_tokens: Option<u32>,
    pub(crate) max_tool_rounds: usize,
    pub(crate) base_instructions: String,
    pub(crate) decision_instructions: String,
    pub(crate) action_execution_instructions: String,
    pub(crate) decision_action_planning_instructions: String,
    pub(crate) deliberation_contributor_instructions: String,
    pub(crate) deliberation_contributor_context_template: String,
    pub(crate) perform_task_instructions: String,
    pub(crate) active_deliberation_modules: Vec<BasicDeliberationModuleConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BasicDeliberationModuleConfig {
    pub(crate) name: String,
    pub(crate) instructions: String,
}

impl std::fmt::Display for ThoughtProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cognition(err) => write!(f, "cognition failed: {}", err),
            Self::Deliberation(err) => write!(f, "deliberation contributor failed: {}", err),
            Self::Decision(err) => write!(f, "{}", err),
            Self::Emission(err) => write!(f, "thought component event emission failed: {}", err),
            Self::Action(err) => write!(f, "action execution failed: {}", err),
        }
    }
}

impl std::error::Error for ThoughtProcessError {}

#[async_trait]
pub(crate) trait CognitionComponent: Send + Sync {
    async fn build_decision_context(
        &self,
        input: &ThoughtProcessInput,
    ) -> Result<CognitionRunResult, CognitionFailure>;
}

#[async_trait]
pub(crate) trait DeliberationContributor: Send + Sync {
    fn source(&self) -> &str;

    async fn contribute(
        &self,
        context: &DecisionContext,
    ) -> Result<DeliberationContributorResult, DeliberationContributorFailure>;
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeliberationContributorResult {
    pub(crate) contribution: DeliberationContribution,
    pub(crate) trace: Option<ComponentTrace>,
    pub(crate) llm_usage: Option<ComponentLlmUsage>,
    pub(crate) input: Option<ContributorComponentInput>,
    pub(crate) rendered_prompt: Option<String>,
    pub(crate) configuration: Option<ComponentExecutionConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeliberationContributorFailure {
    message: String,
    llm_usage: Option<ComponentLlmUsage>,
}

impl DeliberationContributorFailure {
    fn new(message: impl Into<String>, llm_usage: Option<ComponentLlmUsage>) -> Self {
        Self {
            message: message.into(),
            llm_usage,
        }
    }
}

/// Identifies how a standalone component input was obtained. The origin is part
/// of the persisted execution contract, never an inference made by a runner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ComponentInputOrigin {
    Captured {
        source_event_ids: Vec<String>,
    },
    Imported {
        source_record_id: String,
    },
    Synthetic {
        description: String,
    },
    Edited {
        source_record_id: String,
        description: String,
    },
    Runtime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionComponentInput {
    pub(crate) origin: ComponentInputOrigin,
    pub(crate) context: DecisionContext,
    pub(crate) contributions: DeliberationOutput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContributorComponentInput {
    pub(crate) origin: ComponentInputOrigin,
    pub(crate) contributor_name: String,
    pub(crate) context: DecisionContext,
    pub(crate) context_template: String,
}

pub(crate) type ContributorComponentOutput = DeliberationContribution;

/// Explicit immutable data required to run cognition outside the production
/// graph, recall, clock, and module-registry capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CognitionSnapshot {
    /// A fully rendered `<time_context>` captured by the caller's explicit
    /// clock capability. Composition never reads a clock itself.
    pub(crate) fixed_time_context: String,
    pub(crate) recent_event_history: String,
    pub(crate) latest_input: String,
    pub(crate) symbolized_input: String,
    pub(crate) concept_candidate_source: String,
    pub(crate) concept_candidates: Vec<String>,
    pub(crate) active_concepts_and_arousal: String,
    pub(crate) recalled_history: String,
    pub(crate) available_actions: Vec<AvailableAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CognitionComponentInput {
    pub(crate) origin: ComponentInputOrigin,
    pub(crate) event_history: Vec<Event>,
    pub(crate) snapshot: CognitionSnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CognitionComponentOutput {
    pub(crate) context: DecisionContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionEffectFixture {
    pub(crate) action_index: usize,
    pub(crate) action_name: String,
    /// Optional assertion over the runtime-produced executor input. This is
    /// useful for fixtures that depend on prior action results.
    pub(crate) expected_rendered_input: Option<String>,
    /// The recorded result at the LLM/tool/message boundary, not a prebuilt
    /// `ActionResult`. Exactly one of `output` and `error` is required.
    pub(crate) output: Option<String>,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionComponentInput {
    pub(crate) origin: ComponentInputOrigin,
    pub(crate) available_actions: Vec<AvailableAction>,
    pub(crate) selected_actions: Vec<Action>,
    pub(crate) action_context: ActionExecutionContext,
    pub(crate) fixture_effects: Vec<ActionEffectFixture>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionComponentOutput {
    pub(crate) action_results: Vec<ActionResult>,
}

/// Composes the Decision context from already captured values. Production
/// cognition gathers those values from its capabilities, while an experiment
/// supplies a captured snapshot. Neither path has a second composer.
fn compose_cognition_decision_context(
    snapshot: CognitionSnapshot,
) -> Result<DecisionContext, String> {
    validate_cognition_snapshot(&snapshot)?;
    let context = [
        format!(
            "<recent_event_history>\n{}\n</recent_event_history>",
            snapshot.recent_event_history
        ),
        snapshot.fixed_time_context.clone(),
        format!("<latest_input>\n{}\n</latest_input>", snapshot.latest_input),
        format!(
            "<symbolized_input>\n{}\n</symbolized_input>",
            snapshot.symbolized_input
        ),
        format!(
            "<concept_candidates source=\"{}\">\n{}\n</concept_candidates>",
            snapshot.concept_candidate_source,
            format_list_or_none(&snapshot.concept_candidates)
        ),
        format!(
            "<active_concepts_and_arousal>\n{}\n</active_concepts_and_arousal>",
            snapshot.active_concepts_and_arousal
        ),
        format!(
            "<recalled_history>\n{}\n</recalled_history>",
            snapshot.recalled_history
        ),
    ]
    .join("\n\n");
    Ok(DecisionContext {
        context,
        available_actions: snapshot.available_actions,
        action_context: ActionExecutionContext {
            recent_event_history: snapshot.recent_event_history,
            recalled_history: snapshot.recalled_history,
            latest_input: snapshot.latest_input,
        },
    })
}

/// Runs standalone cognition only from a caller-provided snapshot. It has no
/// graph, recall, clock, event, action-executor, or provider capability.
pub(crate) fn execute_isolated_cognition_experiment(
    input: CognitionComponentInput,
) -> ComponentExperimentEnvelope<CognitionComponentInput, CognitionComponentOutput> {
    let started = Instant::now();
    let output = inspect_isolated_cognition_experiment(&input);
    isolated_component_envelope("cognition", input, started, output)
}

/// Validates and composes the same explicit snapshot used by isolated
/// cognition. Full experiments call this during preflight so invalid external
/// input cannot create an execution record first.
pub(crate) fn inspect_isolated_cognition_experiment(
    input: &CognitionComponentInput,
) -> Result<CognitionComponentOutput, String> {
    compose_cognition_decision_context(input.snapshot.clone())
        .map(|context| CognitionComponentOutput { context })
}

/// Runs selected actions through the same `ActionExecutionService` dispatch as
/// runtime. Fixtures replace only external LLM/tool/message effects.
pub(crate) async fn execute_isolated_action_experiment(
    input: ActionComponentInput,
) -> ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput> {
    let started = Instant::now();
    let validation = validate_action_effect_fixtures(
        &input.available_actions,
        &input.selected_actions,
        &input.fixture_effects,
    );
    if let Err(error) = validation {
        return isolated_component_envelope("action_execution", input, started, Err(error));
    }
    let service = ActionExecutionService::with_fixture_effects(input.fixture_effects.clone());
    let output = service
        .execute(
            &input.available_actions,
            &input.selected_actions,
            &input.action_context,
            ThoughtProcessRunMode::DryRun,
            None,
            "isolated-action-experiment",
        )
        .await
        .map_err(|err| err.to_string());
    isolated_component_envelope(
        "action_execution",
        input,
        started,
        output.map(|output| ActionComponentOutput {
            action_results: output.action_results,
        }),
    )
}

fn isolated_component_envelope<I, O>(
    component: &str,
    input: I,
    started: Instant,
    output: Result<O, String>,
) -> ComponentExperimentEnvelope<I, O> {
    match output {
        Ok(output) => ComponentExperimentEnvelope {
            component: component.to_string(),
            input,
            configuration: None,
            rendered_prompt: None,
            state: ComponentExperimentState::Completed,
            duration_ms: started.elapsed().as_millis(),
            adapter_invocations: AdapterInvocationAccounting {
                limit: 0,
                consumed: 0,
                remaining: 0,
            },
            provider_request_budget: None,
            calls: Vec::new(),
            output: Some(output),
            error: None,
            memory_observations: ComponentMemoryObservations::default(),
            memory_changes: ComponentMemoryChanges::default(),
        },
        Err(message) => ComponentExperimentEnvelope {
            component: component.to_string(),
            input,
            configuration: None,
            rendered_prompt: None,
            state: ComponentExperimentState::Failed,
            duration_ms: started.elapsed().as_millis(),
            adapter_invocations: AdapterInvocationAccounting {
                limit: 0,
                consumed: 0,
                remaining: 0,
            },
            provider_request_budget: None,
            calls: Vec::new(),
            output: None,
            error: Some(ComponentExperimentFailure::Configuration { message }),
            memory_observations: ComponentMemoryObservations::default(),
            memory_changes: ComponentMemoryChanges::default(),
        },
    }
}

fn validate_action_effect_fixtures(
    available_actions: &[AvailableAction],
    selected_actions: &[Action],
    fixture_effects: &[ActionEffectFixture],
) -> Result<(), String> {
    let mut fixtures_by_index = HashMap::<usize, &ActionEffectFixture>::new();
    for fixture in fixture_effects {
        if fixtures_by_index
            .insert(fixture.action_index, fixture)
            .is_some()
        {
            return Err(format!(
                "isolated action experiment has duplicate fixture action_index={}",
                fixture.action_index
            ));
        }
        if fixture.output.is_some() == fixture.error.is_some() {
            return Err(format!(
                "isolated action fixture must specify exactly one output or error: action_index={}",
                fixture.action_index
            ));
        }
    }
    if fixtures_by_index.len() != selected_actions.len() {
        return Err(format!(
            "isolated action experiment requires one fixture per selected action: selected={} fixtures={}",
            selected_actions.len(),
            fixtures_by_index.len()
        ));
    }
    for (index, selected) in selected_actions.iter().enumerate() {
        if !available_actions
            .iter()
            .any(|available| available.name == selected.name)
        {
            return Err(format!(
                "isolated action experiment selected unavailable action: {}",
                selected.name
            ));
        }
        let fixture = fixtures_by_index.get(&index).ok_or_else(|| {
            format!("isolated action experiment missing fixture action_index={index}")
        })?;
        if fixture.action_name != selected.name {
            return Err(format!(
                "isolated action fixture does not match selected action_index={} selected={} fixture_action={}",
                index, selected.name, fixture.action_name
            ));
        }
    }
    Ok(())
}

fn validate_cognition_snapshot(snapshot: &CognitionSnapshot) -> Result<(), String> {
    for (name, value) in [
        ("fixed_time_context", &snapshot.fixed_time_context),
        ("recent_event_history", &snapshot.recent_event_history),
        ("latest_input", &snapshot.latest_input),
        ("symbolized_input", &snapshot.symbolized_input),
        (
            "concept_candidate_source",
            &snapshot.concept_candidate_source,
        ),
        (
            "active_concepts_and_arousal",
            &snapshot.active_concepts_and_arousal,
        ),
        ("recalled_history", &snapshot.recalled_history),
    ] {
        if value.trim().is_empty() {
            return Err(format!("cognition snapshot {name} must not be empty"));
        }
    }
    if snapshot.available_actions.is_empty() {
        return Err("cognition snapshot available_actions must not be empty".to_string());
    }
    Ok(())
}

/// A paid-call limit is deliberately measured in adapter calls, not inferred
/// token prices. Callers must select the unit and limit explicitly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PaidCallBudgetUnit {
    LlmAdapterCall,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PaidCallBudget {
    pub(crate) unit: PaidCallBudgetUnit,
    pub(crate) limit: u32,
    pub(crate) consumed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PaidCallBudgetStatus {
    pub(crate) unit: PaidCallBudgetUnit,
    pub(crate) limit: u32,
    pub(crate) consumed: u32,
    pub(crate) remaining: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ComponentAdapterConfig {
    Fixture {
        response: ComponentFixture,
    },
    ResponseApi {
        model: String,
        instructions: String,
        temperature: Option<f32>,
        max_output_tokens: Option<u32>,
    },
    Runtime {
        model: Option<String>,
        temperature: Option<f32>,
        max_output_tokens: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ComponentExecutionAuthorization {
    Runtime,
    Experiment { paid_call_budget: PaidCallBudget },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentExecutionConfig {
    pub(crate) adapter: ComponentAdapterConfig,
    pub(crate) authorization: ComponentExecutionAuthorization,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComponentExecutionState {
    Completed,
    Failed,
    BudgetStopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ComponentCallUsage {
    Unknown,
    Reported {
        usage_stat_id: Option<String>,
        input_tokens: Option<i64>,
        output_tokens: Option<i64>,
        total_tokens: Option<i64>,
        reasoning_tokens: Option<i64>,
        cached_input_tokens: Option<i64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ComponentCallObservation {
    pub(crate) ordinal: u32,
    pub(crate) paid_units: u32,
    pub(crate) elapsed_ms: u128,
    pub(crate) usage: ComponentCallUsage,
    pub(crate) provider_calls: Vec<LlmProviderCall>,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ComponentExecutionFailure {
    Adapter { message: String },
    BudgetStopped { message: String },
    Decision { error: DecisionError },
    Contributor { message: String },
    Configuration { message: String },
    Fixture { message: String },
}

impl ComponentExecutionFailure {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Adapter { message }
            | Self::BudgetStopped { message }
            | Self::Contributor { message }
            | Self::Configuration { message }
            | Self::Fixture { message } => message.clone(),
            Self::Decision { error } => error.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ComponentExecutionEnvelope<I, O> {
    pub(crate) component: String,
    pub(crate) input: I,
    pub(crate) configuration: ComponentExecutionConfig,
    pub(crate) rendered_prompt: String,
    pub(crate) state: ComponentExecutionState,
    pub(crate) duration_ms: u128,
    pub(crate) calls: Vec<ComponentCallObservation>,
    pub(crate) budget: Option<PaidCallBudgetStatus>,
    pub(crate) output: Option<TypedComponentOutput<O>>,
    pub(crate) error: Option<ComponentExecutionFailure>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct TypedComponentOutput<T> {
    pub(crate) value: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DecisionInspection {
    pub(crate) input: DecisionComponentInput,
    pub(crate) rendered_prompt: String,
}

pub(crate) struct ThoughtProcessService {
    cognition: Arc<dyn CognitionComponent>,
    contributors: Vec<Arc<dyn DeliberationContributor>>,
    decision: DecisionService,
    action_execution: ActionExecutionService,
    emit_component_event: Option<Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>>,
}

impl ThoughtProcessService {
    pub(crate) fn new(
        cognition: Arc<dyn CognitionComponent>,
        contributors: Vec<Arc<dyn DeliberationContributor>>,
        decision: DecisionService,
        action_execution: ActionExecutionService,
    ) -> Self {
        Self {
            cognition,
            contributors,
            decision,
            action_execution,
            emit_component_event: None,
        }
    }

    pub(crate) fn with_component_event_emitter(
        mut self,
        emit_component_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
    ) -> Self {
        self.emit_component_event = Some(emit_component_event);
        self
    }

    pub(crate) async fn run(
        &self,
        input: &ThoughtProcessInput,
    ) -> Result<ThoughtProcessResult, ThoughtProcessError> {
        self.run_with_mode(input, ThoughtProcessRunMode::Commit)
            .await
    }

    pub(crate) async fn run_with_mode(
        &self,
        input: &ThoughtProcessInput,
        mode: ThoughtProcessRunMode,
    ) -> Result<ThoughtProcessResult, ThoughtProcessError> {
        eprintln!("THOUGHT_PROCESS stage=start events={}", input.events.len());
        let run_id = Uuid::new_v4().to_string();
        let total_started = Instant::now();
        let mut timings = Vec::<ComponentTiming>::new();
        let mut llm_usages = Vec::<ComponentLlmUsage>::new();
        let emit_observation = self.emit_component_event.as_ref();

        let cognition_started = Instant::now();
        let cognition_run = match self.cognition.build_decision_context(input).await {
            Ok(run) => {
                let elapsed_ms = cognition_started.elapsed().as_millis();
                if let Some(emit_event) = emit_observation {
                    emit_component_observation(
                        emit_event,
                        &run_id,
                        ComponentObservation {
                            component: "cognition",
                            input: Some(_trace_payload(&run.input)),
                            rendered_prompt: None,
                            configuration: None,
                            output: Some(json!({
                                "context": &run.context,
                                "memory_observations": &run.memory_observations,
                                "memory_changes": &run.memory_changes,
                            })),
                            elapsed_ms,
                            metrics: Some(_trace_payload(&run.timings)),
                            usage: None,
                            error: None,
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                run
            }
            Err(failure) => {
                let elapsed_ms = cognition_started.elapsed().as_millis();
                if let Some(emit_event) = emit_observation {
                    emit_component_observation(
                        emit_event,
                        &run_id,
                        ComponentObservation {
                            component: "cognition",
                            input: Some(_trace_payload(&failure.input)),
                            rendered_prompt: None,
                            configuration: None,
                            output: Some(json!({
                                "memory_observations": &failure.memory_observations,
                                "memory_changes": &failure.memory_changes,
                            })),
                            elapsed_ms,
                            metrics: Some(_trace_payload(&failure.timings)),
                            usage: None,
                            error: Some(failure.message.clone()),
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                return Err(ThoughtProcessError::Cognition(failure.message));
            }
        };
        timings.push(component_timing(
            "cognition",
            cognition_started.elapsed().as_millis(),
            true,
        ));
        timings.extend(cognition_run.timings.clone());
        let decision_context = cognition_run.context;

        let deliberation_result = run_deliberation_contributors(
            &self.contributors,
            &decision_context,
            emit_observation,
            &run_id,
        )
        .await?;
        timings.extend(deliberation_result.timings);
        llm_usages.extend(deliberation_result.llm_usages);

        let decision_started = Instant::now();
        let decision_component_input = DecisionComponentInput {
            origin: ComponentInputOrigin::Runtime,
            context: decision_context.clone(),
            contributions: deliberation_result.output.clone(),
        };
        let decision_input = render_decision_input(
            &decision_component_input.context,
            &decision_component_input.contributions,
        );
        let decision_result = match self
            .decision
            .decide(&decision_context, &deliberation_result.output)
            .await
        {
            Ok(result) => {
                let elapsed_ms = decision_started.elapsed().as_millis();
                if let Some(emit_event) = emit_observation {
                    emit_component_observation(
                        emit_event,
                        &run_id,
                        ComponentObservation {
                            component: "decision",
                            input: Some(_trace_payload(&decision_component_input)),
                            rendered_prompt: Some(decision_input.clone()),
                            configuration: Some(self.decision.execution_config.clone()),
                            output: Some(_trace_payload(&result.output)),
                            elapsed_ms,
                            metrics: None,
                            usage: result.llm_usage.clone(),
                            error: None,
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                result
            }
            Err(failure) => {
                let elapsed_ms = decision_started.elapsed().as_millis();
                if let Some(emit_event) = emit_observation {
                    emit_component_observation(
                        emit_event,
                        &run_id,
                        ComponentObservation {
                            component: "decision",
                            input: Some(_trace_payload(&decision_component_input)),
                            rendered_prompt: Some(decision_input),
                            configuration: Some(self.decision.execution_config.clone()),
                            output: None,
                            elapsed_ms,
                            metrics: None,
                            usage: failure.llm_usage.clone(),
                            error: Some(failure.error.to_string()),
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                return Err(ThoughtProcessError::Decision(failure.error));
            }
        };
        timings.push(component_timing(
            "decision",
            decision_started.elapsed().as_millis(),
            true,
        ));
        if let Some(usage) = decision_result.llm_usage {
            llm_usages.push(usage);
        }

        let action_run = self
            .action_execution
            .execute(
                &decision_context.available_actions,
                &decision_result.output.actions,
                &decision_context.action_context,
                mode,
                emit_observation,
                &run_id,
            )
            .await
            .map_err(ThoughtProcessError::Action)?;
        timings.extend(action_run.timings);
        llm_usages.extend(action_run.llm_usages);
        timings.push(component_timing(
            "total",
            total_started.elapsed().as_millis(),
            true,
        ));
        eprintln!(
            "THOUGHT_PROCESS stage=end actions={} action_results={}",
            decision_result.output.actions.len(),
            action_run.action_results.len()
        );
        Ok(ThoughtProcessResult {
            decision_context,
            deliberation_output: deliberation_result.output,
            decision_output: decision_result.output,
            action_results: action_run.action_results,
            trace: ThoughtProcessTrace {
                deliberation: deliberation_result.traces,
                timings,
                llm_usages,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) enum DecisionError {
    Llm(String),
    InvalidJson(String),
    UnavailableAction(String),
    InvalidActionPayload(String),
    UnavailableIntentSource(String),
    InvalidIntentCandidate(String),
}

impl std::fmt::Display for DecisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Llm(err) => write!(f, "decision llm failed: {}", err),
            Self::InvalidJson(err) => write!(f, "decision output must be valid JSON: {}", err),
            Self::UnavailableAction(name) => {
                write!(f, "decision selected unavailable action: {}", name)
            }
            Self::InvalidActionPayload(err) => write!(f, "invalid action payload: {}", err),
            Self::UnavailableIntentSource(source) => {
                write!(f, "decision selected unavailable intent source: {}", source)
            }
            Self::InvalidIntentCandidate(err) => write!(f, "invalid intent candidate: {}", err),
        }
    }
}

impl std::error::Error for DecisionError {}

pub(crate) struct DecisionService {
    llm: Arc<dyn LlmAdapter>,
    execution_config: ComponentExecutionConfig,
}

pub(crate) struct AppCognition {
    state: AppState,
    dry_run: bool,
    embedding_scope: Option<Arc<dyn EmbeddingRequestScope>>,
}

impl AppCognition {
    pub(crate) fn new(state: AppState, dry_run: bool) -> Self {
        Self {
            state,
            dry_run,
            embedding_scope: None,
        }
    }

    pub(crate) fn with_embedding_scope(
        mut self,
        embedding_scope: Arc<dyn EmbeddingRequestScope>,
    ) -> Self {
        self.embedding_scope = Some(embedding_scope);
        self
    }
}

pub(crate) struct PromptDeliberationContributor {
    name: String,
    llm: Arc<dyn LlmAdapter>,
    context_template: String,
    execution_config: ComponentExecutionConfig,
}

impl PromptDeliberationContributor {
    pub(crate) fn new(
        name: impl Into<String>,
        llm: Arc<dyn LlmAdapter>,
        context_template: impl Into<String>,
        execution_config: ComponentExecutionConfig,
    ) -> Self {
        Self {
            name: name.into(),
            llm,
            context_template: context_template.into(),
            execution_config,
        }
    }
}

#[async_trait]
impl DeliberationContributor for PromptDeliberationContributor {
    fn source(&self) -> &str {
        &self.name
    }

    async fn contribute(
        &self,
        context: &DecisionContext,
    ) -> Result<DeliberationContributorResult, DeliberationContributorFailure> {
        let input = ContributorComponentInput {
            origin: ComponentInputOrigin::Runtime,
            contributor_name: self.name.clone(),
            context: context.clone(),
            context_template: self.context_template.clone(),
        };
        let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
        eprintln!(
            "THOUGHT_CONTRIBUTOR stage=start source={} input_len={}",
            self.name,
            rendered_prompt.len()
        );
        let execution =
            execute_contributor_component(input, self.execution_config.clone(), self.llm.clone())
                .await;
        let (execution_output, execution_error, execution_calls) =
            (execution.output, execution.error, execution.calls);
        let llm_usage =
            component_llm_usage_from_call(&format!("deliberation:{}", self.name), &execution_calls);
        let output = execution_output.map(|output| output.value).ok_or_else(|| {
            execution_error
                .map(|failure| failure.message())
                .map(|message| DeliberationContributorFailure::new(message, llm_usage.clone()))
                .unwrap_or_else(|| {
                    DeliberationContributorFailure::new(
                        "contributor execution ended without output",
                        llm_usage.clone(),
                    )
                })
        })?;
        eprintln!(
            "THOUGHT_CONTRIBUTOR stage=end source={} text_len={}",
            self.name,
            output.text.len()
        );
        Ok(DeliberationContributorResult {
            contribution: output,
            trace: None,
            llm_usage,
            input: Some(execution.input),
            rendered_prompt: Some(rendered_prompt),
            configuration: Some(execution.configuration),
        })
    }
}

#[async_trait]
impl CognitionComponent for AppCognition {
    async fn build_decision_context(
        &self,
        input: &ThoughtProcessInput,
    ) -> Result<CognitionRunResult, CognitionFailure> {
        let mut timings = Vec::<ComponentTiming>::new();
        let latest_input = latest_router_input(&input.events);
        let input_text = latest_input
            .as_ref()
            .map(RouterInput::display_text)
            .unwrap_or_default();
        let history_started = Instant::now();
        let recent_event_history = format_event_lines(&input.events);
        timings.push(component_timing(
            "cognition:recent_event_history",
            history_started.elapsed().as_millis(),
            true,
        ));
        let fixed_time_context = format_time_context(&input.events);
        if let Some(router_input) = latest_input.as_ref() {
            let symbolization_started = Instant::now();
            let symbolization =
                symbolize(router_input, self.state.services.router_symbolizer.as_ref()).await;
            timings.push(component_timing(
                "cognition:symbolize",
                symbolization_started.elapsed().as_millis(),
                symbolization.error.is_none(),
            ));
            if let Some(err) = &symbolization.error {
                eprintln!("COGNITION_SYMBOLIZE_ERROR error={}", err);
            }
            let concept_limit = self.state.config.router.query_terms_max.max(1);
            let active_state_limit = self.state.config.router.active_state_limit.max(1);
            let concept_task = async {
                let retrieval_started = Instant::now();
                let retrieval = retrieve_concepts(
                    &symbolization.text,
                    router_input,
                    concept_limit,
                    &self.state.config.router.multimodal_embedding,
                    self.state.services.activation_concept_graph.as_ref(),
                    self.embedding_scope.as_deref(),
                )
                .await;
                let retrieval_elapsed = retrieval_started.elapsed().as_millis();
                let activation_started = Instant::now();
                let activation = activate_concepts(
                    &retrieval.candidate_concepts,
                    active_state_limit,
                    self.state.services.activation_concept_graph.as_ref(),
                    self.dry_run,
                )
                .await;
                let activation_elapsed = activation_started.elapsed().as_millis();
                (retrieval, retrieval_elapsed, activation, activation_elapsed)
            };
            let recall_task = async {
                let recall_started = Instant::now();
                let recalled_history =
                    format_recalled_event_history(&self.state, &input_text, &HashSet::new()).await;
                (recalled_history, recall_started.elapsed().as_millis())
            };
            let (
                (retrieval, retrieval_elapsed, activation, activation_elapsed),
                (recalled_history, recall_elapsed),
            ) = tokio::join!(concept_task, recall_task);
            timings.push(component_timing(
                "cognition:concept_retrieval",
                retrieval_elapsed,
                retrieval.errors.is_empty(),
            ));
            timings.extend(retrieval.timings.iter().map(|metric| {
                component_timing(
                    format!("cognition:{}", metric.key),
                    metric.elapsed_ms,
                    metric.ok,
                )
            }));
            for err in &retrieval.errors {
                eprintln!("COGNITION_CONCEPT_RETRIEVAL_ERROR error={}", err);
            }
            timings.push(component_timing(
                "cognition:concept_activation",
                activation_elapsed,
                activation.errors.is_empty(),
            ));
            timings.extend(activation.timings.iter().map(|metric| {
                component_timing(
                    format!("cognition:{}", metric.key),
                    metric.elapsed_ms,
                    metric.ok,
                )
            }));
            for err in &activation.errors {
                eprintln!("COGNITION_CONCEPT_ACTIVATION_ERROR error={}", err);
            }
            timings.push(component_timing(
                "cognition:conversation_recall",
                recall_elapsed,
                recalled_history.is_ok(),
            ));
            if let Err(error) = &recalled_history {
                eprintln!("COGNITION_CONVERSATION_RECALL_ERROR error={}", error);
            }
            let recall_error = recalled_history.as_ref().err().cloned();
            let mut capability_errors = retrieval.errors.clone();
            capability_errors.extend(activation.errors.clone());
            let recalled_history =
                recalled_history.unwrap_or_else(|error| format!("unavailable: {error}"));
            let recall_output = recall_error.is_none().then(|| json!(&recalled_history));
            let snapshot = CognitionSnapshot {
                fixed_time_context,
                recent_event_history,
                latest_input: input_text.trim().to_string(),
                symbolized_input: symbolization.text.trim().to_string(),
                concept_candidate_source: retrieval.candidate_source,
                concept_candidates: retrieval.candidate_concepts,
                active_concepts_and_arousal: activation.active_concepts_and_arousal,
                recalled_history,
                available_actions: default_available_actions(),
            };
            let mut memory_observations = retrieval.memory_observations;
            memory_observations
                .reads
                .extend(activation.memory_observations.reads);
            memory_observations.reads.push(ComponentMemoryRead {
                kind: "conversation_recall".to_string(),
                input: json!({ "query": input_text }),
                output: recall_output,
                error: recall_error.clone(),
            });
            let memory_changes = activation.memory_changes;
            let cognition_input = CognitionComponentInput {
                origin: ComponentInputOrigin::Runtime,
                event_history: input.events.clone(),
                snapshot,
            };
            if let Some(error) = recall_error {
                capability_errors.push(format!("conversation_recall: {error}"));
            }
            if !capability_errors.is_empty() {
                return Err(CognitionFailure::new(
                    capability_errors.join("; "),
                    cognition_input,
                    memory_observations,
                    memory_changes,
                    timings,
                ));
            }
            let context = compose_cognition_decision_context(cognition_input.snapshot.clone())
                .map_err(|error| {
                    CognitionFailure::new(
                        error,
                        cognition_input.clone(),
                        memory_observations.clone(),
                        memory_changes.clone(),
                        timings.clone(),
                    )
                })?;
            return Ok(CognitionRunResult {
                input: cognition_input,
                context,
                memory_observations,
                memory_changes,
                timings,
            });
        }
        let snapshot = CognitionSnapshot {
            fixed_time_context,
            recent_event_history,
            latest_input: "none".to_string(),
            symbolized_input: "none".to_string(),
            concept_candidate_source: "none".to_string(),
            concept_candidates: Vec::new(),
            active_concepts_and_arousal: "none".to_string(),
            recalled_history: "none".to_string(),
            available_actions: default_available_actions(),
        };
        let cognition_input = CognitionComponentInput {
            origin: ComponentInputOrigin::Runtime,
            event_history: input.events.clone(),
            snapshot,
        };
        let context = compose_cognition_decision_context(cognition_input.snapshot.clone())
            .map_err(|error| {
                CognitionFailure::new(
                    error,
                    cognition_input.clone(),
                    ComponentMemoryObservations::default(),
                    ComponentMemoryChanges::default(),
                    timings.clone(),
                )
            })?;
        Ok(CognitionRunResult {
            input: cognition_input,
            context,
            memory_observations: ComponentMemoryObservations::default(),
            memory_changes: ComponentMemoryChanges::default(),
            timings,
        })
    }
}

pub(crate) async fn run_basic_thought_process(
    state: &AppState,
    events: Vec<Event>,
    runtime: &ModuleRuntime,
    base_instructions: &str,
    decision_instructions: &str,
    action_execution_instructions: &str,
) -> Result<ThoughtProcessResult, ThoughtProcessError> {
    run_basic_thought_process_with_mode(
        state,
        events,
        runtime,
        base_instructions,
        decision_instructions,
        action_execution_instructions,
        ThoughtProcessRunMode::Commit,
    )
    .await
}

pub(crate) async fn run_basic_thought_process_with_mode(
    state: &AppState,
    events: Vec<Event>,
    runtime: &ModuleRuntime,
    base_instructions: &str,
    decision_instructions: &str,
    action_execution_instructions: &str,
    mode: ThoughtProcessRunMode,
) -> Result<ThoughtProcessResult, ThoughtProcessError> {
    let config = capture_basic_thought_process_config(
        state,
        runtime,
        base_instructions,
        decision_instructions,
        action_execution_instructions,
    )
    .await
    .map_err(ThoughtProcessError::Deliberation)?;
    let emit_event = emit_event_blocking(state.clone());
    run_basic_thought_process_with_config_and_event_emitter(
        state, events, runtime, &config, mode, emit_event,
    )
    .await
}

pub(crate) async fn capture_basic_thought_process_config(
    state: &AppState,
    runtime: &ModuleRuntime,
    base_instructions: &str,
    decision_instructions: &str,
    action_execution_instructions: &str,
) -> Result<BasicThoughtProcessConfig, String> {
    let mut modules = state
        .runtime
        .modules
        .registry
        .list_active()
        .await
        .map_err(|err| err.to_string())?
        .into_iter()
        .map(|module| BasicDeliberationModuleConfig {
            name: module.name,
            instructions: module.instructions,
        })
        .collect::<Vec<_>>();
    modules.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(BasicThoughtProcessConfig {
        model: runtime.model.clone(),
        temperature: runtime.temperature,
        max_output_tokens: runtime.max_output_tokens,
        max_tool_rounds: runtime.max_tool_rounds,
        base_instructions: base_instructions.to_string(),
        decision_instructions: decision_instructions.to_string(),
        action_execution_instructions: action_execution_instructions.to_string(),
        decision_action_planning_instructions: state
            .config
            .internal_prompts
            .decision_action_planning_instructions
            .clone(),
        deliberation_contributor_instructions: state
            .config
            .internal_prompts
            .deliberation_contributor_instructions
            .clone(),
        deliberation_contributor_context_template: state
            .config
            .internal_prompts
            .deliberation_contributor_context_template
            .clone(),
        perform_task_instructions: state
            .config
            .internal_prompts
            .perform_task_instructions
            .clone(),
        active_deliberation_modules: modules,
    })
}

pub(crate) async fn run_basic_thought_process_with_config_and_event_emitter(
    state: &AppState,
    events: Vec<Event>,
    runtime: &ModuleRuntime,
    config: &BasicThoughtProcessConfig,
    mode: ThoughtProcessRunMode,
    emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
) -> Result<ThoughtProcessResult, ThoughtProcessError> {
    run_basic_thought_process_with_config_event_emitter_and_embedding_scope(
        state, events, runtime, config, mode, emit_event, None,
    )
    .await
}

pub(crate) async fn run_basic_thought_process_with_config_event_emitter_and_embedding_scope(
    state: &AppState,
    events: Vec<Event>,
    runtime: &ModuleRuntime,
    config: &BasicThoughtProcessConfig,
    mode: ThoughtProcessRunMode,
    emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
    embedding_scope: Option<Arc<dyn EmbeddingRequestScope>>,
) -> Result<ThoughtProcessResult, ThoughtProcessError> {
    let execution_runtime = ModuleRuntime {
        model: config.model.clone(),
        temperature: config.temperature,
        max_output_tokens: config.max_output_tokens,
        tools: runtime.tools.clone(),
        tool_handler: runtime.tool_handler.clone(),
        max_tool_rounds: config.max_tool_rounds,
    };
    let record_production_usage = records_production_usage(mode);
    let usage_recorder = production_usage_recorder(state, record_production_usage);
    let decision = DecisionService::with_execution_config(
        build_response_api_llm(ResponseApiConfig {
            model: execution_runtime.model.clone(),
            instructions: build_decision_instructions(
                &config.base_instructions,
                &config.decision_instructions,
                &config.decision_action_planning_instructions,
            ),
            temperature: execution_runtime.temperature,
            max_output_tokens: execution_runtime.max_output_tokens,
            tools: Vec::new(),
            tool_handler: None,
            usage_recorder,
            usage_context: Some(LlmUsageContext::new("user", "decision")),
            max_tool_rounds: 0,
        }),
        runtime_component_config(&execution_runtime),
    );
    let action_execution = ActionExecutionService::with_default_executors_for_mode(
        emit_event.clone(),
        &execution_runtime,
        state,
        &config.action_execution_instructions,
        &config.perform_task_instructions,
        mode,
    );
    let contributors = build_prompt_deliberation_contributors_from_modules(
        state,
        &execution_runtime,
        &config.base_instructions,
        &config.deliberation_contributor_instructions,
        &config.deliberation_contributor_context_template,
        &config.active_deliberation_modules,
        record_production_usage,
    );
    let cognition = AppCognition::new(state.clone(), mode == ThoughtProcessRunMode::DryRun);
    let cognition = match embedding_scope {
        Some(scope) => cognition.with_embedding_scope(scope),
        None => cognition,
    };
    let service = ThoughtProcessService::new(
        Arc::new(cognition),
        contributors,
        decision,
        action_execution,
    );
    let service = if mode == ThoughtProcessRunMode::Commit {
        service.with_component_event_emitter(emit_event)
    } else {
        service
    };
    service
        .run_with_mode(&ThoughtProcessInput { events }, mode)
        .await
}

pub(crate) async fn build_prompt_deliberation_contributors(
    state: &AppState,
    runtime: &ModuleRuntime,
    base_instructions: &str,
) -> Result<Vec<Arc<dyn DeliberationContributor>>, String> {
    build_prompt_deliberation_contributors_for_mode(
        state,
        runtime,
        base_instructions,
        ThoughtProcessRunMode::Commit,
    )
    .await
}

pub(crate) async fn build_prompt_deliberation_contributors_for_mode(
    state: &AppState,
    runtime: &ModuleRuntime,
    base_instructions: &str,
    mode: ThoughtProcessRunMode,
) -> Result<Vec<Arc<dyn DeliberationContributor>>, String> {
    let modules = state
        .runtime
        .modules
        .registry
        .list_active()
        .await
        .map_err(|err| err.to_string())?;
    let modules = modules
        .into_iter()
        .map(|module| BasicDeliberationModuleConfig {
            name: module.name,
            instructions: module.instructions,
        })
        .collect::<Vec<_>>();
    Ok(build_prompt_deliberation_contributors_from_modules(
        state,
        runtime,
        base_instructions,
        &state
            .config
            .internal_prompts
            .deliberation_contributor_instructions,
        &state
            .config
            .internal_prompts
            .deliberation_contributor_context_template,
        &modules,
        records_production_usage(mode),
    ))
}

fn build_prompt_deliberation_contributors_from_modules(
    state: &AppState,
    runtime: &ModuleRuntime,
    base_instructions: &str,
    contributor_instructions: &str,
    context_template: &str,
    modules: &[BasicDeliberationModuleConfig],
    record_production_usage: bool,
) -> Vec<Arc<dyn DeliberationContributor>> {
    let mut contributors = Vec::<Arc<dyn DeliberationContributor>>::new();
    for module in modules {
        let llm = build_response_api_llm(ResponseApiConfig {
            model: runtime.model.clone(),
            instructions: compose_prompt_sections(&[
                base_instructions,
                module.instructions.as_str(),
                contributor_instructions,
            ]),
            temperature: runtime.temperature,
            max_output_tokens: runtime.max_output_tokens,
            tools: Vec::new(),
            tool_handler: None,
            usage_recorder: production_usage_recorder(state, record_production_usage),
            usage_context: Some(LlmUsageContext::new(
                "user",
                format!("deliberation:{}", module.name),
            )),
            max_tool_rounds: 0,
        });
        contributors.push(Arc::new(PromptDeliberationContributor::new(
            module.name.clone(),
            llm,
            context_template.to_string(),
            runtime_component_config(runtime),
        )));
    }
    contributors
}

fn production_usage_recorder(state: &AppState, enabled: bool) -> Option<Arc<dyn LlmUsageRecorder>> {
    enabled.then(|| {
        Arc::new(DbLlmUsageRecorder::new(state.services.db.clone())) as Arc<dyn LlmUsageRecorder>
    })
}

fn records_production_usage(mode: ThoughtProcessRunMode) -> bool {
    mode == ThoughtProcessRunMode::Commit
}

pub(crate) fn build_decision_instructions(
    base_instructions: &str,
    decision_instructions: &str,
    action_planning_instructions: &str,
) -> String {
    compose_prompt_sections(&[
        base_instructions,
        decision_instructions,
        action_planning_instructions,
    ])
}

pub(crate) fn compose_prompt_sections(sections: &[&str]) -> String {
    sections
        .iter()
        .map(|section| section.trim())
        .filter(|section| !section.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl ComponentExecutionConfig {
    fn runtime() -> Self {
        Self {
            adapter: ComponentAdapterConfig::Runtime {
                model: None,
                temperature: None,
                max_output_tokens: None,
            },
            authorization: ComponentExecutionAuthorization::Runtime,
        }
    }
}

fn runtime_component_config(runtime: &ModuleRuntime) -> ComponentExecutionConfig {
    ComponentExecutionConfig {
        adapter: ComponentAdapterConfig::Runtime {
            model: Some(runtime.model.clone()),
            temperature: runtime.temperature,
            max_output_tokens: runtime.max_output_tokens,
        },
        authorization: ComponentExecutionAuthorization::Runtime,
    }
}

impl ComponentAdapterConfig {
    fn paid_units_per_call(&self) -> u32 {
        match self {
            Self::Fixture { .. } => 0,
            Self::ResponseApi { .. } | Self::Runtime { .. } => 1,
        }
    }
}

fn initial_budget_status(
    authorization: &ComponentExecutionAuthorization,
) -> Result<Option<PaidCallBudgetStatus>, ComponentExecutionFailure> {
    match authorization {
        ComponentExecutionAuthorization::Runtime => Ok(None),
        ComponentExecutionAuthorization::Experiment { paid_call_budget } => {
            if paid_call_budget.consumed > paid_call_budget.limit {
                return Err(ComponentExecutionFailure::Configuration {
                    message: format!(
                        "paid call budget consumed={} exceeds limit={}",
                        paid_call_budget.consumed, paid_call_budget.limit
                    ),
                });
            }
            Ok(Some(PaidCallBudgetStatus {
                unit: paid_call_budget.unit.clone(),
                limit: paid_call_budget.limit,
                consumed: paid_call_budget.consumed,
                remaining: paid_call_budget.limit - paid_call_budget.consumed,
            }))
        }
    }
}

fn component_call_usage(response: &LlmResponse) -> ComponentCallUsage {
    match &response.usage {
        Some(usage) => ComponentCallUsage::Reported {
            usage_stat_id: response.usage_stat_id.clone(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            total_tokens: usage.total_tokens,
            reasoning_tokens: usage.reasoning_tokens,
            cached_input_tokens: usage.cached_input_tokens,
        },
        None => ComponentCallUsage::Unknown,
    }
}

fn component_llm_usage_from_call(
    component_key: &str,
    calls: &[ComponentCallObservation],
) -> Option<ComponentLlmUsage> {
    let calls_first = calls.first()?;
    let provider_calls = calls
        .iter()
        .flat_map(|call| call.provider_calls.clone())
        .collect::<Vec<_>>();
    let usage = match calls_first.usage.clone() {
        ComponentCallUsage::Unknown => ComponentLlmUsage {
            component_key: component_key.to_string(),
            usage_stat_id: None,
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            reasoning_tokens: None,
            cached_input_tokens: None,
            provider_calls,
        },
        ComponentCallUsage::Reported {
            usage_stat_id,
            input_tokens,
            output_tokens,
            total_tokens,
            reasoning_tokens,
            cached_input_tokens,
        } => ComponentLlmUsage {
            component_key: component_key.to_string(),
            usage_stat_id,
            input_tokens,
            output_tokens,
            total_tokens,
            reasoning_tokens,
            cached_input_tokens,
            provider_calls,
        },
    };
    Some(usage)
}

fn failed_component_execution<I, O>(
    component: &str,
    input: I,
    configuration: ComponentExecutionConfig,
    rendered_prompt: String,
    duration_ms: u128,
    calls: Vec<ComponentCallObservation>,
    budget: Option<PaidCallBudgetStatus>,
    state: ComponentExecutionState,
    failure: ComponentExecutionFailure,
) -> ComponentExecutionEnvelope<I, O> {
    ComponentExecutionEnvelope {
        component: component.to_string(),
        input,
        configuration,
        rendered_prompt,
        state,
        duration_ms,
        calls,
        budget,
        output: None,
        error: Some(failure),
    }
}

async fn execute_single_component_call<I, O, F>(
    component: &str,
    input: I,
    rendered_prompt: String,
    configuration: ComponentExecutionConfig,
    llm: Arc<dyn LlmAdapter>,
    decode: F,
) -> ComponentExecutionEnvelope<I, O>
where
    I: Clone,
    F: FnOnce(&LlmResponse) -> Result<O, ComponentExecutionFailure>,
{
    let started = Instant::now();
    let mut budget = match initial_budget_status(&configuration.authorization) {
        Ok(status) => status,
        Err(failure) => {
            return failed_component_execution(
                component,
                input,
                configuration,
                rendered_prompt,
                started.elapsed().as_millis(),
                Vec::new(),
                None,
                ComponentExecutionState::Failed,
                failure,
            )
        }
    };
    let paid_units = configuration.adapter.paid_units_per_call();
    if paid_units > 0 {
        if let Some(status) = budget.as_mut() {
            if status.remaining < paid_units {
                let failure = ComponentExecutionFailure::BudgetStopped {
                    message: format!(
                        "paid call budget exhausted before component={} required_units={} remaining={}",
                        component, paid_units, status.remaining
                    ),
                };
                return failed_component_execution(
                    component,
                    input,
                    configuration,
                    rendered_prompt,
                    started.elapsed().as_millis(),
                    Vec::new(),
                    budget,
                    ComponentExecutionState::BudgetStopped,
                    failure,
                );
            }
            status.consumed += paid_units;
            status.remaining -= paid_units;
        }
    }

    eprintln!(
        "COMPONENT_EXECUTION stage=adapter_call_start component={} paid_units={} prompt_chars={}",
        component,
        paid_units,
        rendered_prompt.len()
    );
    let call_started = Instant::now();
    let response = llm
        .respond(LlmRequest {
            input: rendered_prompt.clone(),
        })
        .await;
    let call_elapsed_ms = call_started.elapsed().as_millis();
    match response {
        Ok(response) => {
            let calls = vec![ComponentCallObservation {
                ordinal: 1,
                paid_units,
                elapsed_ms: call_elapsed_ms,
                usage: component_call_usage(&response),
                provider_calls: response.provider_calls.clone(),
                error: None,
            }];
            match decode(&response) {
                Ok(output) => {
                    eprintln!(
                        "COMPONENT_EXECUTION stage=adapter_call_end component={} ok=true duration_ms={}",
                        component, call_elapsed_ms
                    );
                    ComponentExecutionEnvelope {
                        component: component.to_string(),
                        input,
                        configuration,
                        rendered_prompt,
                        state: ComponentExecutionState::Completed,
                        duration_ms: started.elapsed().as_millis(),
                        calls,
                        budget,
                        output: Some(TypedComponentOutput { value: output }),
                        error: None,
                    }
                }
                Err(failure) => failed_component_execution(
                    component,
                    input,
                    configuration,
                    rendered_prompt,
                    started.elapsed().as_millis(),
                    calls,
                    budget,
                    ComponentExecutionState::Failed,
                    failure,
                ),
            }
        }
        Err(err) => {
            let message = err.to_string();
            eprintln!(
                "COMPONENT_EXECUTION stage=adapter_call_end component={} ok=false duration_ms={} error={}",
                component, call_elapsed_ms, message
            );
            failed_component_execution(
                component,
                input,
                configuration,
                rendered_prompt,
                started.elapsed().as_millis(),
                vec![ComponentCallObservation {
                    ordinal: 1,
                    paid_units,
                    elapsed_ms: call_elapsed_ms,
                    usage: ComponentCallUsage::Unknown,
                    provider_calls: err.provider_calls().to_vec(),
                    error: Some(message.clone()),
                }],
                budget,
                ComponentExecutionState::Failed,
                ComponentExecutionFailure::Adapter { message },
            )
        }
    }
}

fn decode_decision_output(
    input: &DecisionComponentInput,
    response: &LlmResponse,
) -> Result<DecisionOutput, ComponentExecutionFailure> {
    let output = parse_decision_output(&response.text)
        .map_err(|error| ComponentExecutionFailure::Decision { error })?;
    validate_decision_actions(&input.context, &output)
        .map_err(|error| ComponentExecutionFailure::Decision { error })?;
    Ok(output)
}

pub(crate) async fn execute_decision_component(
    input: DecisionComponentInput,
    configuration: ComponentExecutionConfig,
    llm: Arc<dyn LlmAdapter>,
) -> ComponentExecutionEnvelope<DecisionComponentInput, DecisionOutput> {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    execute_single_component_call(
        "decision",
        input.clone(),
        rendered_prompt,
        configuration,
        llm,
        move |response| decode_decision_output(&input, response),
    )
    .await
}

pub(crate) async fn execute_contributor_component(
    input: ContributorComponentInput,
    configuration: ComponentExecutionConfig,
    llm: Arc<dyn LlmAdapter>,
) -> ComponentExecutionEnvelope<ContributorComponentInput, ContributorComponentOutput> {
    let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
    let contributor_name = input.contributor_name.clone();
    let component_key = format!("deliberation:{}", contributor_name);
    execute_single_component_call(
        &component_key,
        input,
        rendered_prompt,
        configuration,
        llm,
        move |response| {
            Ok(ContributorComponentOutput {
                source: contributor_name.clone(),
                text: response.text.trim().to_string(),
            })
        },
    )
    .await
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentFixture {
    text: String,
    usage: Option<ComponentFixtureUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentFixtureUsage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    total_tokens: Option<i64>,
    reasoning_tokens: Option<i64>,
    cached_input_tokens: Option<i64>,
}

struct FixtureLlm {
    fixture: ComponentFixture,
}

#[async_trait]
impl LlmAdapter for FixtureLlm {
    async fn respond(&self, _request: LlmRequest) -> Result<LlmResponse, crate::llm::LlmError> {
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

fn build_component_adapter(
    configuration: &ComponentExecutionConfig,
) -> Result<Arc<dyn LlmAdapter>, ComponentExecutionFailure> {
    match &configuration.adapter {
        ComponentAdapterConfig::Fixture { response } => Ok(Arc::new(FixtureLlm {
            fixture: response.clone(),
        })),
        ComponentAdapterConfig::ResponseApi {
            model,
            instructions,
            temperature,
            max_output_tokens,
        } => {
            if model.trim().is_empty() {
                return Err(ComponentExecutionFailure::Configuration {
                    message: "response_api model must not be empty".to_string(),
                });
            }
            Ok(build_response_api_llm(ResponseApiConfig {
                model: model.clone(),
                instructions: instructions.clone(),
                temperature: *temperature,
                max_output_tokens: *max_output_tokens,
                tools: Vec::new(),
                tool_handler: None,
                usage_recorder: None,
                usage_context: None,
                max_tool_rounds: 0,
            }))
        }
        ComponentAdapterConfig::Runtime { .. } => Err(ComponentExecutionFailure::Configuration {
            message: "runtime adapter must be supplied by the runtime caller".to_string(),
        }),
    }
}

pub(crate) fn load_decision_component_input(path: &Path) -> Result<DecisionComponentInput, String> {
    let text = fs::read_to_string(path).map_err(|err| {
        format!(
            "decision input read failed path={} error={}",
            path.display(),
            err
        )
    })?;
    let input = serde_json::from_str(&text).map_err(|err| {
        format!(
            "decision input parse failed path={} error={}",
            path.display(),
            err
        )
    })?;
    validate_decision_component_input(&input)?;
    Ok(input)
}

pub(crate) fn inspect_decision_component(input: DecisionComponentInput) -> DecisionInspection {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    DecisionInspection {
        input,
        rendered_prompt,
    }
}

pub(crate) async fn execute_saved_decision_component(
    input: DecisionComponentInput,
    configuration: ComponentExecutionConfig,
) -> ComponentExecutionEnvelope<DecisionComponentInput, DecisionOutput> {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    match build_component_adapter(&configuration) {
        Ok(adapter) => execute_decision_component(input, configuration, adapter).await,
        Err(failure) => {
            let budget = initial_budget_status(&configuration.authorization)
                .ok()
                .flatten();
            failed_component_execution(
                "decision",
                input,
                configuration,
                rendered_prompt,
                0,
                Vec::new(),
                budget,
                ComponentExecutionState::Failed,
                failure,
            )
        }
    }
}

pub(crate) fn load_contributor_component_input(
    path: &Path,
) -> Result<ContributorComponentInput, String> {
    let text = fs::read_to_string(path).map_err(|error| {
        format!(
            "contributor input read failed path={} error={}",
            path.display(),
            error
        )
    })?;
    let input = serde_json::from_str::<ContributorComponentInput>(&text).map_err(|error| {
        format!(
            "contributor input parse failed path={} error={}",
            path.display(),
            error
        )
    })?;
    validate_contributor_component_input(&input)?;
    Ok(input)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ContributorInspection {
    pub(crate) input: ContributorComponentInput,
    pub(crate) rendered_prompt: String,
}

pub(crate) fn inspect_contributor_component(
    input: ContributorComponentInput,
) -> Result<ContributorInspection, String> {
    validate_contributor_component_input(&input)?;
    Ok(ContributorInspection {
        rendered_prompt: render_contributor_input(&input.context_template, &input.context),
        input,
    })
}

pub(crate) fn inspect_saved_decision_experiment(
    input: DecisionComponentInput,
) -> Result<DecisionInspection, String> {
    validate_decision_component_input(&input)?;
    Ok(inspect_decision_component(input))
}

pub(crate) async fn execute_saved_decision_experiment(
    input: DecisionComponentInput,
    configuration: ComponentExperimentConfig,
) -> ComponentExperimentEnvelope<DecisionComponentInput, DecisionOutput> {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    if let Err(message) = validate_decision_component_input(&input) {
        return reject_component_experiment(
            "decision",
            input,
            configuration,
            rendered_prompt,
            message,
        );
    }
    let (adapter, provider_request_budget) =
        match crate::application::component_experiment_service::build_experiment_adapter(
            &configuration,
        ) {
            Ok(adapter) => adapter,
            Err(error) => {
                return reject_component_experiment(
                    "decision",
                    input,
                    configuration,
                    rendered_prompt,
                    error.message(),
                )
            }
        };
    execute_saved_decision_experiment_with_adapter(
        input,
        configuration,
        adapter,
        provider_request_budget,
    )
    .await
}

/// Runs a validated saved Decision input using a caller-supplied tool-free
/// adapter. Full experiments use this to share one provider-request budget.
pub(crate) async fn execute_saved_decision_experiment_with_adapter(
    input: DecisionComponentInput,
    configuration: ComponentExperimentConfig,
    adapter: Arc<dyn LlmAdapter>,
    provider_request_budget: Option<crate::provider_request_budget::ProviderRequestBudget>,
) -> ComponentExperimentEnvelope<DecisionComponentInput, DecisionOutput> {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    if let Err(message) = validate_decision_component_input(&input) {
        return reject_component_experiment(
            "decision",
            input,
            configuration,
            rendered_prompt,
            message,
        );
    }
    crate::application::component_experiment_service::execute_component_experiment_with_adapter(
        "decision",
        input.clone(),
        rendered_prompt,
        configuration,
        adapter,
        provider_request_budget,
        move |response| decode_decision_output(&input, response).map_err(|error| error.message()),
    )
    .await
}

pub(crate) async fn execute_saved_contributor_experiment(
    input: ContributorComponentInput,
    configuration: ComponentExperimentConfig,
) -> ComponentExperimentEnvelope<ContributorComponentInput, ContributorComponentOutput> {
    let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
    if let Err(message) = validate_contributor_component_input(&input) {
        return reject_component_experiment(
            format!("deliberation:{}", input.contributor_name),
            input,
            configuration,
            rendered_prompt,
            message,
        );
    }
    let (adapter, provider_request_budget) =
        match crate::application::component_experiment_service::build_experiment_adapter(
            &configuration,
        ) {
            Ok(adapter) => adapter,
            Err(error) => {
                return reject_component_experiment(
                    format!("deliberation:{}", input.contributor_name),
                    input,
                    configuration,
                    rendered_prompt,
                    error.message(),
                )
            }
        };
    execute_saved_contributor_experiment_with_adapter(
        input,
        configuration,
        adapter,
        provider_request_budget,
    )
    .await
}

/// Runs a validated saved contributor input using a caller-supplied tool-free
/// adapter. Full experiments use this to share one provider-request budget.
pub(crate) async fn execute_saved_contributor_experiment_with_adapter(
    input: ContributorComponentInput,
    configuration: ComponentExperimentConfig,
    adapter: Arc<dyn LlmAdapter>,
    provider_request_budget: Option<crate::provider_request_budget::ProviderRequestBudget>,
) -> ComponentExperimentEnvelope<ContributorComponentInput, ContributorComponentOutput> {
    let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
    if let Err(message) = validate_contributor_component_input(&input) {
        return reject_component_experiment(
            format!("deliberation:{}", input.contributor_name),
            input,
            configuration,
            rendered_prompt,
            message,
        );
    }
    let contributor_name = input.contributor_name.clone();
    crate::application::component_experiment_service::execute_component_experiment_with_adapter(
        format!("deliberation:{}", contributor_name),
        input,
        rendered_prompt,
        configuration,
        adapter,
        provider_request_budget,
        move |response| {
            Ok(contributor_output_from_response(
                &contributor_name,
                response,
            ))
        },
    )
    .await
}

pub(crate) async fn execute_persisted_saved_decision_experiment(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    input: DecisionComponentInput,
    configuration: ComponentExperimentConfig,
) -> Result<
    (
        ComponentExperimentEnvelope<DecisionComponentInput, DecisionOutput>,
        ExecutionRecord,
    ),
    String,
> {
    let rendered_prompt = render_decision_input(&input.context, &input.contributions);
    let persisted = begin_persisted_component_experiment(
        persistence,
        request,
        "decision",
        &input,
        Some(&configuration),
        Some(&rendered_prompt),
    )
    .await?;
    let execution = execute_saved_decision_experiment(input, configuration).await;
    let completed_no_action = execution
        .output
        .as_ref()
        .is_some_and(|output| output.actions.is_empty());
    let record = finish_persisted_component_experiment(
        persistence,
        &persisted,
        &execution,
        completed_no_action,
        current_epoch_milliseconds()?,
    )
    .await?;
    Ok((execution, record))
}

pub(crate) async fn execute_persisted_saved_contributor_experiment(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    input: ContributorComponentInput,
    configuration: ComponentExperimentConfig,
) -> Result<
    (
        ComponentExperimentEnvelope<ContributorComponentInput, ContributorComponentOutput>,
        ExecutionRecord,
    ),
    String,
> {
    let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
    let component = format!("deliberation:{}", input.contributor_name);
    let persisted = begin_persisted_component_experiment(
        persistence,
        request,
        &component,
        &input,
        Some(&configuration),
        Some(&rendered_prompt),
    )
    .await?;
    let execution = execute_saved_contributor_experiment(input, configuration).await;
    let record = finish_persisted_component_experiment(
        persistence,
        &persisted,
        &execution,
        false,
        current_epoch_milliseconds()?,
    )
    .await?;
    Ok((execution, record))
}

pub(crate) async fn execute_persisted_isolated_cognition_experiment(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    input: CognitionComponentInput,
) -> Result<
    (
        ComponentExperimentEnvelope<CognitionComponentInput, CognitionComponentOutput>,
        ExecutionRecord,
    ),
    String,
> {
    let persisted =
        begin_persisted_component_experiment(persistence, request, "cognition", &input, None, None)
            .await?;
    let execution = execute_isolated_cognition_experiment(input);
    let record = finish_persisted_component_experiment(
        persistence,
        &persisted,
        &execution,
        false,
        current_epoch_milliseconds()?,
    )
    .await?;
    Ok((execution, record))
}

pub(crate) async fn execute_persisted_isolated_action_experiment(
    persistence: &dyn ComponentExperimentPersistence,
    request: ComponentExperimentPersistenceRequest,
    input: ActionComponentInput,
) -> Result<
    (
        ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput>,
        ExecutionRecord,
    ),
    String,
> {
    let completed_no_action = input.selected_actions.is_empty();
    let persisted = begin_persisted_component_experiment(
        persistence,
        request,
        "action_execution",
        &input,
        None,
        None,
    )
    .await?;
    let execution = execute_isolated_action_experiment(input).await;
    let record = finish_persisted_component_experiment(
        persistence,
        &persisted,
        &execution,
        completed_no_action,
        current_epoch_milliseconds()?,
    )
    .await?;
    Ok((execution, record))
}

fn validate_decision_component_input(input: &DecisionComponentInput) -> Result<(), String> {
    if input.context.context.trim().is_empty() {
        return Err("decision component input context must not be empty".to_string());
    }
    let mut names = HashSet::new();
    for action in &input.context.available_actions {
        if action.name.trim().is_empty() {
            return Err("decision component input action name must not be empty".to_string());
        }
        if !names.insert(action.name.as_str()) {
            return Err(format!(
                "decision component input contains duplicate action name={}",
                action.name
            ));
        }
    }
    Ok(())
}

fn validate_contributor_component_input(input: &ContributorComponentInput) -> Result<(), String> {
    if input.contributor_name.trim().is_empty() {
        return Err("contributor component input contributor_name must not be empty".to_string());
    }
    if input.context_template.trim().is_empty() {
        return Err("contributor component input context_template must not be empty".to_string());
    }
    validate_decision_component_input(&DecisionComponentInput {
        origin: input.origin.clone(),
        context: input.context.clone(),
        contributions: DeliberationOutput::default(),
    })
}

fn contributor_output_from_response(
    contributor_name: &str,
    response: &LlmResponse,
) -> ContributorComponentOutput {
    ContributorComponentOutput {
        source: contributor_name.to_string(),
        text: response.text.trim().to_string(),
    }
}

fn decision_error_from_execution_failure(failure: ComponentExecutionFailure) -> DecisionError {
    match failure {
        ComponentExecutionFailure::Decision { error } => error,
        other => DecisionError::Llm(other.message()),
    }
}

impl DecisionService {
    pub(crate) fn new(llm: Arc<dyn LlmAdapter>) -> Self {
        Self::with_execution_config(llm, ComponentExecutionConfig::runtime())
    }

    pub(crate) fn with_execution_config(
        llm: Arc<dyn LlmAdapter>,
        execution_config: ComponentExecutionConfig,
    ) -> Self {
        Self {
            llm,
            execution_config,
        }
    }

    pub(crate) async fn decide(
        &self,
        context: &DecisionContext,
        contributions: &DeliberationOutput,
    ) -> Result<DecisionRunResult, DecisionFailure> {
        eprintln!(
            "THOUGHT_DECISION stage=start context_len={} available_actions={} contributions={}",
            context.context.len(),
            context.available_actions.len(),
            contributions.contributions.len()
        );
        let execution = execute_decision_component(
            DecisionComponentInput {
                origin: ComponentInputOrigin::Runtime,
                context: context.clone(),
                contributions: contributions.clone(),
            },
            self.execution_config.clone(),
            self.llm.clone(),
        )
        .await;
        let (execution_output, execution_error, execution_calls) =
            (execution.output, execution.error, execution.calls);
        let llm_usage = component_llm_usage_from_call("decision", &execution_calls);
        let output =
            execution_output
                .map(|output| output.value)
                .ok_or_else(|| DecisionFailure {
                    error: execution_error
                        .map(decision_error_from_execution_failure)
                        .unwrap_or_else(|| {
                            DecisionError::Llm(
                                "decision execution ended without output".to_string(),
                            )
                        }),
                    llm_usage: llm_usage.clone(),
                })?;
        eprintln!(
            "THOUGHT_DECISION stage=end actions={} reason_len={}",
            output.actions.len(),
            output.reason.len()
        );
        Ok(DecisionRunResult { output, llm_usage })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecisionFailure {
    error: DecisionError,
    llm_usage: Option<ComponentLlmUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecisionRunResult {
    pub(crate) output: DecisionOutput,
    pub(crate) llm_usage: Option<ComponentLlmUsage>,
}

impl std::ops::Deref for DecisionRunResult {
    type Target = DecisionOutput;

    fn deref(&self) -> &Self::Target {
        &self.output
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DeliberationRunResult {
    pub(crate) output: DeliberationOutput,
    pub(crate) traces: Vec<ComponentTrace>,
    pub(crate) timings: Vec<ComponentTiming>,
    pub(crate) llm_usages: Vec<ComponentLlmUsage>,
}

pub(crate) async fn run_deliberation_contributors(
    contributors: &[Arc<dyn DeliberationContributor>],
    context: &DecisionContext,
    emit_component_event: Option<&Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>>,
    run_id: &str,
) -> Result<DeliberationRunResult, ThoughtProcessError> {
    eprintln!(
        "THOUGHT_CONTRIBUTIONS stage=start active_contributors={}",
        contributors.len()
    );
    let mut tasks = Vec::new();
    for contributor in contributors {
        let component_key = format!("deliberation:{}", contributor.source());
        tasks.push(async move {
            let started = Instant::now();
            let output = contributor.contribute(context).await;
            let elapsed_ms = started.elapsed().as_millis();
            (component_key, output, elapsed_ms)
        });
    }
    let outputs = futures::future::join_all(tasks).await;
    let mut combined = DeliberationOutput::default();
    let mut traces = Vec::<ComponentTrace>::new();
    let mut timings = Vec::<ComponentTiming>::new();
    let mut llm_usages = Vec::<ComponentLlmUsage>::new();
    for (component_key, output, elapsed_ms) in outputs {
        let output = match output {
            Ok(output) => {
                timings.push(component_timing(&component_key, elapsed_ms, true));
                if let Some(emit_event) = emit_component_event {
                    let component = component_key.as_str();
                    let output_payload = json!({
                        "contribution": _trace_payload(&output.contribution),
                        "trace": output.trace.as_ref().map(_trace_payload),
                    });
                    emit_component_observation(
                        emit_event,
                        run_id,
                        ComponentObservation {
                            component,
                            input: output.input.as_ref().map(_trace_payload),
                            rendered_prompt: output.rendered_prompt.clone(),
                            configuration: output.configuration.clone(),
                            output: Some(output_payload),
                            elapsed_ms,
                            metrics: None,
                            usage: output.llm_usage.clone(),
                            error: None,
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                output
            }
            Err(err) => {
                timings.push(component_timing(&component_key, elapsed_ms, false));
                if let Some(emit_event) = emit_component_event {
                    emit_component_observation(
                        emit_event,
                        run_id,
                        ComponentObservation {
                            component: component_key.as_str(),
                            input: Some(json!({ "decision_context": context.context.as_str() })),
                            rendered_prompt: None,
                            configuration: None,
                            output: None,
                            elapsed_ms,
                            metrics: None,
                            usage: err.llm_usage.clone(),
                            error: Some(err.message.clone()),
                        },
                    )
                    .map_err(ThoughtProcessError::Emission)?;
                }
                return Err(ThoughtProcessError::Deliberation(err.message));
            }
        };
        combined.contributions.push(output.contribution);
        if let Some(trace) = output.trace {
            traces.push(trace);
        }
        if let Some(usage) = output.llm_usage {
            llm_usages.push(usage);
        }
    }
    eprintln!(
        "THOUGHT_CONTRIBUTIONS stage=end contributions={} traces={}",
        combined.contributions.len(),
        traces.len()
    );
    Ok(DeliberationRunResult {
        output: combined,
        traces,
        timings,
        llm_usages,
    })
}

fn render_decision_input(context: &DecisionContext, contributions: &DeliberationOutput) -> String {
    format!(
        "Context:\n{}\n\nDeliberation contributions:\n{}\n\nAvailable actions:\n{}",
        context.context,
        format_deliberation_contributions(&contributions.contributions),
        format_available_actions(&context.available_actions)
    )
}

fn render_contributor_input(template: &str, context: &DecisionContext) -> String {
    template
        .replace("{{decision_context}}", &context.context)
        .replace(
            "{{available_actions}}",
            &format_available_actions(&context.available_actions),
        )
}

fn format_available_actions(actions: &[AvailableAction]) -> String {
    if actions.is_empty() {
        return "none".to_string();
    }
    actions
        .iter()
        .map(|action| {
            format!(
                "- name: {}\n  description: {}\n  payload: {}",
                action.name, action.description, action.payload_description
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_deliberation_contributions(contributions: &[DeliberationContribution]) -> String {
    if contributions.is_empty() {
        return "none".to_string();
    }
    contributions
        .iter()
        .map(|contribution| format!("- {}: {}", contribution.source, contribution.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_decision_output(raw: &str) -> Result<DecisionOutput, DecisionError> {
    serde_json::from_str::<DecisionOutput>(raw)
        .map_err(|err| DecisionError::InvalidJson(err.to_string()))
}

fn validate_decision_actions(
    context: &DecisionContext,
    output: &DecisionOutput,
) -> Result<(), DecisionError> {
    for action in &output.actions {
        if !context
            .available_actions
            .iter()
            .any(|available| available.name == action.name)
        {
            return Err(DecisionError::UnavailableAction(action.name.clone()));
        }
        validate_action_payload(action).map_err(DecisionError::InvalidActionPayload)?;
    }
    if output.reason.trim().is_empty() {
        return Err(DecisionError::InvalidActionPayload(
            "decision reason must not be empty".to_string(),
        ));
    }
    Ok(())
}

fn validate_action_payload(action: &Action) -> Result<(), String> {
    match (action.name.as_str(), &action.payload) {
        ("user_reply", ActionPayload::UserReply(intent)) => validate_focus_pragmatic_intent(intent),
        ("perform_task", ActionPayload::PerformTask(payload)) => {
            if payload.task.trim().is_empty() {
                Err("perform_task payload.task must not be empty".to_string())
            } else {
                Ok(())
            }
        }
        ("user_reply", _) => Err("user_reply requires a FocusPragmaticIntent payload".to_string()),
        ("perform_task", _) => Err("perform_task requires {\"task\":\"...\"} payload".to_string()),
        _ => Ok(()),
    }
}

fn validate_focus_pragmatic_intent(intent: &FocusPragmaticIntent) -> Result<(), String> {
    if intent.target.trim().is_empty() {
        return Err("user_reply payload.target must not be empty".to_string());
    }
    if intent.aim.trim().is_empty() {
        return Err("user_reply payload.aim must not be empty".to_string());
    }
    Ok(())
}

fn action_executor_input(
    action: &Action,
    action_context: &ActionExecutionContext,
    prior_action_results: &[ActionResult],
) -> Result<(RuntimeActionComponentInput, String), ActionExecutionError> {
    let input = match &action.payload {
        ActionPayload::UserReply(intent) => RuntimeActionComponentInput::UserReply {
            intent: intent.clone(),
            recent_event_history: action_context.recent_event_history.clone(),
            recalled_history: action_context.recalled_history.clone(),
            latest_input: action_context.latest_input.clone(),
            prior_action_results: prior_action_results.to_vec(),
        },
        ActionPayload::PerformTask(payload) => RuntimeActionComponentInput::PerformTask {
            task: payload.task.clone(),
            recent_event_history: action_context.recent_event_history.clone(),
            recalled_history: action_context.recalled_history.clone(),
            latest_input: action_context.latest_input.clone(),
            prior_action_results: prior_action_results.to_vec(),
        },
    };
    let rendered_prompt_value = match &input {
        RuntimeActionComponentInput::UserReply {
            intent,
            recent_event_history,
            recalled_history,
            latest_input,
            prior_action_results,
        } => json!({
            "intent": intent,
            "recent_event_history": recent_event_history,
            "recalled_history": recalled_history,
            "latest_input": latest_input,
            "prior_action_results": prior_action_results,
        }),
        RuntimeActionComponentInput::PerformTask {
            task,
            recent_event_history,
            recalled_history,
            latest_input,
            prior_action_results,
        } => json!({
            "task": task,
            "recent_event_history": recent_event_history,
            "recalled_history": recalled_history,
            "latest_input": latest_input,
            "prior_action_results": prior_action_results,
        }),
    };
    let rendered_prompt = serde_json::to_string(&rendered_prompt_value)
        .map_err(|err| ActionExecutionError::execution(err.to_string()))?;
    Ok((input, rendered_prompt))
}

/// Produces the exact typed boundary input and rendered request used by the
/// action executor without granting it any effect capability.
pub(crate) fn inspect_action_executor_input(
    action: &Action,
    action_context: &ActionExecutionContext,
    prior_action_results: &[ActionResult],
) -> Result<(RuntimeActionComponentInput, String), String> {
    action_executor_input(action, action_context, prior_action_results)
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActionExecutionError {
    message: String,
    emission_failed: bool,
    llm_usage: Option<ComponentLlmUsage>,
}

impl ActionExecutionError {
    fn execution(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            emission_failed: false,
            llm_usage: None,
        }
    }

    fn emission(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            emission_failed: true,
            llm_usage: None,
        }
    }

    fn is_emission_failure(&self) -> bool {
        self.emission_failed
    }

    fn llm_failure(component_key: &str, error: &crate::llm::LlmError) -> Self {
        Self {
            message: error.to_string(),
            emission_failed: false,
            llm_usage: component_llm_usage_from_provider_calls(
                component_key,
                error.provider_calls(),
            ),
        }
    }
}

impl std::fmt::Display for ActionExecutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ActionExecutionError {}

#[async_trait]
pub(crate) trait ActionExecutor: Send + Sync {
    async fn inspect(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError>;
    async fn commit(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ActionExecutorOutput {
    pub(crate) output: String,
    pub(crate) llm_usage: Option<ComponentLlmUsage>,
}

pub(crate) struct UserReplyExecutor {
    emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
    llm: Arc<dyn LlmAdapter>,
}

impl UserReplyExecutor {
    pub(crate) fn new(
        emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
        llm: Arc<dyn LlmAdapter>,
    ) -> Self {
        Self { emit_event, llm }
    }
}

#[async_trait]
impl ActionExecutor for UserReplyExecutor {
    async fn inspect(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        self.realize(input).await
    }

    async fn commit(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        let output = self.realize(input).await?;
        let event = response_text(output.output.clone());
        (self.emit_event)(event).map_err(ActionExecutionError::emission)?;
        Ok(output)
    }
}

impl UserReplyExecutor {
    async fn realize(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        let response = self
            .llm
            .respond(LlmRequest {
                input: input.to_string(),
            })
            .await
            .map_err(|err| {
                ActionExecutionError::llm_failure("action_execution:user_reply", &err)
            })?;
        let llm_usage = component_llm_usage("action_execution:user_reply", &response);
        Ok(ActionExecutorOutput {
            output: response.text,
            llm_usage,
        })
    }
}

pub(crate) struct PerformTaskExecutor {
    llm: Arc<dyn LlmAdapter>,
}

impl PerformTaskExecutor {
    pub(crate) fn new(llm: Arc<dyn LlmAdapter>) -> Self {
        Self { llm }
    }
}

#[async_trait]
impl ActionExecutor for PerformTaskExecutor {
    async fn inspect(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        Ok(ActionExecutorOutput {
            output: json!({
            "mode": "llm_mediated_task",
            "llm_input": input,
            "tools_available": false,
            "tools_available_in_commit": true,
            })
            .to_string(),
            llm_usage: None,
        })
    }

    async fn commit(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        let response = self
            .llm
            .respond(LlmRequest {
                input: input.to_string(),
            })
            .await
            .map_err(|err| {
                ActionExecutionError::llm_failure("action_execution:perform_task", &err)
            })?;
        let llm_usage = component_llm_usage("action_execution:perform_task", &response);
        Ok(ActionExecutorOutput {
            output: response.text,
            llm_usage,
        })
    }
}

pub(crate) struct ActionExecutionService {
    executors: HashMap<String, Arc<dyn ActionExecutor>>,
    emit_event: Option<Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>>,
    component_config: Option<ComponentExecutionConfig>,
    fixture_effects: Option<Vec<ActionEffectFixture>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ActionExecutionRunResult {
    pub(crate) action_results: Vec<ActionResult>,
    pub(crate) timings: Vec<ComponentTiming>,
    pub(crate) llm_usages: Vec<ComponentLlmUsage>,
}

impl std::ops::Deref for ActionExecutionRunResult {
    type Target = Vec<ActionResult>;

    fn deref(&self) -> &Self::Target {
        &self.action_results
    }
}

impl ActionExecutionService {
    #[cfg(test)]
    pub(crate) fn new(executors: HashMap<String, Arc<dyn ActionExecutor>>) -> Self {
        Self {
            executors,
            emit_event: None,
            component_config: None,
            fixture_effects: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_user_reply(
        emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
        llm: Arc<dyn LlmAdapter>,
    ) -> Self {
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        let emit_event_for_reply = emit_event.clone();
        executors.insert(
            "user_reply".to_string(),
            Arc::new(UserReplyExecutor::new(emit_event_for_reply, llm)),
        );
        Self {
            executors,
            emit_event: Some(emit_event),
            component_config: None,
            fixture_effects: None,
        }
    }

    pub(crate) fn with_default_executors(
        emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
        runtime: &ModuleRuntime,
        state: &AppState,
        user_reply_instructions: &str,
        perform_task_instructions: &str,
    ) -> Self {
        Self::with_default_executors_with_usage(
            emit_event,
            runtime,
            state,
            user_reply_instructions,
            perform_task_instructions,
            true,
        )
    }

    pub(crate) fn with_default_executors_for_mode(
        emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
        runtime: &ModuleRuntime,
        state: &AppState,
        user_reply_instructions: &str,
        perform_task_instructions: &str,
        mode: ThoughtProcessRunMode,
    ) -> Self {
        Self::with_default_executors_with_usage(
            emit_event,
            runtime,
            state,
            user_reply_instructions,
            perform_task_instructions,
            records_production_usage(mode),
        )
    }

    fn with_default_executors_with_usage(
        emit_event: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
        runtime: &ModuleRuntime,
        state: &AppState,
        user_reply_instructions: &str,
        perform_task_instructions: &str,
        record_production_usage: bool,
    ) -> Self {
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        let reply_llm = build_response_api_llm(ResponseApiConfig {
            model: runtime.model.clone(),
            instructions: user_reply_instructions.trim().to_string(),
            temperature: runtime.temperature,
            max_output_tokens: runtime.max_output_tokens,
            tools: Vec::new(),
            tool_handler: None,
            usage_recorder: production_usage_recorder(state, record_production_usage),
            usage_context: Some(LlmUsageContext::new("user", "user_reply")),
            max_tool_rounds: 0,
        });
        executors.insert(
            "user_reply".to_string(),
            Arc::new(UserReplyExecutor::new(emit_event.clone(), reply_llm)),
        );
        let task_tools = runtime
            .tools
            .iter()
            .filter(|tool| tool_name(tool) != Some("emit_user_reply"))
            .cloned()
            .collect::<Vec<_>>();
        let task_llm = build_response_api_llm(ResponseApiConfig {
            model: runtime.model.clone(),
            instructions: perform_task_instructions.trim().to_string(),
            temperature: runtime.temperature,
            max_output_tokens: runtime.max_output_tokens,
            tools: task_tools,
            tool_handler: Some(runtime.tool_handler.clone()),
            usage_recorder: production_usage_recorder(state, record_production_usage),
            usage_context: Some(LlmUsageContext::new("user", "perform_task")),
            max_tool_rounds: runtime.max_tool_rounds,
        });
        executors.insert(
            "perform_task".to_string(),
            Arc::new(PerformTaskExecutor::new(task_llm)),
        );
        Self {
            executors,
            emit_event: Some(emit_event),
            component_config: Some(runtime_component_config(runtime)),
            fixture_effects: None,
        }
    }

    /// Creates an execution service that retains runtime dispatch semantics
    /// while replacing each external action effect with an explicit fixture.
    /// It deliberately has no executor or event-emission capability.
    pub(crate) fn with_fixture_effects(fixture_effects: Vec<ActionEffectFixture>) -> Self {
        Self {
            executors: HashMap::new(),
            emit_event: None,
            component_config: None,
            fixture_effects: Some(fixture_effects),
        }
    }

    /// Builds the action dispatch graph for a full isolated experiment. The
    /// supplied adapter is tool-free, no event emitter is installed, and the
    /// caller must execute only in `DryRun` mode. This preserves action input
    /// rendering and dispatch while making production effects impossible.
    pub(crate) fn with_isolated_experiment_adapter(llm: Arc<dyn LlmAdapter>) -> Self {
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert(
            "user_reply".to_string(),
            Arc::new(UserReplyExecutor::new(
                Arc::new(|_event| Err("isolated experiment cannot emit events".to_string())),
                llm.clone(),
            )),
        );
        executors.insert(
            "perform_task".to_string(),
            Arc::new(PerformTaskExecutor::new(llm)),
        );
        Self {
            executors,
            emit_event: None,
            component_config: None,
            fixture_effects: None,
        }
    }

    pub(crate) async fn execute(
        &self,
        available_actions: &[AvailableAction],
        selected_actions: &[Action],
        action_context: &ActionExecutionContext,
        mode: ThoughtProcessRunMode,
        emit_component_event: Option<&Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>>,
        run_id: &str,
    ) -> Result<ActionExecutionRunResult, ActionExecutionError> {
        let mut results = Vec::with_capacity(selected_actions.len());
        let mut timings = Vec::<ComponentTiming>::new();
        let mut llm_usages = Vec::<ComponentLlmUsage>::new();
        for (action_index, action) in selected_actions.iter().enumerate() {
            let component_key = format!("action_execution:{}", action.name);
            if !available_actions
                .iter()
                .any(|available| available.name == action.name)
            {
                let error = format!("unavailable action: {}", action.name);
                eprintln!(
                    "THOUGHT_ACTION stage=validate name={} ok=false error={}",
                    action.name, error
                );
                let result = ActionResult {
                    name: action.name.clone(),
                    ok: false,
                    output: String::new(),
                    error: Some(error.clone()),
                };
                if mode == ThoughtProcessRunMode::Commit {
                    self.emit_action_result(&result)?;
                }
                timings.push(component_timing(&component_key, 0, false));
                if let Some(emit_event) = emit_component_event {
                    emit_component_observation(
                        emit_event,
                        run_id,
                        ComponentObservation {
                            component: component_key.as_str(),
                            input: Some(json!({
                                "action": _trace_payload(action),
                                "action_context": _trace_payload(action_context),
                            })),
                            rendered_prompt: None,
                            configuration: self.component_config.clone(),
                            output: None,
                            elapsed_ms: 0,
                            metrics: None,
                            usage: None,
                            error: Some(error.clone()),
                        },
                    )
                    .map_err(ActionExecutionError::emission)?;
                }
                results.push(result);
                continue;
            }
            let executor = if self.fixture_effects.is_some() {
                None
            } else {
                let Some(executor) = self.executors.get(&action.name) else {
                    let error = format!("missing executor for action: {}", action.name);
                    eprintln!(
                        "THOUGHT_ACTION stage=resolve name={} ok=false error={}",
                        action.name, error
                    );
                    let result = ActionResult {
                        name: action.name.clone(),
                        ok: false,
                        output: String::new(),
                        error: Some(error.clone()),
                    };
                    if mode == ThoughtProcessRunMode::Commit {
                        self.emit_action_result(&result)?;
                    }
                    timings.push(component_timing(&component_key, 0, false));
                    if let Some(emit_event) = emit_component_event {
                        emit_component_observation(
                            emit_event,
                            run_id,
                            ComponentObservation {
                                component: component_key.as_str(),
                                input: Some(json!({
                                    "action": _trace_payload(action),
                                    "action_context": _trace_payload(action_context),
                                })),
                                rendered_prompt: None,
                                configuration: self.component_config.clone(),
                                output: None,
                                elapsed_ms: 0,
                                metrics: None,
                                usage: None,
                                error: Some(error.clone()),
                            },
                        )
                        .map_err(ActionExecutionError::emission)?;
                    }
                    results.push(result);
                    continue;
                };
                Some(executor)
            };
            eprintln!(
                "THOUGHT_ACTION stage=execute name={} payload_len={} mode={:?}",
                action.name,
                serde_json::to_string(&action.payload)
                    .map(|value| value.len())
                    .unwrap_or_default(),
                mode
            );
            let (component_input, executor_input) =
                match action_executor_input(action, action_context, &results) {
                    Ok(input) => input,
                    Err(err) => {
                        let error = err.to_string();
                        let result = ActionResult {
                            name: action.name.clone(),
                            ok: false,
                            output: String::new(),
                            error: Some(error.clone()),
                        };
                        if mode == ThoughtProcessRunMode::Commit {
                            self.emit_action_result(&result)?;
                        }
                        timings.push(component_timing(&component_key, 0, false));
                        if let Some(emit_event) = emit_component_event {
                            emit_component_observation(
                                emit_event,
                                run_id,
                                ComponentObservation {
                                    component: component_key.as_str(),
                                    input: Some(json!({
                                        "action": _trace_payload(action),
                                        "action_context": _trace_payload(action_context),
                                    })),
                                    rendered_prompt: None,
                                    configuration: self.component_config.clone(),
                                    output: None,
                                    elapsed_ms: 0,
                                    metrics: None,
                                    usage: None,
                                    error: Some(error.clone()),
                                },
                            )
                            .map_err(ActionExecutionError::emission)?;
                        }
                        results.push(result);
                        continue;
                    }
                };
            let started = Instant::now();
            let execution = if self.fixture_effects.is_some() {
                self.execute_fixture_effect(action_index, action, &executor_input)
            } else {
                let executor = executor.expect("runtime action execution requires an executor");
                match mode {
                    ThoughtProcessRunMode::DryRun => executor.inspect(&executor_input).await,
                    ThoughtProcessRunMode::Commit => executor.commit(&executor_input).await,
                }
            };
            let elapsed_ms = started.elapsed().as_millis();
            match execution {
                Ok(output) => {
                    eprintln!("THOUGHT_ACTION stage=end name={} ok=true", action.name);
                    let result = ActionResult {
                        name: action.name.clone(),
                        ok: true,
                        output: output.output,
                        error: None,
                    };
                    if mode == ThoughtProcessRunMode::Commit {
                        self.emit_action_result(&result)?;
                    }
                    timings.push(component_timing(&component_key, elapsed_ms, true));
                    let llm_usage = output.llm_usage;
                    if let Some(usage) = llm_usage.clone() {
                        llm_usages.push(usage);
                    }
                    if let Some(emit_event) = emit_component_event {
                        emit_component_observation(
                            emit_event,
                            run_id,
                            ComponentObservation {
                                component: component_key.as_str(),
                                input: Some(_trace_payload(&component_input)),
                                rendered_prompt: Some(executor_input.clone()),
                                configuration: self.component_config.clone(),
                                output: Some(_trace_payload(&result)),
                                elapsed_ms,
                                metrics: None,
                                usage: llm_usage,
                                error: None,
                            },
                        )
                        .map_err(ActionExecutionError::emission)?;
                    }
                    results.push(result);
                }
                Err(err) => {
                    if err.is_emission_failure() {
                        return Err(err);
                    }
                    let error = err.to_string();
                    if let Some(usage) = err.llm_usage.clone() {
                        llm_usages.push(usage);
                    }
                    eprintln!(
                        "THOUGHT_ACTION stage=end name={} ok=false error={}",
                        action.name, error
                    );
                    let result = ActionResult {
                        name: action.name.clone(),
                        ok: false,
                        output: String::new(),
                        error: Some(error.clone()),
                    };
                    if mode == ThoughtProcessRunMode::Commit {
                        self.emit_action_result(&result)?;
                    }
                    timings.push(component_timing(&component_key, elapsed_ms, false));
                    if let Some(emit_event) = emit_component_event {
                        emit_component_observation(
                            emit_event,
                            run_id,
                            ComponentObservation {
                                component: component_key.as_str(),
                                input: Some(_trace_payload(&component_input)),
                                rendered_prompt: Some(executor_input.clone()),
                                configuration: self.component_config.clone(),
                                output: None,
                                elapsed_ms,
                                metrics: None,
                                usage: err.llm_usage.clone(),
                                error: Some(error.clone()),
                            },
                        )
                        .map_err(ActionExecutionError::emission)?;
                    }
                    results.push(result);
                }
            }
        }
        Ok(ActionExecutionRunResult {
            action_results: results,
            timings,
            llm_usages,
        })
    }

    fn execute_fixture_effect(
        &self,
        action_index: usize,
        action: &Action,
        rendered_input: &str,
    ) -> Result<ActionExecutorOutput, ActionExecutionError> {
        let fixture = self
            .fixture_effects
            .as_ref()
            .and_then(|effects| {
                effects
                    .iter()
                    .find(|effect| effect.action_index == action_index)
            })
            .ok_or_else(|| {
                ActionExecutionError::execution(format!(
                    "isolated action experiment missing fixture action_index={action_index}"
                ))
            })?;
        if fixture.action_name != action.name {
            return Err(ActionExecutionError::execution(format!(
                    "isolated action fixture does not match selected action_index={} selected={} fixture_action={}",
                    action_index, action.name, fixture.action_name
                )));
        }
        if let Some(expected) = &fixture.expected_rendered_input {
            if !rendered_input.contains(expected) {
                return Err(ActionExecutionError::execution(format!(
                        "isolated action fixture input assertion failed: action_index={} expected_fragment={}",
                        action_index, expected
                    )));
            }
        }
        if let Some(error) = &fixture.error {
            return Err(ActionExecutionError::execution(error.clone()));
        }
        fixture
            .output
            .clone()
            .map(|output| ActionExecutorOutput {
                output,
                llm_usage: None,
            })
            .ok_or_else(|| {
                ActionExecutionError::execution(format!(
                    "isolated action fixture missing output action_index={action_index}"
                ))
            })
    }

    fn emit_action_result(&self, result: &ActionResult) -> Result<(), ActionExecutionError> {
        if let Some(emit_event) = &self.emit_event {
            emit_event(action_result(
                &result.name,
                result.ok,
                &result.output,
                result.error.as_deref(),
            ))
            .map_err(ActionExecutionError::emission)?;
        }
        Ok(())
    }
}

pub(crate) fn default_available_actions() -> Vec<AvailableAction> {
    vec![
        AvailableAction {
            name: "user_reply".to_string(),
            description: "Realize a conversational response and send it to the user.".to_string(),
            payload_description: "{\"operation\":\"paraphrase|switch|add|topic_shift\",\"motive\":\"affiliation|self_interest|play|epistemic|meta\",\"target\":\"string\",\"aim\":\"string\"}".to_string(),
        },
        AvailableAction {
            name: "perform_task".to_string(),
            description: "Carry out complex external work using the execution component and tools."
                .to_string(),
            payload_description: "{\"task\":\"concise task description\"}".to_string(),
        },
    ]
}

#[allow(dead_code)]
fn _trace_payload(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_else(|err| json!({ "error": err.to_string() }))
}

struct ComponentObservation<'a> {
    component: &'a str,
    input: Option<Value>,
    rendered_prompt: Option<String>,
    configuration: Option<ComponentExecutionConfig>,
    output: Option<Value>,
    elapsed_ms: u128,
    metrics: Option<Value>,
    usage: Option<ComponentLlmUsage>,
    error: Option<String>,
}

fn emit_component_observation(
    emit_event: &Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>,
    run_id: &str,
    observation: ComponentObservation<'_>,
) -> Result<(), String> {
    let mut payload = serde_json::Map::new();
    if let Some(input) = observation.input {
        payload.insert("input".to_string(), input);
    }
    if let Some(rendered_prompt) = observation.rendered_prompt {
        payload.insert("rendered_prompt".to_string(), json!(rendered_prompt));
    }
    if let Some(configuration) = observation.configuration {
        if let Some(model) = component_configuration_model(&configuration) {
            payload.insert("model".to_string(), json!(model));
        }
        payload.insert("settings".to_string(), _trace_payload(configuration));
    }
    if observation.component == "cognition" {
        if let Some(output) = observation.output.as_ref() {
            if let Some(memory_observations) = output.get("memory_observations") {
                payload.insert(
                    "memory_observations".to_string(),
                    memory_observations.clone(),
                );
            }
            if let Some(memory_changes) = output.get("memory_changes") {
                payload.insert("memory_changes".to_string(), memory_changes.clone());
            }
        }
    }
    if let Some(output) = observation.output {
        payload.insert("output".to_string(), output);
    }
    payload.insert("elapsed_ms".to_string(), json!(observation.elapsed_ms));
    if let Some(metrics) = observation.metrics {
        payload.insert("metrics".to_string(), metrics);
    }
    if let Some(usage) = observation.usage {
        payload.insert("usage".to_string(), _trace_payload(&usage));
    }
    emit_event(thought_process_component(
        run_id,
        observation.component,
        payload,
        observation.error.as_deref(),
    ))
}

fn component_configuration_model(configuration: &ComponentExecutionConfig) -> Option<&str> {
    match &configuration.adapter {
        ComponentAdapterConfig::Fixture { .. } => None,
        ComponentAdapterConfig::ResponseApi { model, .. } => Some(model.as_str()),
        ComponentAdapterConfig::Runtime { model, .. } => model.as_deref(),
    }
}

pub(crate) fn emit_event_blocking(
    state: AppState,
) -> Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync> {
    Arc::new(move |event| {
        let state = state.clone();
        let handle = Handle::try_current().map_err(|err| err.to_string())?;
        tokio::task::block_in_place(|| handle.block_on(record_event(&state, event)))
            .map(|_| ())
            .map_err(|err| err.to_string())
    })
}

fn latest_router_input(events: &[Event]) -> Option<RouterInput> {
    events.iter().rev().find_map(router_input_from_event)
}

async fn list_active_deliberation_contributors(state: &AppState) -> Result<Vec<String>, String> {
    let mut active_modules = state
        .runtime
        .modules
        .registry
        .list_active()
        .await
        .map_err(|err| err.to_string())?
        .into_iter()
        .map(|module| module.name)
        .collect::<Vec<_>>();
    active_modules.sort();
    Ok(active_modules)
}

fn router_input_from_event(event: &Event) -> Option<RouterInput> {
    if !event.meta.tags.iter().any(|tag| tag == "input") {
        return None;
    }
    let kind = event
        .meta
        .tags
        .iter()
        .find_map(|tag| tag.strip_prefix("type:"))
        .unwrap_or("message")
        .to_string();
    let text = event
        .payload
        .get("user_text")
        .or_else(|| event.payload.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let images = serde_json::from_value::<Vec<MediaAttachment>>(
        event
            .payload
            .get("images")
            .cloned()
            .unwrap_or_else(|| json!([])),
    )
    .unwrap_or_default();
    let audio = serde_json::from_value::<Vec<MediaAttachment>>(
        event
            .payload
            .get("audio")
            .cloned()
            .unwrap_or_else(|| json!([])),
    )
    .unwrap_or_default();
    Some(RouterInput::new(kind, text, images, audio))
}

fn format_list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join("\n")
    }
}

fn format_time_context(events: &[Event]) -> String {
    let now = OffsetDateTime::now_utc();
    let now_local = to_local_offset(now);
    let latest_user = events
        .iter()
        .rev()
        .find(|event| event.source == "user" && event.meta.tags.iter().any(|tag| tag == "input"))
        .and_then(|event| OffsetDateTime::parse(event.ts.as_str(), &Rfc3339).ok());
    let (latest_user_elapsed, date_changed) = latest_user
        .map(|ts| {
            let elapsed = now - ts;
            let latest_local = to_local_offset(ts);
            (
                format_duration(elapsed.whole_seconds().max(0)),
                latest_local.date() != now_local.date(),
            )
        })
        .unwrap_or_else(|| ("unknown".to_string(), false));
    format!(
        "<time_context>\ncurrent_time={}\nlatest_user_elapsed={}\ndate_changed_since_latest_user={}\n</time_context>",
        format_local_datetime(now_local),
        latest_user_elapsed,
        date_changed
    )
}

fn to_local_offset(value: OffsetDateTime) -> OffsetDateTime {
    UtcOffset::current_local_offset()
        .map(|offset| value.to_offset(offset))
        .unwrap_or(value)
}

fn format_local_datetime(value: OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        value.year(),
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second()
    )
}

fn format_duration(total_seconds: i64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    if days > 0 {
        format!("{} days {} hours", days, hours)
    } else if hours > 0 {
        format!("{} hours {} minutes", hours, minutes)
    } else {
        format!("{} minutes", minutes)
    }
}

fn tool_name(tool: &async_openai::types::responses::Tool) -> Option<&str> {
    match tool {
        async_openai::types::responses::Tool::Function(def) => Some(def.name.as_str()),
        _ => None,
    }
}

fn component_timing(
    component_key: impl Into<String>,
    elapsed_ms: u128,
    ok: bool,
) -> ComponentTiming {
    ComponentTiming {
        component_key: component_key.into(),
        elapsed_ms,
        ok,
    }
}

fn component_llm_usage(component_key: &str, response: &LlmResponse) -> Option<ComponentLlmUsage> {
    match response.usage.as_ref() {
        Some(usage) => Some(component_llm_usage_from_usage(
            component_key,
            response.usage_stat_id.clone(),
            usage,
            response.provider_calls.clone(),
        )),
        None if !response.provider_calls.is_empty() => Some(ComponentLlmUsage {
            component_key: component_key.to_string(),
            usage_stat_id: None,
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            reasoning_tokens: None,
            cached_input_tokens: None,
            provider_calls: response.provider_calls.clone(),
        }),
        None => None,
    }
}

fn component_llm_usage_from_provider_calls(
    component_key: &str,
    provider_calls: &[LlmProviderCall],
) -> Option<ComponentLlmUsage> {
    (!provider_calls.is_empty()).then(|| ComponentLlmUsage {
        component_key: component_key.to_string(),
        usage_stat_id: None,
        input_tokens: None,
        output_tokens: None,
        total_tokens: None,
        reasoning_tokens: None,
        cached_input_tokens: None,
        provider_calls: provider_calls.to_vec(),
    })
}

fn component_llm_usage_from_usage(
    component_key: &str,
    usage_stat_id: Option<String>,
    usage: &LlmUsage,
    provider_calls: Vec<LlmProviderCall>,
) -> ComponentLlmUsage {
    ComponentLlmUsage {
        component_key: component_key.to_string(),
        usage_stat_id,
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        total_tokens: usage.total_tokens,
        reasoning_tokens: usage.reasoning_tokens,
        cached_input_tokens: usage.cached_input_tokens,
        provider_calls,
    }
}

#[cfg(test)]
#[path = "thought_process_service_tests.rs"]
mod tests;
