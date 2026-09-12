use crate::clock::now_iso8601;
use crate::config::DbConfig;
use crate::conversation_recall_projection::CONVERSATION_RECALL_PROJECTION;
use crate::conversation_recall_store::conversation_recall_text;
use crate::event::Event;
use crate::execution_store::{
    CallUsageRecord, CompletionUnknownDisposition, ComponentCallOutcome, ComponentCallRecord,
    ComponentCallStatus, EventProjectionStateRecord, EventReferenceKind, ExecutionClaim,
    ExecutionEventReference, ExecutionMode, ExecutionRecord, ExecutionStatus,
    ExecutionTerminalOutcome, NewComponentCall, NewExecution, NewExecutionEventReference,
    PaidCallKind, PersistedEventExecution, ProjectionStatus, RecoverySafety, StaleRecoveryResult,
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
        status TEXT NOT NULL CHECK (status IN ('pending', 'running', 'completed', 'completed_no_action', 'failed', 'budget_stopped', 'completion_unknown')),\
        input_json TEXT NOT NULL,\
        config_json TEXT NOT NULL,\
        output_json TEXT,\
        error TEXT,\
        eligible_at_ms INTEGER NOT NULL,\
        created_at_ms INTEGER NOT NULL,\
        updated_at_ms INTEGER NOT NULL,\
        started_at_ms INTEGER,\
        finished_at_ms INTEGER,\
        claim_owner TEXT,\
        claim_token TEXT,\
        lease_expires_at_ms INTEGER,\
        attempt_count INTEGER NOT NULL CHECK (attempt_count >= 0),\
        recovery_safety TEXT NOT NULL CHECK (recovery_safety IN ('retryable', 'completion_may_be_unknown')),\
        completion_unknown_reason TEXT,\
        operator_disposition TEXT CHECK (operator_disposition IS NULL OR operator_disposition IN ('retry', 'confirm_completed', 'confirm_completed_no_action', 'confirm_failed')),\
        operator_disposition_reason TEXT\
      )",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_executions_claimable \
             ON executions(status, eligible_at_ms, created_at_ms, execution_id)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_executions_stale \
             ON executions(status, lease_expires_at_ms, recovery_safety)",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS execution_component_calls (\
        component_call_id TEXT PRIMARY KEY,\
        execution_id TEXT NOT NULL,\
        component TEXT NOT NULL,\
        status TEXT NOT NULL CHECK (status IN ('running', 'completed', 'failed', 'budget_stopped', 'completion_unknown')),\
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
        conn.execute(
            "CREATE TRIGGER IF NOT EXISTS trg_execution_completion_unknown_calls \
             AFTER UPDATE OF status ON executions \
             WHEN OLD.status = 'running' AND NEW.status = 'completion_unknown' \
             BEGIN \
               UPDATE execution_component_calls \
               SET status = 'completion_unknown', \
                   error = COALESCE(error, NEW.completion_unknown_reason), \
                   finished_at_ms = COALESCE(finished_at_ms, NEW.finished_at_ms) \
               WHERE execution_id = NEW.execution_id AND status = 'running'; \
             END",
            params![],
        )
        .await?;
        conn.execute(
            "CREATE TRIGGER IF NOT EXISTS trg_execution_stale_retryable_calls \
             AFTER UPDATE OF status ON executions \
             WHEN OLD.status = 'running' AND NEW.status = 'pending' \
             BEGIN \
               UPDATE execution_component_calls \
               SET status = 'failed', \
                   error = COALESCE(error, 'execution lease expired before a completion-risk boundary'), \
                   finished_at_ms = COALESCE(finished_at_ms, NEW.updated_at_ms) \
               WHERE execution_id = NEW.execution_id AND status = 'running'; \
             END",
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

    pub(crate) async fn persist_event_with_execution(
        &self,
        event: &Event,
        execution: NewExecution,
        source_reference: NewExecutionEventReference,
    ) -> DbResult<PersistedEventExecution> {
        validate_new_execution(&execution)?;
        validate_event_reference(&source_reference)?;
        if source_reference.kind != EventReferenceKind::Source {
            return Err(invalid_data(format!(
                "atomic event persistence requires a source reference: reference_id={}",
                source_reference.reference_id
            )));
        }
        if source_reference.component_call_id.is_some() {
            return Err(invalid_data(format!(
                "atomic source reference must not identify a component call: reference_id={}",
                source_reference.reference_id
            )));
        }
        if source_reference.execution_id != execution.execution_id {
            return Err(invalid_data(format!(
                "atomic event persistence execution mismatch: execution_id={} reference_execution_id={}",
                execution.execution_id, source_reference.execution_id
            )));
        }
        if source_reference.event_id != event.event_id {
            return Err(invalid_data(format!(
                "atomic event persistence event mismatch: event_id={} reference_event_id={}",
                event.event_id, source_reference.event_id
            )));
        }

        let event_payload_json = serde_json::to_string(&event.payload)?;
        let event_tags_json = serde_json::to_string(&event.meta.tags)?;
        let input_json = serde_json::to_string(&execution.input)?;
        let config_json = serde_json::to_string(&execution.config)?;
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
                    event_payload_json,
                    event_tags_json
                ],
            )
            .await?;
            conn.execute(
                "INSERT INTO executions (\
                   execution_id, execution_kind, mode, status, input_json, config_json,\
                   eligible_at_ms, created_at_ms, updated_at_ms, attempt_count, recovery_safety\
                 ) VALUES (?, ?, ?, 'pending', ?, ?, ?, ?, ?, 0, 'retryable')",
                params![
                    execution.execution_id.as_str(),
                    execution.execution_kind.as_str(),
                    execution.mode.as_str(),
                    input_json,
                    config_json,
                    execution.eligible_at_ms,
                    execution.created_at_ms,
                    execution.created_at_ms
                ],
            )
            .await?;
            conn.execute(
                "INSERT INTO execution_event_references (\
                   reference_id, execution_id, component_call_id, event_id, kind, position, created_at_ms\
                 ) VALUES (?, ?, NULL, ?, 'source', ?, ?)",
                params![
                    source_reference.reference_id.as_str(),
                    source_reference.execution_id.as_str(),
                    source_reference.event_id.as_str(),
                    source_reference.position,
                    source_reference.created_at_ms
                ],
            )
            .await?;
            if conversation_recall_text(event).is_some() {
                insert_pending_projection_state(
                    &conn,
                    CONVERSATION_RECALL_PROJECTION,
                    &event.event_id,
                    source_reference.created_at_ms,
                )
                .await?;
            }
            let stored_execution = select_execution(&conn, &execution.execution_id)
                .await?
                .ok_or_else(|| {
                    invalid_data(format!(
                        "execution disappeared inside atomic persistence: execution_id={}",
                        execution.execution_id
                    ))
                })?;
            Ok::<ExecutionRecord, Box<dyn Error + Send + Sync>>(stored_execution)
        }
        .await;

        match operation {
            Ok(stored_execution) => match conn.execute("COMMIT", params![]).await {
                Ok(_) => Ok(PersistedEventExecution {
                    event_id: event.event_id.clone(),
                    execution: stored_execution,
                    source_reference: ExecutionEventReference {
                        reference_id: source_reference.reference_id,
                        execution_id: source_reference.execution_id,
                        component_call_id: None,
                        event_id: source_reference.event_id,
                        kind: EventReferenceKind::Source,
                        position: source_reference.position,
                        created_at_ms: source_reference.created_at_ms,
                    },
                }),
                Err(commit_error) => {
                    rollback_after_error(&conn, "commit", commit_error.into()).await
                }
            },
            Err(operation_error) => {
                rollback_after_error(
                    &conn,
                    "insert event/execution/source reference/pending projection state",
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
               eligible_at_ms, created_at_ms, updated_at_ms, attempt_count, recovery_safety\
             ) VALUES (?, ?, ?, 'pending', ?, ?, ?, ?, ?, 0, 'retryable')",
            params![
                execution.execution_id.as_str(),
                execution.execution_kind.as_str(),
                execution.mode.as_str(),
                input_json,
                config_json,
                execution.eligible_at_ms,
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
                        output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                        started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                        attempt_count, recovery_safety, completion_unknown_reason,\
                        operator_disposition, operator_disposition_reason \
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
                        e.output_json, e.error, e.eligible_at_ms, e.created_at_ms, e.updated_at_ms,\
                        e.started_at_ms, e.finished_at_ms, e.claim_owner, e.claim_token, e.lease_expires_at_ms,\
                        e.attempt_count, e.recovery_safety, e.completion_unknown_reason,\
                        e.operator_disposition, e.operator_disposition_reason \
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

    pub(crate) async fn claim_next_execution(
        &self,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<Option<ExecutionClaim>> {
        require_non_empty("worker_id", worker_id)?;
        require_non_empty("claim_token", claim_token)?;
        if lease_expires_at_ms <= now_ms {
            return Err(invalid_data(format!(
                "execution lease must expire after claim time: worker_id={worker_id} now_ms={now_ms} lease_expires_at_ms={lease_expires_at_ms}"
            )));
        }

        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions \
                 SET status = 'running', claim_owner = ?, claim_token = ?, lease_expires_at_ms = ?,\
                     attempt_count = attempt_count + 1, started_at_ms = COALESCE(started_at_ms, ?),\
                     updated_at_ms = ?, recovery_safety = 'retryable' \
                 WHERE execution_id = (\
                   SELECT execution_id FROM executions \
                   WHERE status = 'pending' AND eligible_at_ms <= ? \
                   ORDER BY eligible_at_ms ASC, created_at_ms ASC, execution_id ASC LIMIT 1\
                 ) AND status = 'pending' \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    worker_id,
                    claim_token,
                    lease_expires_at_ms,
                    now_ms,
                    now_ms,
                    now_ms
                ],
            )
            .await?;
        match rows.next().await? {
            Some(row) => {
                let execution = execution_from_row(&row)?;
                Ok(Some(ExecutionClaim {
                    execution,
                    claim_token: claim_token.to_string(),
                }))
            }
            None => Ok(None),
        }
    }

    pub(crate) async fn claim_next_execution_of_kind(
        &self,
        execution_kind: &str,
        worker_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<Option<ExecutionClaim>> {
        require_non_empty("execution_kind", execution_kind)?;
        require_non_empty("worker_id", worker_id)?;
        require_non_empty("claim_token", claim_token)?;
        if lease_expires_at_ms <= now_ms {
            return Err(invalid_data(format!(
                "execution lease must expire after claim time: execution_kind={execution_kind} worker_id={worker_id} now_ms={now_ms} lease_expires_at_ms={lease_expires_at_ms}"
            )));
        }

        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions \
                 SET status = 'running', claim_owner = ?, claim_token = ?, lease_expires_at_ms = ?,\
                     attempt_count = attempt_count + 1, started_at_ms = COALESCE(started_at_ms, ?),\
                     updated_at_ms = ?, recovery_safety = 'retryable' \
                 WHERE execution_id = (\
                   SELECT execution_id FROM executions \
                   WHERE execution_kind = ? AND status = 'pending' AND eligible_at_ms <= ? \
                   ORDER BY eligible_at_ms ASC, created_at_ms ASC, execution_id ASC LIMIT 1\
                 ) AND execution_kind = ? AND status = 'pending' \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    worker_id,
                    claim_token,
                    lease_expires_at_ms,
                    now_ms,
                    now_ms,
                    execution_kind,
                    now_ms,
                    execution_kind
                ],
            )
            .await?;
        match rows.next().await? {
            Some(row) => {
                let execution = execution_from_row(&row)?;
                Ok(Some(ExecutionClaim {
                    execution,
                    claim_token: claim_token.to_string(),
                }))
            }
            None => Ok(None),
        }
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
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("expected_execution_kind", expected_execution_kind)?;
        require_non_empty("worker_id", worker_id)?;
        require_non_empty("claim_token", claim_token)?;
        if lease_expires_at_ms <= now_ms {
            return Err(invalid_data(format!(
                "execution lease must expire after claim time: execution_id={execution_id} worker_id={worker_id} now_ms={now_ms} lease_expires_at_ms={lease_expires_at_ms}"
            )));
        }

        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions \
                 SET status = 'running', claim_owner = ?, claim_token = ?, lease_expires_at_ms = ?,\
                     attempt_count = attempt_count + 1, started_at_ms = COALESCE(started_at_ms, ?),\
                     updated_at_ms = ?, recovery_safety = 'retryable' \
                 WHERE execution_id = ? AND execution_kind = ? AND status = 'pending' \
                   AND eligible_at_ms <= ? \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    worker_id,
                    claim_token,
                    lease_expires_at_ms,
                    now_ms,
                    now_ms,
                    execution_id,
                    expected_execution_kind,
                    now_ms
                ],
            )
            .await?;
        if let Some(row) = rows.next().await? {
            return Ok(ExecutionClaim {
                execution: execution_from_row(&row)?,
                claim_token: claim_token.to_string(),
            });
        }
        drop(rows);

        let execution = select_execution(&conn, execution_id)
            .await?
            .ok_or_else(|| {
                invalid_data(format!(
                    "execution not found for claim: execution_id={execution_id}"
                ))
            })?;
        if execution.execution_kind != expected_execution_kind {
            return Err(invalid_data(format!(
                "execution kind mismatch for claim: execution_id={execution_id} expected={expected_execution_kind} actual={}",
                execution.execution_kind
            )));
        }
        if execution.status != ExecutionStatus::Pending {
            return Err(invalid_transition(
                "claim_execution_by_id",
                execution_id,
                "pending execution",
            ));
        }
        Err(invalid_data(format!(
            "execution is not eligible for claim: execution_id={execution_id} eligible_at_ms={} now_ms={now_ms}",
            execution.eligible_at_ms
        )))
    }

    pub(crate) async fn earliest_running_execution_lease_expiry(
        &self,
        execution_kind: &str,
    ) -> DbResult<Option<i64>> {
        require_non_empty("execution_kind", execution_kind)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT lease_expires_at_ms FROM executions \
                 WHERE execution_kind = ? AND status = 'running' \
                 ORDER BY lease_expires_at_ms ASC, execution_id ASC LIMIT 1",
                params![execution_kind],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        let lease_expires_at_ms: Option<i64> = row.get(0)?;
        lease_expires_at_ms.map(Some).ok_or_else(|| {
            invalid_data(format!(
                "running execution lacks lease expiry: execution_kind={execution_kind}"
            ))
        })
    }

    pub(crate) async fn renew_execution_claim(
        &self,
        execution_id: &str,
        claim_token: &str,
        now_ms: i64,
        lease_expires_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("claim_token", claim_token)?;
        if lease_expires_at_ms <= now_ms {
            return Err(invalid_data(format!(
                "renewed execution lease must expire after update time: execution_id={execution_id} now_ms={now_ms} lease_expires_at_ms={lease_expires_at_ms}"
            )));
        }
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions SET lease_expires_at_ms = ?, updated_at_ms = ? \
                 WHERE execution_id = ? AND status = 'running' AND claim_token = ? \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![lease_expires_at_ms, now_ms, execution_id, claim_token],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| execution_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_transition(
                    "renew_execution_claim",
                    execution_id,
                    "running execution owned by claim_token",
                )
            })
    }

    pub(crate) async fn set_execution_recovery_safety(
        &self,
        execution_id: &str,
        claim_token: &str,
        recovery_safety: RecoverySafety,
        updated_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("claim_token", claim_token)?;
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions SET recovery_safety = ?, updated_at_ms = ? \
                 WHERE execution_id = ? AND status = 'running' AND claim_token = ? \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    recovery_safety.as_str(),
                    updated_at_ms,
                    execution_id,
                    claim_token
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| execution_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_transition(
                    "set_execution_recovery_safety",
                    execution_id,
                    "running execution owned by claim_token",
                )
            })
    }

    pub(crate) async fn finish_execution(
        &self,
        execution_id: &str,
        claim_token: &str,
        outcome: ExecutionTerminalOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("claim_token", claim_token)?;
        let status = outcome.status();
        debug_assert!(status.is_terminal());
        let (output_json, error, completion_unknown_reason) = match outcome {
            ExecutionTerminalOutcome::Completed { output } => {
                (Some(serde_json::to_string(&output)?), None, None)
            }
            ExecutionTerminalOutcome::CompletedNoAction { output } => (
                output.as_ref().map(serde_json::to_string).transpose()?,
                None,
                None,
            ),
            ExecutionTerminalOutcome::Failed { error }
            | ExecutionTerminalOutcome::BudgetStopped { error } => {
                require_non_empty("execution terminal error", &error)?;
                (None, Some(error), None)
            }
            ExecutionTerminalOutcome::CompletionUnknown { reason } => {
                require_non_empty("completion-unknown reason", &reason)?;
                (None, None, Some(reason))
            }
        };

        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions \
                 SET status = ?, output_json = ?, error = ?, completion_unknown_reason = ?,\
                     finished_at_ms = ?, updated_at_ms = ?, lease_expires_at_ms = NULL \
                 WHERE execution_id = ? AND status = 'running' AND claim_token = ? \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    status.as_str(),
                    output_json,
                    error,
                    completion_unknown_reason,
                    finished_at_ms,
                    finished_at_ms,
                    execution_id,
                    claim_token
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| execution_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_transition(
                    "finish_execution",
                    execution_id,
                    "running execution owned by claim_token",
                )
            })
    }

    pub(crate) async fn recover_stale_executions_of_kind(
        &self,
        execution_kind: &str,
        now_ms: i64,
    ) -> DbResult<StaleRecoveryResult> {
        require_non_empty("execution_kind", execution_kind)?;
        let conn = self.conn.lock().await;
        let completion_unknown_execution_ids = {
            let mut rows = conn
                .query(
                    "UPDATE executions \
                     SET status = 'completion_unknown',\
                         completion_unknown_reason = 'lease expired after a paid call or external side effect may have completed',\
                         finished_at_ms = ?, updated_at_ms = ?, lease_expires_at_ms = NULL \
                     WHERE execution_kind = ? AND status = 'running' \
                       AND lease_expires_at_ms IS NOT NULL AND lease_expires_at_ms <= ? \
                       AND recovery_safety = 'completion_may_be_unknown' \
                     RETURNING execution_id",
                    params![now_ms, now_ms, execution_kind, now_ms],
                )
                .await?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next().await? {
                ids.push(row.get(0)?);
            }
            ids
        };
        let requeued_execution_ids = {
            let mut rows = conn
                .query(
                    "UPDATE executions \
                     SET status = 'pending', claim_owner = NULL, claim_token = NULL,\
                         lease_expires_at_ms = NULL, started_at_ms = NULL, finished_at_ms = NULL,\
                         output_json = NULL, error = NULL, recovery_safety = 'retryable', updated_at_ms = ? \
                     WHERE execution_kind = ? AND status = 'running' \
                       AND lease_expires_at_ms IS NOT NULL AND lease_expires_at_ms <= ? \
                       AND recovery_safety = 'retryable' \
                     RETURNING execution_id",
                    params![now_ms, execution_kind, now_ms],
                )
                .await?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next().await? {
                ids.push(row.get(0)?);
            }
            ids
        };
        Ok(StaleRecoveryResult {
            requeued_execution_ids,
            completion_unknown_execution_ids,
        })
    }

    pub(crate) async fn resolve_completion_unknown(
        &self,
        execution_id: &str,
        disposition: CompletionUnknownDisposition,
        reason: &str,
        output: Option<Value>,
        resolved_at_ms: i64,
    ) -> DbResult<ExecutionRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("operator disposition reason", reason)?;
        if disposition == CompletionUnknownDisposition::ConfirmCompleted && output.is_none() {
            return Err(invalid_data(format!(
                "confirm_completed requires output: execution_id={execution_id}"
            )));
        }
        let resolved_status = disposition.resolved_status();
        let output_json = match disposition {
            CompletionUnknownDisposition::ConfirmCompleted
            | CompletionUnknownDisposition::ConfirmCompletedNoAction => {
                output.as_ref().map(serde_json::to_string).transpose()?
            }
            CompletionUnknownDisposition::Retry | CompletionUnknownDisposition::ConfirmFailed => {
                None
            }
        };
        let error = (disposition == CompletionUnknownDisposition::ConfirmFailed)
            .then(|| reason.to_string());
        let (eligible_at_ms, finished_at_ms): (Option<i64>, Option<i64>) =
            if disposition == CompletionUnknownDisposition::Retry {
                (Some(resolved_at_ms), None)
            } else {
                (None, Some(resolved_at_ms))
            };

        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE executions \
                 SET status = ?, output_json = ?, error = ?,\
                     eligible_at_ms = COALESCE(?, eligible_at_ms),\
                     started_at_ms = CASE WHEN ? = 'retry' THEN NULL ELSE started_at_ms END,\
                     finished_at_ms = ?, updated_at_ms = ?,\
                     claim_owner = CASE WHEN ? = 'retry' THEN NULL ELSE claim_owner END,\
                     claim_token = CASE WHEN ? = 'retry' THEN NULL ELSE claim_token END,\
                     lease_expires_at_ms = NULL, recovery_safety = 'retryable',\
                     operator_disposition = ?, operator_disposition_reason = ? \
                 WHERE execution_id = ? AND status = 'completion_unknown' \
                 RETURNING execution_id, execution_kind, mode, status, input_json, config_json,\
                           output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                           started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                           attempt_count, recovery_safety, completion_unknown_reason,\
                           operator_disposition, operator_disposition_reason",
                params![
                    resolved_status.as_str(),
                    output_json,
                    error,
                    eligible_at_ms,
                    disposition.as_str(),
                    finished_at_ms,
                    resolved_at_ms,
                    disposition.as_str(),
                    disposition.as_str(),
                    disposition.as_str(),
                    reason,
                    execution_id
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| execution_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_transition(
                    "resolve_completion_unknown",
                    execution_id,
                    "completion_unknown",
                )
            })
    }

    pub(crate) async fn start_component_call(
        &self,
        call: NewComponentCall,
        claim_token: &str,
    ) -> DbResult<ComponentCallRecord> {
        validate_new_component_call(&call)?;
        require_non_empty("claim_token", claim_token)?;
        let input_json = serde_json::to_string(&call.input)?;
        let settings_json = serde_json::to_string(&call.settings)?;
        let conn = self.conn.lock().await;
        let affected = conn
            .execute(
                "INSERT INTO execution_component_calls (\
                   component_call_id, execution_id, component, status, input_json, rendered_prompt,\
                   model, settings_json, started_at_ms\
                 ) \
                 SELECT ?, ?, ?, 'running', ?, ?, ?, ?, ? \
                 WHERE EXISTS (\
                   SELECT 1 FROM executions \
                   WHERE execution_id = ? AND status = 'running' AND claim_token = ?\
                 )",
                params![
                    call.component_call_id.as_str(),
                    call.execution_id.as_str(),
                    call.component.as_str(),
                    input_json,
                    call.rendered_prompt,
                    call.model,
                    settings_json,
                    call.started_at_ms,
                    call.execution_id.as_str(),
                    claim_token
                ],
            )
            .await?;
        if affected != 1 {
            return Err(invalid_transition(
                "start_component_call",
                &call.execution_id,
                "running execution owned by claim_token",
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

    pub(crate) async fn finish_component_call(
        &self,
        execution_id: &str,
        component_call_id: &str,
        claim_token: &str,
        outcome: ComponentCallOutcome,
        finished_at_ms: i64,
    ) -> DbResult<ComponentCallRecord> {
        require_non_empty("execution_id", execution_id)?;
        require_non_empty("component_call_id", component_call_id)?;
        require_non_empty("claim_token", claim_token)?;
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
            ComponentCallOutcome::CompletionUnknown { reason } => {
                require_non_empty("component completion-unknown reason", &reason)?;
                (None, Some(reason), None, None)
            }
        };
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "UPDATE execution_component_calls \
                 SET status = ?, output_json = ?, error = ?, memory_observations_json = ?,\
                     memory_changes_json = ?, finished_at_ms = ? \
                 WHERE component_call_id = ? AND execution_id = ? AND status = 'running' \
                   AND EXISTS (\
                     SELECT 1 FROM executions \
                     WHERE execution_id = ? AND status = 'running' AND claim_token = ?\
                   ) \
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
                    execution_id,
                    claim_token
                ],
            )
            .await?;
        rows.next()
            .await?
            .map(|row| component_call_from_row(&row))
            .transpose()?
            .ok_or_else(|| {
                invalid_data(format!(
                    "invalid component-call transition: operation=finish_component_call execution_id={execution_id} component_call_id={component_call_id} expected=running call and matching running execution claim"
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
                    output_json, error, eligible_at_ms, created_at_ms, updated_at_ms,\
                    started_at_ms, finished_at_ms, claim_owner, claim_token, lease_expires_at_ms,\
                    attempt_count, recovery_safety, completion_unknown_reason,\
                    operator_disposition, operator_disposition_reason \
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
    let recovery_safety: String = row.get(17)?;
    let operator_disposition: Option<String> = row.get(19)?;
    Ok(ExecutionRecord {
        execution_id: row.get(0)?,
        execution_kind: row.get(1)?,
        mode: ExecutionMode::parse(&mode).map_err(invalid_data)?,
        status: ExecutionStatus::parse(&status).map_err(invalid_data)?,
        input: serde_json::from_str(&input_json)?,
        config: serde_json::from_str(&config_json)?,
        output: parse_optional_json(output_json)?,
        error: row.get(7)?,
        eligible_at_ms: row.get(8)?,
        created_at_ms: row.get(9)?,
        updated_at_ms: row.get(10)?,
        started_at_ms: row.get(11)?,
        finished_at_ms: row.get(12)?,
        claim_owner: row.get(13)?,
        claim_token: row.get(14)?,
        lease_expires_at_ms: row.get(15)?,
        attempt_count: row.get(16)?,
        recovery_safety: RecoverySafety::parse(&recovery_safety).map_err(invalid_data)?,
        completion_unknown_reason: row.get(18)?,
        operator_disposition: operator_disposition
            .as_deref()
            .map(CompletionUnknownDisposition::parse)
            .transpose()
            .map_err(invalid_data)?,
        operator_disposition_reason: row.get(20)?,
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
