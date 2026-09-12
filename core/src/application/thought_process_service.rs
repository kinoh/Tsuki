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
            execute_component_experiment, finish_persisted_component_experiment,
            reject_component_experiment, ComponentExperimentConfig, ComponentExperimentEnvelope,
            ComponentExperimentPersistence, ComponentExperimentPersistenceRequest,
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
pub(crate) struct DecisionContext {
    pub(crate) context: String,
    pub(crate) available_actions: Vec<AvailableAction>,
    pub(crate) deliberation_contributors: Vec<String>,
    pub(crate) action_context: ActionExecutionContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
pub(crate) struct DeliberationContributions {
    #[serde(default)]
    pub(crate) intent_candidates: Vec<IntentCandidate>,
    #[serde(default)]
    pub(crate) constraints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IntentCandidate {
    pub(crate) source: String,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AvailableAction {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) payload_description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionOutput {
    #[serde(default)]
    pub(crate) actions: Vec<Action>,
    #[serde(default)]
    pub(crate) intent_scores: Vec<IntentScore>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IntentScore {
    pub(crate) source: String,
    pub(crate) relevance: u8,
    pub(crate) specificity: u8,
    pub(crate) conversational_fit: u8,
    pub(crate) grounding: u8,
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
    UserReply(UserReplySelection),
    PerformTask(PerformTaskPayload),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UserReplySelection {
    pub(crate) source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FocusPragmaticIntent {
    pub(crate) operation: FocusOperation,
    pub(crate) motive: PragmaticMotive,
    pub(crate) target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExecutableAction {
    pub(crate) name: String,
    pub(crate) payload: ExecutableActionPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum ExecutableActionPayload {
    UserReply(FocusPragmaticIntent),
    PerformTask(PerformTaskPayload),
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
    pub(crate) deliberation_contributions: DeliberationContributions,
    pub(crate) decision_output: DecisionOutput,
    pub(crate) action_results: Vec<ActionResult>,
    pub(crate) trace: ThoughtProcessTrace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CognitionRunResult {
    pub(crate) context: DecisionContext,
    pub(crate) timings: Vec<ComponentTiming>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ThoughtProcessError {
    Cognition(String),
    Deliberation(String),
    Decision(DecisionError),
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
        }
    }
}

impl std::error::Error for ThoughtProcessError {}

#[async_trait]
pub(crate) trait CognitionComponent: Send + Sync {
    async fn build_decision_context(
        &self,
        input: &ThoughtProcessInput,
    ) -> Result<CognitionRunResult, String>;
}

#[async_trait]
pub(crate) trait DeliberationContributor: Send + Sync {
    fn source(&self) -> &str;

    async fn contribute(
        &self,
        context: &DecisionContext,
    ) -> Result<DeliberationContributorResult, String>;
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct DeliberationContributorResult {
    pub(crate) contributions: DeliberationContributions,
    pub(crate) trace: Option<ComponentTrace>,
    pub(crate) llm_usage: Option<ComponentLlmUsage>,
    pub(crate) input: Option<ContributorComponentInput>,
    pub(crate) rendered_prompt: Option<String>,
    pub(crate) configuration: Option<ComponentExecutionConfig>,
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
    pub(crate) contributions: DeliberationContributions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContributorComponentInput {
    pub(crate) origin: ComponentInputOrigin,
    pub(crate) contributor_name: String,
    pub(crate) context: DecisionContext,
    pub(crate) context_template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContributorComponentOutput {
    pub(crate) contributions: DeliberationContributions,
    pub(crate) trace: Option<ComponentTrace>,
}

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
    pub(crate) deliberation_contributors: Vec<String>,
    pub(crate) available_actions: Vec<AvailableAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CognitionComponentInput {
    pub(crate) origin: ComponentInputOrigin,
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
    pub(crate) selected_actions: Vec<ExecutableAction>,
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
        format!(
            "<deliberation_contributors>\n{}\n</deliberation_contributors>",
            format_list_or_none(&snapshot.deliberation_contributors)
        ),
    ]
    .join("\n\n");
    Ok(DecisionContext {
        context,
        available_actions: snapshot.available_actions,
        deliberation_contributors: snapshot.deliberation_contributors,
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
) -> Result<CognitionComponentOutput, String> {
    Ok(CognitionComponentOutput {
        context: compose_cognition_decision_context(input.snapshot)?,
    })
}

/// Runs selected actions through the same `ActionExecutionService` dispatch as
/// runtime. Fixtures replace only external LLM/tool/message effects.
pub(crate) async fn execute_isolated_action_experiment(
    input: ActionComponentInput,
) -> Result<ActionComponentOutput, String> {
    validate_action_effect_fixtures(
        &input.available_actions,
        &input.selected_actions,
        &input.fixture_effects,
    )?;
    let service = ActionExecutionService::with_fixture_effects(input.fixture_effects);
    let output = service
        .execute(
            &input.available_actions,
            &input.selected_actions,
            &input.action_context,
            ThoughtProcessRunMode::DryRun,
            None,
            "isolated-action-experiment",
        )
        .await;
    Ok(ActionComponentOutput {
        action_results: output.action_results,
    })
}

fn validate_action_effect_fixtures(
    available_actions: &[AvailableAction],
    selected_actions: &[ExecutableAction],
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
        fixture_path: String,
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
    emit_component_event: Option<Arc<dyn Fn(Event) + Send + Sync>>,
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
        emit_component_event: Arc<dyn Fn(Event) + Send + Sync>,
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
        println!("THOUGHT_PROCESS stage=start events={}", input.events.len());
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
                            input: Some(_trace_payload(input)),
                            rendered_prompt: None,
                            configuration: None,
                            output: Some(_trace_payload(&run.context)),
                            elapsed_ms,
                            metrics: Some(_trace_payload(&run.timings)),
                            usage: None,
                            error: None,
                        },
                    );
                }
                run
            }
            Err(err) => {
                let elapsed_ms = cognition_started.elapsed().as_millis();
                if let Some(emit_event) = emit_observation {
                    emit_component_observation(
                        emit_event,
                        &run_id,
                        ComponentObservation {
                            component: "cognition",
                            input: Some(_trace_payload(input)),
                            rendered_prompt: None,
                            configuration: None,
                            output: None,
                            elapsed_ms,
                            metrics: None,
                            usage: None,
                            error: Some(err.clone()),
                        },
                    );
                }
                return Err(ThoughtProcessError::Cognition(err));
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
        .await
        .map_err(ThoughtProcessError::Deliberation)?;
        timings.extend(deliberation_result.timings);
        llm_usages.extend(deliberation_result.llm_usages);

        let decision_started = Instant::now();
        let decision_component_input = DecisionComponentInput {
            origin: ComponentInputOrigin::Runtime,
            context: decision_context.clone(),
            contributions: deliberation_result.contributions.clone(),
        };
        let decision_input = render_decision_input(
            &decision_component_input.context,
            &decision_component_input.contributions,
        );
        let decision_result = match self
            .decision
            .decide(&decision_context, &deliberation_result.contributions)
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
                    );
                }
                result
            }
            Err(err) => {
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
                            usage: None,
                            error: Some(err.to_string()),
                        },
                    );
                }
                return Err(ThoughtProcessError::Decision(err));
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

        let executable_actions = resolve_executable_actions(
            &decision_result.output.actions,
            &deliberation_result.contributions,
        )
        .map_err(ThoughtProcessError::Decision)?;

        let action_run = self
            .action_execution
            .execute(
                &decision_context.available_actions,
                &executable_actions,
                &decision_context.action_context,
                mode,
                emit_observation,
                &run_id,
            )
            .await;
        timings.extend(action_run.timings);
        llm_usages.extend(action_run.llm_usages);
        timings.push(component_timing(
            "total",
            total_started.elapsed().as_millis(),
            true,
        ));
        println!(
            "THOUGHT_PROCESS stage=end actions={} action_results={}",
            decision_result.output.actions.len(),
            action_run.action_results.len()
        );
        Ok(ThoughtProcessResult {
            decision_context,
            deliberation_contributions: deliberation_result.contributions,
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
    ) -> Result<DeliberationContributorResult, String> {
        let input = ContributorComponentInput {
            origin: ComponentInputOrigin::Runtime,
            contributor_name: self.name.clone(),
            context: context.clone(),
            context_template: self.context_template.clone(),
        };
        let rendered_prompt = render_contributor_input(&input.context_template, &input.context);
        println!(
            "THOUGHT_CONTRIBUTOR stage=start source={} input_len={}",
            self.name,
            rendered_prompt.len()
        );
        let execution =
            execute_contributor_component(input, self.execution_config.clone(), self.llm.clone())
                .await;
        let (execution_output, execution_error, execution_calls) =
            (execution.output, execution.error, execution.calls);
        let output = execution_output.map(|output| output.value).ok_or_else(|| {
            execution_error
                .map(|failure| failure.message())
                .unwrap_or_else(|| "contributor execution ended without output".to_string())
        })?;
        let llm_usage =
            component_llm_usage_from_call(&format!("deliberation:{}", self.name), &execution_calls);
        println!(
            "THOUGHT_CONTRIBUTOR stage=end source={} intent_candidates={}",
            self.name,
            output.contributions.intent_candidates.len()
        );
        Ok(DeliberationContributorResult {
            contributions: output.contributions,
            trace: output.trace,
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
    ) -> Result<CognitionRunResult, String> {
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
                println!("COGNITION_SYMBOLIZE_ERROR error={}", err);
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
            let contributors_task = async {
                let contributors_started = Instant::now();
                let result = list_active_deliberation_contributors(&self.state).await;
                (result, contributors_started.elapsed().as_millis())
            };
            let recall_task = async {
                let recall_started = Instant::now();
                let recalled_history =
                    format_recalled_event_history(&self.state, &input_text, &HashSet::new()).await;
                (recalled_history, recall_started.elapsed().as_millis())
            };
            let (
                (retrieval, retrieval_elapsed, activation, activation_elapsed),
                (deliberation_contributors, contributors_elapsed),
                (recalled_history, recall_elapsed),
            ) = tokio::join!(concept_task, contributors_task, recall_task);
            let deliberation_contributors = deliberation_contributors?;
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
                println!("COGNITION_CONCEPT_RETRIEVAL_ERROR error={}", err);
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
                println!("COGNITION_CONCEPT_ACTIVATION_ERROR error={}", err);
            }
            timings.push(component_timing(
                "cognition:active_deliberation_contributors",
                contributors_elapsed,
                true,
            ));
            timings.push(component_timing(
                "cognition:conversation_recall",
                recall_elapsed,
                true,
            ));
            return Ok(CognitionRunResult {
                context: compose_cognition_decision_context(CognitionSnapshot {
                    fixed_time_context,
                    recent_event_history,
                    latest_input: input_text.trim().to_string(),
                    symbolized_input: symbolization.text.trim().to_string(),
                    concept_candidate_source: retrieval.candidate_source,
                    concept_candidates: retrieval.candidate_concepts,
                    active_concepts_and_arousal: activation.active_concepts_and_arousal,
                    recalled_history,
                    deliberation_contributors,
                    available_actions: default_available_actions(),
                })?,
                timings,
            });
        }
        Ok(CognitionRunResult {
            context: compose_cognition_decision_context(CognitionSnapshot {
                fixed_time_context,
                recent_event_history,
                latest_input: "none".to_string(),
                symbolized_input: "none".to_string(),
                concept_candidate_source: "none".to_string(),
                concept_candidates: Vec::new(),
                active_concepts_and_arousal: "none".to_string(),
                recalled_history: "none".to_string(),
                deliberation_contributors: Vec::new(),
                available_actions: default_available_actions(),
            })?,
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
    emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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
    emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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

fn compose_prompt_sections(sections: &[&str]) -> String {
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

    println!(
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
                    println!(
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
            println!(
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
            let text = response.text.trim().to_string();
            let contributions = if text.is_empty() {
                DeliberationContributions::default()
            } else {
                DeliberationContributions {
                    intent_candidates: vec![IntentCandidate {
                        source: contributor_name.clone(),
                        text,
                    }],
                    constraints: Vec::new(),
                }
            };
            Ok(ContributorComponentOutput {
                contributions,
                trace: None,
            })
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentFixture {
    text: String,
    usage: Option<ComponentFixtureUsage>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentFixtureUsage {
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
        ComponentAdapterConfig::Fixture { fixture_path } => {
            let fixture_text = fs::read_to_string(fixture_path).map_err(|err| {
                ComponentExecutionFailure::Fixture {
                    message: format!("fixture read failed path={} error={}", fixture_path, err),
                }
            })?;
            let fixture =
                serde_json::from_str::<ComponentFixture>(&fixture_text).map_err(|err| {
                    ComponentExecutionFailure::Fixture {
                        message: format!(
                            "fixture parse failed path={} error={}",
                            fixture_path, err
                        ),
                    }
                })?;
            Ok(Arc::new(FixtureLlm { fixture }))
        }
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
    execute_component_experiment(
        "decision",
        input.clone(),
        rendered_prompt,
        configuration,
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
    let contributor_name = input.contributor_name.clone();
    execute_component_experiment(
        format!("deliberation:{}", contributor_name),
        input,
        rendered_prompt,
        configuration,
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
        &configuration,
        &rendered_prompt,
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
        &configuration,
        &rendered_prompt,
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
        contributions: DeliberationContributions::default(),
    })
}

fn contributor_output_from_response(
    contributor_name: &str,
    response: &LlmResponse,
) -> ContributorComponentOutput {
    let text = response.text.trim().to_string();
    let contributions = if text.is_empty() {
        DeliberationContributions::default()
    } else {
        DeliberationContributions {
            intent_candidates: vec![IntentCandidate {
                source: contributor_name.to_string(),
                text,
            }],
            constraints: Vec::new(),
        }
    };
    ContributorComponentOutput {
        contributions,
        trace: None,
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
        contributions: &DeliberationContributions,
    ) -> Result<DecisionRunResult, DecisionError> {
        println!(
            "THOUGHT_DECISION stage=start context_len={} available_actions={} intent_candidates={} constraints={}",
            context.context.len(),
            context.available_actions.len(),
            contributions.intent_candidates.len(),
            contributions.constraints.len()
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
        let output = execution_output.map(|output| output.value).ok_or_else(|| {
            execution_error
                .map(decision_error_from_execution_failure)
                .unwrap_or_else(|| {
                    DecisionError::Llm("decision execution ended without output".to_string())
                })
        })?;
        let llm_usage = component_llm_usage_from_call("decision", &execution_calls);
        println!(
            "THOUGHT_DECISION stage=end actions={} intent_scores={}",
            output.actions.len(),
            output.intent_scores.len()
        );
        Ok(DecisionRunResult { output, llm_usage })
    }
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
    pub(crate) contributions: DeliberationContributions,
    pub(crate) traces: Vec<ComponentTrace>,
    pub(crate) timings: Vec<ComponentTiming>,
    pub(crate) llm_usages: Vec<ComponentLlmUsage>,
}

pub(crate) async fn run_deliberation_contributors(
    contributors: &[Arc<dyn DeliberationContributor>],
    context: &DecisionContext,
    emit_component_event: Option<&Arc<dyn Fn(Event) + Send + Sync>>,
    run_id: &str,
) -> Result<DeliberationRunResult, String> {
    let selected = context
        .deliberation_contributors
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    println!(
        "THOUGHT_CONTRIBUTIONS stage=start contributors={} selected={}",
        contributors.len(),
        selected.len()
    );
    let mut tasks = Vec::new();
    let mut executed = HashSet::<String>::new();
    for contributor in contributors {
        if !selected.contains(contributor.source()) {
            continue;
        }
        executed.insert(contributor.source().to_string());
        let component_key = format!("deliberation:{}", contributor.source());
        tasks.push(async move {
            let started = Instant::now();
            let output = contributor.contribute(context).await;
            let elapsed_ms = started.elapsed().as_millis();
            (component_key, output, elapsed_ms)
        });
    }
    let outputs = futures::future::join_all(tasks).await;
    let mut combined = DeliberationContributions::default();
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
                        "contributions": _trace_payload(&output.contributions),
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
                    );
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
                            usage: None,
                            error: Some(err.clone()),
                        },
                    );
                }
                return Err(err);
            }
        };
        combined
            .intent_candidates
            .extend(output.contributions.intent_candidates);
        combined
            .constraints
            .extend(output.contributions.constraints);
        if let Some(trace) = output.trace {
            traces.push(trace);
        }
        if let Some(usage) = output.llm_usage {
            llm_usages.push(usage);
        }
    }
    let missing = selected
        .iter()
        .filter(|source| !executed.contains(**source))
        .map(|source| source.to_string())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "selected deliberation contributors are unavailable: {}",
            missing.join(", ")
        ));
    }
    println!(
        "THOUGHT_CONTRIBUTIONS stage=end intent_candidates={} constraints={} traces={}",
        combined.intent_candidates.len(),
        combined.constraints.len(),
        traces.len()
    );
    Ok(DeliberationRunResult {
        contributions: combined,
        traces,
        timings,
        llm_usages,
    })
}

fn render_decision_input(
    context: &DecisionContext,
    contributions: &DeliberationContributions,
) -> String {
    format!(
        "Context:\n{}\n\nDeliberation contributions:\n{}\n\nConstraints:\n{}\n\nAvailable actions:\n{}",
        context.context,
        format_intent_candidates(&contributions.intent_candidates),
        format_constraints(&contributions.constraints),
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

fn format_intent_candidates(candidates: &[IntentCandidate]) -> String {
    if candidates.is_empty() {
        return "none".to_string();
    }
    candidates
        .iter()
        .map(|candidate| format!("- {}: {}", candidate.source, candidate.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_constraints(constraints: &[String]) -> String {
    if constraints.is_empty() {
        return "none".to_string();
    }
    constraints
        .iter()
        .map(|constraint| format!("- {}", constraint))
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
    validate_intent_scores(&output.intent_scores).map_err(DecisionError::InvalidActionPayload)?;
    Ok(())
}

fn validate_intent_scores(scores: &[IntentScore]) -> Result<(), String> {
    for score in scores {
        if score.source.trim().is_empty() {
            return Err("intent_scores.source must not be empty".to_string());
        }
        for (field, value) in [
            ("relevance", score.relevance),
            ("specificity", score.specificity),
            ("conversational_fit", score.conversational_fit),
            ("grounding", score.grounding),
        ] {
            if !(1..=5).contains(&value) {
                return Err(format!(
                    "intent_scores.{} must be an integer from 1 to 5",
                    field
                ));
            }
        }
    }
    Ok(())
}

fn validate_action_payload(action: &Action) -> Result<(), String> {
    match (action.name.as_str(), &action.payload) {
        ("user_reply", ActionPayload::UserReply(selection)) => {
            if selection.source.trim().is_empty() {
                Err("user_reply payload.source must not be empty".to_string())
            } else {
                Ok(())
            }
        }
        ("perform_task", ActionPayload::PerformTask(payload)) => {
            if payload.task.trim().is_empty() {
                Err("perform_task payload.task must not be empty".to_string())
            } else {
                Ok(())
            }
        }
        ("user_reply", _) => Err("user_reply requires {\"source\":\"...\"} payload".to_string()),
        ("perform_task", _) => Err("perform_task requires {\"task\":\"...\"} payload".to_string()),
        _ => Ok(()),
    }
}

fn validate_focus_pragmatic_intent(intent: &FocusPragmaticIntent) -> Result<(), String> {
    if intent.target.trim().is_empty() {
        return Err("user_reply payload.target must not be empty".to_string());
    }
    Ok(())
}

fn resolve_executable_actions(
    actions: &[Action],
    contributions: &DeliberationContributions,
) -> Result<Vec<ExecutableAction>, DecisionError> {
    actions
        .iter()
        .map(|action| match &action.payload {
            ActionPayload::UserReply(selection) => {
                let candidate = contributions
                    .intent_candidates
                    .iter()
                    .find(|candidate| candidate.source == selection.source)
                    .ok_or_else(|| {
                        DecisionError::UnavailableIntentSource(selection.source.clone())
                    })?;
                let intent = parse_focus_pragmatic_candidate(candidate.text.as_str())
                    .map_err(DecisionError::InvalidIntentCandidate)?;
                Ok(ExecutableAction {
                    name: action.name.clone(),
                    payload: ExecutableActionPayload::UserReply(intent),
                })
            }
            ActionPayload::PerformTask(payload) => Ok(ExecutableAction {
                name: action.name.clone(),
                payload: ExecutableActionPayload::PerformTask(payload.clone()),
            }),
        })
        .collect()
}

fn parse_focus_pragmatic_candidate(raw: &str) -> Result<FocusPragmaticIntent, String> {
    let mut operation = None;
    let mut motive = None;
    let mut target = None;
    for part in raw.split(';') {
        let (key, value) = part
            .trim()
            .split_once('=')
            .ok_or_else(|| format!("intent candidate segment must contain '=': {}", part.trim()))?;
        let value = value.trim();
        match key.trim() {
            "operation" => operation = Some(parse_focus_operation(value)?),
            "motive" => motive = Some(parse_pragmatic_motive(value)?),
            "target" => target = Some(value.to_string()),
            other => return Err(format!("unknown intent candidate field: {}", other)),
        }
    }
    let intent = FocusPragmaticIntent {
        operation: operation.ok_or("intent candidate missing operation")?,
        motive: motive.ok_or("intent candidate missing motive")?,
        target: target.ok_or("intent candidate missing target")?,
    };
    validate_focus_pragmatic_intent(&intent)?;
    Ok(intent)
}

fn parse_focus_operation(raw: &str) -> Result<FocusOperation, String> {
    match raw {
        "paraphrase" => Ok(FocusOperation::Paraphrase),
        "switch" => Ok(FocusOperation::Switch),
        "add" => Ok(FocusOperation::Add),
        "topic_shift" => Ok(FocusOperation::TopicShift),
        _ => Err(format!("unknown focus operation: {}", raw)),
    }
}

fn parse_pragmatic_motive(raw: &str) -> Result<PragmaticMotive, String> {
    match raw {
        "affiliation" => Ok(PragmaticMotive::Affiliation),
        "self_interest" => Ok(PragmaticMotive::SelfInterest),
        "play" => Ok(PragmaticMotive::Play),
        "epistemic" => Ok(PragmaticMotive::Epistemic),
        "meta" => Ok(PragmaticMotive::Meta),
        _ => Err(format!("unknown pragmatic motive: {}", raw)),
    }
}

fn action_executor_input(
    action: &ExecutableAction,
    action_context: &ActionExecutionContext,
    prior_action_results: &[ActionResult],
) -> Result<(RuntimeActionComponentInput, String), ActionExecutionError> {
    let input = match &action.payload {
        ExecutableActionPayload::UserReply(intent) => RuntimeActionComponentInput::UserReply {
            intent: intent.clone(),
            recent_event_history: action_context.recent_event_history.clone(),
            recalled_history: action_context.recalled_history.clone(),
            latest_input: action_context.latest_input.clone(),
            prior_action_results: prior_action_results.to_vec(),
        },
        ExecutableActionPayload::PerformTask(payload) => RuntimeActionComponentInput::PerformTask {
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
    let rendered_prompt =
        serde_json::to_string(&rendered_prompt_value).map_err(|err| ActionExecutionError {
            message: err.to_string(),
        })?;
    Ok((input, rendered_prompt))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActionExecutionError {
    message: String,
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
    emit_event: Arc<dyn Fn(Event) + Send + Sync>,
    llm: Arc<dyn LlmAdapter>,
}

impl UserReplyExecutor {
    pub(crate) fn new(
        emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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
        (self.emit_event)(event);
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
            .map_err(|err| ActionExecutionError {
                message: err.to_string(),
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
            .map_err(|err| ActionExecutionError {
                message: err.to_string(),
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
    emit_event: Option<Arc<dyn Fn(Event) + Send + Sync>>,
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
        emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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
        emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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
        emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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
        emit_event: Arc<dyn Fn(Event) + Send + Sync>,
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

    pub(crate) async fn execute(
        &self,
        available_actions: &[AvailableAction],
        selected_actions: &[ExecutableAction],
        action_context: &ActionExecutionContext,
        mode: ThoughtProcessRunMode,
        emit_component_event: Option<&Arc<dyn Fn(Event) + Send + Sync>>,
        run_id: &str,
    ) -> ActionExecutionRunResult {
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
                println!(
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
                    self.emit_action_result(&result);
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
                    );
                }
                results.push(result);
                continue;
            }
            let executor = if self.fixture_effects.is_some() {
                None
            } else {
                let Some(executor) = self.executors.get(&action.name) else {
                    let error = format!("missing executor for action: {}", action.name);
                    println!(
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
                        self.emit_action_result(&result);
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
                        );
                    }
                    results.push(result);
                    continue;
                };
                Some(executor)
            };
            println!(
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
                            self.emit_action_result(&result);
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
                            );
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
                    println!("THOUGHT_ACTION stage=end name={} ok=true", action.name);
                    let result = ActionResult {
                        name: action.name.clone(),
                        ok: true,
                        output: output.output,
                        error: None,
                    };
                    if mode == ThoughtProcessRunMode::Commit {
                        self.emit_action_result(&result);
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
                        );
                    }
                    results.push(result);
                }
                Err(err) => {
                    let error = err.to_string();
                    println!(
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
                        self.emit_action_result(&result);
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
                                usage: None,
                                error: Some(error.clone()),
                            },
                        );
                    }
                    results.push(result);
                }
            }
        }
        ActionExecutionRunResult {
            action_results: results,
            timings,
            llm_usages,
        }
    }

    fn execute_fixture_effect(
        &self,
        action_index: usize,
        action: &ExecutableAction,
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
            .ok_or_else(|| ActionExecutionError {
                message: format!(
                    "isolated action experiment missing fixture action_index={action_index}"
                ),
            })?;
        if fixture.action_name != action.name {
            return Err(ActionExecutionError {
                message: format!(
                    "isolated action fixture does not match selected action_index={} selected={} fixture_action={}",
                    action_index, action.name, fixture.action_name
                ),
            });
        }
        if let Some(expected) = &fixture.expected_rendered_input {
            if !rendered_input.contains(expected) {
                return Err(ActionExecutionError {
                    message: format!(
                        "isolated action fixture input assertion failed: action_index={} expected_fragment={}",
                        action_index, expected
                    ),
                });
            }
        }
        if let Some(error) = &fixture.error {
            return Err(ActionExecutionError {
                message: error.clone(),
            });
        }
        fixture
            .output
            .clone()
            .map(|output| ActionExecutorOutput {
                output,
                llm_usage: None,
            })
            .ok_or_else(|| ActionExecutionError {
                message: format!(
                    "isolated action fixture missing output action_index={action_index}"
                ),
            })
    }

    fn emit_action_result(&self, result: &ActionResult) {
        if let Some(emit_event) = &self.emit_event {
            emit_event(action_result(
                &result.name,
                result.ok,
                &result.output,
                result.error.as_deref(),
            ));
        }
    }
}

pub(crate) fn default_available_actions() -> Vec<AvailableAction> {
    vec![
        AvailableAction {
            name: "user_reply".to_string(),
            description: "Realize a conversational response and send it to the user.".to_string(),
            payload_description: "{\"source\":\"deliberation contributor source\"}".to_string(),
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
    emit_event: &Arc<dyn Fn(Event) + Send + Sync>,
    run_id: &str,
    observation: ComponentObservation<'_>,
) {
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
    ));
}

fn component_configuration_model(configuration: &ComponentExecutionConfig) -> Option<&str> {
    match &configuration.adapter {
        ComponentAdapterConfig::Fixture { .. } => None,
        ComponentAdapterConfig::ResponseApi { model, .. } => Some(model.as_str()),
        ComponentAdapterConfig::Runtime { model, .. } => model.as_deref(),
    }
}

pub(crate) fn emit_event_blocking(state: AppState) -> Arc<dyn Fn(Event) + Send + Sync> {
    Arc::new(move |event| {
        let state = state.clone();
        tokio::task::block_in_place(|| {
            require_canonical_event_recorded(
                Handle::current().block_on(record_event(&state, event)),
            );
        });
    })
}

fn require_canonical_event_recorded<T, E>(result: Result<T, E>)
where
    E: std::fmt::Display,
{
    if let Err(error) = result {
        panic!("synchronous canonical event emission failed: {error}");
    }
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
mod tests {
    use super::*;
    use crate::application::component_experiment_service::{
        AdapterInvocationLimit, ComponentExperimentState, ExperimentAdapterConfig,
    };
    use crate::llm::{LlmError, LlmResponse};
    use std::sync::Mutex;

    #[test]
    #[should_panic(expected = "synchronous canonical event emission failed: fixture failure")]
    fn synchronous_event_emission_does_not_discard_persistence_failure() {
        require_canonical_event_recorded::<(), _>(Err("fixture failure"));
    }

    #[test]
    fn dry_run_disables_production_usage_accounting() {
        assert!(!records_production_usage(ThoughtProcessRunMode::DryRun));
        assert!(records_production_usage(ThoughtProcessRunMode::Commit));
    }

    fn isolated_cognition_snapshot() -> CognitionSnapshot {
        CognitionSnapshot {
            fixed_time_context: "<time_context>\ncurrent_time=2026-09-12 10:00:00\n</time_context>"
                .to_string(),
            recent_event_history: "2026-09-12 | user | hello".to_string(),
            latest_input: "hello".to_string(),
            symbolized_input: "a greeting".to_string(),
            concept_candidate_source: "captured".to_string(),
            concept_candidates: vec!["greeting".to_string()],
            active_concepts_and_arousal: "greeting: 0.7".to_string(),
            recalled_history: "none".to_string(),
            deliberation_contributors: vec!["curiosity".to_string()],
            available_actions: default_available_actions(),
        }
    }

    #[test]
    fn isolated_cognition_uses_only_the_explicit_snapshot() {
        let input = CognitionComponentInput {
            origin: ComponentInputOrigin::Captured {
                source_event_ids: vec!["event-1".to_string()],
            },
            snapshot: isolated_cognition_snapshot(),
        };

        let output = execute_isolated_cognition_experiment(input)
            .expect("complete snapshot must run without production capabilities");

        assert!(output
            .context
            .context
            .contains("<time_context>\ncurrent_time=2026-09-12 10:00:00"));
        assert!(output
            .context
            .context
            .contains("<symbolized_input>\na greeting"));
        assert_eq!(output.context.action_context.latest_input, "hello");
        assert_eq!(output.context.deliberation_contributors, vec!["curiosity"]);
    }

    #[test]
    fn isolated_cognition_and_runtime_composition_share_one_context_composer() {
        let snapshot = isolated_cognition_snapshot();
        let runtime_composed = compose_cognition_decision_context(snapshot.clone())
            .expect("runtime snapshot composition must be valid");
        let experiment_composed = execute_isolated_cognition_experiment(CognitionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "captured runtime-shaped cognition inputs".to_string(),
            },
            snapshot,
        })
        .expect("experiment must call the shared context composer");

        assert_eq!(experiment_composed.context, runtime_composed);
    }

    #[test]
    fn isolated_cognition_rejects_missing_fixed_snapshot_data() {
        let mut snapshot = isolated_cognition_snapshot();
        snapshot.fixed_time_context.clear();

        let error = execute_isolated_cognition_experiment(CognitionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "missing clock fixture".to_string(),
            },
            snapshot,
        })
        .expect_err("missing fixed-time snapshot must fail");

        assert_eq!(
            error,
            "cognition snapshot fixed_time_context must not be empty"
        );
    }

    #[tokio::test]
    async fn isolated_action_uses_shared_dispatch_and_prior_result_sequencing() {
        let selected = vec![
            perform_task_action("inspect captured state"),
            perform_task_action("summarize captured state"),
        ];
        let input = ActionComponentInput {
            origin: ComponentInputOrigin::Edited {
                source_record_id: "action-record-1".to_string(),
                description: "fixture-only action experiment".to_string(),
            },
            available_actions: default_available_actions(),
            selected_actions: selected,
            action_context: action_execution_context(),
            fixture_effects: vec![
                ActionEffectFixture {
                    action_index: 0,
                    action_name: "perform_task".to_string(),
                    expected_rendered_input: None,
                    output: Some("first fixture result".to_string()),
                    error: None,
                },
                ActionEffectFixture {
                    action_index: 1,
                    action_name: "perform_task".to_string(),
                    expected_rendered_input: Some("first fixture result".to_string()),
                    output: Some("second fixture result".to_string()),
                    error: None,
                },
            ],
        };

        let output = execute_isolated_action_experiment(input)
            .await
            .expect("matching fixture must run without an executor");

        assert_eq!(output.action_results.len(), 2);
        assert_eq!(output.action_results[0].output, "first fixture result");
        assert_eq!(output.action_results[1].output, "second fixture result");
    }

    #[tokio::test]
    async fn isolated_action_rejects_missing_fixture_without_fallback() {
        let error = execute_isolated_action_experiment(ActionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "missing fixture".to_string(),
            },
            available_actions: default_available_actions(),
            selected_actions: vec![ExecutableAction {
                name: "user_reply".to_string(),
                payload: ExecutableActionPayload::UserReply(FocusPragmaticIntent {
                    operation: FocusOperation::Add,
                    motive: PragmaticMotive::Play,
                    target: "greeting".to_string(),
                }),
            }],
            action_context: action_execution_context(),
            fixture_effects: Vec::new(),
        })
        .await
        .expect_err("a missing fixture must not invoke a real executor");

        assert!(error.contains("requires one fixture per selected action"));
    }

    struct StaticLlm {
        response: Result<String, String>,
        requests: Arc<Mutex<Vec<LlmRequest>>>,
    }

    #[async_trait]
    impl LlmAdapter for StaticLlm {
        async fn respond(&self, request: LlmRequest) -> Result<LlmResponse, LlmError> {
            self.requests.lock().expect("lock").push(request);
            match &self.response {
                Ok(text) => Ok(LlmResponse {
                    text: text.clone(),
                    raw: json!({}),
                    tool_calls: Vec::new(),
                    provider_calls: Vec::new(),
                    usage: None,
                    usage_stat_id: None,
                }),
                Err(err) => Err(LlmError::new(err.clone())),
            }
        }
    }

    struct ProviderObservedLlm;

    #[async_trait]
    impl LlmAdapter for ProviderObservedLlm {
        async fn respond(&self, _request: LlmRequest) -> Result<LlmResponse, LlmError> {
            Ok(LlmResponse {
                text: r#"{"actions":[],"intent_scores":[]}"#.to_string(),
                raw: json!({}),
                tool_calls: Vec::new(),
                provider_calls: vec![
                    LlmProviderCall {
                        ordinal: 1,
                        provider_response_id: Some("response-1".to_string()),
                        elapsed_ms: 3,
                        usage: Some(LlmUsage {
                            input_tokens: Some(10),
                            output_tokens: Some(2),
                            total_tokens: Some(12),
                            reasoning_tokens: None,
                            cached_input_tokens: None,
                        }),
                        usage_stat_id: Some("response-1".to_string()),
                        error: None,
                    },
                    LlmProviderCall {
                        ordinal: 2,
                        provider_response_id: Some("response-2".to_string()),
                        elapsed_ms: 5,
                        usage: Some(LlmUsage {
                            input_tokens: Some(4),
                            output_tokens: Some(6),
                            total_tokens: Some(10),
                            reasoning_tokens: None,
                            cached_input_tokens: None,
                        }),
                        usage_stat_id: Some("response-2".to_string()),
                        error: None,
                    },
                ],
                usage: Some(LlmUsage {
                    input_tokens: Some(14),
                    output_tokens: Some(8),
                    total_tokens: Some(22),
                    reasoning_tokens: None,
                    cached_input_tokens: None,
                }),
                usage_stat_id: Some("response-2".to_string()),
            })
        }
    }

    struct FailingExecutor;

    #[async_trait]
    impl ActionExecutor for FailingExecutor {
        async fn inspect(
            &self,
            _input: &str,
        ) -> Result<ActionExecutorOutput, ActionExecutionError> {
            Err(ActionExecutionError {
                message: "boom".to_string(),
            })
        }

        async fn commit(&self, _input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
            Err(ActionExecutionError {
                message: "boom".to_string(),
            })
        }
    }

    struct EchoExecutor;

    #[async_trait]
    impl ActionExecutor for EchoExecutor {
        async fn inspect(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
            Ok(ActionExecutorOutput {
                output: json!({ "input": input }).to_string(),
                llm_usage: None,
            })
        }

        async fn commit(&self, input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
            Ok(ActionExecutorOutput {
                output: format!("executed: {}", input),
                llm_usage: None,
            })
        }
    }

    struct StaticCognition {
        context: Result<DecisionContext, String>,
        seen_event_count: Arc<Mutex<Vec<usize>>>,
    }

    #[async_trait]
    impl CognitionComponent for StaticCognition {
        async fn build_decision_context(
            &self,
            input: &ThoughtProcessInput,
        ) -> Result<CognitionRunResult, String> {
            self.seen_event_count
                .lock()
                .expect("lock")
                .push(input.events.len());
            self.context.clone().map(|context| CognitionRunResult {
                context,
                timings: vec![component_timing("cognition:test", 1, true)],
            })
        }
    }

    struct StaticContributor {
        output: Result<DeliberationContributorResult, String>,
        seen_contexts: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl DeliberationContributor for StaticContributor {
        fn source(&self) -> &str {
            "curiosity"
        }

        async fn contribute(
            &self,
            context: &DecisionContext,
        ) -> Result<DeliberationContributorResult, String> {
            self.seen_contexts
                .lock()
                .expect("lock")
                .push(context.context.clone());
            self.output.clone()
        }
    }

    fn decision_context() -> DecisionContext {
        DecisionContext {
            context: "The user greeted Tsuki.".to_string(),
            available_actions: default_available_actions(),
            deliberation_contributors: vec!["curiosity".to_string()],
            action_context: action_execution_context(),
        }
    }

    fn action_execution_context() -> ActionExecutionContext {
        ActionExecutionContext {
            recent_event_history: "ts | role | message\n2026-05-17 12:00:00 | user | hi"
                .to_string(),
            recalled_history: "none".to_string(),
            latest_input: "hi".to_string(),
        }
    }

    fn empty_contributions() -> DeliberationContributions {
        DeliberationContributions::default()
    }

    fn component_test_config(limit: u32) -> ComponentExecutionConfig {
        ComponentExecutionConfig {
            adapter: ComponentAdapterConfig::ResponseApi {
                model: "test-model".to_string(),
                instructions: "test instructions".to_string(),
                temperature: None,
                max_output_tokens: None,
            },
            authorization: ComponentExecutionAuthorization::Experiment {
                paid_call_budget: PaidCallBudget {
                    unit: PaidCallBudgetUnit::LlmAdapterCall,
                    limit,
                    consumed: 0,
                },
            },
        }
    }

    fn component_experiment_fixture_config(path: &std::path::Path) -> ComponentExperimentConfig {
        ComponentExperimentConfig {
            adapter: ExperimentAdapterConfig::Fixture {
                fixture_path: path.display().to_string(),
            },
            adapter_invocation_limit: AdapterInvocationLimit { limit: 1 },
        }
    }

    fn temporary_component_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "tsuki-component-workbench-{}-{}.json",
            name,
            Uuid::new_v4()
        ))
    }

    #[tokio::test]
    async fn saved_synthetic_decision_input_runs_with_explicit_fixture_and_zero_actions() {
        let input_path = temporary_component_path("input");
        let fixture_path = temporary_component_path("fixture");
        let input = DecisionComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "offline zero-action experiment".to_string(),
            },
            context: decision_context(),
            contributions: empty_contributions(),
        };
        std::fs::write(
            &input_path,
            serde_json::to_vec(&input).expect("input must serialize"),
        )
        .expect("must write saved input");
        std::fs::write(
            &fixture_path,
            json!({
                "text": r#"{"actions":[],"intent_scores":[]}"#,
                "usage": {
                    "input_tokens": 13,
                    "output_tokens": 4,
                    "total_tokens": 17,
                    "reasoning_tokens": null,
                    "cached_input_tokens": null
                }
            })
            .to_string(),
        )
        .expect("must write fixture");

        let loaded = load_decision_component_input(&input_path).expect("must load saved input");
        let execution = execute_saved_decision_component(
            loaded,
            ComponentExecutionConfig {
                adapter: ComponentAdapterConfig::Fixture {
                    fixture_path: fixture_path.display().to_string(),
                },
                authorization: ComponentExecutionAuthorization::Experiment {
                    paid_call_budget: PaidCallBudget {
                        unit: PaidCallBudgetUnit::LlmAdapterCall,
                        limit: 0,
                        consumed: 0,
                    },
                },
            },
        )
        .await;

        assert_eq!(execution.state, ComponentExecutionState::Completed);
        assert_eq!(
            execution.output.expect("typed output").value.actions.len(),
            0
        );
        assert_eq!(execution.calls.len(), 1);
        assert_eq!(execution.calls[0].paid_units, 0);
        assert!(matches!(
            &execution.calls[0].usage,
            ComponentCallUsage::Reported {
                total_tokens: Some(17),
                ..
            }
        ));
        let _ = std::fs::remove_file(input_path);
        let _ = std::fs::remove_file(fixture_path);
    }

    #[test]
    fn inspection_renders_saved_input_without_invoking_an_adapter() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let unused_adapter = StaticLlm {
            response: Ok("must not be called".to_string()),
            requests: requests.clone(),
        };
        let input = DecisionComponentInput {
            origin: ComponentInputOrigin::Imported {
                source_record_id: "record-1".to_string(),
            },
            context: decision_context(),
            contributions: empty_contributions(),
        };

        let inspection = inspect_decision_component(input);

        assert!(inspection
            .rendered_prompt
            .contains("The user greeted Tsuki."));
        assert!(requests.lock().expect("lock").is_empty());
        drop(unused_adapter);
    }

    #[tokio::test]
    async fn exhausted_budget_stops_before_adapter_call() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let execution = execute_decision_component(
            DecisionComponentInput {
                origin: ComponentInputOrigin::Synthetic {
                    description: "zero budget".to_string(),
                },
                context: decision_context(),
                contributions: empty_contributions(),
            },
            component_test_config(0),
            Arc::new(StaticLlm {
                response: Ok(r#"{"actions":[],"intent_scores":[]}"#.to_string()),
                requests: requests.clone(),
            }),
        )
        .await;

        assert_eq!(execution.state, ComponentExecutionState::BudgetStopped);
        assert!(execution.calls.is_empty());
        assert!(requests.lock().expect("lock").is_empty());
        assert_eq!(
            execution.budget.expect("budget status").remaining,
            0,
            "an exhausted budget must remain exhausted without a call"
        );
    }

    #[tokio::test]
    async fn component_observation_preserves_provider_calls_without_spending_extra_budget() {
        let execution = execute_decision_component(
            DecisionComponentInput {
                origin: ComponentInputOrigin::Synthetic {
                    description: "provider call observation".to_string(),
                },
                context: decision_context(),
                contributions: empty_contributions(),
            },
            component_test_config(1),
            Arc::new(ProviderObservedLlm),
        )
        .await;

        assert_eq!(execution.state, ComponentExecutionState::Completed);
        assert_eq!(execution.calls.len(), 1);
        assert_eq!(execution.calls[0].paid_units, 1);
        assert_eq!(execution.calls[0].provider_calls.len(), 2);
        assert_eq!(execution.calls[0].provider_calls[0].ordinal, 1);
        assert_eq!(execution.calls[0].provider_calls[1].ordinal, 2);
        assert_eq!(execution.budget.expect("budget status").consumed, 1);
    }

    #[tokio::test]
    async fn missing_fixture_fails_without_provider_fallback() {
        let fixture_path = temporary_component_path("missing-fixture");
        let execution = execute_saved_decision_component(
            DecisionComponentInput {
                origin: ComponentInputOrigin::Imported {
                    source_record_id: "record-1".to_string(),
                },
                context: decision_context(),
                contributions: empty_contributions(),
            },
            ComponentExecutionConfig {
                adapter: ComponentAdapterConfig::Fixture {
                    fixture_path: fixture_path.display().to_string(),
                },
                authorization: ComponentExecutionAuthorization::Experiment {
                    paid_call_budget: PaidCallBudget {
                        unit: PaidCallBudgetUnit::LlmAdapterCall,
                        limit: 0,
                        consumed: 0,
                    },
                },
            },
        )
        .await;

        assert_eq!(execution.state, ComponentExecutionState::Failed);
        assert!(execution.calls.is_empty());
        assert!(matches!(
            execution.error,
            Some(ComponentExecutionFailure::Fixture { .. })
        ));
    }

    #[tokio::test]
    async fn individual_contributor_runs_without_batch_selection() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let execution = execute_contributor_component(
            ContributorComponentInput {
                origin: ComponentInputOrigin::Edited {
                    source_record_id: "record-1".to_string(),
                    description: "run only curiosity".to_string(),
                },
                contributor_name: "curiosity".to_string(),
                context: decision_context(),
                context_template: "Context: {{decision_context}}\nActions: {{available_actions}}"
                    .to_string(),
            },
            component_test_config(1),
            Arc::new(StaticLlm {
                response: Ok("operation=add; motive=play; target=moon".to_string()),
                requests: requests.clone(),
            }),
        )
        .await;

        let output = execution.output.expect("contributor output").value;
        assert_eq!(execution.state, ComponentExecutionState::Completed);
        assert_eq!(output.contributions.intent_candidates.len(), 1);
        assert_eq!(
            output.contributions.intent_candidates[0].source,
            "curiosity"
        );
        assert_eq!(
            execution.budget.expect("budget status"),
            PaidCallBudgetStatus {
                unit: PaidCallBudgetUnit::LlmAdapterCall,
                limit: 1,
                consumed: 1,
                remaining: 0,
            }
        );
        assert_eq!(requests.lock().expect("lock").len(), 1);
    }

    fn user_reply_action(target: &str) -> ExecutableAction {
        ExecutableAction {
            name: "user_reply".to_string(),
            payload: ExecutableActionPayload::UserReply(FocusPragmaticIntent {
                operation: FocusOperation::Add,
                motive: PragmaticMotive::Affiliation,
                target: target.to_string(),
            }),
        }
    }

    fn perform_task_action(task: &str) -> ExecutableAction {
        ExecutableAction {
            name: "perform_task".to_string(),
            payload: ExecutableActionPayload::PerformTask(PerformTaskPayload {
                task: task.to_string(),
            }),
        }
    }

    #[tokio::test]
    async fn decision_rejects_invalid_json_without_actions() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let service = DecisionService::new(Arc::new(StaticLlm {
            response: Ok("decision=respond reason=test".to_string()),
            requests,
        }));

        let err = service
            .decide(&decision_context(), &empty_contributions())
            .await
            .expect_err("must reject non-json");

        assert!(matches!(err, DecisionError::InvalidJson(_)));
    }

    #[tokio::test]
    async fn decision_rejects_action_not_in_available_actions() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let service = DecisionService::new(Arc::new(StaticLlm {
            response: Ok(
                r#"{"actions":[{"name":"shell_exec","payload":{"task":"date"}}],"intent_scores":[]}"#
                    .to_string(),
            ),
            requests,
        }));

        let err = service
            .decide(&decision_context(), &empty_contributions())
            .await
            .expect_err("must reject unavailable action");

        assert_eq!(
            err,
            DecisionError::UnavailableAction("shell_exec".to_string())
        );
    }

    #[tokio::test]
    async fn decision_rejects_legacy_action_input_field() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let service = DecisionService::new(Arc::new(StaticLlm {
            response: Ok(
                r#"{"actions":[{"name":"user_reply","input":"hi"}],"intent_scores":[]}"#
                    .to_string(),
            ),
            requests,
        }));

        let err = service
            .decide(&decision_context(), &empty_contributions())
            .await
            .expect_err("legacy input must be rejected");

        assert!(matches!(err, DecisionError::InvalidJson(_)));
    }

    #[tokio::test]
    async fn decision_renders_context_and_available_actions_for_llm() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let service = DecisionService::new(Arc::new(StaticLlm {
            response: Ok(
                r#"{"actions":[{"name":"user_reply","payload":{"source":"curiosity"}}],"intent_scores":[{"source":"curiosity","relevance":5,"specificity":5,"conversational_fit":5,"grounding":1}]}"#.to_string(),
            ),
            requests: requests.clone(),
        }));

        let output = service
            .decide(
                &decision_context(),
                &DeliberationContributions {
                    intent_candidates: vec![IntentCandidate {
                        source: "curiosity".to_string(),
                        text: "operation=add; motive=epistemic; target=greeting".to_string(),
                    }],
                    constraints: vec!["do not execute external tasks".to_string()],
                },
            )
            .await
            .expect("must decide");

        assert_eq!(output.actions[0].name, "user_reply");
        let requests = requests.lock().expect("lock");
        assert_eq!(requests.len(), 1);
        assert!(requests[0].input.contains("The user greeted Tsuki."));
        assert!(requests[0]
            .input
            .contains("curiosity: operation=add; motive=epistemic"));
        assert!(requests[0].input.contains("do not execute external tasks"));
        assert!(requests[0].input.contains("name: user_reply"));
        assert!(requests[0].input.contains("name: perform_task"));
    }

    #[tokio::test]
    async fn action_execution_emits_user_reply_event() {
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_executor = emitted.clone();
        let service = ActionExecutionService::with_user_reply(
            Arc::new(move |event| {
                emitted_for_executor.lock().expect("lock").push(event);
            }),
            Arc::new(StaticLlm {
                response: Ok("hello surface".to_string()),
                requests: Arc::new(Mutex::new(Vec::new())),
            }),
        );

        let results = service
            .execute(
                &default_available_actions(),
                &[user_reply_action("greeting")],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(results[0].ok);
        let emitted = emitted.lock().expect("lock");
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0].source, "assistant");
        assert_eq!(emitted[0].payload["text"], "hello surface");
        assert!(emitted[0].meta.tags.iter().any(|tag| tag == "response"));
        assert_eq!(emitted[1].source, "action_execution");
        assert_eq!(emitted[1].payload["action"], "user_reply");
        assert_eq!(emitted[1].payload["ok"], true);
        assert!(emitted[1]
            .meta
            .tags
            .iter()
            .any(|tag| tag == "action.result"));
    }

    #[tokio::test]
    async fn action_execution_rejects_unavailable_action() {
        let service = ActionExecutionService::new(HashMap::new());

        let results = service
            .execute(
                &default_available_actions(),
                &[ExecutableAction {
                    name: "shell_exec".to_string(),
                    payload: ExecutableActionPayload::PerformTask(PerformTaskPayload {
                        task: "inspect logs".to_string(),
                    }),
                }],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(!results[0].ok);
        assert_eq!(
            results[0].error.as_deref(),
            Some("unavailable action: shell_exec")
        );
    }

    #[tokio::test]
    async fn action_execution_reports_missing_executor_for_available_action() {
        let service = ActionExecutionService::new(HashMap::new());

        let results = service
            .execute(
                &default_available_actions(),
                &[perform_task_action("inspect logs")],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(!results[0].ok);
        assert_eq!(
            results[0].error.as_deref(),
            Some("missing executor for action: perform_task")
        );
    }

    #[tokio::test]
    async fn action_execution_delegates_perform_task_to_executor() {
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert("perform_task".to_string(), Arc::new(EchoExecutor));
        let service = ActionExecutionService::new(executors);

        let results = service
            .execute(
                &default_available_actions(),
                &[perform_task_action("inspect logs")],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(results[0].ok);
        assert!(results[0].output.contains("inspect logs"));
        assert!(results[0].output.contains("\"latest_input\":\"hi\""));
    }

    #[tokio::test]
    async fn action_execution_emits_component_observation_when_requested() {
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_observation = emitted.clone();
        let emit_observation: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| {
            emitted_for_observation.lock().expect("lock").push(event);
        });
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert("perform_task".to_string(), Arc::new(EchoExecutor));
        let service = ActionExecutionService::new(executors);

        let results = service
            .execute(
                &default_available_actions(),
                &[perform_task_action("inspect logs")],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                Some(&emit_observation),
                "run-1",
            )
            .await;

        assert_eq!(results.len(), 1);
        let emitted = emitted.lock().expect("lock");
        assert_eq!(emitted.len(), 1);
        let event = &emitted[0];
        assert_eq!(event.source, "thought_process");
        assert_eq!(event.modality, "state");
        assert_eq!(event.payload["run_id"], "run-1");
        assert_eq!(event.payload["component"], "action_execution:perform_task");
        assert!(event.payload["output"]["output"]
            .as_str()
            .expect("output string")
            .contains("inspect logs"));
        assert!(event.payload.get("stage").is_none());
        assert!(event.payload.get("ok").is_none());
        assert!(event.payload.get("error").is_none());
        assert!(event.meta.tags.iter().any(|tag| tag == "debug"));
        assert!(event.meta.tags.iter().any(|tag| tag == "thought_process"));
    }

    #[tokio::test]
    async fn action_execution_reports_executor_failure() {
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert("user_reply".to_string(), Arc::new(FailingExecutor));
        let service = ActionExecutionService::new(executors);

        let results = service
            .execute(
                &default_available_actions(),
                &[user_reply_action("greeting")],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(!results[0].ok);
        assert_eq!(results[0].error.as_deref(), Some("boom"));
    }

    #[tokio::test]
    async fn action_execution_dry_run_realizes_user_reply_without_emitting() {
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_executor = emitted.clone();
        let reply_requests = Arc::new(Mutex::new(Vec::new()));
        let service = ActionExecutionService::with_user_reply(
            Arc::new(move |event| {
                emitted_for_executor.lock().expect("lock").push(event);
            }),
            Arc::new(StaticLlm {
                response: Ok("hello surface".to_string()),
                requests: reply_requests.clone(),
            }),
        );

        let results = service
            .execute(
                &default_available_actions(),
                &[user_reply_action("affiliation")],
                &action_execution_context(),
                ThoughtProcessRunMode::DryRun,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(results[0].ok);
        assert_eq!(results[0].output, "hello surface");
        assert!(emitted.lock().expect("lock").is_empty());
        let reply_requests = reply_requests.lock().expect("lock");
        assert_eq!(reply_requests.len(), 1);
        assert!(reply_requests[0].input.contains("\"recent_event_history\""));
        assert!(reply_requests[0].input.contains("\"latest_input\":\"hi\""));
        assert!(reply_requests[0].input.contains("\"intent\""));
        assert!(reply_requests[0]
            .input
            .contains("\"prior_action_results\":[]"));
    }

    #[tokio::test]
    async fn action_execution_dry_run_inspects_perform_task_without_calling_llm() {
        let task_requests = Arc::new(Mutex::new(Vec::new()));
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert(
            "perform_task".to_string(),
            Arc::new(PerformTaskExecutor::new(Arc::new(StaticLlm {
                response: Ok("done".to_string()),
                requests: task_requests.clone(),
            }))),
        );
        let service = ActionExecutionService::new(executors);

        let results = service
            .execute(
                &default_available_actions(),
                &[perform_task_action("inspect logs")],
                &action_execution_context(),
                ThoughtProcessRunMode::DryRun,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 1);
        assert!(results[0].ok);
        assert!(results[0].output.contains("llm_mediated_task"));
        assert!(results[0].output.contains("tools_available_in_commit"));
        assert!(results[0]
            .output
            .contains("\\\"latest_input\\\":\\\"hi\\\""));
        assert!(task_requests.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn action_execution_passes_prior_results_to_later_user_reply() {
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_reply = emitted.clone();
        let reply_requests = Arc::new(Mutex::new(Vec::new()));
        let mut executors = HashMap::<String, Arc<dyn ActionExecutor>>::new();
        executors.insert("perform_task".to_string(), Arc::new(EchoExecutor));
        executors.insert(
            "user_reply".to_string(),
            Arc::new(UserReplyExecutor::new(
                Arc::new(move |event| {
                    emitted_for_reply.lock().expect("lock").push(event);
                }),
                Arc::new(StaticLlm {
                    response: Ok("task result surfaced".to_string()),
                    requests: reply_requests.clone(),
                }),
            )),
        );
        let service = ActionExecutionService::new(executors);

        let results = service
            .execute(
                &default_available_actions(),
                &[
                    perform_task_action("inspect logs"),
                    user_reply_action("report task result"),
                ],
                &action_execution_context(),
                ThoughtProcessRunMode::Commit,
                None,
                "test-run",
            )
            .await;

        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| result.ok));
        let reply_requests = reply_requests.lock().expect("lock");
        assert_eq!(reply_requests.len(), 1);
        assert!(reply_requests[0].input.contains("\"prior_action_results\""));
        assert!(reply_requests[0]
            .input
            .contains("\"name\":\"perform_task\""));
        assert!(reply_requests[0].input.contains("executed:"));
        let emitted = emitted.lock().expect("lock");
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].source, "assistant");
        assert_eq!(emitted[0].payload["text"], "task result surfaced");
    }

    #[tokio::test]
    async fn thought_process_runs_cognition_decision_and_execution() {
        let seen_event_count = Arc::new(Mutex::new(Vec::new()));
        let expected_context = decision_context();
        let cognition = Arc::new(StaticCognition {
            context: Ok(expected_context.clone()),
            seen_event_count: seen_event_count.clone(),
        });
        let decision_requests = Arc::new(Mutex::new(Vec::new()));
        let decision_configuration = ComponentExecutionConfig {
            adapter: ComponentAdapterConfig::Runtime {
                model: Some("decision-model".to_string()),
                temperature: Some(0.25),
                max_output_tokens: Some(256),
            },
            authorization: ComponentExecutionAuthorization::Runtime,
        };
        let decision = DecisionService::with_execution_config(
            Arc::new(StaticLlm {
                response: Ok(
                    r#"{"actions":[{"name":"user_reply","payload":{"source":"curiosity"}}],"intent_scores":[{"source":"curiosity","relevance":5,"specificity":5,"conversational_fit":5,"grounding":1}]}"#
                        .to_string(),
                ),
                requests: decision_requests,
            }),
            decision_configuration.clone(),
        );
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_executor = emitted.clone();
        let actions = ActionExecutionService::with_user_reply(
            Arc::new(move |event| {
                emitted_for_executor.lock().expect("lock").push(event);
            }),
            Arc::new(StaticLlm {
                response: Ok("hi surface".to_string()),
                requests: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        let contributor_contexts = Arc::new(Mutex::new(Vec::new()));
        let contributor_configuration = ComponentExecutionConfig {
            adapter: ComponentAdapterConfig::Runtime {
                model: Some("contributor-model".to_string()),
                temperature: None,
                max_output_tokens: Some(128),
            },
            authorization: ComponentExecutionAuthorization::Runtime,
        };
        let contributor_input = ContributorComponentInput {
            origin: ComponentInputOrigin::Runtime,
            contributor_name: "curiosity".to_string(),
            context: expected_context.clone(),
            context_template: "Context={{decision_context}} Actions={{available_actions}}"
                .to_string(),
        };
        let contributor_prompt = render_contributor_input(
            &contributor_input.context_template,
            &contributor_input.context,
        );
        let contributor = Arc::new(StaticContributor {
            output: Ok(DeliberationContributorResult {
                contributions: DeliberationContributions {
                    intent_candidates: vec![IntentCandidate {
                        source: "curiosity".to_string(),
                        text: "operation=add; motive=affiliation; target=greeting".to_string(),
                    }],
                    constraints: Vec::new(),
                },
                trace: Some(ComponentTrace {
                    source: "curiosity".to_string(),
                    payload: json!({"prompt": "rendered"}),
                }),
                llm_usage: None,
                input: Some(contributor_input.clone()),
                rendered_prompt: Some(contributor_prompt.clone()),
                configuration: Some(contributor_configuration.clone()),
            }),
            seen_contexts: contributor_contexts.clone(),
        });
        let observations = Arc::new(Mutex::new(Vec::<Event>::new()));
        let observations_for_emitter = observations.clone();
        let service = ThoughtProcessService::new(cognition, vec![contributor], decision, actions)
            .with_component_event_emitter(Arc::new(move |event| {
                observations_for_emitter.lock().expect("lock").push(event);
            }));
        let input = ThoughtProcessInput {
            events: vec![crate::event::contracts::input_text("user", "message", "hi")],
        };

        let result = service.run(&input).await.expect("must run thought process");

        assert_eq!(*seen_event_count.lock().expect("lock"), vec![1]);
        assert_eq!(result.decision_output.intent_scores.len(), 1);
        assert_eq!(result.deliberation_contributions.intent_candidates.len(), 1);
        assert_eq!(
            *contributor_contexts.lock().expect("lock"),
            vec!["The user greeted Tsuki.".to_string()]
        );
        assert_eq!(result.action_results.len(), 1);
        assert!(result.action_results[0].ok);
        assert_eq!(result.trace.deliberation.len(), 1);
        assert_eq!(result.trace.deliberation[0].source, "curiosity");
        assert!(result
            .trace
            .timings
            .iter()
            .any(|timing| timing.component_key == "cognition:test"));
        assert_eq!(emitted.lock().expect("lock").len(), 2);

        let observations = observations.lock().expect("lock");
        let contributor_observation = observations
            .iter()
            .find(|event| event.payload["component"] == "deliberation:curiosity")
            .expect("contributor observation");
        assert_eq!(
            serde_json::from_value::<ContributorComponentInput>(
                contributor_observation.payload["input"].clone()
            )
            .expect("typed contributor input"),
            contributor_input
        );
        assert_eq!(
            contributor_observation.payload["rendered_prompt"],
            contributor_prompt
        );
        assert_eq!(
            contributor_observation.payload["model"],
            "contributor-model"
        );
        assert_eq!(
            contributor_observation.payload["settings"],
            serde_json::to_value(contributor_configuration).expect("contributor settings")
        );

        let decision_observation = observations
            .iter()
            .find(|event| event.payload["component"] == "decision")
            .expect("decision observation");
        let observed_decision_input = serde_json::from_value::<DecisionComponentInput>(
            decision_observation.payload["input"].clone(),
        )
        .expect("typed decision input");
        assert_eq!(
            observed_decision_input.origin,
            ComponentInputOrigin::Runtime
        );
        assert_eq!(observed_decision_input.context, expected_context);
        assert_eq!(
            decision_observation.payload["rendered_prompt"],
            render_decision_input(
                &observed_decision_input.context,
                &observed_decision_input.contributions
            )
        );
        assert_eq!(decision_observation.payload["model"], "decision-model");
        assert_eq!(
            decision_observation.payload["settings"],
            serde_json::to_value(decision_configuration).expect("decision settings")
        );

        let action_observation = observations
            .iter()
            .find(|event| event.payload["component"] == "action_execution:user_reply")
            .expect("action observation");
        serde_json::from_value::<RuntimeActionComponentInput>(
            action_observation.payload["input"].clone(),
        )
        .expect("typed action input");
    }

    #[tokio::test]
    async fn thought_process_stops_before_execution_when_decision_fails() {
        let seen_event_count = Arc::new(Mutex::new(Vec::new()));
        let cognition = Arc::new(StaticCognition {
            context: Ok(DecisionContext {
                deliberation_contributors: Vec::new(),
                ..decision_context()
            }),
            seen_event_count,
        });
        let decision = DecisionService::new(Arc::new(StaticLlm {
            response: Ok("not json".to_string()),
            requests: Arc::new(Mutex::new(Vec::new())),
        }));
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_executor = emitted.clone();
        let actions = ActionExecutionService::with_user_reply(
            Arc::new(move |event| {
                emitted_for_executor.lock().expect("lock").push(event);
            }),
            Arc::new(StaticLlm {
                response: Ok("hi surface".to_string()),
                requests: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        let service = ThoughtProcessService::new(cognition, Vec::new(), decision, actions);
        let input = ThoughtProcessInput { events: Vec::new() };

        let err = service
            .run(&input)
            .await
            .expect_err("decision failure must stop process");

        assert!(matches!(
            err,
            ThoughtProcessError::Decision(DecisionError::InvalidJson(_))
        ));
        assert!(emitted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn thought_process_stops_before_decision_when_contributor_fails() {
        let cognition = Arc::new(StaticCognition {
            context: Ok(decision_context()),
            seen_event_count: Arc::new(Mutex::new(Vec::new())),
        });
        let decision_requests = Arc::new(Mutex::new(Vec::new()));
        let decision = DecisionService::new(Arc::new(StaticLlm {
            response: Ok(
                r#"{"actions":[{"name":"user_reply","payload":{"source":"curiosity"}}],"intent_scores":[{"source":"curiosity","relevance":5,"specificity":5,"conversational_fit":5,"grounding":1}]}"#
                    .to_string(),
            ),
            requests: decision_requests.clone(),
        }));
        let contributor = Arc::new(StaticContributor {
            output: Err("cannot contribute".to_string()),
            seen_contexts: Arc::new(Mutex::new(Vec::new())),
        });
        let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
        let emitted_for_executor = emitted.clone();
        let actions = ActionExecutionService::with_user_reply(
            Arc::new(move |event| {
                emitted_for_executor.lock().expect("lock").push(event);
            }),
            Arc::new(StaticLlm {
                response: Ok("hi surface".to_string()),
                requests: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        let service = ThoughtProcessService::new(cognition, vec![contributor], decision, actions);
        let input = ThoughtProcessInput { events: Vec::new() };

        let err = service
            .run(&input)
            .await
            .expect_err("contributor failure must stop process");

        assert!(matches!(err, ThoughtProcessError::Deliberation(_)));
        assert!(decision_requests.lock().expect("lock").is_empty());
        assert!(emitted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn saved_decision_experiment_preserves_origin_and_runs_fixture_without_provider() {
        let input_path = temporary_component_path("experiment-saved-decision-input");
        let fixture_path = temporary_component_path("experiment-saved-decision-fixture");
        let saved_input = DecisionComponentInput {
            origin: ComponentInputOrigin::Edited {
                source_record_id: "decision-record-1".to_string(),
                description: "test saved decision".to_string(),
            },
            context: decision_context(),
            contributions: empty_contributions(),
        };
        std::fs::write(
            &input_path,
            serde_json::to_vec(&saved_input).expect("saved input must serialize"),
        )
        .expect("saved input must be written");
        std::fs::write(
            &fixture_path,
            json!({ "text": r#"{"actions":[],"intent_scores":[]}"# }).to_string(),
        )
        .expect("fixture must be written");

        let loaded = load_decision_component_input(&input_path).expect("saved input must load");
        let inspection =
            inspect_saved_decision_experiment(loaded.clone()).expect("inspection must validate");
        assert_eq!(inspection.input.origin, saved_input.origin);
        assert!(inspection
            .rendered_prompt
            .contains("The user greeted Tsuki."));
        let execution = execute_saved_decision_experiment(
            loaded,
            component_experiment_fixture_config(&fixture_path),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Completed);
        assert_eq!(execution.input.origin, saved_input.origin);
        assert_eq!(execution.output.expect("decision output").actions.len(), 0);
        assert_eq!(execution.calls.len(), 1);
        assert!(execution.calls[0].provider_calls.is_empty());
        assert!(execution.provider_request_budget.is_none());
        let _ = std::fs::remove_file(input_path);
        let _ = std::fs::remove_file(fixture_path);
    }

    #[tokio::test]
    async fn individual_contributor_experiment_runs_exactly_the_named_contributor() {
        let fixture_path = temporary_component_path("experiment-contributor-fixture");
        std::fs::write(
            &fixture_path,
            json!({ "text": "notice playful greeting" }).to_string(),
        )
        .expect("fixture must be written");
        let input = ContributorComponentInput {
            origin: ComponentInputOrigin::Synthetic {
                description: "run only curiosity".to_string(),
            },
            contributor_name: "curiosity".to_string(),
            context: DecisionContext {
                deliberation_contributors: vec!["curiosity".to_string(), "caution".to_string()],
                ..decision_context()
            },
            context_template: "Context: {{decision_context}}".to_string(),
        };
        let inspection = inspect_contributor_component(input.clone()).expect("must inspect");
        assert_eq!(inspection.input.origin, input.origin);
        let execution = execute_saved_contributor_experiment(
            input,
            component_experiment_fixture_config(&fixture_path),
        )
        .await;

        assert_eq!(execution.state, ComponentExperimentState::Completed);
        assert_eq!(execution.component, "deliberation:curiosity");
        assert_eq!(execution.calls.len(), 1);
        let output = execution.output.expect("contributor output");
        assert_eq!(output.contributions.intent_candidates.len(), 1);
        assert_eq!(
            output.contributions.intent_candidates[0].source,
            "curiosity"
        );
        assert!(execution.provider_request_budget.is_none());
        let _ = std::fs::remove_file(fixture_path);
    }
}
