use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::app_state::AppState;
use crate::application::debug_service::{self, PersistedIngress};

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
