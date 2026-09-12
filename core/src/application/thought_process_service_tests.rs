use super::*;
use crate::application::component_experiment_service::{
    AdapterInvocationLimit, ComponentExperimentState, ComponentMemoryChange,
    ComponentMemoryChangeStatus, ExperimentAdapterConfig,
};
use crate::llm::{LlmError, LlmResponse};
use std::sync::Mutex;

type RecordedRequests = Arc<Mutex<Vec<LlmRequest>>>;

fn tracked_llm(text: &str) -> (Arc<dyn LlmAdapter>, RecordedRequests) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    (
        Arc::new(StaticLlm {
            response: Ok(text.into()),
            requests: requests.clone(),
        }),
        requests,
    )
}

fn two_reply_decision() -> String {
    serde_json::to_string(&DecisionOutput {
        actions: vec![user_reply_action("first"), user_reply_action("second")],
        reason: "exercise sequential action boundaries".into(),
    })
    .unwrap()
}

fn fixture_cognition() -> Arc<dyn CognitionComponent> {
    Arc::new(StaticCognition {
        context: Ok(decision_context()),
        seen_event_count: Arc::new(Mutex::new(Vec::new())),
    })
}

#[tokio::test]
async fn failed_component_observation_stops_every_dependent_paid_stage() {
    for stage in [
        "cognition",
        "deliberation:curiosity",
        "decision",
        "action_execution:user_reply",
    ] {
        let (contributor_llm, contributor_requests) = tracked_llm("notice a playful greeting");
        let (decision_llm, decision_requests) = tracked_llm(&two_reply_decision());
        let (action_llm, action_requests) = tracked_llm("realized reply");
        let contributor = Arc::new(PromptDeliberationContributor::new(
            "curiosity",
            contributor_llm,
            "{{decision_context}}",
            ComponentExecutionConfig::runtime(),
        ));
        let service = ThoughtProcessService::new(
            fixture_cognition(),
            vec![contributor],
            DecisionService::new(decision_llm),
            ActionExecutionService::with_user_reply(Arc::new(|_| Ok(())), action_llm),
        )
        .with_component_event_emitter(Arc::new(move |event| {
            if event.payload["component"] == stage {
                Err(format!("cannot persist {stage}"))
            } else {
                Ok(())
            }
        }));
        let failure = service
            .run(&ThoughtProcessInput { events: Vec::new() })
            .await
            .unwrap_err();
        if stage.starts_with("action_execution:") {
            assert!(matches!(failure, ThoughtProcessError::Action(_)));
        } else {
            assert!(matches!(failure, ThoughtProcessError::Emission(_)));
        }
        assert_eq!(
            contributor_requests.lock().unwrap().len(),
            usize::from(stage != "cognition"),
            "{stage}"
        );
        assert_eq!(
            decision_requests.lock().unwrap().len(),
            usize::from(matches!(stage, "decision" | "action_execution:user_reply")),
            "{stage}"
        );
        assert_eq!(
            action_requests.lock().unwrap().len(),
            usize::from(stage == "action_execution:user_reply"),
            "{stage}"
        );
    }
}

#[tokio::test]
async fn canonical_response_or_action_result_failure_prevents_the_next_paid_action() {
    for failed_source in ["assistant", "action_execution"] {
        let (decision_llm, _) = tracked_llm(&two_reply_decision());
        let (action_llm, requests) = tracked_llm("realized before persistence failure");
        let service = ThoughtProcessService::new(
            fixture_cognition(),
            Vec::new(),
            DecisionService::new(decision_llm),
            ActionExecutionService::with_user_reply(
                Arc::new(move |event| {
                    if event.source == failed_source {
                        Err("canonical store unavailable".into())
                    } else {
                        Ok(())
                    }
                }),
                action_llm,
            ),
        );
        let failure = service
            .run(&ThoughtProcessInput { events: Vec::new() })
            .await
            .unwrap_err();
        assert!(matches!(failure, ThoughtProcessError::Action(_)));
        assert_eq!(requests.lock().unwrap().len(), 1, "{failed_source}");
    }
}

struct ObservedCognitionFailure(CognitionFailure);

#[async_trait]
impl CognitionComponent for ObservedCognitionFailure {
    async fn build_decision_context(
        &self,
        _: &ThoughtProcessInput,
    ) -> Result<CognitionRunResult, CognitionFailure> {
        Err(self.0.clone())
    }
}

#[tokio::test]
async fn cognition_failure_preserves_exact_snapshot_and_memory_before_stopping_llms() {
    let captured = CognitionComponentInput {
        origin: ComponentInputOrigin::Runtime,
        event_history: vec![crate::event::contracts::input_text(
            "user", "message", "hello",
        )],
        snapshot: isolated_cognition_snapshot(),
    };
    let reads = ComponentMemoryObservations {
        reads: vec![ComponentMemoryRead {
            kind: "conversation_recall".into(),
            input: json!({"query":"hello"}),
            output: None,
            error: Some("recall unavailable".into()),
        }],
    };
    let changes = ComponentMemoryChanges {
        changes: vec![ComponentMemoryChange {
            kind: "recall_query".into(),
            input: json!({"seeds":["greeting"]}),
            status: ComponentMemoryChangeStatus::Failure {
                error: "graph unavailable".into(),
            },
        }],
    };
    let (decision_llm, requests) = tracked_llm(&two_reply_decision());
    let observed = Arc::new(Mutex::new(Vec::<Event>::new()));
    let captured_events = observed.clone();
    let cognition = Arc::new(ObservedCognitionFailure(CognitionFailure::new(
        "memory capability failed",
        captured.clone(),
        reads.clone(),
        changes.clone(),
        vec![component_timing("cognition:conversation_recall", 12, false)],
    )));
    let service = ThoughtProcessService::new(
        cognition,
        Vec::new(),
        DecisionService::new(decision_llm),
        ActionExecutionService::new(HashMap::new()),
    )
    .with_component_event_emitter(Arc::new(move |event| {
        captured_events.lock().unwrap().push(event);
        Ok(())
    }));
    assert!(matches!(
        service
            .run(&ThoughtProcessInput { events: Vec::new() })
            .await,
        Err(ThoughtProcessError::Cognition(_))
    ));
    assert!(requests.lock().unwrap().is_empty());
    let observed = observed.lock().unwrap();
    assert_eq!(observed.len(), 1);
    assert_eq!(
        observed[0].payload["input"],
        serde_json::to_value(captured).unwrap()
    );
    assert_eq!(
        observed[0].payload["memory_observations"],
        serde_json::to_value(reads).unwrap()
    );
    assert_eq!(
        observed[0].payload["memory_changes"],
        serde_json::to_value(changes).unwrap()
    );
    assert_eq!(observed[0].payload["error"], "memory capability failed");
}

struct PaidFailureLlm;

#[async_trait]
impl LlmAdapter for PaidFailureLlm {
    async fn respond(&self, _: LlmRequest) -> Result<LlmResponse, LlmError> {
        Err(LlmError::with_provider_calls(
            "provider timeout",
            vec![LlmProviderCall {
                ordinal: 1,
                provider_response_id: None,
                elapsed_ms: 7,
                usage: None,
                usage_stat_id: None,
                error: Some("provider timeout".into()),
            }],
        ))
    }
}

#[tokio::test]
async fn failed_paid_calls_remain_in_each_component_observation_with_unknown_usage() {
    for stage in [
        "deliberation:curiosity",
        "decision",
        "action_execution:user_reply",
    ] {
        let (contributor_llm, _) = tracked_llm("notice a greeting");
        let (decision_llm, _) = tracked_llm(&two_reply_decision());
        let (action_llm, _) = tracked_llm("realized reply");
        let failed: Arc<dyn LlmAdapter> = Arc::new(PaidFailureLlm);
        let observed = Arc::new(Mutex::new(Vec::<Event>::new()));
        let captured_events = observed.clone();
        let service = ThoughtProcessService::new(
            fixture_cognition(),
            vec![Arc::new(PromptDeliberationContributor::new(
                "curiosity",
                if stage == "deliberation:curiosity" {
                    failed.clone()
                } else {
                    contributor_llm
                },
                "{{decision_context}}",
                ComponentExecutionConfig::runtime(),
            ))],
            DecisionService::new(if stage == "decision" {
                failed.clone()
            } else {
                decision_llm
            }),
            ActionExecutionService::with_user_reply(
                Arc::new(|_| Ok(())),
                if stage == "action_execution:user_reply" {
                    failed
                } else {
                    action_llm
                },
            ),
        )
        .with_component_event_emitter(Arc::new(move |event| {
            captured_events.lock().unwrap().push(event);
            Ok(())
        }));
        let _outcome = service
            .run(&ThoughtProcessInput { events: Vec::new() })
            .await;
        let observed = observed.lock().unwrap();
        let event = observed
            .iter()
            .find(|event| event.payload["component"] == stage)
            .unwrap();
        assert!(event.payload["error"]
            .as_str()
            .unwrap()
            .contains("provider timeout"));
        assert!(event.payload["usage"]["total_tokens"].is_null());
        let calls = event.payload["usage"]["provider_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1, "{stage}");
        assert_eq!(calls[0]["error"], "provider timeout");
        assert_eq!(calls[0]["elapsed_ms"], 7);
        assert!(calls[0]["usage"].is_null());
    }
}

#[test]
fn dry_run_disables_production_usage_accounting() {
    assert!(!records_production_usage(ThoughtProcessRunMode::DryRun));
    assert!(records_production_usage(ThoughtProcessRunMode::Commit));
}

#[test]
fn shipped_decision_instructions_match_the_typed_action_contract() {
    let config: crate::config::Config = toml::from_str(include_str!("../../config.toml")).unwrap();
    let instructions = &config
        .internal_prompts
        .decision_action_planning_instructions;
    assert!(instructions.contains("exactly actions and reason"));
    assert!(instructions.contains("operation, motive, target, and aim"));
    assert!(!instructions.contains("keep its payload as {\"source\""));
}

#[test]
fn omitted_actions_are_not_reinterpreted_as_intentional_silence() {
    assert!(serde_json::from_value::<DecisionOutput>(json!({"reason":"no action"})).is_err());
    assert!(
        serde_json::from_value::<DecisionOutput>(json!({"actions":[],"reason":"no action"}))
            .is_ok()
    );
    let mut context = serde_json::to_value(decision_context()).unwrap();
    context["deliberation_contributors"] = json!(["curiosity"]);
    assert!(serde_json::from_value::<DecisionContext>(context).is_err());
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

        available_actions: default_available_actions(),
    }
}

#[test]
fn isolated_cognition_uses_only_the_explicit_snapshot() {
    let input = CognitionComponentInput {
        origin: ComponentInputOrigin::Captured {
            source_event_ids: vec!["event-1".to_string()],
        },
        event_history: Vec::new(),
        snapshot: isolated_cognition_snapshot(),
    };

    let output = execute_isolated_cognition_experiment(input)
        .output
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
        event_history: Vec::new(),
        snapshot,
    })
    .output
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
        event_history: Vec::new(),
        snapshot,
    })
    .error
    .expect("missing fixed-time snapshot must fail")
    .message();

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
        .output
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
        selected_actions: vec![Action {
            name: "user_reply".to_string(),
            payload: ActionPayload::UserReply(FocusPragmaticIntent {
                operation: FocusOperation::Add,
                motive: PragmaticMotive::Play,
                target: "greeting".to_string(),
                aim: "invite playful conversation".to_string(),
            }),
        }],
        action_context: action_execution_context(),
        fixture_effects: Vec::new(),
    })
    .await
    .error
    .expect("a missing fixture must not invoke a real executor")
    .message();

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
            text: r#"{"actions":[],"reason":"fixture decision"}"#.to_string(),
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
    async fn inspect(&self, _input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        Err(ActionExecutionError {
            message: "boom".to_string(),
            llm_usage: None,
            emission_failed: false,
        })
    }

    async fn commit(&self, _input: &str) -> Result<ActionExecutorOutput, ActionExecutionError> {
        Err(ActionExecutionError {
            message: "boom".to_string(),
            llm_usage: None,
            emission_failed: false,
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
    ) -> Result<CognitionRunResult, CognitionFailure> {
        self.seen_event_count
            .lock()
            .expect("lock")
            .push(input.events.len());
        let captured = CognitionComponentInput {
            origin: ComponentInputOrigin::Runtime,
            event_history: input.events.clone(),
            snapshot: isolated_cognition_snapshot(),
        };
        self.context
            .clone()
            .map(|context| CognitionRunResult {
                input: captured.clone(),
                context,
                memory_observations: ComponentMemoryObservations::default(),
                memory_changes: ComponentMemoryChanges::default(),
                timings: vec![component_timing("cognition:test", 1, true)],
            })
            .map_err(|message| {
                CognitionFailure::new(
                    message,
                    captured,
                    ComponentMemoryObservations::default(),
                    ComponentMemoryChanges::default(),
                    Vec::new(),
                )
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
    ) -> Result<DeliberationContributorResult, DeliberationContributorFailure> {
        self.seen_contexts
            .lock()
            .expect("lock")
            .push(context.context.clone());
        self.output
            .clone()
            .map_err(|error| DeliberationContributorFailure::new(error, None))
    }
}

fn decision_context() -> DecisionContext {
    DecisionContext {
        context: "The user greeted Tsuki.".to_string(),
        available_actions: default_available_actions(),

        action_context: action_execution_context(),
    }
}

fn action_execution_context() -> ActionExecutionContext {
    ActionExecutionContext {
        recent_event_history: "ts | role | message\n2026-05-17 12:00:00 | user | hi".to_string(),
        recalled_history: "none".to_string(),
        latest_input: "hi".to_string(),
    }
}

fn empty_contributions() -> DeliberationOutput {
    DeliberationOutput::default()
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
            response: serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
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
            "text": r#"{"actions":[],"reason":"fixture decision"}"#,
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
                response: serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap())
                    .unwrap(),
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
            response: Ok(r#"{"actions":[],"reason":"fixture decision"}"#.to_string()),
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

#[test]
fn legacy_fixture_path_is_not_a_component_adapter_contract() {
    assert!(serde_json::from_value::<ComponentAdapterConfig>(
        json!({"kind":"fixture", "fixture_path":"/not-read"})
    )
    .is_err());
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

    assert_eq!(output.source, "curiosity");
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

fn user_reply_action(target: &str) -> Action {
    Action {
        name: "user_reply".to_string(),
        payload: ActionPayload::UserReply(FocusPragmaticIntent {
            operation: FocusOperation::Add,
            motive: PragmaticMotive::Affiliation,
            target: target.to_string(),
            aim: "invite playful conversation".to_string(),
        }),
    }
}

fn perform_task_action(task: &str) -> Action {
    Action {
        name: "perform_task".to_string(),
        payload: ActionPayload::PerformTask(PerformTaskPayload {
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

    assert!(matches!(err.error, DecisionError::InvalidJson(_)));
}

#[tokio::test]
async fn decision_rejects_action_not_in_available_actions() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let service = DecisionService::new(Arc::new(StaticLlm {
        response: Ok(
            r#"{"actions":[{"name":"shell_exec","payload":{"task":"date"}}],"reason":"fixture decision"}"#
                .to_string(),
        ),
        requests,
    }));

    let err = service
        .decide(&decision_context(), &empty_contributions())
        .await
        .expect_err("must reject unavailable action");

    assert_eq!(
        err.error,
        DecisionError::UnavailableAction("shell_exec".to_string())
    );
}

#[tokio::test]
async fn decision_rejects_legacy_action_input_field() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let service = DecisionService::new(Arc::new(StaticLlm {
        response: Ok(
            r#"{"actions":[{"name":"user_reply","input":"hi"}],"reason":"fixture decision"}"#
                .to_string(),
        ),
        requests,
    }));

    let err = service
        .decide(&decision_context(), &empty_contributions())
        .await
        .expect_err("legacy input must be rejected");

    assert!(matches!(err.error, DecisionError::InvalidJson(_)));
}

#[tokio::test]
async fn decision_renders_context_and_available_actions_for_llm() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let service = DecisionService::new(Arc::new(StaticLlm {
        response: Ok(
            r#"{"actions":[{"name":"user_reply","payload":{"operation":"add","motive":"affiliation","target":"greeting","aim":"continue playful conversation"}}],"reason":"fixture decision"}"#.to_string(),
        ),
        requests: requests.clone(),
    }));

    let output = service
        .decide(
            &decision_context(),
            &DeliberationOutput {
                contributions: vec![DeliberationContribution {
                    source: "curiosity".to_string(),
                    text: "operation=add; motive=epistemic; target=greeting".to_string(),
                }],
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
            Ok(())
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
        .await
        .unwrap();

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
            &[Action {
                name: "shell_exec".to_string(),
                payload: ActionPayload::PerformTask(PerformTaskPayload {
                    task: "inspect logs".to_string(),
                }),
            }],
            &action_execution_context(),
            ThoughtProcessRunMode::Commit,
            None,
            "test-run",
        )
        .await
        .unwrap();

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
        .await
        .unwrap();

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
        .await
        .unwrap();

    assert_eq!(results.len(), 1);
    assert!(results[0].ok);
    assert!(results[0].output.contains("inspect logs"));
    assert!(results[0].output.contains("\"latest_input\":\"hi\""));
}

#[tokio::test]
async fn action_execution_emits_component_observation_when_requested() {
    let emitted = Arc::new(Mutex::new(Vec::<Event>::new()));
    let emitted_for_observation = emitted.clone();
    let emit_observation: Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync> =
        Arc::new(move |event| {
            emitted_for_observation.lock().expect("lock").push(event);
            Ok(())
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
        .await
        .unwrap();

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
        .await
        .unwrap();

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
            Ok(())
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
        .await
        .unwrap();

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
        .await
        .unwrap();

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
                Ok(())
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
        .await
        .unwrap();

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
                r#"{"actions":[{"name":"user_reply","payload":{"operation":"add","motive":"affiliation","target":"greeting","aim":"continue playful conversation"}}],"reason":"fixture decision"}"#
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
            Ok(())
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
        context_template: "Context={{decision_context}} Actions={{available_actions}}".to_string(),
    };
    let contributor_prompt = render_contributor_input(
        &contributor_input.context_template,
        &contributor_input.context,
    );
    let contributor = Arc::new(StaticContributor {
        output: Ok(DeliberationContributorResult {
            contribution: DeliberationContribution {
                source: "curiosity".to_string(),
                text: "operation=add; motive=affiliation; target=greeting".to_string(),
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
            Ok(())
        }));
    let input = ThoughtProcessInput {
        events: vec![crate::event::contracts::input_text("user", "message", "hi")],
    };

    let result = service.run(&input).await.expect("must run thought process");

    assert_eq!(*seen_event_count.lock().expect("lock"), vec![1]);
    assert_eq!(result.decision_output.reason, "fixture decision");
    assert_eq!(result.deliberation_output.contributions.len(), 1);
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
            Ok(())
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
            r#"{"actions":[{"name":"user_reply","payload":{"operation":"add","motive":"affiliation","target":"greeting","aim":"continue playful conversation"}}],"reason":"fixture decision"}"#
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
            Ok(())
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
        json!({ "text": r#"{"actions":[],"reason":"fixture decision"}"# }).to_string(),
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

    assert_eq!(output.source, "curiosity");
    assert!(execution.provider_request_budget.is_none());
    let _ = std::fs::remove_file(fixture_path);
}
