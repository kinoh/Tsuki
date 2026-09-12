use std::time::{SystemTime, UNIX_EPOCH};

use crate::conversation_recall_projection::CONVERSATION_RECALL_PROJECTION;
use crate::conversation_recall_store::conversation_recall_text;
use crate::db::{Db, DbResult};
use crate::event::Event;
use crate::execution_store::EventProjectionStateRecord;
use std::sync::Arc;

#[derive(Clone)]
pub struct EventStore {
    db: Arc<Db>,
}

impl EventStore {
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub async fn append(&self, event: &Event) -> DbResult<()> {
        if conversation_recall_text(event).is_some() {
            self.db
                .insert_event_with_projection_state(
                    event,
                    CONVERSATION_RECALL_PROJECTION,
                    system_epoch_milliseconds()?,
                )
                .await
        } else {
            self.db.insert_event(event).await
        }
    }

    pub async fn latest(&self, limit: usize) -> DbResult<Vec<Event>> {
        self.db.load_latest_events(limit).await
    }

    pub async fn get_by_id(&self, event_id: &str) -> DbResult<Option<Event>> {
        self.db.get_event_by_id(event_id).await
    }

    pub(crate) async fn get_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
    ) -> DbResult<Option<EventProjectionStateRecord>> {
        self.db
            .get_event_projection_state(projection_name, event_id)
            .await
    }

    pub(crate) async fn list_repairable_projection_states(
        &self,
        projection_name: &str,
        limit: usize,
    ) -> DbResult<Vec<EventProjectionStateRecord>> {
        self.db
            .list_repairable_event_projection_states(projection_name, limit)
            .await
    }

    pub(crate) async fn mark_projection_projected(
        &self,
        projection_name: &str,
        event_id: &str,
        attempted_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        self.db
            .mark_event_projection_projected(projection_name, event_id, attempted_at_ms)
            .await
    }

    pub(crate) async fn mark_projection_failed(
        &self,
        projection_name: &str,
        event_id: &str,
        error: &str,
        attempted_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        self.db
            .mark_event_projection_failed(projection_name, event_id, error, attempted_at_ms)
            .await
    }

    pub async fn list(
        &self,
        limit: usize,
        before_ts: Option<&str>,
        desc: bool,
    ) -> DbResult<Vec<Event>> {
        self.db.load_events(limit, before_ts, desc).await
    }

    pub async fn list_before_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<Event>> {
        self.db
            .load_events_before_anchor(anchor_ts, anchor_event_id, limit)
            .await
    }

    pub async fn list_after_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<Event>> {
        self.db
            .load_events_after_anchor(anchor_ts, anchor_event_id, limit)
            .await
    }
}

fn system_epoch_milliseconds() -> DbResult<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            std::io::Error::other(format!(
                "system clock precedes Unix epoch while creating projection state: {error}"
            ))
        })?;
    i64::try_from(elapsed.as_millis()).map_err(|_| {
        std::io::Error::other("system time exceeds the supported projection timestamp range").into()
    })
}
