use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    application::component_experiment_service::{
        ComponentExperimentConfig, ComponentExperimentEnvelope,
    },
    application::thought_process_service::{
        ContributorComponentInput, ContributorComponentOutput, DecisionComponentInput,
        DecisionOutput,
    },
    event::Event,
    execution_store::{
        CallUsageRecord, CompletionUnknownDisposition, ComponentCallRecord,
        EventProjectionStateRecord, ExecutionEventReference, ExecutionRecord,
    },
};

#[derive(Debug, Serialize)]
pub(crate) struct ExecutionListResponse {
    pub(crate) items: Vec<ExecutionRecord>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExecutionProjectionInspection {
    pub(crate) event_id: String,
    pub(crate) states: Vec<EventProjectionStateRecord>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExecutionDetailResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) component_calls: Vec<ComponentCallRecord>,
    pub(crate) event_references: Vec<ExecutionEventReference>,
    pub(crate) call_usage: Vec<CallUsageRecord>,
    pub(crate) projections: Vec<ExecutionProjectionInspection>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectionRepairListResponse {
    pub(crate) items: Vec<EventProjectionStateRecord>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectionInspectionResponse {
    pub(crate) state: EventProjectionStateRecord,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectionRetryOutcome {
    Projected,
    Failed,
    StateUpdateFailed,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectionRetryResponse {
    pub(crate) outcome: ProjectionRetryOutcome,
    pub(crate) state: Option<EventProjectionStateRecord>,
    pub(crate) provider_error: Option<String>,
    pub(crate) state_error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompletionUnknownResolutionRequest {
    pub(crate) disposition: CompletionUnknownDisposition,
    pub(crate) reason: String,
    #[serde(default)]
    pub(crate) output: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThoughtProcessEventHistoryRequest {
    #[serde(default)]
    pub(crate) input: Option<String>,
    #[serde(default)]
    pub(crate) history_limit: Option<usize>,
    #[serde(default)]
    pub(crate) history_cutoff_ts: Option<String>,
    #[serde(default)]
    pub(crate) exclude_event_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ThoughtProcessEventHistoryResponse {
    pub(crate) event_history: Vec<Event>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionExperimentRunRequest {
    pub(crate) input: DecisionComponentInput,
    pub(crate) configuration: ComponentExperimentConfig,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContributorExperimentRunRequest {
    pub(crate) input: ContributorComponentInput,
    pub(crate) configuration: ComponentExperimentConfig,
}

#[derive(Debug, Serialize)]
pub(crate) struct DecisionExperimentRunResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) result: ComponentExperimentEnvelope<DecisionComponentInput, DecisionOutput>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ContributorExperimentRunResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) result:
        ComponentExperimentEnvelope<ContributorComponentInput, ContributorComponentOutput>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DebugTriggerRequest {
    pub(crate) event: String,
    #[serde(default)]
    pub(crate) payload: Option<Value>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DebugTriggerResponse {
    pub(crate) event_id: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DebugImproveProposalRequest {
    pub(crate) target: String,
    pub(crate) job_id: String,
    pub(crate) diff_text: String,
    #[serde(default)]
    pub(crate) requires_approval: Option<bool>,
    #[serde(default)]
    pub(crate) created_by: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DebugImproveReviewRequest {
    pub(crate) proposal_id: String,
    pub(crate) job_id: String,
    pub(crate) target: String,
    pub(crate) decision: String,
    #[serde(default)]
    pub(crate) reviewed_by: Option<String>,
    #[serde(default)]
    pub(crate) review_reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DebugImproveResponse {
    pub(crate) proposal_id: Option<String>,
    pub(crate) review_event_id: Option<String>,
    pub(crate) apply_event_id: Option<String>,
    pub(crate) applied: bool,
}

#[cfg(test)]
mod tests {
    use super::ThoughtProcessEventHistoryRequest;
    use serde_json::json;

    #[test]
    fn history_preview_accepts_only_read_only_inputs() {
        let request = serde_json::from_value::<ThoughtProcessEventHistoryRequest>(json!({
            "input": "synthetic preview",
            "history_limit": 5,
            "exclude_event_ids": ["saved-event"]
        }))
        .expect("read-only preview request");
        assert_eq!(request.input.as_deref(), Some("synthetic preview"));
        assert_eq!(request.history_limit, Some(5));
    }

    #[test]
    fn history_preview_rejects_legacy_execution_and_commit_fields() {
        for forbidden in [
            json!({"mode": "commit"}),
            json!({"events": []}),
            json!({"selected_actions": []}),
        ] {
            assert!(
                serde_json::from_value::<ThoughtProcessEventHistoryRequest>(forbidden).is_err()
            );
        }
    }
}
