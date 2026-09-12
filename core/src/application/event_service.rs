use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::broadcast;

use crate::app_state::AppState;
use crate::conversation_recall_store::ConversationRecallStore;
use crate::{db::DbResult, event::Event, event_store::EventStore};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EventProjectionStatus {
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
trait EventAppender: Send + Sync {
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
        &state.services.tx,
        state.services.conversation_recall_store.as_ref(),
        event,
    )
    .await
}

async fn persist_publish_and_project(
    event_store: &dyn EventAppender,
    tx: &broadcast::Sender<Event>,
    conversation_recall_store: &dyn ConversationRecallStore,
    event: Event,
) -> Result<EventRecordOutcome, EventRecordError> {
    if let Err(err) = event_store.append(&event).await {
        let failure = EventRecordError {
            event_id: event.event_id.clone(),
            source: event.source.clone(),
            error: err.to_string(),
        };
        eprintln!("EVENT_PERSISTENCE_ERROR {}", failure);
        return Err(failure);
    }

    Ok(publish_and_project(tx, conversation_recall_store, event).await)
}

async fn publish_and_project(
    tx: &broadcast::Sender<Event>,
    conversation_recall_store: &dyn ConversationRecallStore,
    event: Event,
) -> EventRecordOutcome {
    let _ = tx.send(event.clone());
    log_event(&event);
    let projection = match conversation_recall_store
        .upsert_event_projection(&event)
        .await
    {
        Ok(()) => EventProjectionStatus::Synchronized,
        Err(error) => {
            eprintln!(
                "CONVERSATION_RECALL_PROJECTION_PENDING event_id={} error={}",
                event.event_id, error
            );
            EventProjectionStatus::PendingRepair { error }
        }
    };

    EventRecordOutcome {
        event_id: event.event_id,
        projection,
    }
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
        conversation_recall_store::{ConversationRecallCandidate, ConversationRecallStore},
        db::DbResult,
        event::{contracts::input_text, Event},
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

        let outcome = publish_and_project(&tx, &projection, event).await;

        assert_eq!(outcome.event_id, event_id);
        assert_eq!(outcome.projection, EventProjectionStatus::Synchronized);
        assert_eq!(projection_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            rx.try_recv().expect("event must be published").event_id,
            event_id
        );
    }
}
