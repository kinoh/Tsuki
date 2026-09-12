use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::app_state::AppState;
use crate::application::debug_service::{self, PersistedIngress};
use crate::event::Event;
use crate::input_ingress::RouterInput;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PipelineIngressOutcome {
    Enqueued {
        event_id: String,
        execution_id: String,
    },
    RecordedOnly {
        event_id: String,
    },
}

pub(crate) async fn handle_input(
    raw: String,
    state: &AppState,
) -> Result<PipelineIngressOutcome, String> {
    let trace_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|err| format!("pipeline clock is before Unix epoch: {err}"))?
        .as_millis();
    let pipeline_started = Instant::now();
    println!(
        "PERF pipeline trace={} stage=start raw_len={}",
        trace_id,
        raw.len()
    );

    let persist_started = Instant::now();
    let persisted = match debug_service::persist_ingress(&raw, state).await {
        Ok(value) => value,
        Err(err) => {
            println!(
                "PERF pipeline trace={} stage=persist_ingress ok=false ms={} error={}",
                trace_id,
                persist_started.elapsed().as_millis(),
                err
            );
            return Err(err);
        }
    };
    let outcome = match persisted {
        PersistedIngress::EligibleInput {
            input,
            event_id,
            execution_id,
        } => {
            println!(
                "PERF pipeline trace={} stage=persist_ingress ok=true eligible=true ms={} input_len={} event_id={} execution_id={}",
                trace_id,
                persist_started.elapsed().as_millis(),
                input.display_text().len(),
                event_id,
                execution_id
            );
            PipelineIngressOutcome::Enqueued {
                event_id,
                execution_id,
            }
        }
        PersistedIngress::RecordedOnly { event_id } => {
            println!(
                "PERF pipeline trace={} stage=persist_ingress ok=true eligible=false ms={} event_id={}",
                trace_id,
                persist_started.elapsed().as_millis(),
                event_id
            );
            PipelineIngressOutcome::RecordedOnly { event_id }
        }
    };
    println!(
        "PERF pipeline trace={} stage=end total_ms={}",
        trace_id,
        pipeline_started.elapsed().as_millis(),
    );
    Ok(outcome)
}

pub(crate) async fn handle_scheduler_notice(
    event: Event,
    state: &AppState,
) -> Result<PipelineIngressOutcome, String> {
    if event.source != "scheduler"
        || !event.meta.tags.iter().any(|tag| tag == "scheduler.notice")
        || !event.meta.tags.iter().any(|tag| tag == "input")
        || !event
            .meta
            .tags
            .iter()
            .any(|tag| tag == "type:scheduler_notice")
    {
        return Err(format!(
            "scheduler notice event contract mismatch: event_id={}",
            event.event_id
        ));
    }
    let text = event
        .payload
        .get("text")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!(
                "scheduler notice event text is required: event_id={}",
                event.event_id
            )
        })?
        .to_string();
    let persisted = debug_service::persist_eligible_input(
        event,
        RouterInput::from_text("scheduler_notice", text),
        state,
    )
    .await?;
    match persisted {
        PersistedIngress::EligibleInput {
            event_id,
            execution_id,
            ..
        } => Ok(PipelineIngressOutcome::Enqueued {
            event_id,
            execution_id,
        }),
        PersistedIngress::RecordedOnly { event_id } => Err(format!(
            "scheduler notice was recorded without durable execution: event_id={event_id}"
        )),
    }
}
