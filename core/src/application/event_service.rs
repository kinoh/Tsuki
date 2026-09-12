use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use tokio::sync::broadcast;

use crate::app_state::AppState;
use crate::conversation_recall_projection::{
    apply_persisted_conversation_recall_projection, ConversationRecallProjectionStateStore,
    ProjectionApplicationOutcome,
};
use crate::conversation_recall_store::{conversation_recall_text, ConversationRecallStore};
use crate::{db::DbResult, event::Event, event_store::EventStore};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EventProjectionStatus {
    NotApplicable,
    Synchronized,
    PendingRepair { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EventRecordOutcome {
    pub(crate) event_id: String,
    pub(crate) projection: EventProjectionStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EventRecordError {
    pub(crate) event_id: String,
    pub(crate) source: String,
    pub(crate) error: String,
}

impl std::fmt::Display for EventRecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "canonical event persistence failed: event_id={} source={} error={}",
            self.event_id, self.source, self.error
        )
    }
}

impl std::error::Error for EventRecordError {}

#[async_trait]
trait EventAppender: ConversationRecallProjectionStateStore {
    async fn append(&self, event: &Event) -> DbResult<()>;
}

#[async_trait]
impl EventAppender for EventStore {
    async fn append(&self, event: &Event) -> DbResult<()> {
        EventStore::append(self, event).await
    }
}

pub(crate) fn build_emit_event_callback(
    event_store: Arc<EventStore>,
    tx: broadcast::Sender<Event>,
    conversation_recall_store: Arc<dyn ConversationRecallStore>,
) -> Arc<dyn Fn(Event) + Send + Sync> {
    Arc::new(move |event: Event| {
        let event_store = event_store.clone();
        let tx = tx.clone();
        let conversation_recall_store = conversation_recall_store.clone();
        tokio::spawn(async move {
            if let Err(err) = persist_publish_and_project(
                event_store.as_ref(),
                &tx,
                conversation_recall_store.as_ref(),
                event,
            )
            .await
            {
                eprintln!("ASYNC_EVENT_EMIT_FAILED {}", err);
            }
        });
    })
}

pub(crate) async fn record_event(
    state: &AppState,
    event: Event,
) -> Result<EventRecordOutcome, EventRecordError> {
    persist_publish_and_project(
        state.services.event_store.as_ref(),
        &state.services.tx,
        state.services.conversation_recall_store.as_ref(),
        event,
    )
    .await
}

pub(crate) async fn publish_and_project_persisted_event(
    state: &AppState,
    event: Event,
) -> EventRecordOutcome {
    publish_and_project(
        state.services.event_store.as_ref(),
        &state.services.tx,
        state.services.conversation_recall_store.as_ref(),
        event,
    )
    .await
}

async fn persist_publish_and_project<S>(
    event_store: &S,
    tx: &broadcast::Sender<Event>,
    conversation_recall_store: &dyn ConversationRecallStore,
    event: Event,
) -> Result<EventRecordOutcome, EventRecordError>
where
    S: EventAppender + ?Sized,
{
    if let Err(err) = event_store.append(&event).await {
        let failure = EventRecordError {
            event_id: event.event_id.clone(),
            source: event.source.clone(),
            error: err.to_string(),
        };
        eprintln!("EVENT_PERSISTENCE_ERROR {}", failure);
        return Err(failure);
    }

    Ok(publish_and_project(event_store, tx, conversation_recall_store, event).await)
}

async fn publish_and_project<S>(
    state_store: &S,
    tx: &broadcast::Sender<Event>,
    conversation_recall_store: &dyn ConversationRecallStore,
    event: Event,
) -> EventRecordOutcome
where
    S: ConversationRecallProjectionStateStore + ?Sized,
{
    let _ = tx.send(event.clone());
    log_event(&event);
    let projection = if conversation_recall_text(&event).is_none() {
        EventProjectionStatus::NotApplicable
    } else {
        match system_epoch_milliseconds() {
            Ok(attempted_at_ms) => match apply_persisted_conversation_recall_projection(
                state_store,
                conversation_recall_store,
                &event,
                attempted_at_ms,
            )
            .await
            {
                Ok(ProjectionApplicationOutcome::NotApplicable) => {
                    EventProjectionStatus::NotApplicable
                }
                Ok(ProjectionApplicationOutcome::Projected { .. }) => {
                    EventProjectionStatus::Synchronized
                }
                Ok(ProjectionApplicationOutcome::Failed { error, .. }) => {
                    EventProjectionStatus::PendingRepair { error }
                }
                Ok(ProjectionApplicationOutcome::StateUpdateFailed {
                    provider_error,
                    state_error,
                }) => EventProjectionStatus::PendingRepair {
                    error: format!(
                        "projection state update failed after provider_error={}: {state_error}",
                        provider_error.as_deref().unwrap_or("none")
                    ),
                },
                Err(error) => {
                    eprintln!(
                        "CONVERSATION_RECALL_PROJECTION_PENDING event_id={} error={}",
                        event.event_id, error
                    );
                    EventProjectionStatus::PendingRepair { error }
                }
            },
            Err(error) => {
                eprintln!(
                    "CONVERSATION_RECALL_PROJECTION_PENDING event_id={} error={}",
                    event.event_id, error
                );
                EventProjectionStatus::PendingRepair { error }
            }
        }
    };

    EventRecordOutcome {
        event_id: event.event_id,
        projection,
    }
}

fn system_epoch_milliseconds() -> Result<i64, String> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock precedes Unix epoch: {error}"))?;
    i64::try_from(elapsed.as_millis())
        .map_err(|_| "system time exceeds the supported projection timestamp range".to_string())
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    value.chars().take(max).collect::<String>() + "…"
}

fn log_event(event: &Event) {
    let tags = if event.meta.tags.is_empty() {
        "none".to_string()
    } else {
        event.meta.tags.join(",")
    };
    let payload_text = event
        .payload
        .get("text")
        .and_then(|value| value.as_str())
        .map(|value| truncate(value, 120))
        .unwrap_or_else(|| truncate(&event.payload.to_string(), 120));
    println!(
        "EVENT ts={} source={} modality={} tags={} payload={}",
        event.ts, event.source, event.modality, tags, payload_text
    );
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use async_trait::async_trait;
    use tokio::sync::broadcast::error::TryRecvError;

    use super::{
        persist_publish_and_project, publish_and_project, EventAppender, EventProjectionStatus,
        EventRecordError,
    };
    use crate::{
        conversation_recall_projection::ConversationRecallProjectionStateStore,
        conversation_recall_store::{ConversationRecallCandidate, ConversationRecallStore},
        db::DbResult,
        event::{contracts::input_text, rehydrate_event, Event},
        execution_store::{EventProjectionStateRecord, ProjectionStatus},
    };

    struct StubAppender {
        error: Option<String>,
        calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl EventAppender for StubAppender {
        async fn append(&self, _event: &Event) -> DbResult<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match &self.error {
                Some(error) => Err(std::io::Error::other(error.clone()).into()),
                None => Ok(()),
            }
        }
    }

    #[async_trait]
    impl ConversationRecallProjectionStateStore for StubAppender {
        async fn get_canonical_event(&self, _event_id: &str) -> Result<Option<Event>, String> {
            panic!("canonical event lookup must not run during initial projection")
        }

        async fn get_projection_state(
            &self,
            projection_name: &str,
            event_id: &str,
        ) -> Result<Option<EventProjectionStateRecord>, String> {
            Ok(Some(projection_state(
                projection_name,
                event_id,
                ProjectionStatus::Pending,
                0,
                None,
            )))
        }

        async fn list_repairable_projection_states(
            &self,
            _projection_name: &str,
            _limit: usize,
        ) -> Result<Vec<EventProjectionStateRecord>, String> {
            panic!("projection list must not run while recording an event")
        }

        async fn mark_projection_projected(
            &self,
            projection_name: &str,
            event_id: &str,
            attempted_at_ms: i64,
        ) -> Result<EventProjectionStateRecord, String> {
            Ok(projection_state(
                projection_name,
                event_id,
                ProjectionStatus::Projected,
                1,
                Some(attempted_at_ms),
            ))
        }

        async fn mark_projection_failed(
            &self,
            projection_name: &str,
            event_id: &str,
            error: &str,
            attempted_at_ms: i64,
        ) -> Result<EventProjectionStateRecord, String> {
            let mut state = projection_state(
                projection_name,
                event_id,
                ProjectionStatus::Failed,
                1,
                Some(attempted_at_ms),
            );
            state.last_error = Some(error.to_string());
            Ok(state)
        }
    }

    fn projection_state(
        projection_name: &str,
        event_id: &str,
        status: ProjectionStatus,
        attempt_count: i64,
        attempted_at_ms: Option<i64>,
    ) -> EventProjectionStateRecord {
        EventProjectionStateRecord {
            projection_name: projection_name.to_string(),
            event_id: event_id.to_string(),
            status,
            attempt_count,
            last_error: None,
            last_attempt_at_ms: attempted_at_ms,
            projected_at_ms: if status == ProjectionStatus::Projected {
                attempted_at_ms
            } else {
                None
            },
            updated_at_ms: attempted_at_ms.unwrap_or(1),
        }
    }

    struct StubProjection {
        error: Option<String>,
        calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl ConversationRecallStore for StubProjection {
        async fn upsert_event_projection(&self, _event: &Event) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match &self.error {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }

        async fn search_event_projections(
            &self,
            _input_text: &str,
            _limit: usize,
        ) -> Result<Vec<ConversationRecallCandidate>, String> {
            panic!("search must not be called while recording an event")
        }
    }

    #[tokio::test]
    async fn canonical_failure_prevents_publication_and_projection() {
        let append_calls = Arc::new(AtomicUsize::new(0));
        let projection_calls = Arc::new(AtomicUsize::new(0));
        let appender = StubAppender {
            error: Some("disk unavailable".to_string()),
            calls: append_calls.clone(),
        };
        let projection = StubProjection {
            error: None,
            calls: projection_calls.clone(),
        };
        let (tx, mut rx) = tokio::sync::broadcast::channel(2);
        let event = input_text("user", "message", "hello");
        let event_id = event.event_id.clone();

        let result = persist_publish_and_project(&appender, &tx, &projection, event).await;

        assert_eq!(append_calls.load(Ordering::SeqCst), 1);
        assert_eq!(projection_calls.load(Ordering::SeqCst), 0);
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
        assert_eq!(
            result,
            Err(EventRecordError {
                event_id,
                source: "user".to_string(),
                error: "disk unavailable".to_string(),
            })
        );
    }

    #[tokio::test]
    async fn projection_failure_is_visible_after_canonical_publication() {
        let appender = StubAppender {
            error: None,
            calls: Arc::new(AtomicUsize::new(0)),
        };
        let projection = StubProjection {
            error: Some("graph unavailable".to_string()),
            calls: Arc::new(AtomicUsize::new(0)),
        };
        let (tx, mut rx) = tokio::sync::broadcast::channel(2);
        let event = input_text("user", "message", "hello");
        let event_id = event.event_id.clone();

        let outcome = persist_publish_and_project(&appender, &tx, &projection, event)
            .await
            .expect("canonical append must succeed");

        assert_eq!(outcome.event_id, event_id);
        assert_eq!(
            outcome.projection,
            EventProjectionStatus::PendingRepair {
                error: "graph unavailable".to_string(),
            }
        );
        assert_eq!(
            rx.try_recv().expect("event must be published").event_id,
            event_id
        );
    }

    #[tokio::test]
    async fn already_persisted_event_is_published_and_projected_without_an_append_boundary() {
        let projection_calls = Arc::new(AtomicUsize::new(0));
        let projection = StubProjection {
            error: None,
            calls: projection_calls.clone(),
        };
        let (tx, mut rx) = tokio::sync::broadcast::channel(2);
        let event = input_text("user", "message", "hello");
        let event_id = event.event_id.clone();

        let appender = StubAppender {
            error: None,
            calls: Arc::new(AtomicUsize::new(0)),
        };
        let outcome = publish_and_project(&appender, &tx, &projection, event).await;

        assert_eq!(outcome.event_id, event_id);
        assert_eq!(outcome.projection, EventProjectionStatus::Synchronized);
        assert_eq!(projection_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            rx.try_recv().expect("event must be published").event_id,
            event_id
        );
    }

    #[tokio::test]
    async fn ineligible_event_is_published_without_projection_attempt() {
        let projection_calls = Arc::new(AtomicUsize::new(0));
        let projection = StubProjection {
            error: None,
            calls: projection_calls.clone(),
        };
        let appender = StubAppender {
            error: None,
            calls: Arc::new(AtomicUsize::new(0)),
        };
        let (tx, mut rx) = tokio::sync::broadcast::channel(2);
        let event = rehydrate_event(
            "internal-event".to_string(),
            "2026-09-12T00:00:00Z".to_string(),
            "decision".to_string(),
            "text".to_string(),
            serde_json::json!({"text": "internal"}),
            vec!["decision".to_string()],
        );

        let outcome = publish_and_project(&appender, &tx, &projection, event).await;

        assert_eq!(outcome.projection, EventProjectionStatus::NotApplicable);
        assert_eq!(projection_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            rx.try_recv().expect("event must be published").event_id,
            "internal-event"
        );
    }
}
