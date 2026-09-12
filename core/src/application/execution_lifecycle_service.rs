use std::future::Future;

use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::app_state::AppState;
use crate::application::execution_service::process_runtime_event;
use crate::event::Event;
use crate::execution_store::ExecutionStatus;

/// Delivery is in-process and best effort, like the event stream itself. There is no
/// persisted worklist, ownership reservation, deadline recovery or automatic replay.
pub(crate) fn start_runtime_event_processor(state: AppState) -> JoinHandle<()> {
    let receiver = state.services.tx.subscribe();
    tokio::spawn(async move {
        observe_events(receiver, move |event| {
            let state = state.clone();
            async move {
                let execution = process_runtime_event(state, event).await?;
                eprintln!(
                    "RUNTIME_EXECUTION_FINISH_OBSERVED execution_id={} status={}",
                    execution.execution_id,
                    execution.status.as_str(),
                );
                match execution.status {
                    ExecutionStatus::Failed | ExecutionStatus::BudgetStopped => Err(format!(
                        "execution_id={} status={} error={}",
                        execution.execution_id,
                        execution.status.as_str(),
                        execution
                            .error
                            .ok_or("failed execution observation is missing its error")?,
                    )),
                    ExecutionStatus::Completed | ExecutionStatus::CompletedNoAction => Ok(()),
                    ExecutionStatus::Started => Err(format!(
                        "execution_id={} returned without a finish observation",
                        execution.execution_id,
                    )),
                }
            }
        })
        .await;
    })
}

fn is_thought_input(event: &Event) -> bool {
    let tags = &event.meta.tags;
    if tags.iter().any(|tag| tag == "debug") || !tags.iter().any(|tag| tag == "input") {
        return false;
    }
    match event.source.as_str() {
        "user" => tags
            .iter()
            .any(|tag| tag == "type:message" || tag == "type:sensory"),
        "scheduler" => {
            tags.iter().any(|tag| tag == "scheduler.notice")
                && tags.iter().any(|tag| tag == "type:scheduler_notice")
        }
        _ => false,
    }
}

async fn observe_events<F, Fut>(mut receiver: broadcast::Receiver<Event>, mut process: F)
where
    F: FnMut(Event) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    loop {
        match receiver.recv().await {
            Ok(event) if is_thought_input(&event) => {
                let event_id = event.event_id.clone();
                eprintln!("RUNTIME_EVENT_PROCESSING_STARTED source_event_id={event_id}");
                match process(event).await {
                    Ok(()) => {
                        eprintln!("RUNTIME_EVENT_PROCESSING_FINISHED source_event_id={event_id}")
                    }
                    Err(error) => eprintln!(
                        "RUNTIME_EVENT_PROCESSING_FAILED source_event_id={event_id} error={error}"
                    ),
                }
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(count)) => {
                eprintln!("RUNTIME_EVENT_DELIVERY_LAGGED missed={count} automatic_replay=false");
            }
            Err(broadcast::error::RecvError::Closed) => {
                eprintln!("RUNTIME_EVENT_PROCESSOR_STOPPED reason=event_stream_closed");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::contracts;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn only_primary_input_domains_trigger_thought() {
        let input = contracts::input_text("user", "message", "hello");
        assert!(is_thought_input(&input));
        let sensory = contracts::input_sensory("user", "sensory", json!({"text":"rain"}));
        assert!(is_thought_input(&sensory));
        let mut debug = input.clone();
        debug.meta.tags.push("debug".to_string());
        assert!(!is_thought_input(&debug));
        let mut output = input;
        output.source = "decision".to_string();
        assert!(!is_thought_input(&output));
        let notice = contracts::scheduler_notice(json!({"text":"scheduled notice"}));
        assert!(is_thought_input(&notice));
    }

    #[tokio::test]
    async fn serial_processing_preserves_repeated_inputs_and_does_not_retry_failure() {
        let (sender, receiver) = broadcast::channel(8);
        let first = contracts::input_text("user", "message", "same content");
        let second = contracts::input_text("user", "message", "same content");
        let expected = vec![first.event_id.clone(), second.event_id.clone()];
        sender.send(first).unwrap();
        sender.send(second).unwrap();
        drop(sender);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let captured = seen.clone();
        observe_events(receiver, move |event| {
            captured.lock().unwrap().push(event.event_id);
            async { Err("deliberate isolated processing failure".to_string()) }
        })
        .await;
        assert_eq!(*seen.lock().unwrap(), expected);
    }

    #[tokio::test]
    async fn delivery_lag_does_not_create_a_replay_or_claim_path() {
        let (sender, receiver) = broadcast::channel(1);
        sender
            .send(contracts::input_text("user", "message", "older"))
            .unwrap();
        let latest = contracts::input_text("user", "message", "newer");
        let expected = latest.event_id.clone();
        sender.send(latest).unwrap();
        drop(sender);
        let mut seen = Vec::new();
        observe_events(receiver, |event| {
            seen.push(event.event_id);
            async { Ok(()) }
        })
        .await;
        assert_eq!(seen, vec![expected]);
    }
}
