use serde::Deserialize;
use serde_json::Value;

use crate::app_state::AppState;
use crate::application::event_service::{publish_and_project_persisted_event, record_event};
use crate::application::execution_service::{
    capture_runtime_execution_config, persist_runtime_input, wake_runtime_execution_worker,
    RuntimeExecutionEnqueueRequest,
};
use crate::event::contracts::{
    input_sensory as emit_input_sensory, input_text as emit_input_text, named_trigger, parse_error,
};
use crate::execution_store::ExecutionStore;
use crate::input_ingress::{MediaAttachment, RouterInput};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PersistedIngress {
    EligibleInput {
        input: RouterInput,
        event_id: String,
        execution_id: String,
    },
    RecordedOnly {
        event_id: String,
    },
}

#[derive(Debug, Deserialize)]
struct InputMessage {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: Vec<MediaAttachment>,
    #[serde(default)]
    audio: Vec<MediaAttachment>,
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    payload: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
enum ParsedIngress {
    Trigger { event: String, payload: Value },
    Input { input: RouterInput },
}

pub(crate) async fn persist_ingress(
    raw: &str,
    state: &AppState,
) -> Result<PersistedIngress, String> {
    let ingress = match parse_input_message(raw) {
        Ok(value) => value,
        Err(message) => {
            let event = parse_error(message);
            record_event(state, event)
                .await
                .map_err(|err| err.to_string())?;
            return Err(message.to_string());
        }
    };

    match ingress {
        ParsedIngress::Trigger { event, payload } => {
            let trigger_event = named_trigger("system", &event, payload);
            let event_id = trigger_event.event_id.clone();
            record_event(state, trigger_event)
                .await
                .map_err(|err| err.to_string())?;
            Ok(PersistedIngress::RecordedOnly { event_id })
        }
        ParsedIngress::Input { input } => {
            let source = if input.kind == "scheduler_notice" {
                "system"
            } else {
                "user"
            };
            let display_text = input.display_text();
            let input_event = if input.has_media() || input.kind == "sensory" {
                emit_input_sensory(source, input.kind.as_str(), input.event_payload())
            } else {
                emit_input_text(source, input.kind.as_str(), display_text.as_str())
            };
            persist_eligible_input(input_event, input, state).await
        }
    }
}

pub(crate) async fn persist_eligible_input(
    input_event: crate::event::Event,
    input: RouterInput,
    state: &AppState,
) -> Result<PersistedIngress, String> {
    let event_id = input_event.event_id.clone();
    let config = capture_runtime_execution_config(state).await?;
    let enqueue_request = RuntimeExecutionEnqueueRequest::new_now()?;
    let persisted = persist_runtime_input(
        &ExecutionStore::new(state.services.db.clone()),
        &input_event,
        &input,
        &config,
        enqueue_request,
    )
    .await?;
    publish_and_project_persisted_event(state, input_event).await;
    wake_runtime_execution_worker();

    Ok(PersistedIngress::EligibleInput {
        input,
        event_id,
        execution_id: persisted.execution.execution_id,
    })
}

fn parse_input_message(raw: &str) -> Result<ParsedIngress, &'static str> {
    let input: InputMessage = serde_json::from_str(raw).map_err(|_| "invalid input payload")?;

    let kind = if input.kind.trim().is_empty() {
        "message".to_string()
    } else {
        input.kind.trim().to_string()
    };

    if kind == "trigger" {
        let event = input
            .event
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_default();
        if event.is_empty() {
            return Err("trigger event is required");
        }
        return Ok(ParsedIngress::Trigger {
            event,
            payload: input
                .payload
                .unwrap_or_else(|| Value::Object(Default::default())),
        });
    }

    if kind != "message" && kind != "sensory" && kind != "scheduler_notice" {
        return Err("invalid input type");
    }

    let router_input = RouterInput::new(kind, input.text, input.images, input.audio);
    if router_input.display_text().is_empty() {
        return Err("input text or sensory media is required");
    }
    Ok(ParsedIngress::Input {
        input: router_input,
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_input_message, ParsedIngress};
    use crate::input_ingress::{MediaAttachment, RouterInput};
    use serde_json::json;

    #[test]
    fn parse_input_accepts_default_message_kind() {
        let parsed = parse_input_message(r#"{"text":"hello"}"#).expect("must parse");
        assert_eq!(
            parsed,
            ParsedIngress::Input {
                input: RouterInput::from_text("message", "hello"),
            }
        );
    }

    #[test]
    fn parse_input_accepts_sensory_kind() {
        let parsed =
            parse_input_message(r#"{"type":"sensory","text":"rain"}"#).expect("must parse");
        assert_eq!(
            parsed,
            ParsedIngress::Input {
                input: RouterInput::from_text("sensory", "rain"),
            }
        );
    }

    #[test]
    fn parse_input_accepts_scheduler_notice_as_durable_work() {
        let parsed =
            parse_input_message(r#"{"type":"scheduler_notice","text":"scheduled reflection"}"#)
                .expect("must parse");
        assert_eq!(
            parsed,
            ParsedIngress::Input {
                input: RouterInput::from_text("scheduler_notice", "scheduled reflection"),
            }
        );
    }

    #[test]
    fn parse_input_accepts_sensory_media_without_text() {
        let parsed = parse_input_message(
            r#"{"type":"sensory","images":[{"data":"abc","mimeType":"image/png"}]}"#,
        )
        .expect("must parse");
        assert_eq!(
            parsed,
            ParsedIngress::Input {
                input: RouterInput::new(
                    "sensory",
                    "",
                    vec![MediaAttachment {
                        data: "abc".to_string(),
                        mime_type: "image/png".to_string(),
                    }],
                    Vec::new(),
                ),
            }
        );
    }

    #[test]
    fn parse_input_rejects_unknown_kind() {
        let err = parse_input_message(r#"{"type":"unknown","text":"x"}"#).expect_err("must fail");
        assert_eq!(err, "invalid input type");
    }

    #[test]
    fn parse_input_accepts_trigger_event() {
        let parsed = parse_input_message(
            r#"{"type":"trigger","event":"self_improvement.run","payload":{"target":"router"}}"#,
        )
        .expect("must parse");
        assert_eq!(
            parsed,
            ParsedIngress::Trigger {
                event: "self_improvement.run".to_string(),
                payload: json!({"target":"router"}),
            }
        );
    }

    #[test]
    fn parse_input_rejects_trigger_without_event() {
        let err = parse_input_message(r#"{"type":"trigger","payload":{"target":"router"}}"#)
            .expect_err("must fail");
        assert_eq!(err, "trigger event is required");
    }

    #[test]
    fn parse_input_rejects_invalid_json() {
        let err = parse_input_message("not-json").expect_err("must fail");
        assert_eq!(err, "invalid input payload");
    }
}
