use async_trait::async_trait;

use crate::conversation_recall_store::{conversation_recall_text, ConversationRecallStore};
use crate::event::Event;
use crate::event_store::EventStore;
use crate::execution_store::{EventProjectionStateRecord, ProjectionStatus};

pub(crate) const CONVERSATION_RECALL_PROJECTION: &str = "conversation-recall";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectionApplicationOutcome {
    NotApplicable,
    Projected {
        state: EventProjectionStateRecord,
    },
    Failed {
        state: EventProjectionStateRecord,
        error: String,
    },
    StateUpdateFailed {
        provider_error: Option<String>,
        state_error: String,
    },
}

#[async_trait]
pub(crate) trait ConversationRecallProjectionStateStore: Send + Sync {
    async fn get_canonical_event(&self, event_id: &str) -> Result<Option<Event>, String>;

    async fn get_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
    ) -> Result<Option<EventProjectionStateRecord>, String>;

    async fn list_repairable_projection_states(
        &self,
        projection_name: &str,
        limit: usize,
    ) -> Result<Vec<EventProjectionStateRecord>, String>;

    async fn mark_projection_projected(
        &self,
        projection_name: &str,
        event_id: &str,
        attempted_at_ms: i64,
    ) -> Result<EventProjectionStateRecord, String>;

    async fn mark_projection_failed(
        &self,
        projection_name: &str,
        event_id: &str,
        error: &str,
        attempted_at_ms: i64,
    ) -> Result<EventProjectionStateRecord, String>;
}

#[async_trait]
impl ConversationRecallProjectionStateStore for EventStore {
    async fn get_canonical_event(&self, event_id: &str) -> Result<Option<Event>, String> {
        self.get_by_id(event_id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn get_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
    ) -> Result<Option<EventProjectionStateRecord>, String> {
        EventStore::get_projection_state(self, projection_name, event_id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn list_repairable_projection_states(
        &self,
        projection_name: &str,
        limit: usize,
    ) -> Result<Vec<EventProjectionStateRecord>, String> {
        EventStore::list_repairable_projection_states(self, projection_name, limit)
            .await
            .map_err(|error| error.to_string())
    }

    async fn mark_projection_projected(
        &self,
        projection_name: &str,
        event_id: &str,
        attempted_at_ms: i64,
    ) -> Result<EventProjectionStateRecord, String> {
        EventStore::mark_projection_projected(self, projection_name, event_id, attempted_at_ms)
            .await
            .map_err(|error| error.to_string())
    }

    async fn mark_projection_failed(
        &self,
        projection_name: &str,
        event_id: &str,
        error: &str,
        attempted_at_ms: i64,
    ) -> Result<EventProjectionStateRecord, String> {
        EventStore::mark_projection_failed(self, projection_name, event_id, error, attempted_at_ms)
            .await
            .map_err(|error| error.to_string())
    }
}

pub(crate) async fn list_conversation_recall_repairs<S>(
    state_store: &S,
    projection_name: &str,
    limit: usize,
) -> Result<Vec<EventProjectionStateRecord>, String>
where
    S: ConversationRecallProjectionStateStore + ?Sized,
{
    require_known_projection(projection_name)?;
    if limit == 0 {
        return Err("projection repair list limit must be greater than zero".to_string());
    }
    state_store
        .list_repairable_projection_states(projection_name, limit)
        .await
}

pub(crate) async fn inspect_conversation_recall_projection<S>(
    state_store: &S,
    projection_name: &str,
    event_id: &str,
) -> Result<EventProjectionStateRecord, String>
where
    S: ConversationRecallProjectionStateStore + ?Sized,
{
    require_known_projection(projection_name)?;
    require_event_id(event_id)?;
    state_store
        .get_projection_state(projection_name, event_id)
        .await?
        .ok_or_else(|| {
            format!(
                "projection state not found: projection_name={projection_name} event_id={event_id}"
            )
        })
}

pub(crate) async fn apply_persisted_conversation_recall_projection<S>(
    state_store: &S,
    projector: &dyn ConversationRecallStore,
    event: &Event,
    attempted_at_ms: i64,
) -> Result<ProjectionApplicationOutcome, String>
where
    S: ConversationRecallProjectionStateStore + ?Sized,
{
    require_attempted_at(attempted_at_ms)?;
    if conversation_recall_text(event).is_none() {
        return Ok(ProjectionApplicationOutcome::NotApplicable);
    }
    let state = state_store
        .get_projection_state(CONVERSATION_RECALL_PROJECTION, &event.event_id)
        .await?
        .ok_or_else(|| {
            format!(
                "projection state not found before attempt: projection_name={} event_id={}",
                CONVERSATION_RECALL_PROJECTION, event.event_id
            )
        })?;
    validate_repairable_state(&state, CONVERSATION_RECALL_PROJECTION, &event.event_id)?;

    let provider_error = projector.upsert_event_projection(event).await.err();
    let expected_status = if provider_error.is_some() {
        ProjectionStatus::Failed
    } else {
        ProjectionStatus::Projected
    };
    let state_result = match provider_error.as_deref() {
        Some(error) => {
            state_store
                .mark_projection_failed(
                    CONVERSATION_RECALL_PROJECTION,
                    &event.event_id,
                    error,
                    attempted_at_ms,
                )
                .await
        }
        None => {
            state_store
                .mark_projection_projected(
                    CONVERSATION_RECALL_PROJECTION,
                    &event.event_id,
                    attempted_at_ms,
                )
                .await
        }
    }
    .and_then(|updated_state| {
        validate_recorded_attempt(
            &updated_state,
            &state,
            expected_status,
            provider_error.as_deref(),
            attempted_at_ms,
        )?;
        Ok(updated_state)
    });

    match (provider_error, state_result) {
        (None, Ok(state)) => Ok(ProjectionApplicationOutcome::Projected { state }),
        (Some(error), Ok(state)) => {
            eprintln!(
                "CONVERSATION_RECALL_PROJECTION_FAILED projection_name={} event_id={} error={}",
                CONVERSATION_RECALL_PROJECTION, event.event_id, error
            );
            Ok(ProjectionApplicationOutcome::Failed { state, error })
        }
        (provider_error, Err(state_error)) => {
            eprintln!(
                "CONVERSATION_RECALL_PROJECTION_STATE_UPDATE_FAILED projection_name={} event_id={} provider_error={} state_error={}",
                CONVERSATION_RECALL_PROJECTION,
                event.event_id,
                provider_error.as_deref().unwrap_or("none"),
                state_error
            );
            Ok(ProjectionApplicationOutcome::StateUpdateFailed {
                provider_error,
                state_error,
            })
        }
    }
}

pub(crate) async fn retry_conversation_recall_projection<S>(
    state_store: &S,
    projector: &dyn ConversationRecallStore,
    projection_name: &str,
    event_id: &str,
    attempted_at_ms: i64,
) -> Result<ProjectionApplicationOutcome, String>
where
    S: ConversationRecallProjectionStateStore + ?Sized,
{
    require_known_projection(projection_name)?;
    require_event_id(event_id)?;
    require_attempted_at(attempted_at_ms)?;
    let event = state_store
        .get_canonical_event(event_id)
        .await?
        .ok_or_else(|| {
            format!("canonical event not found for projection repair: event_id={event_id}")
        })?;
    if event.event_id != event_id {
        return Err(format!(
            "canonical event identity mismatch for projection repair: requested_event_id={event_id} actual_event_id={}",
            event.event_id
        ));
    }
    if conversation_recall_text(&event).is_none() {
        return Err(format!(
            "canonical event is ineligible for projection repair: projection_name={projection_name} event_id={event_id}"
        ));
    }
    apply_persisted_conversation_recall_projection(state_store, projector, &event, attempted_at_ms)
        .await
}

fn validate_repairable_state(
    state: &EventProjectionStateRecord,
    projection_name: &str,
    event_id: &str,
) -> Result<(), String> {
    if state.projection_name != projection_name || state.event_id != event_id {
        return Err(format!(
            "projection state identity mismatch: requested_projection_name={projection_name} requested_event_id={event_id} actual_projection_name={} actual_event_id={}",
            state.projection_name, state.event_id
        ));
    }
    if !matches!(
        state.status,
        ProjectionStatus::Pending | ProjectionStatus::Failed
    ) {
        return Err(format!(
            "projection state is not repairable: projection_name={projection_name} event_id={event_id} status={:?}",
            state.status
        ));
    }
    Ok(())
}

fn validate_recorded_attempt(
    state: &EventProjectionStateRecord,
    prior_state: &EventProjectionStateRecord,
    expected_status: ProjectionStatus,
    provider_error: Option<&str>,
    attempted_at_ms: i64,
) -> Result<(), String> {
    if state.projection_name != prior_state.projection_name
        || state.event_id != prior_state.event_id
    {
        return Err(format!(
            "projection attempt state identity mismatch: expected_projection_name={} expected_event_id={} actual_projection_name={} actual_event_id={}",
            prior_state.projection_name,
            prior_state.event_id,
            state.projection_name,
            state.event_id
        ));
    }
    let expected_attempt_count = prior_state.attempt_count.checked_add(1).ok_or_else(|| {
        format!(
            "projection attempt count overflow: projection_name={} event_id={}",
            state.projection_name, state.event_id
        )
    })?;
    let fields_match = state.status == expected_status
        && state.attempt_count == expected_attempt_count
        && state.last_attempt_at_ms == Some(attempted_at_ms)
        && state.updated_at_ms == attempted_at_ms
        && match expected_status {
            ProjectionStatus::Projected => {
                state.last_error.is_none() && state.projected_at_ms == Some(attempted_at_ms)
            }
            ProjectionStatus::Failed => {
                state.last_error.as_deref() == provider_error && state.projected_at_ms.is_none()
            }
            ProjectionStatus::Pending => false,
        };
    if !fields_match {
        return Err(format!(
            "projection attempt state mismatch: projection_name={} event_id={} expected_status={expected_status:?} expected_attempt_count={expected_attempt_count} attempted_at_ms={attempted_at_ms} provider_error={} actual_state={state:?}",
            state.projection_name,
            state.event_id,
            provider_error.unwrap_or("none")
        ));
    }
    Ok(())
}

fn require_known_projection(projection_name: &str) -> Result<(), String> {
    if projection_name == CONVERSATION_RECALL_PROJECTION {
        Ok(())
    } else {
        Err(format!(
            "unsupported projection repair: projection_name={projection_name}"
        ))
    }
}

fn require_event_id(event_id: &str) -> Result<(), String> {
    if event_id.trim().is_empty() {
        Err("projection repair event_id must not be empty".to_string())
    } else {
        Ok(())
    }
}

fn require_attempted_at(attempted_at_ms: i64) -> Result<(), String> {
    if attempted_at_ms < 0 {
        Err(format!(
            "projection attempt timestamp must not be negative: attempted_at_ms={attempted_at_ms}"
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::config::DbConfig;
    use crate::conversation_recall_store::ConversationRecallCandidate;
    use crate::db::Db;
    use crate::event::rehydrate_event;

    struct TestDatabase {
        db: Arc<Db>,
        store: EventStore,
        directory: PathBuf,
    }

    impl TestDatabase {
        async fn new(test_name: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "tsuki-projection-repair-{test_name}-{}",
                Uuid::new_v4()
            ));
            let config = DbConfig {
                path: directory.join("core.db").to_string_lossy().into_owned(),
                remote_url: None,
            };
            let db = Db::connect(&config).await.expect("open isolated test db");
            let store = EventStore::new(db.clone());
            Self {
                db,
                store,
                directory,
            }
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.directory) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    panic!(
                        "failed to remove isolated projection test directory {}: {error}",
                        self.directory.display()
                    );
                }
            }
        }
    }

    struct StubProjector {
        outcomes: Mutex<VecDeque<Result<(), String>>>,
        projected_events: Mutex<Vec<Event>>,
    }

    impl StubProjector {
        fn new(outcomes: impl IntoIterator<Item = Result<(), String>>) -> Self {
            Self {
                outcomes: Mutex::new(outcomes.into_iter().collect()),
                projected_events: Mutex::new(Vec::new()),
            }
        }

        fn call_count(&self) -> usize {
            self.projected_events
                .lock()
                .expect("lock projected events")
                .len()
        }

        fn projected_event_json(&self, index: usize) -> serde_json::Value {
            serde_json::to_value(
                &self.projected_events.lock().expect("lock projected events")[index],
            )
            .expect("serialize projected event")
        }
    }

    #[async_trait]
    impl ConversationRecallStore for StubProjector {
        async fn upsert_event_projection(&self, event: &Event) -> Result<(), String> {
            self.projected_events
                .lock()
                .expect("lock projected events")
                .push(event.clone());
            self.outcomes
                .lock()
                .expect("lock projection outcomes")
                .pop_front()
                .expect("projection call exceeded configured outcomes")
        }

        async fn search_event_projections(
            &self,
            _input_text: &str,
            _limit: usize,
        ) -> Result<Vec<ConversationRecallCandidate>, String> {
            panic!("projection repair must not search conversation recall")
        }
    }

    #[derive(Clone)]
    struct FailingMarkStore {
        inner: EventStore,
        error: String,
    }

    #[async_trait]
    impl ConversationRecallProjectionStateStore for FailingMarkStore {
        async fn get_canonical_event(&self, event_id: &str) -> Result<Option<Event>, String> {
            self.inner
                .get_by_id(event_id)
                .await
                .map_err(|error| error.to_string())
        }

        async fn get_projection_state(
            &self,
            projection_name: &str,
            event_id: &str,
        ) -> Result<Option<EventProjectionStateRecord>, String> {
            self.inner
                .get_projection_state(projection_name, event_id)
                .await
                .map_err(|error| error.to_string())
        }

        async fn list_repairable_projection_states(
            &self,
            projection_name: &str,
            limit: usize,
        ) -> Result<Vec<EventProjectionStateRecord>, String> {
            self.inner
                .list_repairable_projection_states(projection_name, limit)
                .await
                .map_err(|error| error.to_string())
        }

        async fn mark_projection_projected(
            &self,
            _projection_name: &str,
            _event_id: &str,
            _attempted_at_ms: i64,
        ) -> Result<EventProjectionStateRecord, String> {
            Err(self.error.clone())
        }

        async fn mark_projection_failed(
            &self,
            _projection_name: &str,
            _event_id: &str,
            _error: &str,
            _attempted_at_ms: i64,
        ) -> Result<EventProjectionStateRecord, String> {
            Err(self.error.clone())
        }
    }

    fn eligible_event(event_id: &str, text: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "user".to_string(),
            "text".to_string(),
            json!({"text": text}),
            vec!["input".to_string(), "type:message".to_string()],
        )
    }

    fn ineligible_event(event_id: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "decision".to_string(),
            "text".to_string(),
            json!({"text": "internal"}),
            vec!["decision".to_string()],
        )
    }

    #[tokio::test]
    async fn eligible_append_creates_pending_state_and_ineligible_append_skips_it() {
        let test_db = TestDatabase::new("append-state").await;
        let eligible = eligible_event("eligible-event", "hello");
        test_db.store.append(&eligible).await.unwrap();

        let state = test_db
            .store
            .get_projection_state(CONVERSATION_RECALL_PROJECTION, &eligible.event_id)
            .await
            .unwrap()
            .expect("eligible event must have pending projection state");
        assert_eq!(state.status, ProjectionStatus::Pending);
        assert_eq!(state.attempt_count, 0);
        assert_eq!(state.last_error, None);
        assert_eq!(state.last_attempt_at_ms, None);
        assert_eq!(state.projected_at_ms, None);

        let ineligible = ineligible_event("ineligible-event");
        test_db.store.append(&ineligible).await.unwrap();
        assert!(test_db
            .store
            .get_projection_state(CONVERSATION_RECALL_PROJECTION, &ineligible.event_id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn pending_state_insert_failure_rolls_back_new_canonical_event() {
        let test_db = TestDatabase::new("append-rollback").await;
        let event = eligible_event("rolled-back-event", "hello");

        let error = test_db
            .db
            .insert_event_with_projection_state(&event, CONVERSATION_RECALL_PROJECTION, -1)
            .await
            .expect_err("invalid pending state must roll back canonical insert");

        assert!(error.to_string().contains("must not be negative"));
        assert!(test_db
            .store
            .get_by_id(&event.event_id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn successful_and_failed_attempts_update_durable_state() {
        let test_db = TestDatabase::new("attempt-results").await;
        let projected_event = eligible_event("projected-event", "one");
        let failed_event = eligible_event("failed-event", "two");
        test_db.store.append(&projected_event).await.unwrap();
        test_db.store.append(&failed_event).await.unwrap();

        let success = StubProjector::new([Ok(())]);
        let outcome = apply_persisted_conversation_recall_projection(
            &test_db.store,
            &success,
            &projected_event,
            10,
        )
        .await
        .unwrap();
        let ProjectionApplicationOutcome::Projected { state } = outcome else {
            panic!("successful projection must report projected state");
        };
        assert_eq!(state.status, ProjectionStatus::Projected);
        assert_eq!(state.attempt_count, 1);
        assert_eq!(state.last_attempt_at_ms, Some(10));
        assert_eq!(state.projected_at_ms, Some(10));
        assert_eq!(state.last_error, None);

        let failure = StubProjector::new([Err("graph unavailable".to_string())]);
        let outcome = apply_persisted_conversation_recall_projection(
            &test_db.store,
            &failure,
            &failed_event,
            20,
        )
        .await
        .unwrap();
        let ProjectionApplicationOutcome::Failed { state, error } = outcome else {
            panic!("failed projection must report durable failed state");
        };
        assert_eq!(error, "graph unavailable");
        assert_eq!(state.status, ProjectionStatus::Failed);
        assert_eq!(state.attempt_count, 1);
        assert_eq!(state.last_attempt_at_ms, Some(20));
        assert_eq!(state.projected_at_ms, None);
        assert_eq!(state.last_error.as_deref(), Some("graph unavailable"));
    }

    #[tokio::test]
    async fn retry_replays_exact_canonical_event_without_mutating_history() {
        let test_db = TestDatabase::new("exact-retry").await;
        let event = eligible_event("repair-event", "exact original text");
        test_db.store.append(&event).await.unwrap();
        let initial_failure = StubProjector::new([Err("first failure".to_string())]);
        apply_persisted_conversation_recall_projection(
            &test_db.store,
            &initial_failure,
            &event,
            10,
        )
        .await
        .unwrap();
        let before = test_db
            .store
            .get_by_id(&event.event_id)
            .await
            .unwrap()
            .expect("canonical event must exist");
        let before_json = serde_json::to_value(&before).unwrap();
        let before_count = test_db.store.latest(100).await.unwrap().len();

        let retry = StubProjector::new([Ok(())]);
        let outcome = retry_conversation_recall_projection(
            &test_db.store,
            &retry,
            CONVERSATION_RECALL_PROJECTION,
            &event.event_id,
            20,
        )
        .await
        .unwrap();
        let ProjectionApplicationOutcome::Projected { state } = outcome else {
            panic!("successful repair must report projected state");
        };

        assert_eq!(state.attempt_count, 2);
        assert_eq!(state.last_attempt_at_ms, Some(20));
        assert_eq!(state.projected_at_ms, Some(20));
        assert_eq!(retry.call_count(), 1);
        assert_eq!(retry.projected_event_json(0), before_json);
        let after = test_db
            .store
            .get_by_id(&event.event_id)
            .await
            .unwrap()
            .expect("canonical event must remain");
        assert_eq!(serde_json::to_value(after).unwrap(), before_json);
        assert_eq!(test_db.store.latest(100).await.unwrap().len(), before_count);
    }

    #[tokio::test]
    async fn failed_retry_records_the_new_concrete_error() {
        let test_db = TestDatabase::new("failed-retry").await;
        let event = eligible_event("repair-event", "hello");
        test_db.store.append(&event).await.unwrap();
        let initial_failure = StubProjector::new([Err("first failure".to_string())]);
        apply_persisted_conversation_recall_projection(
            &test_db.store,
            &initial_failure,
            &event,
            10,
        )
        .await
        .unwrap();

        let retry_failure = StubProjector::new([Err("second concrete failure".to_string())]);
        let outcome = retry_conversation_recall_projection(
            &test_db.store,
            &retry_failure,
            CONVERSATION_RECALL_PROJECTION,
            &event.event_id,
            20,
        )
        .await
        .unwrap();
        let ProjectionApplicationOutcome::Failed { state, error } = outcome else {
            panic!("failed repair must remain failed");
        };

        assert_eq!(error, "second concrete failure");
        assert_eq!(state.status, ProjectionStatus::Failed);
        assert_eq!(state.attempt_count, 2);
        assert_eq!(state.last_attempt_at_ms, Some(20));
        assert_eq!(state.last_error.as_deref(), Some("second concrete failure"));
    }

    #[tokio::test]
    async fn repair_list_and_detail_are_database_only() {
        let test_db = TestDatabase::new("read-only-inspection").await;
        let first = eligible_event("first-event", "one");
        let second = eligible_event("second-event", "two");
        test_db
            .db
            .insert_event_with_projection_state(&first, CONVERSATION_RECALL_PROJECTION, 20)
            .await
            .unwrap();
        test_db
            .db
            .insert_event_with_projection_state(&second, CONVERSATION_RECALL_PROJECTION, 10)
            .await
            .unwrap();

        let listed =
            list_conversation_recall_repairs(&test_db.store, CONVERSATION_RECALL_PROJECTION, 10)
                .await
                .unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|state| state.event_id.as_str())
                .collect::<Vec<_>>(),
            vec!["second-event", "first-event"]
        );
        let detail = inspect_conversation_recall_projection(
            &test_db.store,
            CONVERSATION_RECALL_PROJECTION,
            "first-event",
        )
        .await
        .unwrap();
        assert_eq!(detail.event_id, "first-event");
        assert_eq!(detail.status, ProjectionStatus::Pending);
        assert_eq!(detail.attempt_count, 0);
    }

    #[tokio::test]
    async fn invalid_repairs_fail_before_provider_invocation() {
        let test_db = TestDatabase::new("invalid-repairs").await;
        let no_calls = StubProjector::new(std::iter::empty::<Result<(), String>>());

        let error = retry_conversation_recall_projection(
            &test_db.store,
            &no_calls,
            "unknown-projection",
            "missing-event",
            10,
        )
        .await
        .expect_err("unknown projection must fail");
        assert!(error.contains("unsupported projection repair"));

        let error = retry_conversation_recall_projection(
            &test_db.store,
            &no_calls,
            CONVERSATION_RECALL_PROJECTION,
            "missing-event",
            10,
        )
        .await
        .expect_err("missing canonical event must fail");
        assert!(error.contains("canonical event not found"));

        let ineligible = ineligible_event("ineligible-event");
        test_db.db.insert_event(&ineligible).await.unwrap();
        let error = retry_conversation_recall_projection(
            &test_db.store,
            &no_calls,
            CONVERSATION_RECALL_PROJECTION,
            &ineligible.event_id,
            10,
        )
        .await
        .expect_err("ineligible canonical event must fail");
        assert!(error.contains("ineligible"));

        let projected = eligible_event("projected-event", "done");
        test_db.store.append(&projected).await.unwrap();
        test_db
            .store
            .mark_projection_projected(CONVERSATION_RECALL_PROJECTION, &projected.event_id, 10)
            .await
            .unwrap();
        let error = retry_conversation_recall_projection(
            &test_db.store,
            &no_calls,
            CONVERSATION_RECALL_PROJECTION,
            &projected.event_id,
            20,
        )
        .await
        .expect_err("projected state must not be retried");
        assert!(error.contains("not repairable"));
        assert_eq!(no_calls.call_count(), 0);
    }

    #[tokio::test]
    async fn state_update_failure_leaves_pending_lag_visible() {
        let test_db = TestDatabase::new("state-update-failure").await;
        let event = eligible_event("pending-event", "hello");
        test_db.store.append(&event).await.unwrap();
        let failing_store = FailingMarkStore {
            inner: test_db.store.clone(),
            error: "projection state write failed".to_string(),
        };
        let projector = StubProjector::new([Ok(())]);

        let outcome =
            apply_persisted_conversation_recall_projection(&failing_store, &projector, &event, 10)
                .await
                .unwrap();
        assert_eq!(
            outcome,
            ProjectionApplicationOutcome::StateUpdateFailed {
                provider_error: None,
                state_error: "projection state write failed".to_string(),
            }
        );
        let state = test_db
            .store
            .get_projection_state(CONVERSATION_RECALL_PROJECTION, &event.event_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.status, ProjectionStatus::Pending);
        assert_eq!(state.attempt_count, 0);
        assert_eq!(projector.call_count(), 1);
    }
}
