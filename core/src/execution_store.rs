use crate::db::{Db, DbResult};
use crate::event::Event;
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
    Pending,
    Running,
    Completed,
    CompletedNoAction,
    Failed,
    BudgetStopped,
    CompletionUnknown,
}

impl ExecutionStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::CompletedNoAction => "completed_no_action",
            Self::Failed => "failed",
            Self::BudgetStopped => "budget_stopped",
            Self::CompletionUnknown => "completion_unknown",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "completed_no_action" => Ok(Self::CompletedNoAction),
            "failed" => Ok(Self::Failed),
            "budget_stopped" => Ok(Self::BudgetStopped),
            "completion_unknown" => Ok(Self::CompletionUnknown),
            _ => Err(format!("invalid execution status: {value}")),
        }
    }

    pub(crate) fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::CompletedNoAction
                | Self::Failed
                | Self::BudgetStopped
                | Self::CompletionUnknown
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecoverySafety {
    Retryable,
    CompletionMayBeUnknown,
}

impl RecoverySafety {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Retryable => "retryable",
            Self::CompletionMayBeUnknown => "completion_may_be_unknown",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "retryable" => Ok(Self::Retryable),
            "completion_may_be_unknown" => Ok(Self::CompletionMayBeUnknown),
            _ => Err(format!("invalid recovery safety: {value}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CompletionUnknownDisposition {
    Retry,
    ConfirmCompleted,
    ConfirmCompletedNoAction,
    ConfirmFailed,
}

impl CompletionUnknownDisposition {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::ConfirmCompleted => "confirm_completed",
            Self::ConfirmCompletedNoAction => "confirm_completed_no_action",
            Self::ConfirmFailed => "confirm_failed",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "retry" => Ok(Self::Retry),
            "confirm_completed" => Ok(Self::ConfirmCompleted),
            "confirm_completed_no_action" => Ok(Self::ConfirmCompletedNoAction),
            "confirm_failed" => Ok(Self::ConfirmFailed),
            _ => Err(format!("invalid completion-unknown disposition: {value}")),
        }
    }

    pub(crate) fn resolved_status(self) -> ExecutionStatus {
        match self {
            Self::Retry => ExecutionStatus::Pending,
            Self::ConfirmCompleted => ExecutionStatus::Completed,
            Self::ConfirmCompletedNoAction => ExecutionStatus::CompletedNoAction,
            Self::ConfirmFailed => ExecutionStatus::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NewExecution {
    pub execution_id: String,
    pub execution_kind: String,
    pub mode: ExecutionMode,
    pub input: Value,
    pub config: Value,
    pub eligible_at_ms: i64,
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
    pub eligible_at_ms: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub claim_owner: Option<String>,
    pub claim_token: Option<String>,
    pub lease_expires_at_ms: Option<i64>,
    pub attempt_count: i64,
    pub recovery_safety: RecoverySafety,
    pub completion_unknown_reason: Option<String>,
    pub operator_disposition: Option<CompletionUnknownDisposition>,
    pub operator_disposition_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ExecutionClaim {
    pub execution: ExecutionRecord,
    pub claim_token: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PersistedEventExecution {
    pub event_id: String,
    pub execution: ExecutionRecord,
    pub source_reference: ExecutionEventReference,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum ExecutionTerminalOutcome {
    Completed { output: Value },
    CompletedNoAction { output: Option<Value> },
    Failed { error: String },
    BudgetStopped { error: String },
    CompletionUnknown { reason: String },
}

impl ExecutionTerminalOutcome {
    pub(crate) fn status(&self) -> ExecutionStatus {
        match self {
            Self::Completed { .. } => ExecutionStatus::Completed,
            Self::CompletedNoAction { .. } => ExecutionStatus::CompletedNoAction,
            Self::Failed { .. } => ExecutionStatus::Failed,
            Self::BudgetStopped { .. } => ExecutionStatus::BudgetStopped,
            Self::CompletionUnknown { .. } => ExecutionStatus::CompletionUnknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StaleRecoveryResult {
    pub requeued_execution_ids: Vec<String>,
    pub completion_unknown_execution_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComponentCallStatus {
    Running,
    Completed,
    Failed,
    BudgetStopped,
    CompletionUnknown,
}

impl ComponentCallStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::BudgetStopped => "budget_stopped",
            Self::CompletionUnknown => "completion_unknown",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "budget_stopped" => Ok(Self::BudgetStopped),
            "completion_unknown" => Ok(Self::CompletionUnknown),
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
    CompletionUnknown {
        reason: String,
    },
}

impl ComponentCallOutcome {
    pub(crate) fn status(&self) -> ComponentCallStatus {
        match self {
            Self::Completed { .. } => ComponentCallStatus::Completed,
            Self::Failed { .. } => ComponentCallStatus::Failed,
            Self::BudgetStopped { .. } => ComponentCallStatus::BudgetStopped,
            Self::CompletionUnknown { .. } => ComponentCallStatus::CompletionUnknown,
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

    pub(crate) async fn persist_event_with_execution(
        &self,
        event: &Event,
        execution: NewExecution,
        source_reference: NewExecutionEventReference,
    ) -> DbResult<PersistedEventExecution> {
        let event_id = event.event_id.clone();
        let execution_id = execution.execution_id.clone();
        log_result(
            self.db
                .persist_event_with_execution(event, execution, source_reference)
                .await,
            "persist_event_with_execution",
            Some(&execution_id),
            None,
            Some(&event_id),
        )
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

    pub(crate) async fn claim_next(
        &self,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<Option<ExecutionClaim>> {
        log_result(
            self.db
                .claim_next_execution(worker_id, claim_token, now_ms, lease_expires_at_ms)
                .await,
            "claim_next_execution",
            None,
            None,
            None,
        )
    }

    pub(crate) async fn claim_next_of_kind(
        &self,
        execution_kind: &str,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<Option<ExecutionClaim>> {
        log_result(
            self.db
                .claim_next_execution_of_kind(
                    execution_kind,
                    worker_id,
                    claim_token,
                    now_ms,
                    lease_expires_at_ms,
                )
                .await,
            "claim_next_execution_of_kind",
            None,
            None,
            None,
        )
    }

    pub(crate) async fn claim_execution_by_id(
        &self,
        execution_id: &str,
        expected_execution_kind: &str,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<ExecutionClaim> {
        log_result(
            self.db
                .claim_execution_by_id(
                    execution_id,
                    expected_execution_kind,
                    worker_id,
                    claim_token,
                    now_ms,
                    lease_expires_at_ms,
                )
                .await,
            "claim_execution_by_id",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn earliest_running_lease_expiry(
        &self,
        execution_kind: &str,
    ) -> DbResult<Option<i64>> {
        log_result(
            self.db
                .earliest_running_execution_lease_expiry(execution_kind)
                .await,
            "earliest_running_execution_lease_expiry",
            None,
            None,
            None,
        )
    }

    pub(crate) async fn renew_claim(
        &self,
        execution_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        log_result(
            self.db
                .renew_execution_claim(execution_id, claim_token, now_ms, lease_expires_at_ms)
                .await,
            "renew_execution_claim",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn set_recovery_safety(
        &self,
        execution_id: &str,
        claim_token: &str,
        recovery_safety: RecoverySafety,
        updated_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        log_result(
            self.db
                .set_execution_recovery_safety(
                    execution_id,
                    claim_token,
                    recovery_safety,
                    updated_at_ms,
                )
                .await,
            "set_execution_recovery_safety",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn finish_execution(
        &self,
        execution_id: &str,
        claim_token: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        log_result(
            self.db
                .finish_execution(execution_id, claim_token, outcome, finished_at_ms)
                .await,
            "finish_execution",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn recover_stale_of_kind(
        &self,
        execution_kind: &str,
        now_ms: i64,
    ) -> DbResult<StaleRecoveryResult> {
        log_result(
            self.db
                .recover_stale_executions_of_kind(execution_kind, now_ms)
                .await,
            "recover_stale_executions_of_kind",
            None,
            None,
            None,
        )
    }

    pub(crate) async fn resolve_completion_unknown(
        &self,
        execution_id: &str,
        disposition: CompletionUnknownDisposition,
        reason: &str,
        output: Option<Value>,
        resolved_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        log_result(
            self.db
                .resolve_completion_unknown(
                    execution_id,
                    disposition,
                    reason,
                    output,
                    resolved_at_ms,
                )
                .await,
            "resolve_completion_unknown",
            Some(execution_id),
            None,
            None,
        )
    }

    pub(crate) async fn start_component_call(
        &self,
        call: NewComponentCall,
        claim_token: &str,
    ) -> DbResult<ComponentCallRecord> {
        let execution_id = call.execution_id.clone();
        let component_call_id = call.component_call_id.clone();
        log_result(
            self.db.start_component_call(call, claim_token).await,
            "start_component_call",
            Some(&execution_id),
            Some(&component_call_id),
            None,
        )
    }

    pub(crate) async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        claim_token: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ComponentCallRecord> {
        log_result(
            self.db
                .finish_component_call(
                    execution_id,
                    component_call_id,
                    claim_token,
                    outcome,
                    finished_at_ms,
                )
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

    fn execution(execution_id: &str, eligible_at_ms: i64) -> NewExecution {
        NewExecution {
            execution_id: execution_id.to_string(),
            execution_kind: "event_processing".to_string(),
            mode: ExecutionMode::Runtime,
            input: json!({"text": "hello"}),
            config: json!({"model": "fixture"}),
            eligible_at_ms,
            created_at_ms: eligible_at_ms,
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
    async fn atomic_event_execution_persistence_commits_all_three_records() {
        let test_db = TestDatabase::new("atomic-success").await;
        let result = test_db
            .store
            .persist_event_with_execution(
                &event("event-1"),
                execution("execution-1", 10),
                source_reference("reference-1", "execution-1", "event-1"),
            )
            .await
            .expect("persist event with durable execution");

        assert_eq!(result.event_id, "event-1");
        assert_eq!(result.execution.status, ExecutionStatus::Pending);
        assert_eq!(result.source_reference.event_id, "event-1");
        assert!(test_db
            .db
            .get_event_by_id("event-1")
            .await
            .expect("load event")
            .is_some());
        assert_eq!(
            test_db
                .store
                .list_event_references("execution-1")
                .await
                .expect("load source reference"),
            vec![result.source_reference]
        );
    }

    #[tokio::test]
    async fn atomic_event_execution_persistence_adds_pending_state_for_eligible_event() {
        let test_db = TestDatabase::new("atomic-projection-success").await;
        test_db
            .store
            .persist_event_with_execution(
                &eligible_event("event-1"),
                execution("execution-1", 10),
                source_reference("reference-1", "execution-1", "event-1"),
            )
            .await
            .expect("persist eligible event with durable execution and projection state");

        assert_eq!(
            test_db
                .db
                .get_event_projection_state("conversation-recall", "event-1")
                .await
                .expect("load pending projection state")
                .expect("eligible event must have projection state")
                .status,
            ProjectionStatus::Pending
        );
    }

    #[tokio::test]
    async fn projection_state_failure_rolls_back_atomic_event_execution_and_reference() {
        let test_db = TestDatabase::new("atomic-projection-rollback").await;
        let mut reference = source_reference("reference-1", "execution-1", "event-1");
        reference.created_at_ms = -1;

        let error = test_db
            .store
            .persist_event_with_execution(
                &eligible_event("event-1"),
                execution("execution-1", 10),
                reference,
            )
            .await
            .expect_err("invalid projection state must roll back the whole transaction");

        assert!(error.to_string().contains("must not be negative"));
        assert!(test_db
            .db
            .get_event_by_id("event-1")
            .await
            .expect("query rolled-back event")
            .is_none());
        assert!(test_db
            .store
            .get_execution("execution-1")
            .await
            .expect("query rolled-back execution")
            .is_none());
        assert!(test_db
            .store
            .list_event_references("execution-1")
            .await
            .expect("query rolled-back source reference")
            .is_empty());
    }

    #[tokio::test]
    async fn atomic_event_execution_persistence_rolls_back_event_on_execution_failure() {
        let test_db = TestDatabase::new("atomic-execution-rollback").await;
        test_db
            .store
            .create_execution(execution("duplicate-execution", 1))
            .await
            .expect("create conflicting execution");

        let error = test_db
            .store
            .persist_event_with_execution(
                &event("rolled-back-event"),
                execution("duplicate-execution", 2),
                source_reference("new-reference", "duplicate-execution", "rolled-back-event"),
            )
            .await
            .expect_err("duplicate execution must fail");

        assert!(error.to_string().contains("UNIQUE"));
        assert!(test_db
            .db
            .get_event_by_id("rolled-back-event")
            .await
            .expect("query rolled-back event")
            .is_none());
    }

    #[tokio::test]
    async fn atomic_event_execution_persistence_rolls_back_event_and_execution_on_reference_failure(
    ) {
        let test_db = TestDatabase::new("atomic-reference-rollback").await;
        test_db
            .db
            .insert_event(&event("existing-event"))
            .await
            .unwrap();
        test_db
            .store
            .create_execution(execution("existing-execution", 1))
            .await
            .unwrap();
        test_db
            .store
            .add_event_reference(source_reference(
                "duplicate-reference",
                "existing-execution",
                "existing-event",
            ))
            .await
            .unwrap();

        let error = test_db
            .store
            .persist_event_with_execution(
                &event("rolled-back-event"),
                execution("rolled-back-execution", 2),
                source_reference(
                    "duplicate-reference",
                    "rolled-back-execution",
                    "rolled-back-event",
                ),
            )
            .await
            .expect_err("duplicate reference must fail");

        assert!(error.to_string().contains("UNIQUE"));
        assert!(test_db
            .db
            .get_event_by_id("rolled-back-event")
            .await
            .expect("query rolled-back event")
            .is_none());
        assert!(test_db
            .store
            .get_execution("rolled-back-execution")
            .await
            .expect("query rolled-back execution")
            .is_none());
    }

    #[tokio::test]
    async fn atomic_event_execution_persistence_rejects_mismatched_ids_before_insert() {
        let test_db = TestDatabase::new("atomic-id-mismatch").await;
        let error = test_db
            .store
            .persist_event_with_execution(
                &event("event-1"),
                execution("execution-1", 1),
                source_reference("reference-1", "execution-2", "event-1"),
            )
            .await
            .expect_err("mismatched execution ids must fail");

        assert!(error.to_string().contains("execution mismatch"));
        assert!(test_db
            .db
            .get_event_by_id("event-1")
            .await
            .expect("query rejected event")
            .is_none());

        let error = test_db
            .store
            .persist_event_with_execution(
                &event("event-2"),
                execution("execution-2", 1),
                source_reference("reference-2", "execution-2", "different-event"),
            )
            .await
            .expect_err("mismatched event ids must fail");
        assert!(error.to_string().contains("event mismatch"));
        assert!(test_db
            .db
            .get_event_by_id("event-2")
            .await
            .expect("query rejected event")
            .is_none());
    }

    #[tokio::test]
    async fn claim_next_is_exclusive_across_database_connections() {
        let test_db = TestDatabase::new("claim-exclusive").await;
        test_db
            .store
            .create_execution(execution("execution-1", 10))
            .await
            .unwrap();
        let second_db = Db::connect(&test_db.config)
            .await
            .expect("open second database connection");
        let second_store = ExecutionStore::new(second_db);

        let (first, second) = tokio::join!(
            test_db.store.claim_next("worker-1", "token-1", 10, 20),
            second_store.claim_next("worker-2", "token-2", 10, 20)
        );
        let claims = [first.unwrap(), second.unwrap()];

        assert_eq!(claims.iter().filter(|claim| claim.is_some()).count(), 1);
        let claimed = claims.into_iter().flatten().next().unwrap();
        assert_eq!(claimed.execution.execution_id, "execution-1");
        assert_eq!(claimed.execution.attempt_count, 1);
    }

    #[tokio::test]
    async fn kind_filtered_claim_skips_earlier_foreign_work() {
        let test_db = TestDatabase::new("claim-kind-filter").await;
        let mut foreign = execution("foreign-execution", 1);
        foreign.execution_kind = "component_experiment".to_string();
        test_db.store.create_execution(foreign).await.unwrap();
        test_db
            .store
            .create_execution(execution("runtime-execution", 2))
            .await
            .unwrap();

        let claimed = test_db
            .store
            .claim_next_of_kind("event_processing", "runtime-worker", "runtime-token", 2, 10)
            .await
            .unwrap()
            .expect("runtime work must be claimed");

        assert_eq!(claimed.execution.execution_id, "runtime-execution");
        assert_eq!(
            test_db
                .store
                .get_execution("foreign-execution")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::Pending
        );
    }

    #[tokio::test]
    async fn exact_id_claim_leaves_earlier_same_kind_work_pending() {
        let test_db = TestDatabase::new("claim-exact-id").await;
        test_db
            .store
            .create_execution(execution("earlier-execution", 1))
            .await
            .unwrap();
        test_db
            .store
            .create_execution(execution("target-execution", 2))
            .await
            .unwrap();

        let claimed = test_db
            .store
            .claim_execution_by_id(
                "target-execution",
                "event_processing",
                "component-worker",
                "target-token",
                2,
                10,
            )
            .await
            .unwrap();

        assert_eq!(claimed.execution.execution_id, "target-execution");
        assert_eq!(
            test_db
                .store
                .get_execution("earlier-execution")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::Pending
        );
    }

    #[tokio::test]
    async fn exact_id_claim_rejects_kind_mismatch_without_claiming() {
        let test_db = TestDatabase::new("claim-exact-kind-mismatch").await;
        test_db
            .store
            .create_execution(execution("target-execution", 1))
            .await
            .unwrap();

        let error = test_db
            .store
            .claim_execution_by_id(
                "target-execution",
                "component_experiment",
                "component-worker",
                "target-token",
                1,
                10,
            )
            .await
            .expect_err("kind mismatch must fail");

        assert!(error.to_string().contains("execution kind mismatch"));
        assert_eq!(
            test_db
                .store
                .get_execution("target-execution")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::Pending
        );
    }

    #[tokio::test]
    async fn exact_id_claim_reports_not_yet_eligible_without_claiming() {
        let test_db = TestDatabase::new("claim-exact-ineligible").await;
        test_db
            .store
            .create_execution(execution("future-execution", 20))
            .await
            .unwrap();

        let error = test_db
            .store
            .claim_execution_by_id(
                "future-execution",
                "event_processing",
                "component-worker",
                "future-token",
                10,
                30,
            )
            .await
            .expect_err("future work must not be claimed");

        assert!(error.to_string().contains("not eligible"));
        assert_eq!(
            test_db
                .store
                .get_execution("future-execution")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::Pending
        );
    }

    #[tokio::test]
    async fn earliest_running_lease_expiry_filters_kind_and_returns_none_without_matches() {
        let test_db = TestDatabase::new("earliest-runtime-lease").await;
        for execution_id in ["runtime-later", "runtime-earlier"] {
            test_db
                .store
                .create_execution(execution(execution_id, 1))
                .await
                .unwrap();
        }
        let mut foreign = execution("foreign-earliest", 1);
        foreign.execution_kind = "component_experiment".to_string();
        test_db.store.create_execution(foreign).await.unwrap();

        test_db
            .store
            .claim_execution_by_id(
                "runtime-later",
                "event_processing",
                "runtime-worker",
                "runtime-later-token",
                1,
                80,
            )
            .await
            .unwrap();
        test_db
            .store
            .claim_execution_by_id(
                "runtime-earlier",
                "event_processing",
                "runtime-worker",
                "runtime-earlier-token",
                1,
                50,
            )
            .await
            .unwrap();
        test_db
            .store
            .claim_execution_by_id(
                "foreign-earliest",
                "component_experiment",
                "component-worker",
                "foreign-token",
                1,
                10,
            )
            .await
            .unwrap();

        assert_eq!(
            test_db
                .store
                .earliest_running_lease_expiry("event_processing")
                .await
                .unwrap(),
            Some(50)
        );
        assert_eq!(
            test_db
                .store
                .earliest_running_lease_expiry("unknown_kind")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            test_db
                .store
                .get_execution("foreign-earliest")
                .await
                .unwrap()
                .unwrap()
                .lease_expires_at_ms,
            Some(10)
        );
    }

    #[tokio::test]
    async fn stale_recovery_requeues_only_retryable_work_and_requires_disposition_for_unknown() {
        let test_db = TestDatabase::new("stale-recovery").await;
        test_db
            .store
            .create_execution(execution("retryable", 1))
            .await
            .unwrap();
        test_db
            .store
            .create_execution(execution("uncertain", 2))
            .await
            .unwrap();
        test_db
            .store
            .claim_next("worker", "retry-token", 2, 10)
            .await
            .unwrap()
            .unwrap();
        test_db
            .store
            .claim_next("worker", "uncertain-token", 2, 10)
            .await
            .unwrap()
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

        let recovery = test_db
            .store
            .recover_stale_of_kind("event_processing", 10)
            .await
            .unwrap();
        assert_eq!(recovery.requeued_execution_ids, vec!["retryable"]);
        assert_eq!(recovery.completion_unknown_execution_ids, vec!["uncertain"]);
        assert_eq!(
            test_db
                .store
                .get_execution("uncertain")
                .await
                .unwrap()
                .unwrap()
                .status,
            ExecutionStatus::CompletionUnknown
        );
        let reclaimed = test_db
            .store
            .claim_next("worker-2", "new-token", 10, 20)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reclaimed.execution.execution_id, "retryable");
        assert!(test_db
            .store
            .claim_next("worker-2", "none", 10, 20)
            .await
            .unwrap()
            .is_none());

        let disposed = test_db
            .store
            .resolve_completion_unknown(
                "uncertain",
                CompletionUnknownDisposition::Retry,
                "operator verified the provider did not accept the request",
                None,
                11,
            )
            .await
            .unwrap();
        assert_eq!(disposed.status, ExecutionStatus::Pending);
        assert_eq!(
            disposed.operator_disposition,
            Some(CompletionUnknownDisposition::Retry)
        );
    }

    #[tokio::test]
    async fn kind_filtered_stale_recovery_leaves_expired_foreign_work_running() {
        let test_db = TestDatabase::new("stale-recovery-kind-filter").await;
        for execution_id in ["runtime-retryable", "runtime-unknown"] {
            test_db
                .store
                .create_execution(execution(execution_id, 1))
                .await
                .unwrap();
        }
        for execution_id in ["foreign-retryable", "foreign-unknown"] {
            let mut foreign = execution(execution_id, 1);
            foreign.execution_kind = "component_experiment".to_string();
            test_db.store.create_execution(foreign).await.unwrap();
        }

        for (execution_id, kind, token) in [
            (
                "runtime-retryable",
                "event_processing",
                "runtime-retry-token",
            ),
            (
                "runtime-unknown",
                "event_processing",
                "runtime-unknown-token",
            ),
            (
                "foreign-retryable",
                "component_experiment",
                "foreign-retry-token",
            ),
            (
                "foreign-unknown",
                "component_experiment",
                "foreign-unknown-token",
            ),
        ] {
            test_db
                .store
                .claim_execution_by_id(execution_id, kind, "worker", token, 1, 5)
                .await
                .unwrap();
        }
        test_db
            .store
            .set_recovery_safety(
                "runtime-unknown",
                "runtime-unknown-token",
                RecoverySafety::CompletionMayBeUnknown,
                2,
            )
            .await
            .unwrap();
        test_db
            .store
            .set_recovery_safety(
                "foreign-unknown",
                "foreign-unknown-token",
                RecoverySafety::CompletionMayBeUnknown,
                2,
            )
            .await
            .unwrap();

        let recovered = test_db
            .store
            .recover_stale_of_kind("event_processing", 10)
            .await
            .unwrap();

        assert_eq!(recovered.requeued_execution_ids, vec!["runtime-retryable"]);
        assert_eq!(
            recovered.completion_unknown_execution_ids,
            vec!["runtime-unknown"]
        );
        for execution_id in ["foreign-retryable", "foreign-unknown"] {
            let foreign = test_db
                .store
                .get_execution(execution_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(foreign.status, ExecutionStatus::Running);
            assert_eq!(foreign.lease_expires_at_ms, Some(5));
        }
    }

    #[tokio::test]
    async fn completed_no_action_is_terminal_and_rejects_a_second_transition() {
        let test_db = TestDatabase::new("no-action").await;
        test_db
            .store
            .create_execution(execution("execution-1", 1))
            .await
            .unwrap();
        test_db
            .store
            .claim_next("worker", "token", 1, 10)
            .await
            .unwrap();

        let completed = test_db
            .store
            .finish_execution(
                "execution-1",
                "token",
                ExecutionTerminalOutcome::CompletedNoAction {
                    output: Some(json!({"reason": "nothing useful to add"})),
                },
                2,
            )
            .await
            .unwrap();
        assert_eq!(completed.status, ExecutionStatus::CompletedNoAction);
        assert!(completed.status.is_terminal());
        let error = test_db
            .store
            .finish_execution(
                "execution-1",
                "token",
                ExecutionTerminalOutcome::Failed {
                    error: "late failure".to_string(),
                },
                3,
            )
            .await
            .expect_err("terminal execution must reject another transition");
        assert!(error.to_string().contains("invalid execution transition"));
    }

    #[tokio::test]
    async fn explicit_completion_unknown_is_terminal_until_operator_disposition() {
        let test_db = TestDatabase::new("completion-unknown").await;
        test_db
            .store
            .create_execution(execution("execution-1", 1))
            .await
            .unwrap();
        test_db
            .store
            .claim_next("worker", "token", 1, 10)
            .await
            .unwrap();
        let unknown = test_db
            .store
            .finish_execution(
                "execution-1",
                "token",
                ExecutionTerminalOutcome::CompletionUnknown {
                    reason: "provider timed out after accepting request".to_string(),
                },
                2,
            )
            .await
            .unwrap();
        assert_eq!(unknown.status, ExecutionStatus::CompletionUnknown);
        assert_eq!(
            unknown.completion_unknown_reason.as_deref(),
            Some("provider timed out after accepting request")
        );
        assert!(test_db
            .store
            .claim_next("worker-2", "token-2", 2, 10)
            .await
            .unwrap()
            .is_none());

        let resolved = test_db
            .store
            .resolve_completion_unknown(
                "execution-1",
                CompletionUnknownDisposition::ConfirmCompleted,
                "operator verified provider result",
                Some(json!({"reply": "done"})),
                3,
            )
            .await
            .unwrap();
        assert_eq!(resolved.status, ExecutionStatus::Completed);
        assert_eq!(resolved.output, Some(json!({"reply": "done"})));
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
            .claim_next("worker", "token", 1, 10)
            .await
            .unwrap();
        test_db
            .store
            .start_component_call(
                NewComponentCall {
                    component_call_id: "component-call-1".to_string(),
                    execution_id: "execution-1".to_string(),
                    component: "decision".to_string(),
                    input: json!({"events": ["event-1"]}),
                    rendered_prompt: Some("fixture prompt".to_string()),
                    model: Some("fixture-model".to_string()),
                    settings: json!({"temperature": 0.2}),
                    started_at_ms: 2,
                },
                "token",
            )
            .await
            .unwrap();
        test_db
            .store
            .finish_component_call(
                "execution-1",
                "component-call-1",
                "token",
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
}
