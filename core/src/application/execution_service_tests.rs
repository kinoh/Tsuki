use super::*;

use async_trait::async_trait;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

use crate::application::thought_process_service::BasicThoughtProcessConfig;
use crate::config::DbConfig;
use crate::db::Db;
use crate::event::rehydrate_event;
use crate::execution_store::{
    ComponentCallOutcome, ComponentCallStatus, EventReferenceKind, ExecutionMode, ExecutionStatus,
    ExecutionTerminalOutcome, NewExecution, PaidCallKind,
};
use crate::multimodal_embedding::{EmbeddingProviderObservation, EmbeddingRequestScope};
use crate::provider_request_budget::{ProviderRequestBudget, ProviderRequestBudgetDeclaration};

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
        let db = Db::connect(&config)
            .await
            .expect("open isolated runtime execution test db");
        Self {
            store: ExecutionStore::new(db.clone()),
            db,
            directory,
        }
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.directory) {
            if error.kind() != std::io::ErrorKind::NotFound {
                panic!(
                    "failed to remove isolated runtime execution test directory {}: {error}",
                    self.directory.display()
                );
            }
        }
    }
}

#[derive(Debug, Clone)]
struct FixtureClock {
    now_ms: i64,
}

impl ExecutionClock for FixtureClock {
    fn now_ms(&self) -> Result<i64, String> {
        Ok(self.now_ms)
    }
}

#[derive(Clone)]
struct FixtureRunner {
    prepared: PreparedRuntimeExecution,
    report: Result<RuntimeExecutionReport, RuntimeExecutionFailure>,
    prepared_inputs: Arc<Mutex<Vec<RuntimeExecutionInput>>>,
}

#[async_trait]
impl RuntimeExecutionRunner for FixtureRunner {
    async fn prepare(
        &self,
        input: &RuntimeExecutionInput,
        _config: &RuntimeExecutionConfig,
    ) -> Result<PreparedRuntimeExecution, RuntimeExecutionFailure> {
        self.prepared_inputs
            .lock()
            .expect("fixture runner input lock")
            .push(input.clone());
        Ok(self.prepared.clone())
    }

    async fn execute(
        &self,
        _execution: &ExecutionRecord,
        _prepared: &PreparedRuntimeExecution,
    ) -> Result<RuntimeExecutionReport, RuntimeExecutionFailure> {
        self.report.clone()
    }
}

fn fixture_event(event_id: &str) -> Event {
    rehydrate_event(
        event_id.to_string(),
        "2026-09-12T00:00:00Z".to_string(),
        "fixture:test".to_string(),
        "text".to_string(),
        json!({"text": "fixture input"}),
        vec!["sensory.input".to_string()],
    )
}

fn fixture_config() -> RuntimeExecutionConfig {
    RuntimeExecutionConfig {
        history_limit: 8,
        thought_process: BasicThoughtProcessConfig {
            model: "fixture-model".to_string(),
            temperature: None,
            max_output_tokens: None,
            max_tool_rounds: 0,
            base_instructions: "fixture base".to_string(),
            decision_instructions: "fixture decision".to_string(),
            action_execution_instructions: "fixture action".to_string(),
            decision_action_planning_instructions: "fixture planning".to_string(),
            deliberation_contributor_instructions: "fixture contributor".to_string(),
            deliberation_contributor_context_template: "fixture context".to_string(),
            perform_task_instructions: "fixture task".to_string(),
            active_deliberation_modules: Vec::new(),
        },
        router: RuntimeRouterConfigSnapshot {
            query_terms_max: 8,
            active_state_limit: 8,
            multimodal_embedding_enabled: false,
            multimodal_embedding_shadow_enabled: false,
            multimodal_embedding_primary_source: "text".to_string(),
            multimodal_embedding_model: "fixture-embedding".to_string(),
            multimodal_embedding_output_dimensionality: 2,
            symbolizer_model: None,
            router_model: "fixture-router".to_string(),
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

fn fixture_prepared(config: RuntimeExecutionConfig) -> PreparedRuntimeExecution {
    PreparedRuntimeExecution {
        consumed_events: Vec::new(),
        config,
    }
}

async fn fixture_execution(test_db: &TestDatabase, execution_id: &str) -> ExecutionRecord {
    let config = fixture_config();
    test_db
        .store
        .create_execution(NewExecution {
            execution_id: execution_id.to_string(),
            execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Runtime,
            input: json!({"source_event": {"event_id": "fixture-source"}}),
            config: serde_json::to_value(config).expect("serialize fixture config"),
            created_at_ms: 100,
        })
        .await
        .expect("create fixture execution")
}

fn fixture_component(
    component_call_id: &str,
    component: &str,
    input: Value,
    memory_observations: Option<Value>,
    memory_changes: Option<Value>,
    outcome: ComponentCallOutcome,
    usage: Vec<RuntimeCallUsage>,
) -> RuntimeComponentInspection {
    RuntimeComponentInspection {
        component_call_id: component_call_id.to_string(),
        component: component.to_string(),
        input,
        rendered_prompt: Some("fixture rendered prompt".to_string()),
        model: Some("fixture-model".to_string()),
        settings: json!({"temperature": 0.0}),
        memory_observations,
        memory_changes,
        outcome,
        started_at_ms: 110,
        finished_at_ms: 120,
        usage,
    }
}

fn fixture_usage(call_id: &str, _component_call_id: &str) -> RuntimeCallUsage {
    RuntimeCallUsage {
        call_id: call_id.to_string(),
        provider_call_id: Some("provider-fixture-1".to_string()),
        kind: PaidCallKind::Llm,
        model: Some("fixture-model".to_string()),
        input_tokens: None,
        output_tokens: None,
        total_tokens: None,
        reasoning_tokens: None,
        cached_input_tokens: None,
        elapsed_ms: None,
        error: None,
        created_at_ms: 120,
    }
}

fn fixture_produced_event(
    execution_id: &str,
    component_call_id: Option<&str>,
    event_id: &str,
) -> RuntimeProducedEvent {
    RuntimeProducedEvent {
        reference_id: format!("{execution_id}:produced:0"),
        event_id: event_id.to_string(),
        component_call_id: component_call_id.map(str::to_string),
        position: 0,
        created_at_ms: 120,
    }
}

#[tokio::test]
async fn observe_uses_supplied_input_and_persists_no_action_without_pending_selection() {
    let test_db = TestDatabase::new("supplied-input-no-action").await;
    let config = fixture_config();
    test_db
        .store
        .create_execution(NewExecution {
            execution_id: "preexisting-unfinished".to_string(),
            execution_kind: RUNTIME_EXECUTION_KIND.to_string(),
            mode: ExecutionMode::Runtime,
            input: json!({"source_event": {"event_id": "pending-event"}}),
            config: serde_json::to_value(&config).expect("serialize fixture config"),
            created_at_ms: 1,
        })
        .await
        .expect("create preexisting unfinished execution");

    let input = RuntimeExecutionInput {
        source_event: fixture_event("supplied-event"),
    };
    test_db.db.insert_event(&input.source_event).await.unwrap();
    let prepared_inputs = Arc::new(Mutex::new(Vec::new()));
    let runner = FixtureRunner {
        prepared: fixture_prepared(config.clone()),
        report: Ok(RuntimeExecutionReport {
            terminal: ExecutionTerminalOutcome::CompletedNoAction { output: None },
            components: Vec::new(),
            produced_events: Vec::new(),
        }),
        prepared_inputs: prepared_inputs.clone(),
    };

    let record = observe_runtime_execution(
        &test_db.store,
        &runner,
        input.clone(),
        config,
        "observed-execution".to_string(),
        &FixtureClock { now_ms: 100 },
    )
    .await
    .expect("supplied runtime input must be observed");

    let prepared_inputs = prepared_inputs.lock().expect("fixture runner input lock");
    assert_eq!(prepared_inputs.len(), 1);
    assert_eq!(
        prepared_inputs[0].source_event.event_id,
        input.source_event.event_id
    );
    assert_eq!(record.execution_id, "observed-execution");
    assert_eq!(record.status, ExecutionStatus::CompletedNoAction);
    assert_eq!(
        record.input,
        serde_json::to_value(input).expect("serialize input")
    );

    let pending = test_db
        .store
        .get_execution("preexisting-unfinished")
        .await
        .expect("load preexisting execution")
        .expect("preexisting execution must remain");
    assert_eq!(pending.status, ExecutionStatus::Started);
    assert!(pending.finished_at_ms.is_none());
}

#[tokio::test]
async fn observe_persists_failed_outcome_without_recovery_fields() {
    let test_db = TestDatabase::new("failed-outcome").await;
    test_db
        .db
        .insert_event(&fixture_event("failed-source"))
        .await
        .unwrap();
    let config = fixture_config();
    let runner = FixtureRunner {
        prepared: fixture_prepared(config.clone()),
        report: Err(RuntimeExecutionFailure::Failed(
            "fixture thought-process failure".to_string(),
        )),
        prepared_inputs: Arc::new(Mutex::new(Vec::new())),
    };

    let record = observe_runtime_execution(
        &test_db.store,
        &runner,
        RuntimeExecutionInput {
            source_event: fixture_event("failed-source"),
        },
        config,
        "failed-execution".to_string(),
        &FixtureClock { now_ms: 200 },
    )
    .await
    .expect("failed runtime outcome must persist");

    assert_eq!(record.status, ExecutionStatus::Failed);
    assert_eq!(
        record.error.as_deref(),
        Some("fixture thought-process failure")
    );
    assert!(record.output.is_none());
    assert!(record.finished_at_ms.is_some());
}

#[tokio::test]
async fn runtime_report_persists_exact_references_component_shape_and_nullable_usage() {
    let test_db = TestDatabase::new("report-shape").await;
    let config = fixture_config();
    let component_call_id = "report-execution:component:cognition";
    let consumed = fixture_event("consumed-event");
    let produced = fixture_event("produced-event");
    let input = RuntimeExecutionInput {
        source_event: fixture_event("source-event"),
    };
    for event in [&input.source_event, &consumed, &produced] {
        test_db.db.insert_event(event).await.unwrap();
    }
    let runner = FixtureRunner {
        prepared: PreparedRuntimeExecution {
            consumed_events: vec![consumed.clone()],
            config: config.clone(),
        },
        report: Ok(RuntimeExecutionReport {
            terminal: ExecutionTerminalOutcome::Completed {
                output: json!({"result": "fixture"}),
            },
            components: vec![fixture_component(
                component_call_id,
                "cognition",
                json!({"full": "component input"}),
                Some(json!({"reads": ["memory-1"]})),
                Some(json!({"changes": ["memory-2"]})),
                ComponentCallOutcome::Completed {
                    output: json!({"decision": "fixture"}),
                    memory_observations: Some(json!({"reads": ["memory-1"]})),
                    memory_changes: Some(json!({"changes": ["memory-2"]})),
                },
                vec![fixture_usage("llm-call-1", component_call_id)],
            )],
            produced_events: vec![fixture_produced_event(
                "report-execution",
                Some(component_call_id),
                &produced.event_id,
            )],
        }),
        prepared_inputs: Arc::new(Mutex::new(Vec::new())),
    };

    let record = observe_runtime_execution(
        &test_db.store,
        &runner,
        input,
        config,
        "report-execution".to_string(),
        &FixtureClock { now_ms: 100 },
    )
    .await
    .expect("runtime report must persist");

    assert_eq!(record.status, ExecutionStatus::Completed);
    assert_eq!(record.output, Some(json!({"result": "fixture"})));

    let references = test_db
        .store
        .list_event_references("report-execution")
        .await
        .expect("list exact event references");
    assert_eq!(references.len(), 3);
    assert_eq!(references[0].kind, EventReferenceKind::Source);
    assert_eq!(references[0].event_id, "source-event");
    assert_eq!(references[1].kind, EventReferenceKind::Consumed);
    assert_eq!(references[1].event_id, consumed.event_id);
    assert_eq!(references[2].kind, EventReferenceKind::Produced);
    assert_eq!(references[2].event_id, produced.event_id);
    assert_eq!(
        references[2].component_call_id.as_deref(),
        Some(component_call_id)
    );

    let calls = test_db
        .store
        .list_component_calls("report-execution")
        .await
        .expect("list persisted component call");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].component_call_id, component_call_id);
    assert_eq!(calls[0].component, "cognition");
    assert_eq!(calls[0].input, json!({"full": "component input"}));
    assert_eq!(
        calls[0].rendered_prompt.as_deref(),
        Some("fixture rendered prompt")
    );
    assert_eq!(calls[0].output, Some(json!({"decision": "fixture"})));
    assert_eq!(
        calls[0].memory_observations,
        Some(json!({"reads": ["memory-1"]}))
    );
    assert_eq!(
        calls[0].memory_changes,
        Some(json!({"changes": ["memory-2"]}))
    );

    let usage = test_db
        .store
        .list_call_usage("report-execution")
        .await
        .expect("list persisted nullable provider usage");
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].call_id, "llm-call-1");
    assert_eq!(
        usage[0].provider_call_id.as_deref(),
        Some("provider-fixture-1")
    );
    assert_eq!(
        usage[0].component_call_id.as_deref(),
        Some(component_call_id)
    );
    assert_eq!(usage[0].input_tokens, None);
    assert_eq!(usage[0].output_tokens, None);
    assert_eq!(usage[0].total_tokens, None);
    assert_eq!(usage[0].elapsed_ms, None);
    assert_eq!(usage[0].error, None);
}

#[tokio::test]
async fn precreated_cognition_receives_final_input_and_keeps_memory_evidence() {
    let test_db = TestDatabase::new("precreated-cognition").await;
    let execution = fixture_execution(&test_db, "cognition-execution").await;
    let full_input: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/component-experiments/cognition-input.json"
    ))
    .unwrap();
    let cognition_call_id = cognition_component_call_id(&execution.execution_id);
    let scope = RuntimeEmbeddingRequestScope::new(
        test_db.store.clone(),
        &execution,
        json!({"events": [{"event_id": "source-event"}]}),
        json!({"temperature": 0.0}),
        Some("fixture-cognition-model".to_string()),
        None,
        Arc::new(FixtureClock { now_ms: 110 }),
    );

    let reservation = scope
        .reserve_before_transport("fixture-embedding-model")
        .await
        .expect("embedding reservation must start cognition");
    assert_eq!(
        reservation.call_id,
        "cognition-execution:component:cognition:embedding:1"
    );
    scope
        .record_observation(EmbeddingProviderObservation {
            call_id: reservation.call_id,
            model: "fixture-embedding-model".to_string(),
            elapsed_ms: 7,
            provider_response_id: Some("embedding-provider-response".to_string()),
            input_tokens: Some(11),
            output_tokens: Some(13),
            total_tokens: Some(24),
            error: None,
        })
        .await
        .expect("successful embedding observation must persist");

    let report = RuntimeExecutionReport {
        terminal: ExecutionTerminalOutcome::Completed {
            output: json!({"decision": "memory-aware"}),
        },
        components: vec![RuntimeComponentInspection {
            component_call_id: cognition_call_id.clone(),
            component: "cognition".to_string(),
            input: full_input.clone(),
            rendered_prompt: Some("final cognition prompt".to_string()),
            model: Some("fixture-cognition-model".to_string()),
            settings: json!({"temperature": 0.0}),
            memory_observations: Some(json!({"reads": ["memory-read-1"]})),
            memory_changes: Some(json!({"changes": ["memory-change-1"]})),
            outcome: ComponentCallOutcome::Completed {
                output: json!({"context": "final"}),
                memory_observations: Some(json!({"reads": ["memory-read-1"]})),
                memory_changes: Some(json!({"changes": ["memory-change-1"]})),
            },
            started_at_ms: 110,
            finished_at_ms: 130,
            usage: Vec::new(),
        }],
        produced_events: Vec::new(),
    };
    persist_runtime_report(&test_db.store, &execution, &report)
        .await
        .expect("precreated cognition must accept its final report");

    let calls = test_db
        .store
        .list_component_calls(&execution.execution_id)
        .await
        .expect("list cognition component");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].component_call_id, cognition_call_id);
    assert_eq!(calls[0].input, full_input);
    assert_eq!(
        calls[0].memory_observations,
        Some(json!({"reads": ["memory-read-1"]}))
    );
    assert_eq!(
        calls[0].memory_changes,
        Some(json!({"changes": ["memory-change-1"]}))
    );

    let usage = test_db
        .store
        .list_call_usage(&execution.execution_id)
        .await
        .expect("list embedding usage");
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].kind, PaidCallKind::Embedding);
    assert_eq!(
        usage[0].provider_call_id.as_deref(),
        Some("embedding-provider-response")
    );
    assert_eq!(usage[0].model.as_deref(), Some("fixture-embedding-model"));
    assert_eq!(usage[0].input_tokens, Some(11));
    assert_eq!(usage[0].output_tokens, Some(13));
    assert_eq!(usage[0].total_tokens, Some(24));
    assert_eq!(usage[0].elapsed_ms, Some(7));
    assert_eq!(usage[0].error, None);
}

#[tokio::test]
async fn embedding_scope_persists_success_failure_and_budget_refusal_without_transport() {
    let test_db = TestDatabase::new("embedding-accounting").await;
    let execution = fixture_execution(&test_db, "embedding-accounting-execution").await;
    let scope = RuntimeEmbeddingRequestScope::new(
        test_db.store.clone(),
        &execution,
        json!({"full": "embedding input"}),
        json!({"mode": "fixture"}),
        Some("fixture-cognition-model".to_string()),
        None,
        Arc::new(FixtureClock { now_ms: 300 }),
    );

    let success = scope
        .reserve_before_transport("fixture-embedding-model")
        .await
        .expect("success reservation must not use transport");
    scope
        .record_observation(EmbeddingProviderObservation {
            call_id: success.call_id,
            model: "fixture-embedding-model".to_string(),
            elapsed_ms: 3,
            provider_response_id: Some("provider-success".to_string()),
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            error: None,
        })
        .await
        .expect("success observation must persist nullable counts");

    let failure = scope
        .reserve_before_transport("fixture-embedding-model")
        .await
        .expect("failure reservation must happen before transport");
    scope
        .record_observation(EmbeddingProviderObservation {
            call_id: failure.call_id,
            model: "fixture-embedding-model".to_string(),
            elapsed_ms: 4,
            provider_response_id: None,
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            error: Some("fixture embedding transport failure".to_string()),
        })
        .await
        .expect("failed provider observation must persist");

    let usage = test_db
        .store
        .list_call_usage(&execution.execution_id)
        .await
        .expect("list success and failure observations");
    assert_eq!(usage.len(), 2);
    assert_eq!(
        usage[0].provider_call_id.as_deref(),
        Some("provider-success")
    );
    assert_eq!(usage[0].input_tokens, None);
    assert_eq!(usage[0].error, None);
    assert_eq!(usage[1].provider_call_id, None);
    assert_eq!(
        usage[1].error.as_deref(),
        Some("fixture embedding transport failure")
    );
    assert_eq!(usage[1].input_tokens, None);
    assert_eq!(usage[1].output_tokens, None);
    assert_eq!(usage[1].total_tokens, None);

    let budget_execution = fixture_execution(&test_db, "budget-execution").await;
    let budget_scope = RuntimeEmbeddingRequestScope::new(
        test_db.store.clone(),
        &budget_execution,
        json!({"full": "budget input"}),
        json!({"mode": "fixture"}),
        Some("fixture-cognition-model".to_string()),
        Some(ProviderRequestBudget::new(
            ProviderRequestBudgetDeclaration::paid_provider_requests(1),
        )),
        Arc::new(FixtureClock { now_ms: 400 }),
    );
    budget_scope
        .reserve_before_transport("fixture-embedding-model")
        .await
        .expect("first finite-budget reservation must succeed");
    let refusal = budget_scope
        .reserve_before_transport("fixture-embedding-model")
        .await
        .expect_err("finite budget must refuse before a second transport");
    assert!(refusal.contains("provider request budget refused before transport"));
    let budget_snapshot = budget_scope
        .provider_request_budget
        .as_ref()
        .expect("fixture budget")
        .snapshot();
    assert_eq!(budget_snapshot.limit, 1);
    assert_eq!(budget_snapshot.consumed, 1);
    assert_eq!(budget_snapshot.remaining, 0);

    let refusal_usage = test_db
        .store
        .list_call_usage(&budget_execution.execution_id)
        .await
        .expect("list persisted budget refusal");
    assert_eq!(refusal_usage.len(), 1);
    assert_eq!(refusal_usage[0].provider_call_id, None);
    assert_eq!(refusal_usage[0].input_tokens, None);
    assert_eq!(refusal_usage[0].output_tokens, None);
    assert_eq!(refusal_usage[0].total_tokens, None);
    assert_eq!(
        refusal_usage[0].error.as_deref(),
        Some(
            "gemini embed provider request budget refused before transport: \
provider request budget exhausted: unit=PaidProviderRequest limit=1 consumed=1 remaining=0"
        )
    );
}

#[tokio::test]
async fn report_collection_keeps_completed_component_when_later_stage_fails() {
    let test_db = TestDatabase::new("later-stage-failure").await;
    let execution = fixture_execution(&test_db, "later-stage-execution").await;
    let completed_id = "later-stage-execution:component:01-completed";
    let failed_id = "later-stage-execution:component:02-failed";
    let report = RuntimeExecutionReport {
        terminal: ExecutionTerminalOutcome::Failed {
            error: "fixture later thought-process stage failed".to_string(),
        },
        components: vec![
            fixture_component(
                completed_id,
                "cognition",
                json!({"stage": "cognition"}),
                Some(json!({"reads": ["prior-memory"]})),
                Some(json!({"changes": ["cognition-change"]})),
                ComponentCallOutcome::Completed {
                    output: json!({"stage": "completed"}),
                    memory_observations: Some(json!({"reads": ["prior-memory"]})),
                    memory_changes: Some(json!({"changes": ["cognition-change"]})),
                },
                Vec::new(),
            ),
            fixture_component(
                failed_id,
                "action_execution",
                json!({"stage": "action"}),
                Some(json!({"reads": ["action-memory"]})),
                Some(json!({"changes": ["action-change"]})),
                ComponentCallOutcome::Failed {
                    error: "fixture action stage failed".to_string(),
                },
                Vec::new(),
            ),
        ],
        produced_events: Vec::new(),
    };

    persist_runtime_report(&test_db.store, &execution, &report)
        .await
        .expect("a later failed component must not discard prior completed components");
    let finished = test_db
        .store
        .finish_execution(&execution.execution_id, report.terminal.clone(), 140)
        .await
        .expect("failed terminal outcome must persist after report collection");
    assert_eq!(finished.status, ExecutionStatus::Failed);

    let calls = test_db
        .store
        .list_component_calls(&execution.execution_id)
        .await
        .expect("list completed and failed components");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].component_call_id, completed_id);
    assert_eq!(calls[0].status, ComponentCallStatus::Completed);
    assert_eq!(calls[0].output, Some(json!({"stage": "completed"})));
    assert_eq!(
        calls[0].memory_observations,
        Some(json!({"reads": ["prior-memory"]}))
    );
    assert_eq!(
        calls[0].memory_changes,
        Some(json!({"changes": ["cognition-change"]}))
    );
    assert_eq!(calls[1].component_call_id, failed_id);
    assert_eq!(calls[1].status, ComponentCallStatus::Failed);
    assert_eq!(
        calls[1].error.as_deref(),
        Some("fixture action stage failed")
    );
    assert_eq!(
        calls[1].memory_observations,
        Some(json!({"reads": ["action-memory"]}))
    );
    assert_eq!(
        calls[1].memory_changes,
        Some(json!({"changes": ["action-change"]}))
    );
}

#[tokio::test]
async fn malformed_component_events_fail_with_explicit_diagnostics() {
    let test_db = TestDatabase::new("malformed-component-event").await;
    let execution = fixture_execution(&test_db, "malformed-event-execution").await;

    let missing_input = fixture_event("missing-input");
    let input_error = component_inspection_from_event(
        &execution,
        &missing_input,
        "malformed-event-execution:component:cognition".to_string(),
        "cognition",
        120,
    )
    .expect_err("component event without typed input must fail");
    assert!(input_error.contains("component event lacks typed input"));
    assert!(input_error.contains("event_id=missing-input"));

    let missing_elapsed = rehydrate_event(
        "missing-elapsed".to_string(),
        "2026-09-12T00:00:00Z".to_string(),
        "thought_process".to_string(),
        "state".to_string(),
        json!({"input": {"stage": "fixture"}}),
        vec!["debug".to_string()],
    );
    let elapsed_error = component_inspection_from_event(
        &execution,
        &missing_elapsed,
        "malformed-event-execution:component:cognition".to_string(),
        "cognition",
        120,
    )
    .expect_err("component event without elapsed time must fail");
    assert!(elapsed_error.contains("component event lacks elapsed_ms"));
    assert!(elapsed_error.contains("event_id=missing-elapsed"));
}

#[tokio::test]
async fn collector_uses_each_component_observation_time_and_retains_failure_memory() {
    let test_db = TestDatabase::new("collector-observation-times").await;
    let execution = fixture_execution(&test_db, "event-report").await;
    let earlier = rehydrate_event(
        "cognition-finished".into(),
        "2026-09-12T00:00:00Z".into(),
        "thought_process".into(),
        "state".into(),
        json!({"component":"cognition", "input":{"snapshot":"captured"},
            "output":{"context":"composed"}, "elapsed_ms":25,
            "memory_observations":{"reads":[]}, "memory_changes":{"changes":[]}}),
        vec!["debug".into()],
    );
    let later = rehydrate_event(
        "decision-failed".into(),
        "2026-09-12T00:00:01Z".into(),
        "thought_process".into(),
        "state".into(),
        json!({"component":"decision", "input":{"context":"composed"},
            "elapsed_ms":500, "error":"provider timeout",
            "usage":{"provider_calls":[{"provider_response_id":null,"elapsed_ms":500,
                "usage":null,"error":"provider timeout"}]}}),
        vec!["debug".into()],
    );
    let report = build_runtime_report(
        &execution,
        Err("provider timeout".into()),
        vec![earlier, later],
        &FixtureClock {
            now_ms: 1_789_171_202_000,
        },
    )
    .unwrap();
    assert_eq!(report.components.len(), 2);
    assert_eq!(
        report.components[1].finished_at_ms - report.components[0].finished_at_ms,
        1000
    );
    assert_eq!(
        report.components[0].finished_at_ms - report.components[0].started_at_ms,
        25
    );
    assert!(matches!(
        report.components[0].outcome,
        ComponentCallOutcome::Completed { .. }
    ));
    assert!(matches!(
        report.components[1].outcome,
        ComponentCallOutcome::Failed { .. }
    ));
    assert_eq!(report.components[1].usage[0].total_tokens, None);
    assert_eq!(
        report.components[1].usage[0].error.as_deref(),
        Some("provider timeout")
    );
    assert_eq!(report.produced_events.len(), 2);
}
