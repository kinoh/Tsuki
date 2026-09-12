use crate::clock::now_iso8601;
use crate::config::DbConfig;
use crate::event::Event;
use crate::execution_store::{
    CallUsageRecord, ComponentCallOutcome, ComponentCallRecord, ComponentCallStatus,
    EventProjectionStateRecord, EventReferenceKind, ExecutionEventReference, ExecutionMode,
    ExecutionRecord, ExecutionStatus, ExecutionTerminalOutcome, NewComponentCall, NewExecution,
    NewExecutionEventReference, PaidCallKind, ProjectionStatus,
};
use libsql::{params, Connection, Row};
use serde_json::Value;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

pub type DbResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone)]
pub struct RuntimeConfigRecord {
    pub enable_notification: bool,
    pub enable_sensory: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct AdminSessionRecord {
    pub session_id: String,
    pub created_at: String,
    pub last_seen_at: String,
    pub password_fingerprint: String,
}

pub struct Db {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone)]
pub struct UsageStatRecord {
    pub id: String,
    pub user_id: String,
    pub agent_name: String,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct UsageMetricsSummary {
    pub total_messages: i64,
    pub total_users: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub reasoning_tokens: i64,
    pub cached_input_tokens: i64,
}

impl Db {
    pub async fn connect(config: &DbConfig) -> DbResult<Arc<Self>> {
        let db_path = config.path.clone();
        if let Some(parent) = Path::new(&db_path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let db = if let Some(url) = config.remote_url.clone() {
            let token = std::env::var("TURSO_AUTH_TOKEN").map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "TURSO_AUTH_TOKEN is required for remote databases",
                )
            })?;
            libsql::Builder::new_remote_replica(&db_path, url, token)
                .build()
                .await?
        } else {
            libsql::Builder::new_local(&db_path).build().await?
        };

        let conn = db.connect()?;
        let db = Arc::new(Self {
            conn: Mutex::new(conn),
        });
        db.init_schema().await?;
        Ok(db)
    }

    async fn init_schema(&self) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute("PRAGMA foreign_keys = ON", params![]).await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS events (\
        event_id TEXT PRIMARY KEY,\
        ts TEXT NOT NULL,\
        source TEXT NOT NULL,\
        modality TEXT NOT NULL,\
        payload_json TEXT NOT NULL,\
        tags_json TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_events_ts ON events(ts)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS schedules (\
        scope TEXT NOT NULL,\
        id TEXT NOT NULL,\
        recurrence_json TEXT NOT NULL,\
        timezone TEXT NOT NULL,\
        action_json TEXT NOT NULL,\
        enabled INTEGER NOT NULL,\
        next_fire_at TEXT,\
        updated_at TEXT NOT NULL,\
        PRIMARY KEY (scope, id)\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_schedules_due ON schedules(enabled, next_fire_at)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS state_records (\
        key TEXT PRIMARY KEY,\
        content TEXT NOT NULL,\
        related_keys_json TEXT NOT NULL,\
        metadata_json TEXT NOT NULL,\
        updated_at TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS modules (\
        name TEXT PRIMARY KEY,\
        instructions TEXT NOT NULL,\
        enabled INTEGER NOT NULL,\
        updated_at TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS runtime_config (\
        id INTEGER PRIMARY KEY CHECK (id = 1),\
        enable_notification INTEGER NOT NULL,\
        enable_sensory INTEGER NOT NULL,\
        updated_at TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS notification_tokens (\
        user_id TEXT NOT NULL,\
        token TEXT NOT NULL,\
        created_at TEXT NOT NULL,\
        PRIMARY KEY (user_id, token)\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS admin_sessions (\
        session_id TEXT PRIMARY KEY,\
        created_at TEXT NOT NULL,\
        last_seen_at TEXT NOT NULL,\
        password_fingerprint TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS usage_stats (\
        id TEXT PRIMARY KEY,\
        user_id TEXT NOT NULL,\
        agent_name TEXT NOT NULL,\
        input_tokens INTEGER,\
        output_tokens INTEGER,\
        total_tokens INTEGER,\
        reasoning_tokens INTEGER,\
        cached_input_tokens INTEGER,\
        created_at TEXT NOT NULL\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_admin_sessions_last_seen ON admin_sessions(last_seen_at)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_usage_stats_created_at ON usage_stats(created_at)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_usage_stats_user_id ON usage_stats(user_id)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS executions (\
        execution_id TEXT PRIMARY KEY,\
        execution_kind TEXT NOT NULL,\
        mode TEXT NOT NULL CHECK (mode IN ('runtime', 'experiment')),\
        status TEXT NOT NULL CHECK (status IN ('started', 'completed', 'completed_no_action', 'failed', 'budget_stopped')),\
        input_json TEXT NOT NULL,\
        config_json TEXT NOT NULL,\
        output_json TEXT,\
        error TEXT,\
        created_at_ms INTEGER NOT NULL,\
        updated_at_ms INTEGER NOT NULL,\
        started_at_ms INTEGER NOT NULL,\
        finished_at_ms INTEGER\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS execution_component_calls (\
        component_call_id TEXT PRIMARY KEY,\
        execution_id TEXT NOT NULL,\
        component TEXT NOT NULL,\
        status TEXT NOT NULL CHECK (status IN ('started', 'completed', 'failed', 'budget_stopped')),\
        input_json TEXT NOT NULL,\
        rendered_prompt TEXT,\
        model TEXT,\
        settings_json TEXT NOT NULL,\
        output_json TEXT,\
        error TEXT,\
        memory_observations_json TEXT,\
        memory_changes_json TEXT,\
        started_at_ms INTEGER NOT NULL,\
        finished_at_ms INTEGER,\
        FOREIGN KEY (execution_id) REFERENCES executions(execution_id) ON DELETE CASCADE\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_execution_component_calls_execution \
             ON execution_component_calls(execution_id, started_at_ms, component_call_id)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS execution_event_references (\
        reference_id TEXT PRIMARY KEY,\
        execution_id TEXT NOT NULL,\
        component_call_id TEXT,\
        event_id TEXT NOT NULL,\
        kind TEXT NOT NULL CHECK (kind IN ('source', 'consumed', 'produced')),\
        position INTEGER NOT NULL CHECK (position >= 0),\
        created_at_ms INTEGER NOT NULL,\
        UNIQUE (execution_id, kind, position),\
        FOREIGN KEY (execution_id) REFERENCES executions(execution_id) ON DELETE CASCADE,\
        FOREIGN KEY (component_call_id) REFERENCES execution_component_calls(component_call_id) ON DELETE CASCADE,\
        FOREIGN KEY (event_id) REFERENCES events(event_id) ON DELETE RESTRICT\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_execution_event_references_event \
             ON execution_event_references(event_id, kind, execution_id)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS execution_call_usage (\
        call_id TEXT PRIMARY KEY,\
        execution_id TEXT NOT NULL,\
        component_call_id TEXT,\
        provider_call_id TEXT,\
        kind TEXT NOT NULL CHECK (kind IN ('llm', 'embedding')),\
        model TEXT,\
        input_tokens INTEGER CHECK (input_tokens IS NULL OR input_tokens >= 0),\
        output_tokens INTEGER CHECK (output_tokens IS NULL OR output_tokens >= 0),\
        total_tokens INTEGER CHECK (total_tokens IS NULL OR total_tokens >= 0),\
        reasoning_tokens INTEGER CHECK (reasoning_tokens IS NULL OR reasoning_tokens >= 0),\
        cached_input_tokens INTEGER CHECK (cached_input_tokens IS NULL OR cached_input_tokens >= 0),\
        elapsed_ms INTEGER CHECK (elapsed_ms IS NULL OR elapsed_ms >= 0),\
        error TEXT,\
        created_at_ms INTEGER NOT NULL,\
        FOREIGN KEY (execution_id) REFERENCES executions(execution_id) ON DELETE CASCADE,\
        FOREIGN KEY (component_call_id) REFERENCES execution_component_calls(component_call_id) ON DELETE CASCADE\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_execution_call_usage_execution \
             ON execution_call_usage(execution_id, created_at_ms, call_id)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS event_projection_states (\
        projection_name TEXT NOT NULL,\
        event_id TEXT NOT NULL,\
        status TEXT NOT NULL CHECK (status IN ('pending', 'projected', 'failed')),\
        attempt_count INTEGER NOT NULL CHECK (attempt_count >= 0),\
        last_error TEXT,\
        last_attempt_at_ms INTEGER,\
        projected_at_ms INTEGER,\
        updated_at_ms INTEGER NOT NULL,\
        PRIMARY KEY (projection_name, event_id),\
        FOREIGN KEY (event_id) REFERENCES events(event_id) ON DELETE CASCADE\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_event_projection_states_status \
             ON event_projection_states(projection_name, status, updated_at_ms, event_id)",
            params![],
        )
        .await?;
        let now = now_iso8601();
        conn.execute(
            "INSERT OR IGNORE INTO runtime_config (id, enable_notification, enable_sensory, updated_at) \
             VALUES (1, 1, 1, ?)",
            params![now],
        )
        .await?;
        Ok(())
    }

    pub async fn insert_event(&self, event: &Event) -> DbResult<()> {
        let payload_json = serde_json::to_string(&event.payload)?;
        let tags_json = serde_json::to_string(&event.meta.tags)?;
        let conn = self.conn.lock().await;
        conn
      .execute(
        "INSERT INTO events (event_id, ts, source, modality, payload_json, tags_json) VALUES (?, ?, ?, ?, ?, ?)",
        params![
          event.event_id.as_str(),
          event.ts.as_str(),
          event.source.as_str(),
          event.modality.as_str(),
          payload_json,
          tags_json
        ],
      )
      .await?;
        Ok(())
    }

    pub(crate) async fn insert_event_with_projection_state(
        &self,
        event: &Event,
        projection_name: &str,
        projection_created_at_ms: i64,
    ) -> DbResult<()> {
        require_non_empty("projection_name", projection_name)?;
        let payload_json = serde_json::to_string(&event.payload)?;
        let tags_json = serde_json::to_string(&event.meta.tags)?;
        let conn = self.conn.lock().await;
        conn.execute("BEGIN IMMEDIATE", params![]).await?;
        let operation = async {
            conn.execute(
                "INSERT INTO events (event_id, ts, source, modality, payload_json, tags_json) \
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    event.event_id.as_str(),
                    event.ts.as_str(),
                    event.source.as_str(),
                    event.modality.as_str(),
                    payload_json,
                    tags_json
                ],
            )
            .await?;
            insert_pending_projection_state(
                &conn,
                projection_name,
                &event.event_id,
                projection_created_at_ms,
            )
            .await
        }
        .await;

        match operation {
            Ok(()) => match conn.execute("COMMIT", params![]).await {
                Ok(_) => Ok(()),
                Err(commit_error) => {
                    rollback_after_error(
                        &conn,
                        "event/projection-state commit",
                        commit_error.into(),
                    )
                    .await
                }
            },
            Err(operation_error) => {
                rollback_after_error(
                    &conn,
                    "insert event/pending projection state",
                    operation_error,
                )
                .await
            }
        }
    }

    pub async fn load_latest_events(&self, limit: usize) -> DbResult<Vec<Event>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
      .query(
        "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events ORDER BY ts DESC LIMIT ?",
        params![limit as i64],
      )
      .await?;
        let mut events = Vec::new();
        while let Some(row) = rows.next().await? {
            let event_id: String = row.get(0)?;
            let ts: String = row.get(1)?;
            let source: String = row.get(2)?;
            let modality: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            let tags_json: String = row.get(5)?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json)?;
            events.push(crate::event::rehydrate_event(
                event_id, ts, source, modality, payload, tags,
            ));
        }
        events.reverse();
        Ok(events)
    }

    pub async fn load_events(
        &self,
        limit: usize,
        before_ts: Option<&str>,
        desc: bool,
    ) -> DbResult<Vec<Event>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let conn = self.conn.lock().await;
        let mut rows = match (before_ts, desc) {
            (Some(ts), true) => {
                conn.query(
                    "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                     WHERE ts < ? \
                     ORDER BY ts DESC, event_id DESC \
                     LIMIT ?",
                    params![ts, limit as i64],
                )
                .await?
            }
            (Some(ts), false) => {
                conn.query(
                    "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                     WHERE ts < ? \
                     ORDER BY ts ASC, event_id ASC \
                     LIMIT ?",
                    params![ts, limit as i64],
                )
                .await?
            }
            (None, true) => {
                conn.query(
                    "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                     ORDER BY ts DESC, event_id DESC \
                     LIMIT ?",
                    params![limit as i64],
                )
                .await?
            }
            (None, false) => {
                conn.query(
                    "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                     ORDER BY ts ASC, event_id ASC \
                     LIMIT ?",
                    params![limit as i64],
                )
                .await?
            }
        };

        let mut events = Vec::new();
        while let Some(row) = rows.next().await? {
            let event_id: String = row.get(0)?;
            let ts: String = row.get(1)?;
            let source: String = row.get(2)?;
            let modality: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            let tags_json: String = row.get(5)?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json)?;
            events.push(crate::event::rehydrate_event(
                event_id, ts, source, modality, payload, tags,
            ));
        }
        Ok(events)
    }

    pub async fn load_events_before_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<Event>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                 WHERE ts < ? OR (ts = ? AND event_id < ?) \
                 ORDER BY ts DESC, event_id DESC \
                 LIMIT ?",
                params![anchor_ts, anchor_ts, anchor_event_id, limit as i64],
            )
            .await?;
        let mut events = Vec::new();
        while let Some(row) = rows.next().await? {
            let event_id: String = row.get(0)?;
            let ts: String = row.get(1)?;
            let source: String = row.get(2)?;
            let modality: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            let tags_json: String = row.get(5)?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json)?;
            events.push(crate::event::rehydrate_event(
                event_id, ts, source, modality, payload, tags,
            ));
        }
        Ok(events)
    }

    pub async fn load_events_after_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<Event>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events \
                 WHERE ts > ? OR (ts = ? AND event_id > ?) \
                 ORDER BY ts ASC, event_id ASC \
                 LIMIT ?",
                params![anchor_ts, anchor_ts, anchor_event_id, limit as i64],
            )
            .await?;
        let mut events = Vec::new();
        while let Some(row) = rows.next().await? {
            let event_id: String = row.get(0)?;
            let ts: String = row.get(1)?;
            let source: String = row.get(2)?;
            let modality: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            let tags_json: String = row.get(5)?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json)?;
            events.push(crate::event::rehydrate_event(
                event_id, ts, source, modality, payload, tags,
            ));
        }
        Ok(events)
    }

    pub async fn get_event_by_id(&self, event_id: &str) -> DbResult<Option<Event>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
      .query(
        "SELECT event_id, ts, source, modality, payload_json, tags_json FROM events WHERE event_id = ? LIMIT 1",
        params![event_id],
      )
      .await?;
        if let Some(row) = rows.next().await? {
            let event_id: String = row.get(0)?;
            let ts: String = row.get(1)?;
            let source: String = row.get(2)?;
            let modality: String = row.get(3)?;
            let payload_json: String = row.get(4)?;
            let tags_json: String = row.get(5)?;
            let payload: Value = serde_json::from_str(&payload_json)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json)?;
            return Ok(Some(crate::event::rehydrate_event(
                event_id, ts, source, modality, payload, tags,
            )));
        }
        Ok(None)
    }

    pub async fn exists_scheduler_fired(
        &self,
        schedule_id: &str,
        scheduled_at: &str,
    ) -> DbResult<bool> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT 1 FROM events \
                 WHERE tags_json LIKE '%\"scheduler.fired\"%' \
                   AND json_extract(payload_json, '$.schedule_id') = ? \
                   AND json_extract(payload_json, '$.scheduled_at') = ? \
                 LIMIT 1",
                params![schedule_id, scheduled_at],
            )
            .await?;
        Ok(rows.next().await?.is_some())
    }

    pub async fn upsert_schedule(
        &self,
        scope: &str,
        id: &str,
        recurrence_json: &str,
        timezone: &str,
        action_json: &str,
        enabled: bool,
        next_fire_at: Option<&str>,
    ) -> DbResult<String> {
        let updated_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO schedules (scope, id, recurrence_json, timezone, action_json, enabled, next_fire_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(scope, id) DO UPDATE SET \
               recurrence_json=excluded.recurrence_json,\
               timezone=excluded.timezone,\
               action_json=excluded.action_json,\
               enabled=excluded.enabled,\
               next_fire_at=excluded.next_fire_at,\
               updated_at=excluded.updated_at",
            params![
                scope,
                id,
                recurrence_json,
                timezone,
                action_json,
                if enabled { 1 } else { 0 },
                next_fire_at,
                updated_at.clone()
            ],
        )
        .await?;
        Ok(updated_at)
    }

    pub async fn load_schedules(
        &self,
        scope: &str,
    ) -> DbResult<
        Vec<(
            String,
            String,
            String,
            String,
            String,
            i64,
            Option<String>,
            String,
        )>,
    > {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT scope, id, recurrence_json, timezone, action_json, enabled, next_fire_at, updated_at \
                 FROM schedules WHERE scope = ? ORDER BY id ASC",
                params![scope],
            )
            .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let scope: String = row.get(0)?;
            let id: String = row.get(1)?;
            let recurrence_json: String = row.get(2)?;
            let timezone: String = row.get(3)?;
            let action_json: String = row.get(4)?;
            let enabled: i64 = row.get(5)?;
            let next_fire_at: Option<String> = row.get(6)?;
            let updated_at: String = row.get(7)?;
            results.push((
                scope,
                id,
                recurrence_json,
                timezone,
                action_json,
                enabled,
                next_fire_at,
                updated_at,
            ));
        }
        Ok(results)
    }

    pub async fn remove_schedule(&self, scope: &str, id: &str) -> DbResult<bool> {
        let conn = self.conn.lock().await;
        let affected = conn
            .execute(
                "DELETE FROM schedules WHERE scope = ? AND id = ?",
                params![scope, id],
            )
            .await?;
        Ok(affected > 0)
    }

    pub async fn acquire_due_schedules(
        &self,
        now_ts: &str,
        limit: usize,
    ) -> DbResult<Vec<(String, String, String, String, String, String)>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT scope, id, recurrence_json, timezone, action_json, next_fire_at \
                 FROM schedules \
                 WHERE enabled = 1 AND next_fire_at IS NOT NULL AND next_fire_at <= ? \
                 ORDER BY next_fire_at ASC, id ASC LIMIT ?",
                params![now_ts, limit as i64],
            )
            .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let scope: String = row.get(0)?;
            let id: String = row.get(1)?;
            let recurrence_json: String = row.get(2)?;
            let timezone: String = row.get(3)?;
            let action_json: String = row.get(4)?;
            let next_fire_at: String = row.get(5)?;
            results.push((
                scope,
                id,
                recurrence_json,
                timezone,
                action_json,
                next_fire_at,
            ));
        }
        Ok(results)
    }

    pub async fn update_schedule_next_fire(
        &self,
        scope: &str,
        id: &str,
        next_fire_at: Option<&str>,
    ) -> DbResult<()> {
        let updated_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn.execute(
            "UPDATE schedules SET next_fire_at = ?, updated_at = ? WHERE scope = ? AND id = ?",
            params![next_fire_at, updated_at, scope, id],
        )
        .await?;
        Ok(())
    }

    pub async fn upsert_state_record(
        &self,
        key: &str,
        content: &str,
        related_keys_json: &str,
        metadata_json: &str,
    ) -> DbResult<String> {
        let updated_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn
      .execute(
        "INSERT INTO state_records (key, content, related_keys_json, metadata_json, updated_at)\
         VALUES (?, ?, ?, ?, ?)\
         ON CONFLICT(key) DO UPDATE SET \
           content=excluded.content,\
           related_keys_json=excluded.related_keys_json,\
           metadata_json=excluded.metadata_json,\
           updated_at=excluded.updated_at",
        params![key, content, related_keys_json, metadata_json, updated_at.clone()],
      )
      .await?;
        Ok(updated_at)
    }

    pub async fn get_state_record(
        &self,
        key: &str,
    ) -> DbResult<Option<(String, String, String, String)>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
      .query(
        "SELECT content, related_keys_json, metadata_json, updated_at FROM state_records WHERE key = ?",
        params![key],
      )
      .await?;
        if let Some(row) = rows.next().await? {
            let content: String = row.get(0)?;
            let related_keys_json: String = row.get(1)?;
            let metadata_json: String = row.get(2)?;
            let updated_at: String = row.get(3)?;
            Ok(Some((
                content,
                related_keys_json,
                metadata_json,
                updated_at,
            )))
        } else {
            Ok(None)
        }
    }

    pub async fn search_state_records(
        &self,
        query: &str,
        limit: usize,
    ) -> DbResult<Vec<(String, String, String, String, String)>> {
        let q = format!("%{}%", query);
        let conn = self.conn.lock().await;
        let mut rows = conn
      .query(
        "SELECT key, content, related_keys_json, metadata_json, updated_at FROM state_records WHERE\
         key LIKE ? OR content LIKE ? OR related_keys_json LIKE ?\
         ORDER BY updated_at DESC LIMIT ?",
        params![q.clone(), q.clone(), q, limit as i64],
      )
      .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let key: String = row.get(0)?;
            let content: String = row.get(1)?;
            let related_keys_json: String = row.get(2)?;
            let metadata_json: String = row.get(3)?;
            let updated_at: String = row.get(4)?;
            results.push((key, content, related_keys_json, metadata_json, updated_at));
        }
        Ok(results)
    }

    pub async fn list_state_records(
        &self,
        limit: usize,
    ) -> DbResult<Vec<(String, String, String, String, String)>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT key, content, related_keys_json, metadata_json, updated_at FROM state_records \
                 ORDER BY updated_at DESC LIMIT ?",
                params![limit as i64],
            )
            .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let key: String = row.get(0)?;
            let content: String = row.get(1)?;
            let related_keys_json: String = row.get(2)?;
            let metadata_json: String = row.get(3)?;
            let updated_at: String = row.get(4)?;
            results.push((key, content, related_keys_json, metadata_json, updated_at));
        }
        Ok(results)
    }

    pub async fn upsert_module(
        &self,
        name: &str,
        instructions: &str,
        enabled: bool,
    ) -> DbResult<()> {
        let updated_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO modules (name, instructions, enabled, updated_at) VALUES (?, ?, ?, ?)\
         ON CONFLICT(name) DO UPDATE SET \
           instructions=excluded.instructions,\
           enabled=excluded.enabled,\
           updated_at=excluded.updated_at",
            params![name, instructions, if enabled { 1 } else { 0 }, updated_at],
        )
        .await?;
        Ok(())
    }

    pub async fn list_active_modules(&self) -> DbResult<Vec<(String, String, bool)>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT name, instructions, enabled FROM modules WHERE enabled = 1 ORDER BY name",
                params![],
            )
            .await?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            let name: String = row.get(0)?;
            let instructions: String = row.get(1)?;
            let enabled: i64 = row.get(2)?;
            results.push((name, instructions, enabled != 0));
        }
        Ok(results)
    }

    pub async fn get_runtime_config(&self) -> DbResult<RuntimeConfigRecord> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT enable_notification, enable_sensory, updated_at \
                 FROM runtime_config WHERE id = 1 LIMIT 1",
                params![],
            )
            .await?;

        if let Some(row) = rows.next().await? {
            let enable_notification: i64 = row.get(0)?;
            let enable_sensory: i64 = row.get(1)?;
            let updated_at: String = row.get(2)?;
            return Ok(RuntimeConfigRecord {
                enable_notification: enable_notification != 0,
                enable_sensory: enable_sensory != 0,
                updated_at,
            });
        }

        Err("runtime config row not found".into())
    }

    pub async fn set_runtime_config(
        &self,
        enable_notification: bool,
        enable_sensory: bool,
    ) -> DbResult<RuntimeConfigRecord> {
        let updated_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO runtime_config (id, enable_notification, enable_sensory, updated_at) \
             VALUES (1, ?, ?, ?) \
             ON CONFLICT(id) DO UPDATE SET \
               enable_notification = excluded.enable_notification, \
               enable_sensory = excluded.enable_sensory, \
               updated_at = excluded.updated_at",
            params![
                if enable_notification { 1 } else { 0 },
                if enable_sensory { 1 } else { 0 },
                updated_at.clone()
            ],
        )
        .await?;
        Ok(RuntimeConfigRecord {
            enable_notification,
            enable_sensory,
            updated_at,
        })
    }

    pub async fn add_notification_token(&self, user_id: &str, token: &str) -> DbResult<()> {
        let created_at = now_iso8601();
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO notification_tokens (user_id, token, created_at) VALUES (?, ?, ?) \
             ON CONFLICT(user_id, token) DO NOTHING",
            params![user_id, token, created_at],
        )
        .await?;
        Ok(())
    }

    pub async fn remove_notification_token(&self, user_id: &str, token: &str) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM notification_tokens WHERE user_id = ? AND token = ?",
            params![user_id, token],
        )
        .await?;
        Ok(())
    }

    pub async fn list_notification_tokens(&self, user_id: &str) -> DbResult<Vec<String>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT token FROM notification_tokens WHERE user_id = ? ORDER BY created_at DESC",
                params![user_id],
            )
            .await?;
        let mut tokens = Vec::new();
        while let Some(row) = rows.next().await? {
            let token: String = row.get(0)?;
            tokens.push(token);
        }
        Ok(tokens)
    }

    pub async fn create_admin_session(
        &self,
        session_id: &str,
        created_at: &str,
        last_seen_at: &str,
        password_fingerprint: &str,
    ) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO admin_sessions (session_id, created_at, last_seen_at, password_fingerprint) \
             VALUES (?, ?, ?, ?)",
            params![session_id, created_at, last_seen_at, password_fingerprint],
        )
        .await?;
        Ok(())
    }

    pub async fn get_admin_session(
        &self,
        session_id: &str,
    ) -> DbResult<Option<AdminSessionRecord>> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT session_id, created_at, last_seen_at, password_fingerprint \
                 FROM admin_sessions WHERE session_id = ? LIMIT 1",
                params![session_id],
            )
            .await?;
        if let Some(row) = rows.next().await? {
            let session_id: String = row.get(0)?;
            let created_at: String = row.get(1)?;
            let last_seen_at: String = row.get(2)?;
            let password_fingerprint: String = row.get(3)?;
            return Ok(Some(AdminSessionRecord {
                session_id,
                created_at,
                last_seen_at,
                password_fingerprint,
            }));
        }
        Ok(None)
    }

    pub async fn update_admin_session_last_seen(
        &self,
        session_id: &str,
        last_seen_at: &str,
    ) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "UPDATE admin_sessions SET last_seen_at = ? WHERE session_id = ?",
            params![last_seen_at, session_id],
        )
        .await?;
        Ok(())
    }

    pub async fn delete_admin_session(&self, session_id: &str) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM admin_sessions WHERE session_id = ?",
            params![session_id],
        )
        .await?;
        Ok(())
    }

    pub async fn delete_admin_sessions_not_matching_fingerprint(
        &self,
        password_fingerprint: &str,
    ) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM admin_sessions WHERE password_fingerprint != ?",
            params![password_fingerprint],
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn create_execution(
        &self,
        execution: NewExecution,
    ) -> DbResult<ExecutionRecord> {
        validate_new_execution(&execution)?;
        let input_json = serde_json::to_string(&execution.input)?;
        let config_json = serde_json::to_string(&execution.config)?;
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO executions (\
               execution_id, execution_kind, mode, status, input_json, config_json,\
               created_at_ms, updated_at_ms, started_at_ms\
             ) VALUES (?, ?, ?, 'started', ?, ?, ?, ?, ?)",
            params![
                execution.execution_id.as_str(),
                execution.execution_kind.as_str(),
                execution.mode.as_str(),
                input_json,
                config_json,
                execution.created_at_ms,
                execution.created_at_ms,
                execution.created_at_ms
            ],
        )
        .await?;
        select_execution(&conn, &execution.execution_id)
            .await?
            .ok_or_else(|| {
                invalid_data(format!(
                    "execution not found after insert: execution_id={}",
                    execution.execution_id
                ))
            })
    }

    pub(crate) async fn get_execution(
        &self,
        execution_id: &str,
    ) -> DbResult<Option<ExecutionRecord>> {
        require_non_empty("execution_id", execution_id)?;
        let conn = self.conn.lock().await;
        select_execution(&conn, execution_id).await
    }

    pub(crate) async fn list_executions(&self, limit: usize) -> DbResult<Vec<ExecutionRecord>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT execution_id, execution_kind, mode, status, input_json, config_json,\
                        output_json, error, created_at_ms, updated_at_ms, started_at_ms, finished_at_ms \
                 FROM executions \
                 ORDER BY created_at_ms DESC, execution_id DESC LIMIT ?",
                params![usize_to_i64("execution list limit", limit)?],
            )
            .await?;
        let mut executions = Vec::new();
        while let Some(row) = rows.next().await? {
            executions.push(execution_from_row(&row)?);
        }
        Ok(executions)
    }

    pub(crate) async fn list_executions_for_event(
        &self,
        event_id: &str,
        limit: usize,
    ) -> DbResult<Vec<ExecutionRecord>> {
        require_non_empty("event_id", event_id)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT e.execution_id, e.execution_kind, e.mode, e.status, e.input_json, e.config_json,\
                        e.output_json, e.error, e.created_at_ms, e.updated_at_ms, e.started_at_ms, e.finished_at_ms \
                 FROM executions e \
                 WHERE EXISTS (\
                   SELECT 1 FROM execution_event_references r \
                   WHERE r.execution_id = e.execution_id AND r.event_id = ?\
                 ) \
                 ORDER BY e.created_at_ms DESC, e.execution_id DESC LIMIT ?",
                params![event_id, usize_to_i64("execution list limit", limit)?],
            )
            .await?;
        let mut executions = Vec::new();
        while let Some(row) = rows.next().await? {
            executions.push(execution_from_row(&row)?);
        }
        Ok(executions)
    }

    /// Store an observed finish; this never schedules or authorizes an invocation.
    pub(crate) async fn finish_execution(
        &self,
        execution_id: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        require_non_empty("execution_id", execution_id)?;
        let status = outcome.status();
        let (output_json, error) = match outcome {
            ExecutionTerminalOutcome::Completed { output } => {
                (Some(serde_json::to_string(&output)?), None)
            }
            ExecutionTerminalOutcome::CompletedNoAction { output } => (
                output.as_ref().map(serde_json::to_string).transpose()?,
                None,
            ),
            ExecutionTerminalOutcome::Failed { error }
            | ExecutionTerminalOutcome::BudgetStopped { error } => {
                require_non_empty("execution terminal error", &error)?;
                (None, Some(error))
            }
        };
        let conn = self.conn.lock().await;
        let changed = conn.execute(
            "UPDATE executions SET status = ?, output_json = ?, error = ?, finished_at_ms = ?, updated_at_ms = ? \
             WHERE execution_id = ? AND status = 'started' AND started_at_ms <= ?",
            params![status.as_str(), output_json, error, finished_at_ms, finished_at_ms, execution_id, finished_at_ms],
        ).await?;
        if changed != 1 {
            return Err(invalid_transition(
                "finish_execution",
                execution_id,
                "one unfinished start observation with a nondecreasing timestamp",
            ));
        }
        select_execution(&conn, execution_id).await?.ok_or_else(|| {
            invalid_data(format!(
                "execution disappeared after finish: {execution_id}"
            ))
        })
    }

    pub(crate) async fn start_component_call(
        &self,
        call: NewComponentCall,
    ) -> DbResult<ComponentCallRecord> {
        validate_new_component_call(&call)?;
        let input_json = serde_json::to_string(&call.input)?;
        let settings_json = serde_json::to_string(&call.settings)?;
        let conn = self.conn.lock().await;
        let affected = conn
            .execute(
                "INSERT INTO execution_component_calls (\
                   component_call_id, execution_id, component, status, input_json, rendered_prompt,\
                   model, settings_json, started_at_ms\
                 ) \
                 VALUES (?, ?, ?, 'started', ?, ?, ?, ?, ?)",
                params![
                    call.component_call_id.as_str(),
                    call.execution_id.as_str(),
                    call.component.as_str(),
                    input_json,
                    call.rendered_prompt,
                    call.model,
                    settings_json,
                    call.started_at_ms
                ],
            )
            .await?;
        if affected != 1 {
            return Err(invalid_transition(
                "start_component_call",
                &call.execution_id,
                "existing parent execution observation",
            ));
        }
        select_component_call(&conn, &call.component_call_id)
            .await?
            .ok_or_else(|| {
                invalid_data(format!(
                    "component call not found after insert: execution_id={} component_call_id={}",
                    call.execution_id, call.component_call_id
                ))
            })
    }

    /// Complete a progressively captured input and memory trace, independently of outcome.
    pub(crate) async fn record_component_snapshot(
        &self,
        call: NewComponentCall,
        memory_observations: Option<Value>,
        memory_changes: Option<Value>,
    ) -> DbResult<ComponentCallRecord> {
        validate_new_component_call(&call)?;
        let conn = self.conn.lock().await;
        let changed = conn.execute(
            "UPDATE execution_component_calls SET input_json = ?, rendered_prompt = ?, model = ?, settings_json = ?, \
             memory_observations_json = ?, memory_changes_json = ? \
             WHERE component_call_id = ? AND execution_id = ? AND component = ? AND status = 'started'",
            params![
                serde_json::to_string(&call.input)?, call.rendered_prompt, call.model,
                serde_json::to_string(&call.settings)?,
                memory_observations.as_ref().map(serde_json::to_string).transpose()?,
                memory_changes.as_ref().map(serde_json::to_string).transpose()?,
                call.component_call_id.as_str(), call.execution_id.as_str(), call.component.as_str(),
            ],
        ).await?;
        if changed != 1 {
            return Err(invalid_data(format!(
                "component snapshot has no matching unfinished observation: execution_id={} component_call_id={}",
                call.execution_id, call.component_call_id,
            )));
        }
        select_component_call(&conn, &call.component_call_id)
            .await?
            .ok_or_else(|| {
                invalid_data(format!(
                    "component observation disappeared: {}",
                    call.component_call_id
                ))
            })
    }

    pub(crate) async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ComponentCallRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("component_call_id", component_call_id)?;
        let status = outcome.status();
        let (output_json, error, memory_observations_json, memory_changes_json) = match outcome {
            ComponentCallOutcome::Completed {
                output,
                memory_observations,
                memory_changes,
            } => (
                Some(serde_json::to_string(&output)?),
                None,
                memory_observations
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                memory_changes
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ),
            ComponentCallOutcome::Failed { error }
            | ComponentCallOutcome::BudgetStopped { error } => {
                require_non_empty("component-call error", &error)?;
                (None, Some(error), None, None)
            }
        };
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE execution_component_calls \
                 SET status = ?, output_json = ?, error = ?, memory_observations_json = COALESCE(?, memory_observations_json),\
                     memory_changes_json = COALESCE(?, memory_changes_json), finished_at_ms = ? \
                 WHERE component_call_id = ? AND execution_id = ? AND status = 'started' AND started_at_ms <= ? \
                 RETURNING component_call_id, execution_id, component, status, input_json,\
                           rendered_prompt, model, settings_json, output_json, error,\
                           memory_observations_json, memory_changes_json, started_at_ms, finished_at_ms",
                params![
                    status.as_str(),
                    output_json,
                    error,
                    memory_observations_json,
                    memory_changes_json,
                    finished_at_ms,
                    component_call_id,
                    execution_id,
                    finished_at_ms
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| component_call_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_data(format!(
                    "invalid component-call transition: operation=finish_component_call execution_id={execution_id} component_call_id={component_call_id} expected=one unfinished component observation with a nondecreasing timestamp"
                ))
            })
    }

    pub(crate) async fn list_component_calls(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<ComponentCallRecord>> {
        require_non_empty("execution_id", execution_id)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT component_call_id, execution_id, component, status, input_json,\
                        rendered_prompt, model, settings_json, output_json, error,\
                        memory_observations_json, memory_changes_json, started_at_ms, finished_at_ms \
                 FROM execution_component_calls WHERE execution_id = ? \
                 ORDER BY started_at_ms ASC, component_call_id ASC",
                params![execution_id],
            )
            .await?;
        let mut calls = Vec::new();
        while let Some(row) = rows.next().await? {
            calls.push(component_call_from_row(&row)?);
        }
        Ok(calls)
    }

    pub(crate) async fn add_execution_event_reference(
        &self,
        reference: NewExecutionEventReference,
    ) -> DbResult<ExecutionEventReference> {
        validate_event_reference(&reference)?;
        let conn = self.conn.lock().await;
        if let Some(component_call_id) = reference.component_call_id.as_deref() {
            let mut rows = conn
                .query(
                    "SELECT 1 FROM execution_component_calls \
                     WHERE component_call_id = ? AND execution_id = ? LIMIT 1",
                    params![component_call_id, reference.execution_id.as_str()],
                )
                .await?;
            if rows.next().await?.is_none() {
                return Err(invalid_data(format!(
                    "event reference component call does not belong to execution: execution_id={} component_call_id={} reference_id={}",
                    reference.execution_id, component_call_id, reference.reference_id
                )));
            }
        }
        conn.execute(
            "INSERT INTO execution_event_references (\
               reference_id, execution_id, component_call_id, event_id, kind, position, created_at_ms\
             ) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                reference.reference_id.as_str(),
                reference.execution_id.as_str(),
                reference.component_call_id.as_deref(),
                reference.event_id.as_str(),
                reference.kind.as_str(),
                reference.position,
                reference.created_at_ms
            ],
        )
        .await?;
        Ok(ExecutionEventReference {
            reference_id: reference.reference_id,
            execution_id: reference.execution_id,
            component_call_id: reference.component_call_id,
            event_id: reference.event_id,
            kind: reference.kind,
            position: reference.position,
            created_at_ms: reference.created_at_ms,
        })
    }

    pub(crate) async fn list_execution_event_references(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<ExecutionEventReference>> {
        require_non_empty("execution_id", execution_id)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT reference_id, execution_id, component_call_id, event_id, kind, position, created_at_ms \
                 FROM execution_event_references WHERE execution_id = ? \
                 ORDER BY CASE kind WHEN 'source' THEN 0 WHEN 'consumed' THEN 1 ELSE 2 END,\
                          position ASC, reference_id ASC",
                params![execution_id],
            )
            .await?;
        let mut references = Vec::new();
        while let Some(row) = rows.next().await? {
            references.push(event_reference_from_row(&row)?);
        }
        Ok(references)
    }

    pub(crate) async fn record_execution_call_usage(
        &self,
        usage: CallUsageRecord,
    ) -> DbResult<CallUsageRecord> {
        validate_call_usage(&usage)?;
        let conn = self.conn.lock().await;
        if let Some(component_call_id) = usage.component_call_id.as_deref() {
            let mut rows = conn
                .query(
                    "SELECT 1 FROM execution_component_calls \
                     WHERE component_call_id = ? AND execution_id = ? LIMIT 1",
                    params![component_call_id, usage.execution_id.as_str()],
                )
                .await?;
            if rows.next().await?.is_none() {
                return Err(invalid_data(format!(
                    "usage component call does not belong to execution: execution_id={} component_call_id={} call_id={}",
                    usage.execution_id, component_call_id, usage.call_id
                )));
            }
        }
        conn.execute(
            "INSERT INTO execution_call_usage (\
               call_id, execution_id, component_call_id, provider_call_id, kind, model,\
               input_tokens, output_tokens, total_tokens, reasoning_tokens, cached_input_tokens,\
               elapsed_ms, error, created_at_ms\
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                usage.call_id.as_str(),
                usage.execution_id.as_str(),
                usage.component_call_id.as_deref(),
                usage.provider_call_id.as_deref(),
                usage.kind.as_str(),
                usage.model.as_deref(),
                usage.input_tokens,
                usage.output_tokens,
                usage.total_tokens,
                usage.reasoning_tokens,
                usage.cached_input_tokens,
                usage.elapsed_ms,
                usage.error.as_deref(),
                usage.created_at_ms
            ],
        )
        .await?;
        Ok(usage)
    }

    pub(crate) async fn list_execution_call_usage(
        &self,
        execution_id: &str,
    ) -> DbResult<Vec<CallUsageRecord>> {
        require_non_empty("execution_id", execution_id)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT call_id, execution_id, component_call_id, provider_call_id, kind, model,\
                        input_tokens, output_tokens, total_tokens, reasoning_tokens,\
                        cached_input_tokens, elapsed_ms, error, created_at_ms \
                 FROM execution_call_usage WHERE execution_id = ? \
                 ORDER BY created_at_ms ASC, call_id ASC",
                params![execution_id],
            )
            .await?;
        let mut usage = Vec::new();
        while let Some(row) = rows.next().await? {
            usage.push(call_usage_from_row(&row)?);
        }
        Ok(usage)
    }

    pub(crate) async fn create_event_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
        created_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        require_non_empty("projection_name", projection_name)?;
        require_non_empty("event_id", event_id)?;
        let conn = self.conn.lock().await;
        insert_pending_projection_state(&conn, projection_name, event_id, created_at_ms).await?;
        select_projection_state(&conn, projection_name, event_id)
            .await?
            .ok_or_else(|| {
                invalid_data(format!(
                    "projection state not found after insert: projection_name={projection_name} event_id={event_id}"
                ))
            })
    }

    pub(crate) async fn mark_event_projection_projected(
        &self,
        projection_name: &str,
        event_id: &str,
        projected_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        require_non_empty("projection_name", projection_name)?;
        require_non_empty("event_id", event_id)?;
        require_non_negative("projected_at_ms", projected_at_ms)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE event_projection_states \
                 SET status = 'projected', attempt_count = attempt_count + 1, last_error = NULL,\
                     last_attempt_at_ms = ?, projected_at_ms = ?, updated_at_ms = ? \
                 WHERE projection_name = ? AND event_id = ? AND status IN ('pending', 'failed') \
                 RETURNING projection_name, event_id, status, attempt_count, last_error,\
                           last_attempt_at_ms, projected_at_ms, updated_at_ms",
                params![
                    projected_at_ms,
                    projected_at_ms,
                    projected_at_ms,
                    projection_name,
                    event_id
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| projection_state_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_data(format!(
                    "invalid projection transition: operation=mark_projected projection_name={projection_name} event_id={event_id} expected=pending_or_failed"
                ))
            })
    }

    pub(crate) async fn mark_event_projection_failed(
        &self,
        projection_name: &str,
        event_id: &str,
        error: &str,
        attempted_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        require_non_empty("projection_name", projection_name)?;
        require_non_empty("event_id", event_id)?;
        require_non_empty("projection error", error)?;
        require_non_negative("attempted_at_ms", attempted_at_ms)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE event_projection_states \
                 SET status = 'failed', attempt_count = attempt_count + 1, last_error = ?,\
                     last_attempt_at_ms = ?, projected_at_ms = NULL, updated_at_ms = ? \
                 WHERE projection_name = ? AND event_id = ? AND status IN ('pending', 'failed') \
                 RETURNING projection_name, event_id, status, attempt_count, last_error,\
                           last_attempt_at_ms, projected_at_ms, updated_at_ms",
                params![
                    error,
                    attempted_at_ms,
                    attempted_at_ms,
                    projection_name,
                    event_id
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| projection_state_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_data(format!(
                    "invalid projection transition: operation=mark_failed projection_name={projection_name} event_id={event_id} expected=pending_or_failed"
                ))
            })
    }

    pub(crate) async fn retry_event_projection(
        &self,
        projection_name: &str,
        event_id: &str,
        updated_at_ms: i64,
    ) -> DbResult<EventProjectionStateRecord> {
        require_non_empty("projection_name", projection_name)?;
        require_non_empty("event_id", event_id)?;
        require_non_negative("updated_at_ms", updated_at_ms)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE event_projection_states \
                 SET status = 'pending', updated_at_ms = ? \
                 WHERE projection_name = ? AND event_id = ? AND status = 'failed' \
                 RETURNING projection_name, event_id, status, attempt_count, last_error,\
                           last_attempt_at_ms, projected_at_ms, updated_at_ms",
                params![updated_at_ms, projection_name, event_id],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| projection_state_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_data(format!(
                    "invalid projection transition: operation=retry projection_name={projection_name} event_id={event_id} expected=failed"
                ))
            })
    }

    pub(crate) async fn list_event_projection_states(
        &self,
        event_id: &str,
    ) -> DbResult<Vec<EventProjectionStateRecord>> {
        require_non_empty("event_id", event_id)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT projection_name, event_id, status, attempt_count, last_error,\
                        last_attempt_at_ms, projected_at_ms, updated_at_ms \
                 FROM event_projection_states WHERE event_id = ? ORDER BY projection_name ASC",
                params![event_id],
            )
            .await?;
        let mut states = Vec::new();
        while let Some(row) = rows.next().await? {
            states.push(projection_state_from_row(&row)?);
        }
        Ok(states)
    }

    pub(crate) async fn get_event_projection_state(
        &self,
        projection_name: &str,
        event_id: &str,
    ) -> DbResult<Option<EventProjectionStateRecord>> {
        require_non_empty("projection_name", projection_name)?;
        require_non_empty("event_id", event_id)?;
        let conn = self.conn.lock().await;
        select_projection_state(&conn, projection_name, event_id).await
    }

    pub(crate) async fn list_repairable_event_projection_states(
        &self,
        projection_name: &str,
        limit: usize,
    ) -> DbResult<Vec<EventProjectionStateRecord>> {
        require_non_empty("projection_name", projection_name)?;
        if limit == 0 {
            return Err(invalid_data(
                "projection repair list limit must be greater than zero",
            ));
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT projection_name, event_id, status, attempt_count, last_error,\
                        last_attempt_at_ms, projected_at_ms, updated_at_ms \
                 FROM event_projection_states \
                 WHERE projection_name = ? AND status IN ('pending', 'failed') \
                 ORDER BY updated_at_ms ASC, event_id ASC LIMIT ?",
                params![
                    projection_name,
                    usize_to_i64("projection repair list limit", limit)?
                ],
            )
            .await?;
        let mut states = Vec::new();
        while let Some(row) = rows.next().await? {
            states.push(projection_state_from_row(&row)?);
        }
        Ok(states)
    }

    pub async fn insert_usage_stat(&self, record: UsageStatRecord) -> DbResult<()> {
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT OR IGNORE INTO usage_stats (\
             id, user_id, agent_name, input_tokens, output_tokens, total_tokens, reasoning_tokens, cached_input_tokens, created_at\
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                record.id,
                record.user_id,
                record.agent_name,
                record.input_tokens,
                record.output_tokens,
                record.total_tokens,
                record.reasoning_tokens,
                record.cached_input_tokens,
                record.created_at
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn get_usage_metrics_summary(&self) -> DbResult<UsageMetricsSummary> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT\
                 COUNT(*) AS total_messages,\
                 COUNT(DISTINCT user_id) AS total_users,\
                 COALESCE(SUM(input_tokens), 0) AS input_tokens,\
                 COALESCE(SUM(output_tokens), 0) AS output_tokens,\
                 COALESCE(SUM(total_tokens), 0) AS total_tokens,\
                 COALESCE(SUM(reasoning_tokens), 0) AS reasoning_tokens,\
                 COALESCE(SUM(cached_input_tokens), 0) AS cached_input_tokens\
                 FROM usage_stats",
                params![],
            )
            .await?;

        if let Some(row) = rows.next().await? {
            let total_messages: i64 = row.get(0)?;
            let total_users: i64 = row.get(1)?;
            let input_tokens: i64 = row.get(2)?;
            let output_tokens: i64 = row.get(3)?;
            let total_tokens: i64 = row.get(4)?;
            let reasoning_tokens: i64 = row.get(5)?;
            let cached_input_tokens: i64 = row.get(6)?;
            return Ok(UsageMetricsSummary {
                total_messages,
                total_users,
                input_tokens,
                output_tokens,
                total_tokens,
                reasoning_tokens,
                cached_input_tokens,
            });
        }

        Ok(UsageMetricsSummary {
            total_messages: 0,
            total_users: 0,
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            reasoning_tokens: 0,
            cached_input_tokens: 0,
        })
    }
}

async fn select_execution(
    conn: &Connection,
    execution_id: &str,
) -> DbResult<Option<ExecutionRecord>> {
    let mut rows = conn
        .query(
            "SELECT execution_id, execution_kind, mode, status, input_json, config_json,\
                    output_json, error, created_at_ms, updated_at_ms, started_at_ms, finished_at_ms \
             FROM executions WHERE execution_id = ? LIMIT 1",
            params![execution_id],
        )
        .await?;
    rows.next()
        .await?
        .map(|row| execution_from_row(&row))
        .transpose()
}

fn execution_from_row(row: &Row) -> DbResult<ExecutionRecord> {
    let mode: String = row.get(2)?;
    let status: String = row.get(3)?;
    let input_json: String = row.get(4)?;
    let config_json: String = row.get(5)?;
    let output_json: Option<String> = row.get(6)?;
    Ok(ExecutionRecord {
        execution_id: row.get(0)?,
        execution_kind: row.get(1)?,
        mode: ExecutionMode::parse(&mode).map_err(invalid_data)?,
        status: ExecutionStatus::parse(&status).map_err(invalid_data)?,
        input: serde_json::from_str(&input_json)?,
        config: serde_json::from_str(&config_json)?,
        output: parse_optional_json(output_json)?,
        error: row.get(7)?,
        created_at_ms: row.get(8)?,
        updated_at_ms: row.get(9)?,
        started_at_ms: row.get(10)?,
        finished_at_ms: row.get(11)?,
    })
}

async fn select_component_call(
    conn: &Connection,
    component_call_id: &str,
) -> DbResult<Option<ComponentCallRecord>> {
    let mut rows = conn
        .query(
            "SELECT component_call_id, execution_id, component, status, input_json,\
                    rendered_prompt, model, settings_json, output_json, error,\
                    memory_observations_json, memory_changes_json, started_at_ms, finished_at_ms \
             FROM execution_component_calls WHERE component_call_id = ? LIMIT 1",
            params![component_call_id],
        )
        .await?;
    rows.next()
        .await?
        .map(|row| component_call_from_row(&row))
        .transpose()
}

fn component_call_from_row(row: &Row) -> DbResult<ComponentCallRecord> {
    let status: String = row.get(3)?;
    let input_json: String = row.get(4)?;
    let settings_json: String = row.get(7)?;
    let output_json: Option<String> = row.get(8)?;
    let memory_observations_json: Option<String> = row.get(10)?;
    let memory_changes_json: Option<String> = row.get(11)?;
    Ok(ComponentCallRecord {
        component_call_id: row.get(0)?,
        execution_id: row.get(1)?,
        component: row.get(2)?,
        status: ComponentCallStatus::parse(&status).map_err(invalid_data)?,
        input: serde_json::from_str(&input_json)?,
        rendered_prompt: row.get(5)?,
        model: row.get(6)?,
        settings: serde_json::from_str(&settings_json)?,
        output: parse_optional_json(output_json)?,
        error: row.get(9)?,
        memory_observations: parse_optional_json(memory_observations_json)?,
        memory_changes: parse_optional_json(memory_changes_json)?,
        started_at_ms: row.get(12)?,
        finished_at_ms: row.get(13)?,
    })
}

fn event_reference_from_row(row: &Row) -> DbResult<ExecutionEventReference> {
    let kind: String = row.get(4)?;
    Ok(ExecutionEventReference {
        reference_id: row.get(0)?,
        execution_id: row.get(1)?,
        component_call_id: row.get(2)?,
        event_id: row.get(3)?,
        kind: EventReferenceKind::parse(&kind).map_err(invalid_data)?,
        position: row.get(5)?,
        created_at_ms: row.get(6)?,
    })
}

fn call_usage_from_row(row: &Row) -> DbResult<CallUsageRecord> {
    let kind: String = row.get(4)?;
    Ok(CallUsageRecord {
        call_id: row.get(0)?,
        execution_id: row.get(1)?,
        component_call_id: row.get(2)?,
        provider_call_id: row.get(3)?,
        kind: PaidCallKind::parse(&kind).map_err(invalid_data)?,
        model: row.get(5)?,
        input_tokens: row.get(6)?,
        output_tokens: row.get(7)?,
        total_tokens: row.get(8)?,
        reasoning_tokens: row.get(9)?,
        cached_input_tokens: row.get(10)?,
        elapsed_ms: row.get(11)?,
        error: row.get(12)?,
        created_at_ms: row.get(13)?,
    })
}

async fn select_projection_state(
    conn: &Connection,
    projection_name: &str,
    event_id: &str,
) -> DbResult<Option<EventProjectionStateRecord>> {
    let mut rows = conn
        .query(
            "SELECT projection_name, event_id, status, attempt_count, last_error,\
                    last_attempt_at_ms, projected_at_ms, updated_at_ms \
             FROM event_projection_states WHERE projection_name = ? AND event_id = ? LIMIT 1",
            params![projection_name, event_id],
        )
        .await?;
    rows.next()
        .await?
        .map(|row| projection_state_from_row(&row))
        .transpose()
}

async fn insert_pending_projection_state(
    conn: &Connection,
    projection_name: &str,
    event_id: &str,
    created_at_ms: i64,
) -> DbResult<()> {
    require_non_empty("projection_name", projection_name)?;
    require_non_empty("event_id", event_id)?;
    require_non_negative("projection state created_at_ms", created_at_ms)?;
    conn.execute(
        "INSERT INTO event_projection_states (\
           projection_name, event_id, status, attempt_count, updated_at_ms\
         ) VALUES (?, ?, 'pending', 0, ?)",
        params![projection_name, event_id, created_at_ms],
    )
    .await?;
    Ok(())
}

fn projection_state_from_row(row: &Row) -> DbResult<EventProjectionStateRecord> {
    let status: String = row.get(2)?;
    Ok(EventProjectionStateRecord {
        projection_name: row.get(0)?,
        event_id: row.get(1)?,
        status: ProjectionStatus::parse(&status).map_err(invalid_data)?,
        attempt_count: row.get(3)?,
        last_error: row.get(4)?,
        last_attempt_at_ms: row.get(5)?,
        projected_at_ms: row.get(6)?,
        updated_at_ms: row.get(7)?,
    })
}

fn parse_optional_json(value: Option<String>) -> DbResult<Option<Value>> {
    value
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(Into::into)
}

fn validate_new_execution(execution: &NewExecution) -> DbResult<()> {
    require_non_empty("execution_id", &execution.execution_id)?;
    require_non_empty("execution_kind", &execution.execution_kind)
}

fn validate_new_component_call(call: &NewComponentCall) -> DbResult<()> {
    require_non_empty("component_call_id", &call.component_call_id)?;
    require_non_empty("execution_id", &call.execution_id)?;
    require_non_empty("component", &call.component)
}

fn validate_event_reference(reference: &NewExecutionEventReference) -> DbResult<()> {
    require_non_empty("reference_id", &reference.reference_id)?;
    require_non_empty("execution_id", &reference.execution_id)?;
    require_non_empty("event_id", &reference.event_id)?;
    if reference.position < 0 {
        return Err(invalid_data(format!(
            "event-reference position must be non-negative: reference_id={} position={}",
            reference.reference_id, reference.position
        )));
    }
    Ok(())
}

fn validate_call_usage(usage: &CallUsageRecord) -> DbResult<()> {
    require_non_empty("call_id", &usage.call_id)?;
    require_non_empty("execution_id", &usage.execution_id)?;
    for (field, value) in [
        ("input_tokens", usage.input_tokens),
        ("output_tokens", usage.output_tokens),
        ("total_tokens", usage.total_tokens),
        ("reasoning_tokens", usage.reasoning_tokens),
        ("cached_input_tokens", usage.cached_input_tokens),
    ] {
        if value.is_some_and(|value| value < 0) {
            return Err(invalid_data(format!(
                "usage token count must be non-negative: execution_id={} call_id={} field={} value={:?}",
                usage.execution_id, usage.call_id, field, value
            )));
        }
    }
    if usage.elapsed_ms.is_some_and(|value| value < 0) {
        return Err(invalid_data(format!(
            "provider-call elapsed_ms must be non-negative: execution_id={} call_id={} value={:?}",
            usage.execution_id, usage.call_id, usage.elapsed_ms
        )));
    }
    if usage
        .error
        .as_ref()
        .is_some_and(|error| error.trim().is_empty())
    {
        return Err(invalid_data(format!(
            "provider-call error must not be empty: execution_id={} call_id={}",
            usage.execution_id, usage.call_id
        )));
    }
    Ok(())
}

fn require_non_empty(field: &str, value: &str) -> DbResult<()> {
    if value.trim().is_empty() {
        return Err(invalid_data(format!("{field} must not be empty")));
    }
    Ok(())
}

fn require_non_negative(field: &str, value: i64) -> DbResult<()> {
    if value < 0 {
        return Err(invalid_data(format!(
            "{field} must not be negative: value={value}"
        )));
    }
    Ok(())
}

fn usize_to_i64(field: &str, value: usize) -> DbResult<i64> {
    i64::try_from(value).map_err(|_| {
        invalid_data(format!(
            "{field} exceeds the supported integer range: {value}"
        ))
    })
}

fn invalid_transition(
    operation: &str,
    execution_id: &str,
    expected: &str,
) -> Box<dyn Error + Send + Sync> {
    invalid_data(format!(
        "invalid execution transition: operation={operation} execution_id={execution_id} expected={expected}"
    ))
}

fn invalid_data(message: impl Into<String>) -> Box<dyn Error + Send + Sync> {
    Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message.into(),
    ))
}

async fn rollback_after_error<T>(
    conn: &Connection,
    operation: &str,
    operation_error: Box<dyn Error + Send + Sync>,
) -> DbResult<T> {
    match conn.execute("ROLLBACK", params![]).await {
        Ok(_) => Err(operation_error),
        Err(rollback_error) => Err(invalid_data(format!(
            "atomic persistence {operation} failed: {operation_error}; rollback also failed: {rollback_error}"
        ))),
    }
}
