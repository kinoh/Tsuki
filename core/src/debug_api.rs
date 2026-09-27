use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    application::component_experiment_service::{
        ComponentExperimentConfig, ComponentExperimentEnvelope,
    },
    application::full_experiment_service::{
        FullExperimentConfig, FullExperimentResult, FullExperimentTemplate,
    },
    application::thought_process_service::{
        ActionComponentInput, ActionComponentOutput, CognitionComponentInput,
        CognitionComponentOutput, ContributorComponentInput, ContributorComponentOutput,
        DecisionComponentInput, DecisionOutput,
    },
    event::Event,
    execution_store::{
        CallUsageRecord, ComponentCallRecord, EventProjectionStateRecord, ExecutionEventReference,
        ExecutionRecord,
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CognitionExperimentRunRequest {
    pub(crate) input: CognitionComponentInput,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionExecutionExperimentRunRequest {
    pub(crate) input: ActionComponentInput,
}

#[derive(Debug, Serialize)]
pub(crate) struct CognitionExperimentRunResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) result:
        ComponentExperimentEnvelope<CognitionComponentInput, CognitionComponentOutput>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ActionExecutionExperimentRunResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) result: ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput>,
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
#[serde(deny_unknown_fields)]
pub(crate) struct FullExperimentRunRequest {
    pub(crate) input: CognitionComponentInput,
    pub(crate) configuration: FullExperimentConfig,
}

#[derive(Debug, Serialize)]
pub(crate) struct FullExperimentTemplateResponse {
    pub(crate) input: CognitionComponentInput,
    pub(crate) configuration: FullExperimentConfig,
}

impl From<FullExperimentTemplate> for FullExperimentTemplateResponse {
    fn from(template: FullExperimentTemplate) -> Self {
        Self {
            input: template.input,
            configuration: template.configuration,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct FullExperimentRunResponse {
    pub(crate) execution: ExecutionRecord,
    pub(crate) result: FullExperimentResult,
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
    use super::*;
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

    const COGNITION_INPUT: &str =
        include_str!("../tests/fixtures/component-experiments/cognition-input.json");
    const ACTION_INPUT: &str =
        include_str!("../tests/fixtures/component-experiments/action-execution-input.json");

    #[test]
    fn stateful_requests_accept_only_typed_input_without_llm_or_queue_controls() {
        let cognition: Value = serde_json::from_str(COGNITION_INPUT).unwrap();
        let action: Value = serde_json::from_str(ACTION_INPUT).unwrap();
        assert!(serde_json::from_value::<CognitionExperimentRunRequest>(
            json!({"input": cognition})
        )
        .is_ok());
        assert!(
            serde_json::from_value::<ActionExecutionExperimentRunRequest>(json!({"input": action}))
                .is_ok()
        );
        for field in [
            "configuration",
            "claim_token",
            "worker_id",
            "eligible_at_ms",
            "retry",
        ] {
            let mut request = json!({"input": cognition});
            request[field] = Value::Null;
            assert!(
                serde_json::from_value::<CognitionExperimentRunRequest>(request).is_err(),
                "{field}"
            );
            let mut request = json!({"input": action});
            request[field] = Value::Null;
            assert!(
                serde_json::from_value::<ActionExecutionExperimentRunRequest>(request).is_err(),
                "{field}"
            );
        }
    }

    #[tokio::test]
    async fn stateful_responses_wrap_actual_persisted_envelopes_and_match_shared_fixtures() {
        use crate::application::component_experiment_service::ComponentExperimentPersistenceRequest;
        use crate::application::thought_process_service::{
            execute_persisted_isolated_action_experiment,
            execute_persisted_isolated_cognition_experiment,
        };
        use crate::config::DbConfig;
        use crate::db::Db;
        use crate::execution_store::ExecutionStore;
        let db = Db::connect(&DbConfig {
            path: ":memory:".into(),
            remote_url: None,
        })
        .await
        .unwrap();
        let store = ExecutionStore::new(db);
        let request = ComponentExperimentPersistenceRequest::new_now().unwrap();
        let (result, execution) = execute_persisted_isolated_cognition_experiment(
            &store,
            request,
            serde_json::from_str(COGNITION_INPUT).unwrap(),
        )
        .await
        .unwrap();
        let cognition =
            serde_json::to_value(CognitionExperimentRunResponse { execution, result }).unwrap();
        assert_eq!(
            cognition["result"]["output"],
            serde_json::from_str::<Value>(include_str!(
                "../tests/fixtures/component-experiments/cognition-output.json"
            ))
            .unwrap()
        );
        let request = ComponentExperimentPersistenceRequest::new_now().unwrap();
        let (result, execution) = execute_persisted_isolated_action_experiment(
            &store,
            request,
            serde_json::from_str(ACTION_INPUT).unwrap(),
        )
        .await
        .unwrap();
        let action =
            serde_json::to_value(ActionExecutionExperimentRunResponse { execution, result })
                .unwrap();
        assert_eq!(
            action["result"]["output"],
            serde_json::from_str::<Value>(include_str!(
                "../tests/fixtures/component-experiments/action-execution-output.json"
            ))
            .unwrap()
        );
        for response in [cognition, action] {
            assert_eq!(response.as_object().unwrap().len(), 2);
            assert_eq!(response["result"]["state"], "completed");
            assert_eq!(response["execution"]["status"], "completed");
            assert_eq!(response["execution"]["mode"], "experiment");
            assert!(response["result"].get("provider_request_budget").is_none());
            assert_eq!(response["result"]["calls"], json!([]));
            assert!(response["result"].get("configuration").is_none());
            assert!(response["result"].get("rendered_prompt").is_none());
            let id = response["execution"]["execution_id"].as_str().unwrap();
            let stored = store.list_component_calls(id).await.unwrap();
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].input, response["result"]["input"]);
            assert_eq!(
                stored[0].output.as_ref().unwrap(),
                &response["result"]["output"]
            );
            assert_eq!(
                stored[0].memory_observations.as_ref().unwrap(),
                &response["result"]["memory_observations"]
            );
            assert!(store.list_call_usage(id).await.unwrap().is_empty());
        }
    }
}
