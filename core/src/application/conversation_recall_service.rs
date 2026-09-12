use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use time::{format_description::well_known::Rfc3339, OffsetDateTime, UtcOffset};

use crate::app_state::AppState;
use crate::application::history_service::{event_role, truncate};
use crate::config::ConversationRecallConfig;
use crate::conversation_recall_store::{conversation_recall_text, ConversationRecallStore};
use crate::event::Event;
use crate::event_store::EventStore;

const RAW_LIMIT_MULTIPLIER: usize = 4;
const WINDOW_FETCH_MULTIPLIER: usize = 4;
const WINDOW_FETCH_MAX_BATCH: usize = 200;

#[derive(Debug)]
struct RankedRecallAnchor {
    event: Event,
    score: f64,
}

#[derive(Debug)]
struct RecalledConversationEvent {
    event: Event,
    anchor_score: f64,
}

#[async_trait::async_trait]
trait ConversationRecallEventReader: Send + Sync {
    async fn get_by_id(&self, event_id: &str) -> Result<Option<Event>, String>;
    async fn list_before_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> Result<Vec<Event>, String>;
    async fn list_after_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> Result<Vec<Event>, String>;
}

#[async_trait::async_trait]
impl ConversationRecallEventReader for EventStore {
    async fn get_by_id(&self, event_id: &str) -> Result<Option<Event>, String> {
        EventStore::get_by_id(self, event_id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn list_before_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> Result<Vec<Event>, String> {
        EventStore::list_before_anchor(self, anchor_ts, anchor_event_id, limit)
            .await
            .map_err(|error| error.to_string())
    }

    async fn list_after_anchor(
        &self,
        anchor_ts: &str,
        anchor_event_id: &str,
        limit: usize,
    ) -> Result<Vec<Event>, String> {
        EventStore::list_after_anchor(self, anchor_ts, anchor_event_id, limit)
            .await
            .map_err(|error| error.to_string())
    }
}

pub(crate) async fn format_recalled_event_history(
    state: &AppState,
    input_text: &str,
    excluded_event_ids: &HashSet<String>,
) -> Result<String, String> {
    format_recalled_event_history_with_readers(
        &state.config.conversation_recall,
        state.services.conversation_recall_store.as_ref(),
        state.services.event_store.as_ref(),
        input_text,
        excluded_event_ids,
        current_epoch_milliseconds,
    )
    .await
}

async fn format_recalled_event_history_with_readers<F>(
    config: &ConversationRecallConfig,
    recall_store: &dyn ConversationRecallStore,
    event_reader: &dyn ConversationRecallEventReader,
    input_text: &str,
    excluded_event_ids: &HashSet<String>,
    current_time_ms: F,
) -> Result<String, String>
where
    F: FnOnce() -> Result<i64, String>,
{
    if !config.enabled || config.top_k_hits == 0 {
        return Ok("none".to_string());
    }
    let query = input_text.trim();
    if query.is_empty() {
        return Ok("none".to_string());
    }
    let raw_limit = config
        .top_k_hits
        .max(1)
        .saturating_mul(RAW_LIMIT_MULTIPLIER.max(1));
    let candidates = match recall_store
        .search_event_projections(query, raw_limit)
        .await
    {
        Ok(items) => items,
        Err(err) => {
            let failure = format!("conversation recall search failed: {err}");
            println!(
                "CONVERSATION_RECALL_SEARCH_ERROR query_len={} error={}",
                query.len(),
                failure
            );
            return Err(failure);
        }
    };
    if candidates.is_empty() {
        return Ok("none".to_string());
    }

    let semantic_weight = config.semantic_weight.clamp(0.0, 1.0);
    let recency_weight = config.recency_weight.clamp(0.0, 1.0);
    let recency_tau_ms = config.recency_tau_ms.max(1.0);
    let now_ms = match current_time_ms() {
        Ok(value) => value,
        Err(err) => {
            let failure = format!("conversation recall clock failed: {err}");
            println!("CONVERSATION_RECALL_CLOCK_ERROR error={}", failure);
            return Err(failure);
        }
    };
    let mut ranked = Vec::<RankedRecallAnchor>::new();

    for candidate in candidates {
        if excluded_event_ids.contains(candidate.event_id.as_str()) {
            continue;
        }
        let event = match event_reader.get_by_id(candidate.event_id.as_str()).await {
            Ok(Some(event)) => event,
            Ok(None) => {
                let failure = format!(
                    "conversation recall canonical event missing for projection event_id={}",
                    candidate.event_id
                );
                println!(
                    "CONVERSATION_RECALL_DANGLING_PROJECTION event_id={} error={}",
                    candidate.event_id, failure
                );
                return Err(failure);
            }
            Err(err) => {
                let failure = format!(
                    "conversation recall canonical event load failed event_id={}: {}",
                    candidate.event_id, err
                );
                println!(
                    "CONVERSATION_RECALL_EVENT_LOAD_ERROR event_id={} error={}",
                    candidate.event_id, failure
                );
                return Err(failure);
            }
        };
        if conversation_recall_text(&event).is_none() {
            continue;
        }
        let recency = match recency_score(event.ts.as_str(), now_ms, recency_tau_ms) {
            Ok(value) => value,
            Err(err) => {
                let failure = format!(
                    "conversation recall anchor timestamp failed event_id={}: {}",
                    event.event_id, err
                );
                println!(
                    "CONVERSATION_RECALL_ANCHOR_TIMESTAMP_ERROR event_id={} error={}",
                    event.event_id, failure
                );
                return Err(failure);
            }
        };
        let score = round_score(
            (candidate.semantic_similarity.clamp(0.0, 1.0) * semantic_weight)
                + (recency * recency_weight),
        );
        ranked.push(RankedRecallAnchor { event, score });
    }

    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.event.ts.cmp(&a.event.ts))
            .then_with(|| a.event.event_id.cmp(&b.event.event_id))
    });
    ranked.truncate(config.top_k_hits);
    if ranked.is_empty() {
        return Ok("none".to_string());
    }

    let expanded = expand_recall_windows(
        event_reader,
        &ranked,
        config.surrounding_event_window,
        excluded_event_ids,
    )
    .await?;
    if expanded.is_empty() {
        return Ok("none".to_string());
    }

    let mut lines = Vec::with_capacity(expanded.len() + 1);
    lines.push("ts | role | message | recall_score".to_string());
    for item in expanded {
        let text = match conversation_recall_text(&item.event) {
            Some(text) => text,
            None => {
                let failure = format!(
                    "conversation recall selected event has no recallable text event_id={}",
                    item.event.event_id
                );
                println!(
                    "CONVERSATION_RECALL_FORMAT_ERROR event_id={} error={}",
                    item.event.event_id, failure
                );
                return Err(failure);
            }
        };
        let timestamp = match format_recalled_timestamp(item.event.ts.as_str()) {
            Ok(value) => value,
            Err(err) => {
                let failure = format!(
                    "conversation recall timestamp formatting failed event_id={}: {}",
                    item.event.event_id, err
                );
                println!(
                    "CONVERSATION_RECALL_FORMAT_ERROR event_id={} error={}",
                    item.event.event_id, failure
                );
                return Err(failure);
            }
        };
        lines.push(format!(
            "{} | {} | {} | {:.3}",
            timestamp,
            event_role(&item.event),
            truncate(text.as_str(), 160),
            item.anchor_score,
        ));
    }
    Ok(lines.join("\n"))
}

async fn expand_recall_windows(
    event_reader: &dyn ConversationRecallEventReader,
    anchors: &[RankedRecallAnchor],
    surrounding_event_window: usize,
    excluded_event_ids: &HashSet<String>,
) -> Result<Vec<RecalledConversationEvent>, String> {
    let mut merged = HashMap::<String, RecalledConversationEvent>::new();
    for anchor in anchors {
        remember_recalled_event(&mut merged, &anchor.event, anchor.score, excluded_event_ids);
        if surrounding_event_window == 0 {
            continue;
        }
        let before_events = load_neighbor_conversation_events(
            event_reader,
            &anchor.event,
            NeighborDirection::Before,
            surrounding_event_window,
            excluded_event_ids,
        )
        .await?;
        for event in before_events {
            remember_recalled_event(&mut merged, &event, anchor.score, excluded_event_ids);
        }
        let after_events = load_neighbor_conversation_events(
            event_reader,
            &anchor.event,
            NeighborDirection::After,
            surrounding_event_window,
            excluded_event_ids,
        )
        .await?;
        for event in after_events {
            remember_recalled_event(&mut merged, &event, anchor.score, excluded_event_ids);
        }
    }

    let mut items = merged.into_values().collect::<Vec<_>>();
    items.sort_by(|a, b| {
        a.event
            .ts
            .cmp(&b.event.ts)
            .then_with(|| a.event.event_id.cmp(&b.event.event_id))
    });
    Ok(items)
}

fn remember_recalled_event(
    merged: &mut HashMap<String, RecalledConversationEvent>,
    event: &Event,
    anchor_score: f64,
    excluded_event_ids: &HashSet<String>,
) {
    if excluded_event_ids.contains(event.event_id.as_str())
        || conversation_recall_text(event).is_none()
    {
        return;
    }
    let entry = merged
        .entry(event.event_id.clone())
        .or_insert_with(|| RecalledConversationEvent {
            event: event.clone(),
            anchor_score,
        });
    if anchor_score > entry.anchor_score {
        entry.anchor_score = anchor_score;
    }
}

#[derive(Debug, Clone, Copy)]
enum NeighborDirection {
    Before,
    After,
}

async fn load_neighbor_conversation_events(
    event_reader: &dyn ConversationRecallEventReader,
    anchor: &Event,
    direction: NeighborDirection,
    limit: usize,
    excluded_event_ids: &HashSet<String>,
) -> Result<Vec<Event>, String> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let batch_size = limit
        .saturating_mul(WINDOW_FETCH_MULTIPLIER)
        .max(limit)
        .min(WINDOW_FETCH_MAX_BATCH.max(limit));
    let mut matched = Vec::<Event>::new();
    let mut cursor_ts = anchor.ts.clone();
    let mut cursor_event_id = anchor.event_id.clone();

    loop {
        if matched.len() >= limit {
            break;
        }
        let batch = match direction {
            NeighborDirection::Before => {
                event_reader
                    .list_before_anchor(cursor_ts.as_str(), cursor_event_id.as_str(), batch_size)
                    .await
            }
            NeighborDirection::After => {
                event_reader
                    .list_after_anchor(cursor_ts.as_str(), cursor_event_id.as_str(), batch_size)
                    .await
            }
        };
        let batch = match batch {
            Ok(items) => items,
            Err(err) => {
                let failure = format!(
                    "conversation recall window load failed anchor_event_id={} direction={}: {}",
                    anchor.event_id,
                    direction_name(direction),
                    err
                );
                println!(
                    "CONVERSATION_RECALL_WINDOW_LOAD_ERROR anchor_event_id={} direction={} error={}",
                    anchor.event_id,
                    direction_name(direction),
                    failure
                );
                return Err(failure);
            }
        };
        if batch.is_empty() {
            break;
        }
        for event in &batch {
            if excluded_event_ids.contains(event.event_id.as_str()) {
                continue;
            }
            if conversation_recall_text(event).is_none() {
                continue;
            }
            matched.push(event.clone());
            if matched.len() >= limit {
                break;
            }
        }
        if let Some(last) = batch.last() {
            cursor_ts = last.ts.clone();
            cursor_event_id = last.event_id.clone();
        } else {
            break;
        }
    }

    if matches!(direction, NeighborDirection::Before) {
        matched.reverse();
    }
    Ok(matched)
}

fn direction_name(direction: NeighborDirection) -> &'static str {
    match direction {
        NeighborDirection::Before => "before",
        NeighborDirection::After => "after",
    }
}

fn current_epoch_milliseconds() -> Result<i64, String> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock precedes Unix epoch: {error}"))?;
    i64::try_from(elapsed.as_millis())
        .map_err(|_| "system clock exceeds supported recall timestamp range".to_string())
}

fn format_recalled_timestamp(ts: &str) -> Result<String, String> {
    let parsed = OffsetDateTime::parse(ts, &Rfc3339)
        .map_err(|error| format!("invalid RFC3339 timestamp {ts:?}: {error}"))?;
    let offset = UtcOffset::current_local_offset()
        .map_err(|error| format!("unable to resolve local UTC offset: {error}"))?;
    let local = parsed.to_offset(offset);
    Ok(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.year(),
        local.month() as u8,
        local.day(),
        local.hour(),
        local.minute(),
        local.second()
    ))
}

fn recency_score(ts: &str, now_ms: i64, tau_ms: f64) -> Result<f64, String> {
    let parsed = OffsetDateTime::parse(ts, &Rfc3339)
        .map_err(|error| format!("invalid RFC3339 timestamp {ts:?}: {error}"))?;
    let event_ms = parsed.unix_timestamp_nanos() / 1_000_000;
    let age_ms = (now_ms as i128 - event_ms).max(0) as f64;
    Ok((-age_ms / tau_ms).exp().clamp(0.0, 1.0))
}

fn round_score(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use async_trait::async_trait;
    use serde_json::json;

    use super::{
        direction_name, format_recalled_event_history_with_readers, recency_score, round_score,
        ConversationRecallEventReader, NeighborDirection,
    };
    use crate::config::ConversationRecallConfig;
    use crate::conversation_recall_store::{ConversationRecallCandidate, ConversationRecallStore};
    use crate::event::{rehydrate_event, Event};

    #[derive(Clone)]
    struct StubRecallStore {
        search_result: Result<Vec<ConversationRecallCandidate>, String>,
    }

    #[async_trait]
    impl ConversationRecallStore for StubRecallStore {
        async fn upsert_event_projection(&self, _event: &Event) -> Result<(), String> {
            Ok(())
        }

        async fn search_event_projections(
            &self,
            _input_text: &str,
            _limit: usize,
        ) -> Result<Vec<ConversationRecallCandidate>, String> {
            self.search_result.clone()
        }
    }

    #[derive(Default)]
    struct StubEventReader {
        events: HashMap<String, Event>,
        get_error: Option<String>,
        before_error: Option<String>,
        after_error: Option<String>,
    }

    #[async_trait]
    impl ConversationRecallEventReader for StubEventReader {
        async fn get_by_id(&self, event_id: &str) -> Result<Option<Event>, String> {
            if let Some(error) = &self.get_error {
                return Err(error.clone());
            }
            Ok(self.events.get(event_id).cloned())
        }

        async fn list_before_anchor(
            &self,
            _anchor_ts: &str,
            _anchor_event_id: &str,
            _limit: usize,
        ) -> Result<Vec<Event>, String> {
            match &self.before_error {
                Some(error) => Err(error.clone()),
                None => Ok(Vec::new()),
            }
        }

        async fn list_after_anchor(
            &self,
            _anchor_ts: &str,
            _anchor_event_id: &str,
            _limit: usize,
        ) -> Result<Vec<Event>, String> {
            match &self.after_error {
                Some(error) => Err(error.clone()),
                None => Ok(Vec::new()),
            }
        }
    }

    fn recall_config(surrounding_event_window: usize) -> ConversationRecallConfig {
        ConversationRecallConfig {
            enabled: true,
            top_k_hits: 1,
            surrounding_event_window,
            semantic_weight: 1.0,
            recency_weight: 0.0,
            recency_tau_ms: 1_000.0,
        }
    }

    fn recallable_event(event_id: &str) -> Event {
        rehydrate_event(
            event_id.to_string(),
            "2025-03-09T00:00:00Z".to_string(),
            "user".to_string(),
            "text".to_string(),
            json!({ "text": "remember this" }),
            vec!["input".to_string()],
        )
    }

    fn candidate(event_id: &str) -> ConversationRecallCandidate {
        ConversationRecallCandidate {
            event_id: event_id.to_string(),
            semantic_similarity: 1.0,
        }
    }

    #[tokio::test]
    async fn genuine_empty_result_is_distinguishable_from_search_error() {
        let config = recall_config(0);
        let empty_store = StubRecallStore {
            search_result: Ok(Vec::new()),
        };
        let empty = format_recalled_event_history_with_readers(
            &config,
            &empty_store,
            &StubEventReader::default(),
            "memory",
            &HashSet::new(),
            || Ok(1_741_500_800_000),
        )
        .await
        .expect("empty search is a genuine no-result condition");
        assert_eq!(empty, "none");

        let failing_store = StubRecallStore {
            search_result: Err("vector search unavailable".to_string()),
        };
        let error = format_recalled_event_history_with_readers(
            &config,
            &failing_store,
            &StubEventReader::default(),
            "memory",
            &HashSet::new(),
            || Ok(1_741_500_800_000),
        )
        .await
        .expect_err("search failure must not be rendered as no results");
        assert!(error.contains("conversation recall search failed: vector search unavailable"));
    }

    #[tokio::test]
    async fn missing_or_unreadable_canonical_event_propagates() {
        let config = recall_config(0);
        let store = StubRecallStore {
            search_result: Ok(vec![candidate("event-1")]),
        };
        let missing = format_recalled_event_history_with_readers(
            &config,
            &store,
            &StubEventReader::default(),
            "memory",
            &HashSet::new(),
            || Ok(1_741_500_800_000),
        )
        .await
        .expect_err("dangling recall projection must fail");
        assert!(missing.contains("canonical event missing for projection event_id=event-1"));

        let unreadable = format_recalled_event_history_with_readers(
            &config,
            &store,
            &StubEventReader {
                get_error: Some("database unavailable".to_string()),
                ..Default::default()
            },
            "memory",
            &HashSet::new(),
            || Ok(1_741_500_800_000),
        )
        .await
        .expect_err("canonical event read failure must fail");
        assert!(unreadable
            .contains("canonical event load failed event_id=event-1: database unavailable"));
    }

    #[tokio::test]
    async fn neighbor_window_and_clock_failures_propagate() {
        let config = recall_config(1);
        let store = StubRecallStore {
            search_result: Ok(vec![candidate("event-1")]),
        };
        let mut reader = StubEventReader {
            before_error: Some("window database unavailable".to_string()),
            ..Default::default()
        };
        reader
            .events
            .insert("event-1".to_string(), recallable_event("event-1"));
        let window_error = format_recalled_event_history_with_readers(
            &config,
            &store,
            &reader,
            "memory",
            &HashSet::new(),
            || Ok(1_741_500_800_000),
        )
        .await
        .expect_err("neighbor window failure must not produce a partial recall");
        assert!(
            window_error.contains("window load failed anchor_event_id=event-1 direction=before")
        );
        assert!(window_error.contains("window database unavailable"));

        let clock_error = format_recalled_event_history_with_readers(
            &recall_config(0),
            &store,
            &reader,
            "memory",
            &HashSet::new(),
            || Err("clock source unavailable".to_string()),
        )
        .await
        .expect_err("clock failure must not become epoch zero");
        assert!(clock_error.contains("conversation recall clock failed: clock source unavailable"));
    }

    #[test]
    fn recency_score_decays() {
        let now_ms = 1_741_500_800_000i64;
        let recent = recency_score("2025-03-09T00:00:00Z", now_ms, 1000.0 * 60.0 * 60.0)
            .expect("valid timestamp");
        let older = recency_score("2025-03-08T00:00:00Z", now_ms, 1000.0 * 60.0 * 60.0)
            .expect("valid timestamp");
        assert!(recent > older);
    }

    #[test]
    fn round_score_keeps_three_decimals() {
        assert_eq!(round_score(0.12349), 0.123);
        assert_eq!(round_score(0.1235), 0.124);
    }

    #[test]
    fn direction_name_is_stable() {
        assert_eq!(direction_name(NeighborDirection::Before), "before");
        assert_eq!(direction_name(NeighborDirection::After), "after");
    }
}
