use crate::db::{Db, DbResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExecutionMode {
    Runtime,
    Experiment,
}

impl ExecutionMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Experiment => "experiment",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "runtime" => Ok(Self::Runtime),
            "experiment" => Ok(Self::Experiment),
            _ => Err(format!("invalid execution mode: {value}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExecutionStatus {
    Started,
    Completed,
    CompletedNoAction,
    Failed,
    BudgetStopped,
}

impl ExecutionStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Completed => "completed",
            Self::CompletedNoAction => "completed_no_action",
            Self::Failed => "failed",
            Self::BudgetStopped => "budget_stopped",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "started" => Ok(Self::Started),
            "completed" => Ok(Self::Completed),
            "completed_no_action" => Ok(Self::CompletedNoAction),
            "failed" => Ok(Self::Failed),
            "budget_stopped" => Ok(Self::BudgetStopped),
            _ => Err(format!("invalid execution status: {value}")),
        }
    }

    pub(crate) fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::CompletedNoAction | Self::Failed | Self::BudgetStopped
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NewExecution {
    pub execution_id: String,
    pub execution_kind: String,
    pub mode: ExecutionMode,
    pub input: Value,
    pub config: Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ExecutionRecord {
    pub execution_id: String,
    pub execution_kind: String,
    pub mode: ExecutionMode,
    pub status: ExecutionStatus,
    pub input: Value,
    pub config: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum ExecutionTerminalOutcome {
    Completed { output: Value },
    CompletedNoAction { output: Option<Value> },
    Failed { error: String },
    BudgetStopped { error: String },
}

impl ExecutionTerminalOutcome {
    pub(crate) fn status(&self) -> ExecutionStatus {
        match self {
            Self::Completed { .. } => ExecutionStatus::Completed,
            Self::CompletedNoAction { .. } => ExecutionStatus::CompletedNoAction,
            Self::Failed { .. } => ExecutionStatus::Failed,
            Self::BudgetStopped { .. } => ExecutionStatus::BudgetStopped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComponentCallStatus {
    Started,
    Completed,
    Failed,
    BudgetStopped,
}

impl ComponentCallStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::BudgetStopped => "budget_stopped",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "started" => Ok(Self::Started),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "budget_stopped" => Ok(Self::BudgetStopped),
            _ => Err(format!("invalid component-call status: {value}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NewComponentCall {
    pub component_call_id: String,
    pub execution_id: String,
    pub component: String,
    pub input: Value,
    pub rendered_prompt: Option<String>,
    pub model: Option<String>,
    pub settings: Value,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ComponentCallRecord {
    pub component_call_id: String,
    pub execution_id: String,
    pub component: String,
    pub status: ComponentCallStatus,
    pub input: Value,
    pub rendered_prompt: Option<String>,
    pub model: Option<String>,
    pub settings: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub memory_observations: Option<Value>,
    pub memory_changes: Option<Value>,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum ComponentCallOutcome {
    Completed {
        output: Value,
        memory_observations: Option<Value>,
        memory_changes: Option<Value>,
    },
    Failed {
        error: String,
    },
    BudgetStopped {
        error: String,
    },
}

impl ComponentCallOutcome {
    pub(crate) fn status(&self) -> ComponentCallStatus {
        match self {
            Self::Completed { .. } => ComponentCallStatus::Completed,
            Self::Failed { .. } => ComponentCallStatus::Failed,
            Self::BudgetStopped { .. } => ComponentCallStatus::BudgetStopped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EventReferenceKind {
    Source,
    Consumed,
    Produced,
}

impl EventReferenceKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Consumed => "consumed",
            Self::Produced => "produced",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "source" => Ok(Self::Source),
            "consumed" => Ok(Self::Consumed),
            "produced" => Ok(Self::Produced),
            _ => Err(format!("invalid event-reference kind: {value}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewExecutionEventReference {
    pub reference_id: String,
    pub execution_id: String,
    pub component_call_id: Option<String>,
    pub event_id: String,
    pub kind: EventReferenceKind,
    pub position: i64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ExecutionEventReference {
    pub reference_id: String,
    pub execution_id: String,
    pub component_call_id: Option<String>,
    pub event_id: String,
    pub kind: EventReferenceKind,
    pub position: i64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PaidCallKind {
    Llm,
    Embedding,
}

impl PaidCallKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Llm => "llm",
            Self::Embedding => "embedding",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "llm" => Ok(Self::Llm),
            "embedding" => Ok(Self::Embedding),
            _ => Err(format!("invalid paid-call kind: {value}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CallUsageRecord {
    pub call_id: String,
    pub execution_id: String,
    pub component_call_id: Option<String>,
    pub provider_call_id: Option<String>,
    pub kind: PaidCallKind,
    pub model: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub elapsed_ms: Option<i64>,
    pub error: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectionStatus {
    Pending,
    Projected,
    Failed,
}

impl ProjectionStatus {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "pending" => Ok(Self::Pending),
            "projected" => Ok(Self::Projected),
            "failed" => Ok(Self::Failed),
            _ => Err(format!("invalid projection status: {value}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EventProjectionStateRecord {
    pub projection_name: String,
    pub event_id: String,
    pub status: ProjectionStatus,
    pub attempt_count: i64,
    pub last_error: Option<String>,
    pub last_attempt_at_ms: Option<i64>,
    pub projected_at_ms: Option<i64>,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
pub(crate) struct ExecutionStore {
    db: Arc<Db>,
}

impl fmt::Debug for ExecutionStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExecutionStore")
            .finish_non_exhaustive()
    }
}

impl ExecutionStore {
    pub(crate) fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub(crate) async fn create_execution(
        &self,
        execution: NewExecution,
    ) -> DbResult<ExecutionRecord> {
        let execution_id = execution.execution_id.clone();
        log_result(
            self.db.create_execution(execution).await,
            "create_execution",
            Some(&execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn get_execution(
        &self,
        execution_id: &str,
    ) -> DbResult<Option<ExecutionRecord>> {
        log_result(
            self.db.get_execution(execution_id).await,
            "get_execution",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn list_executions(&self, limit: usize) -> DbResult<Vec<ExecutionRecord>> {
        log_result(
            self.db.list_executions(limit).await,
            "list_executions",
            None,
            None,
            None,
        )
    }

    pub(crate) async fn list_executions_for_event(
        &self,
        event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<ExecutionRecord>> {
        log_result(
            self.db.list_executions_for_event(event_id, limit).await,
            "list_executions_for_event",
            None,
            None,
            Some(event_id),
        )
    }

    pub(crate) async fn finish_execution(
        &self,
        execution_id: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        log_result(
            self.db
                .finish_execution(execution_id, outcome, finished_at_ms)
                .await,
            "finish_execution",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn start_component_call(
        &self,
        call: NewComponentCall,
    ) -> DbResult<ComponentCallRecord> {
        let execution_id = call.execution_id.clone();
        let component_call_id = call.component_call_id.clone();
        log_result(
            self.db.start_component_call(call).await,
            "start_component_call",
            Some(&execution_id),
            Some(&component_call_id),
            None,
        )
    }

    pub(crate) async fn record_component_snapshot(
        &self,
        call: NewComponentCall,
        memory_observations: Option<Value>,
        memory_changes: Option<Value>,
    ) -> DbResult<ComponentCallRecord> {
        let execution_id = call.execution_id.clone();
        let component_call_id = call.component_call_id.clone();
        log_result(
            self.db
                .record_component_snapshot(call, memory_observations, memory_changes)
                .await,
            "record_component_snapshot",
            Some(&execution_id),
            Some(&component_call_id),
            None,
        )
    }

    pub(crate) async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ComponentCallRecord> {
        log_result(
            self.db
                .finish_component_call(execution_id, component_call_id, outcome, finished_at_ms)
                .await,
            "finish_component_call",
            Some(execution_id),
            Some(component_call_id),
            None,
        )
    }

    pub(crate) async fn list_component_calls(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<ComponentCallRecord>> {
        log_result(
            self.db.list_component_calls(execution_id).await,
            "list_component_calls",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn add_event_reference(
        &self,
        reference: NewExecutionEventReference,
    ) -> DbResult<ExecutionEventReference> {
        let execution_id = reference.execution_id.clone();
        let component_call_id = reference.component_call_id.clone();
        let event_id = reference.event_id.clone();
        log_result(
            self.db.add_execution_event_reference(reference).await,
            "add_execution_event_reference",
            Some(&execution_id),
            component_call_id.as_deref(),
            Some(&event_id),
        )
    }

    pub(crate) async fn list_event_references(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<ExecutionEventReference>> {
        log_result(
            self.db.list_execution_event_references(execution_id).await,
            "list_execution_event_references",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn record_call_usage(
        &self,
        usage: CallUsageRecord,
    ) -> DbResult<CallUsageRecord> {
        let execution_id = usage.execution_id.clone();
        let component_call_id = usage.component_call_id.clone();
        let call_id = usage.call_id.clone();
        log_result(
            self.db.record_execution_call_usage(usage).await,
            "record_execution_call_usage",
            Some(&execution_id),
            component_call_id.as_deref(),
            Some(&call_id),
        )
    }

    pub(crate) async fn list_call_usage(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<CallUsageRecord>> {
        log_result(
            self.db.list_execution_call_usage(execution_id).await,
            "list_execution_call_usage",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn create_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
        created_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        log_result(
            self.db
                .create_event_projection_state(projection_name, event_id, created_at_ms)
                .await,
            "create_event_projection_state",
            None,
            None,
            Some(event_id),
        )
    }

    pub(crate) async fn mark_projection_projected(
        &self,
        projection_name: &str,
        event_id: &str,
        projected_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        log_result(
            self.db
                .mark_event_projection_projected(projection_name, event_id, projected_at_ms)
                .await,
            "mark_event_projection_projected",
            None,
            None,
            Some(event_id),
        )
    }

    pub(crate) async fn mark_projection_failed(
        &self,
        projection_name: &str,
        event_id: &str,
        error: &str,
        attempted_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        log_result(
            self.db
                .mark_event_projection_failed(projection_name, event_id, error, attempted_at_ms)
                .await,
            "mark_event_projection_failed",
            None,
            None,
            Some(event_id),
        )
    }

    pub(crate) async fn retry_projection(
        &self,
        projection_name: &str,
        event_id: &str,
        updated_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        log_result(
            self.db
                .retry_event_projection(projection_name, event_id, updated_at_ms)
                .await,
            "retry_event_projection",
            None,
            None,
            Some(event_id),
        )
    }

    pub(crate) async fn list_projection_states(
        &self,
        event_id: &str,
    ) -> DbResult<Vec<EventProjectionStateRecord>> {
        log_result(
            self.db.list_event_projection_states(event_id).await,
            "list_event_projection_states",
            None,
            None,
            Some(event_id),
        )
    }
}

fn log_result<T>(
    result: DbResult<T>,
    operation: &str,
    execution_id: Option<&str>,
    component_call_id: Option<&str>,
    call_or_event_id: Option<&str>,
) -> DbResult<T> {
    if let Err(error) = &result {
        eprintln!(
            "EXECUTION_STORE_ERROR operation={} execution_id={} component_call_id={} call_or_event_id={} error={}",
            operation,
            execution_id.unwrap_or("not_applicable"),
            component_call_id.unwrap_or("not_applicable"),
            call_or_event_id.unwrap_or("not_applicable"),
            error
        );
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DbConfig;
    use crate::event::rehydrate_event;
    use crate::event::Event;
    use serde_json::json;
    use std::path::PathBuf;
    use uuid::Uuid;

    struct TestDatabase {
        db: Arc<Db>,
        store: ExecutionStore,
        config: DbConfig,
        directory: PathBuf,
    }

    impl TestDatabase {
        async fn new(test_name: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "tsuki-execution-persistence-{test_name}-{}",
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
                config,
                directory,
            }
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.directory) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    panic!(
                        "failed to remove isolated execution test directory {}: {error}",
                        self.directory.display()
                    );
                }
            }
        }
    }

    fn execution(execution_id: &str, observed_at_ms: i64) -> NewExecution {
        NewExecution {
            execution_id: execution_id.to_string(),
            execution_kind: "event_processing".to_string(),
            mode: ExecutionMode::Runtime,
            input: json!({"text": "hello"}),
            config: json!({"model": "fixture"}),
            created_at_ms: observed_at_ms,
        }
    }

    fn event(event_id: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "user:test".to_string(),
            "text".to_string(),
            json!({"text": "hello"}),
            vec!["sensory.input".to_string()],
        )
    }

    fn eligible_event(event_id: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "user".to_string(),
            "text".to_string(),
            json!({"text": "hello"}),
            vec!["input".to_string()],
        )
    }

    fn source_reference(
        reference_id: &str,
        execution_id: &str,
        event_id: &str,
    ) -> NewExecutionEventReference {
        NewExecutionEventReference {
            reference_id: reference_id.to_string(),
            execution_id: execution_id.to_string(),
            component_call_id: None,
            event_id: event_id.to_string(),
            kind: EventReferenceKind::Source,
            position: 0,
            created_at_ms: 1,
        }
    }

    #[tokio::test]
    async fn event_references_preserve_exact_source_consumed_and_produced_ids() {
        let test_db = TestDatabase::new("event-references").await;
        for event_id in ["source-event", "consumed-event", "produced-event"] {
            test_db.db.insert_event(&event(event_id)).await.unwrap();
        }
        test_db
            .store
            .create_execution(execution("execution-1", 1))
            .await
            .unwrap();
        for (reference_id, event_id, kind, position) in [
            (
                "source-reference",
                "source-event",
                EventReferenceKind::Source,
                0,
            ),
            (
                "consumed-reference",
                "consumed-event",
                EventReferenceKind::Consumed,
                0,
            ),
            (
                "produced-reference",
                "produced-event",
                EventReferenceKind::Produced,
                0,
            ),
        ] {
            test_db
                .store
                .add_event_reference(NewExecutionEventReference {
                    reference_id: reference_id.to_string(),
                    execution_id: "execution-1".to_string(),
                    component_call_id: None,
                    event_id: event_id.to_string(),
                    kind,
                    position,
                    created_at_ms: 2,
                })
                .await
                .unwrap();
        }

        let references = test_db
            .store
            .list_event_references("execution-1")
            .await
            .unwrap();
        assert_eq!(
            references
                .iter()
                .map(|reference| (reference.kind, reference.event_id.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (EventReferenceKind::Source, "source-event"),
                (EventReferenceKind::Consumed, "consumed-event"),
                (EventReferenceKind::Produced, "produced-event"),
            ]
        );
    }

    #[tokio::test]
    async fn call_usage_preserves_unknown_values_and_distinguishes_llm_from_embedding() {
        let test_db = TestDatabase::new("call-usage").await;
        test_db
            .store
            .create_execution(execution("execution-1", 1))
            .await
            .unwrap();
        let unknown_llm = CallUsageRecord {
            call_id: "llm-call".to_string(),
            execution_id: "execution-1".to_string(),
            component_call_id: None,
            provider_call_id: None,
            kind: PaidCallKind::Llm,
            model: Some("fixture-llm".to_string()),
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            reasoning_tokens: None,
            cached_input_tokens: None,
            elapsed_ms: Some(9),
            error: Some("fixture provider failure".to_string()),
            created_at_ms: 2,
        };
        let embedding = CallUsageRecord {
            call_id: "embedding-call".to_string(),
            execution_id: "execution-1".to_string(),
            component_call_id: None,
            provider_call_id: Some("provider-embedding-id".to_string()),
            kind: PaidCallKind::Embedding,
            model: Some("fixture-embedding".to_string()),
            input_tokens: Some(12),
            output_tokens: None,
            total_tokens: Some(12),
            reasoning_tokens: None,
            cached_input_tokens: None,
            elapsed_ms: None,
            error: None,
            created_at_ms: 3,
        };
        for invalid in [
            CallUsageRecord {
                elapsed_ms: Some(-1),
                ..unknown_llm.clone()
            },
            CallUsageRecord {
                error: Some("  ".to_string()),
                ..unknown_llm.clone()
            },
        ] {
            let error = test_db.store.record_call_usage(invalid).await.unwrap_err();
            assert!(error.to_string().contains("provider-call"));
        }
        test_db
            .store
            .record_call_usage(unknown_llm.clone())
            .await
            .unwrap();
        test_db
            .store
            .record_call_usage(embedding.clone())
            .await
            .unwrap();

        let usage = test_db.store.list_call_usage("execution-1").await.unwrap();
        assert_eq!(usage, vec![unknown_llm, embedding]);
        assert_eq!(usage[0].input_tokens, None);
        assert_ne!(usage[0].input_tokens, Some(0));
        assert_eq!(usage[0].elapsed_ms, Some(9));
        assert_eq!(usage[0].error.as_deref(), Some("fixture provider failure"));
        assert_eq!(usage[1].elapsed_ms, None);
        assert_eq!(usage[1].error, None);
    }

    #[tokio::test]
    async fn component_call_and_projection_state_are_inspectable() {
        let test_db = TestDatabase::new("component-projection").await;
        test_db.db.insert_event(&event("event-1")).await.unwrap();
        test_db
            .store
            .create_execution(execution("execution-1", 1))
            .await
            .unwrap();
        test_db
            .store
            .start_component_call(NewComponentCall {
                component_call_id: "component-call-1".to_string(),
                execution_id: "execution-1".to_string(),
                component: "decision".to_string(),
                input: json!({"events": ["event-1"]}),
                rendered_prompt: Some("fixture prompt".to_string()),
                model: Some("fixture-model".to_string()),
                settings: json!({"temperature": 0.2}),
                started_at_ms: 2,
            })
            .await
            .unwrap();
        test_db
            .store
            .finish_component_call(
                "execution-1",
                "component-call-1",
                ComponentCallOutcome::Completed {
                    output: json!({"action": null}),
                    memory_observations: Some(json!(["memory-a"])),
                    memory_changes: Some(json!([])),
                },
                3,
            )
            .await
            .unwrap();

        let calls = test_db
            .store
            .list_component_calls("execution-1")
            .await
            .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].status, ComponentCallStatus::Completed);
        assert_eq!(calls[0].rendered_prompt.as_deref(), Some("fixture prompt"));
        assert_eq!(calls[0].memory_observations, Some(json!(["memory-a"])));

        let pending = test_db
            .store
            .create_projection_state("conversation-recall", "event-1", 4)
            .await
            .unwrap();
        assert_eq!(pending.status, ProjectionStatus::Pending);
        let failed = test_db
            .store
            .mark_projection_failed(
                "conversation-recall",
                "event-1",
                "fixture projection failure",
                5,
            )
            .await
            .unwrap();
        assert_eq!(failed.status, ProjectionStatus::Failed);
        assert_eq!(failed.attempt_count, 1);
        let retried = test_db
            .store
            .retry_projection("conversation-recall", "event-1", 6)
            .await
            .unwrap();
        assert_eq!(retried.status, ProjectionStatus::Pending);
        let projected = test_db
            .store
            .mark_projection_projected("conversation-recall", "event-1", 7)
            .await
            .unwrap();
        assert_eq!(projected.status, ProjectionStatus::Projected);
        assert_eq!(projected.attempt_count, 2);
    }

    #[tokio::test]
    async fn start_is_observation_only_and_reopening_does_not_retry_it() {
        let db = TestDatabase::new("observe-start").await;
        let started = db
            .store
            .create_execution(execution("first", 10))
            .await
            .unwrap();
        assert_eq!(started.status, ExecutionStatus::Started);
        assert_eq!(started.started_at_ms, Some(10));
        let json = serde_json::to_value(&started).unwrap();
        for removed in [
            "claim_owner",
            "claim_token",
            "lease_expires_at_ms",
            "attempt_count",
            "recovery_safety",
            "eligible_at_ms",
            "operator_disposition",
        ] {
            assert!(
                json.get(removed).is_none(),
                "{removed} is not an observation field"
            );
        }
        let reopened = ExecutionStore::new(Db::connect(&db.config).await.unwrap());
        assert_eq!(
            reopened.get_execution("first").await.unwrap().unwrap(),
            started
        );
    }

    #[tokio::test]
    async fn no_action_finish_is_visible_and_cannot_be_overwritten() {
        let db = TestDatabase::new("observe-finish").await;
        db.store
            .create_execution(execution("first", 10))
            .await
            .unwrap();
        assert!(db
            .store
            .finish_execution(
                "first",
                ExecutionTerminalOutcome::CompletedNoAction { output: None },
                9
            )
            .await
            .is_err());
        let finished = db
            .store
            .finish_execution(
                "first",
                ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(json!({"actions":[]})),
                },
                12,
            )
            .await
            .unwrap();
        assert_eq!(finished.status, ExecutionStatus::CompletedNoAction);
        assert!(db
            .store
            .finish_execution(
                "first",
                ExecutionTerminalOutcome::Failed {
                    error: "must not overwrite".into()
                },
                13
            )
            .await
            .is_err());
        assert_eq!(
            db.store.get_execution("first").await.unwrap().unwrap(),
            finished
        );
    }

    #[tokio::test]
    async fn observation_insert_failure_does_not_erase_canonical_history() {
        let db = TestDatabase::new("independent-history").await;
        db.db.insert_event(&eligible_event("source")).await.unwrap();
        db.store
            .create_execution(execution("duplicate", 10))
            .await
            .unwrap();
        assert!(db
            .store
            .create_execution(execution("duplicate", 11))
            .await
            .is_err());
        assert_eq!(db.db.load_latest_events(10).await.unwrap().len(), 1);
    }
}
