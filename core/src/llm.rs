use async_openai::{
    config::OpenAIConfig,
    types::responses::{
        CreateResponseArgs, FunctionCallOutput, FunctionCallOutputItemParam, FunctionToolCall,
        InputItem, InputParam, Item, OutputItem, Tool,
    },
    Client,
};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::provider_request_budget::{ProviderRequestBudget, ProviderRequestBudgetExhausted};

#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub input: String,
}

#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub text: String,
    pub raw: Value,
    pub tool_calls: Vec<ToolCallTrace>,
    /// One entry for every provider request made by this adapter invocation.
    /// A tool loop can therefore expose more than one provider call while
    /// remaining one `LlmAdapter::respond` call to its component caller.
    pub provider_calls: Vec<LlmProviderCall>,
    pub usage: Option<LlmUsage>,
    pub usage_stat_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCallTrace {
    pub call_id: String,
    pub name: String,
    pub output: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LlmUsage {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LlmProviderCall {
    pub ordinal: u32,
    pub provider_response_id: Option<String>,
    pub elapsed_ms: u128,
    pub usage: Option<LlmUsage>,
    pub usage_stat_id: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug)]
pub struct LlmError {
    message: String,
    provider_calls: Vec<LlmProviderCall>,
}

impl LlmError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            provider_calls: Vec::new(),
        }
    }

    pub(crate) fn with_provider_calls(
        message: impl Into<String>,
        provider_calls: Vec<LlmProviderCall>,
    ) -> Self {
        Self {
            message: message.into(),
            provider_calls,
        }
    }

    pub fn provider_calls(&self) -> &[LlmProviderCall] {
        &self.provider_calls
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl Error for LlmError {}

#[async_trait]
pub trait LlmAdapter: Send + Sync {
    async fn respond(&self, request: LlmRequest) -> Result<LlmResponse, LlmError>;
}

#[derive(Debug, Clone)]
pub struct LlmUsageContext {
    pub user_id: String,
    pub agent_name: String,
}

impl LlmUsageContext {
    pub fn new(user_id: impl Into<String>, agent_name: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            agent_name: agent_name.into(),
        }
    }
}

#[async_trait]
pub trait LlmUsageRecorder: Send + Sync {
    async fn record_usage(
        &self,
        response_id: &str,
        usage: &LlmUsage,
        context: &LlmUsageContext,
    ) -> Result<(), String>;
}

pub trait ToolHandler: Send + Sync {
    fn handle(&self, tool_name: &str, arguments: &str) -> Result<String, ToolError>;
}

#[derive(Debug)]
pub struct ToolError {
    message: String,
}

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl Error for ToolError {}

#[derive(Clone)]
pub struct ResponseApiConfig {
    pub model: String,
    pub instructions: String,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub tools: Vec<Tool>,
    pub tool_handler: Option<Arc<dyn ToolHandler>>,
    pub usage_recorder: Option<Arc<dyn LlmUsageRecorder>>,
    pub usage_context: Option<LlmUsageContext>,
    pub max_tool_rounds: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ProviderResponse {
    pub(crate) response_id: String,
    pub(crate) text: String,
    pub(crate) raw: Value,
    pub(crate) function_calls: Vec<FunctionToolCall>,
}

#[async_trait]
pub(crate) trait ResponseApiTransport: Send + Sync {
    async fn create_response(
        &self,
        config: &ResponseApiConfig,
        input: InputParam,
        previous_response_id: Option<String>,
    ) -> Result<ProviderResponse, LlmError>;
}

struct OpenAiResponseApiTransport {
    client: Client<OpenAIConfig>,
}

pub struct ResponseApiAdapter {
    config: ResponseApiConfig,
    transport: Arc<dyn ResponseApiTransport>,
    provider_request_budget: Option<ProviderRequestBudget>,
}

impl ResponseApiAdapter {
    pub fn new(config: ResponseApiConfig) -> Self {
        Self {
            transport: Arc::new(OpenAiResponseApiTransport {
                client: Client::new(),
            }),
            config,
            provider_request_budget: None,
        }
    }

    /// Builds an adapter for an explicit live experiment with a finite shared
    /// paid-provider-request allowance. Ordinary runtime adapters stay unbudgeted.
    pub fn new_for_experiment(
        config: ResponseApiConfig,
        provider_request_budget: ProviderRequestBudget,
    ) -> Self {
        Self {
            transport: Arc::new(OpenAiResponseApiTransport {
                client: Client::new(),
            }),
            config,
            provider_request_budget: Some(provider_request_budget),
        }
    }

    #[cfg(test)]
    fn with_transport(config: ResponseApiConfig, transport: Arc<dyn ResponseApiTransport>) -> Self {
        Self {
            config,
            transport,
            provider_request_budget: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_transport_and_budget(
        config: ResponseApiConfig,
        transport: Arc<dyn ResponseApiTransport>,
        provider_request_budget: ProviderRequestBudget,
    ) -> Self {
        Self {
            config,
            transport,
            provider_request_budget: Some(provider_request_budget),
        }
    }
}

pub fn build_response_api_llm(config: ResponseApiConfig) -> Arc<dyn LlmAdapter> {
    Arc::new(ResponseApiAdapter::new(config))
}

/// Builds an LLM adapter for a live experiment. The caller must provide the
/// finite budget shared by every chargeable provider path in that experiment.
pub fn build_experiment_response_api_llm(
    config: ResponseApiConfig,
    provider_request_budget: ProviderRequestBudget,
) -> Arc<dyn LlmAdapter> {
    Arc::new(ResponseApiAdapter::new_for_experiment(
        config,
        provider_request_budget,
    ))
}

#[async_trait]
impl LlmAdapter for ResponseApiAdapter {
    async fn respond(&self, request: LlmRequest) -> Result<LlmResponse, LlmError> {
        let respond_id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let total_started = Instant::now();
        eprintln!(
            "PERF llm respond_id={} stage=start model={} input_chars={} max_tool_rounds={} tools={}",
            respond_id,
            self.config.model,
            request.input.len(),
            self.config.max_tool_rounds,
            self.config.tools.len()
        );
        let mut tool_calls = Vec::<ToolCallTrace>::new();
        let mut provider_calls = Vec::<LlmProviderCall>::new();
        let mut response = self
            .call_provider(
                respond_id,
                1,
                InputParam::Text(request.input),
                None,
                &mut provider_calls,
            )
            .await?;

        if let Some(handler) = &self.config.tool_handler {
            for round in 0..self.config.max_tool_rounds {
                let calls = response.function_calls.clone();
                if calls.is_empty() {
                    eprintln!(
                        "PERF llm respond_id={} stage=tool_round round={} calls=0 stop=true",
                        respond_id,
                        round + 1
                    );
                    break;
                }
                eprintln!(
                    "PERF llm respond_id={} stage=tool_round round={} calls={}",
                    respond_id,
                    round + 1,
                    calls.len()
                );

                let mut outputs_with_trace = Vec::with_capacity(calls.len());
                for call in &calls {
                    let tool_started = Instant::now();
                    let (output, trace) = build_tool_output_with_trace(call, handler.as_ref());
                    eprintln!(
                        "PERF llm respond_id={} stage=tool_call round={} name={} ms={} error={}",
                        respond_id,
                        round + 1,
                        trace.name,
                        tool_started.elapsed().as_millis(),
                        trace.error.is_some()
                    );
                    outputs_with_trace.push((output, trace));
                }
                tool_calls.extend(outputs_with_trace.iter().map(|(_, trace)| trace.clone()));

                let items = outputs_with_trace
                    .into_iter()
                    .map(|(output, _)| InputItem::Item(Item::FunctionCallOutput(output)))
                    .collect::<Vec<_>>();

                let next_ordinal = provider_calls.len() as u32 + 1;
                response = self
                    .call_provider(
                        respond_id,
                        next_ordinal,
                        InputParam::Items(items),
                        Some(response.response_id.clone()),
                        &mut provider_calls,
                    )
                    .await?;
            }
        }

        let usage = aggregate_provider_usage(&provider_calls);
        let usage_stat_id = provider_calls
            .last()
            .and_then(|call| call.usage_stat_id.clone());
        eprintln!(
            "PERF llm respond_id={} stage=end total_ms={} output_chars={} tool_calls={} llm_rounds={}",
            respond_id,
            total_started.elapsed().as_millis(),
            response.text.len(),
            tool_calls.len(),
            provider_calls.len()
        );

        Ok(LlmResponse {
            text: response.text,
            raw: response.raw,
            tool_calls,
            provider_calls,
            usage,
            usage_stat_id,
        })
    }
}

impl ResponseApiAdapter {
    async fn call_provider(
        &self,
        respond_id: u128,
        ordinal: u32,
        input: InputParam,
        previous_response_id: Option<String>,
        provider_calls: &mut Vec<LlmProviderCall>,
    ) -> Result<ProviderResponse, LlmError> {
        if let Some(provider_request_budget) = &self.provider_request_budget {
            if let Err(exhausted) = provider_request_budget.reserve() {
                return Err(self.record_budget_refusal(
                    respond_id,
                    ordinal,
                    provider_calls,
                    exhausted,
                ));
            }
        }
        let started = Instant::now();
        let response = self
            .transport
            .create_response(&self.config, input, previous_response_id)
            .await;
        let elapsed_ms = started.elapsed().as_millis();
        match response {
            Ok(response) => {
                let usage = extract_usage_from_raw(&response.raw);
                let usage_stat_id = self
                    .record_provider_usage(&response.response_id, usage.as_ref())
                    .await;
                eprintln!(
                    "PERF llm respond_id={} stage=llm_call round={} ms={} ok=true provider_response_id={}",
                    respond_id, ordinal, elapsed_ms, response.response_id
                );
                provider_calls.push(LlmProviderCall {
                    ordinal,
                    provider_response_id: Some(response.response_id.clone()),
                    elapsed_ms,
                    usage,
                    usage_stat_id,
                    error: None,
                });
                Ok(response)
            }
            Err(error) => {
                let message = error.to_string();
                eprintln!(
                    "PERF llm respond_id={} stage=llm_call round={} ms={} ok=false error={}",
                    respond_id, ordinal, elapsed_ms, message
                );
                provider_calls.push(LlmProviderCall {
                    ordinal,
                    provider_response_id: None,
                    elapsed_ms,
                    usage: None,
                    usage_stat_id: None,
                    error: Some(message.clone()),
                });
                Err(LlmError::with_provider_calls(
                    message,
                    provider_calls.clone(),
                ))
            }
        }
    }

    fn record_budget_refusal(
        &self,
        respond_id: u128,
        ordinal: u32,
        provider_calls: &mut Vec<LlmProviderCall>,
        exhausted: ProviderRequestBudgetExhausted,
    ) -> LlmError {
        let message = format!(
            "provider request budget refused before transport: {}",
            exhausted
        );
        eprintln!(
            "PERF llm respond_id={} stage=llm_call round={} ms=0 ok=false transport_sent=false error={}",
            respond_id, ordinal, message
        );
        provider_calls.push(LlmProviderCall {
            ordinal,
            provider_response_id: None,
            elapsed_ms: 0,
            usage: None,
            usage_stat_id: None,
            error: Some(message.clone()),
        });
        LlmError::with_provider_calls(message, provider_calls.clone())
    }

    async fn record_provider_usage(
        &self,
        response_id: &str,
        usage: Option<&LlmUsage>,
    ) -> Option<String> {
        let (Some(recorder), Some(context), Some(usage)) = (
            &self.config.usage_recorder,
            &self.config.usage_context,
            usage,
        ) else {
            return None;
        };
        match recorder.record_usage(response_id, usage, context).await {
            Ok(()) => Some(response_id.to_string()),
            Err(error) => {
                eprintln!(
                    "LLM_USAGE_RECORD_ERROR user_id={} agent_name={} response_id={} error={}",
                    context.user_id, context.agent_name, response_id, error
                );
                None
            }
        }
    }
}

#[async_trait]
impl ResponseApiTransport for OpenAiResponseApiTransport {
    async fn create_response(
        &self,
        config: &ResponseApiConfig,
        input: InputParam,
        previous_response_id: Option<String>,
    ) -> Result<ProviderResponse, LlmError> {
        let mut builder = CreateResponseArgs::default();
        builder
            .model(&config.model)
            .input(input)
            .instructions(config.instructions.clone());

        if let Some(temperature) = config.temperature {
            builder.temperature(temperature);
        }

        if let Some(max_output_tokens) = config.max_output_tokens {
            builder.max_output_tokens(max_output_tokens);
        }

        if !config.tools.is_empty() {
            builder.tools(config.tools.clone());
        }

        if let Some(previous) = previous_response_id {
            builder.previous_response_id(previous);
        }

        let built = builder
            .build()
            .map_err(|err| LlmError::new(err.to_string()))?;
        let response = self
            .client
            .responses()
            .create(built)
            .await
            .map_err(|err| LlmError::new(err.to_string()))?;
        let text = response
            .output_text()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "(empty response)".to_string());
        let raw = serde_json::to_value(&response)
            .unwrap_or_else(|_| json!({ "error": "failed to serialize response" }));
        Ok(ProviderResponse {
            response_id: response.id.clone(),
            text,
            raw,
            function_calls: extract_function_calls(&response.output),
        })
    }
}

fn aggregate_provider_usage(provider_calls: &[LlmProviderCall]) -> Option<LlmUsage> {
    if provider_calls.is_empty() {
        return None;
    }
    fn sum_known(
        provider_calls: &[LlmProviderCall],
        field: impl Fn(&LlmUsage) -> Option<i64>,
    ) -> Option<i64> {
        provider_calls.iter().try_fold(0_i64, |total, call| {
            let value = field(call.usage.as_ref()?)?;
            total.checked_add(value)
        })
    }

    let usage = LlmUsage {
        input_tokens: sum_known(provider_calls, |usage| usage.input_tokens),
        output_tokens: sum_known(provider_calls, |usage| usage.output_tokens),
        total_tokens: sum_known(provider_calls, |usage| usage.total_tokens),
        reasoning_tokens: sum_known(provider_calls, |usage| usage.reasoning_tokens),
        cached_input_tokens: sum_known(provider_calls, |usage| usage.cached_input_tokens),
    };
    if usage.input_tokens.is_none()
        && usage.output_tokens.is_none()
        && usage.total_tokens.is_none()
        && usage.reasoning_tokens.is_none()
        && usage.cached_input_tokens.is_none()
    {
        None
    } else {
        Some(usage)
    }
}

fn extract_function_calls(items: &[OutputItem]) -> Vec<FunctionToolCall> {
    items
        .iter()
        .filter_map(|item| match item {
            OutputItem::FunctionCall(call) => Some(call.clone()),
            _ => None,
        })
        .collect()
}

fn build_tool_output_with_trace(
    call: &FunctionToolCall,
    handler: &dyn ToolHandler,
) -> (FunctionCallOutputItemParam, ToolCallTrace) {
    let (output, error) = match handler.handle(&call.name, &call.arguments) {
        Ok(value) => (value, None),
        Err(err) => {
            let message = err.to_string();
            (format!("error: {}", message), Some(message))
        }
    };
    let item = FunctionCallOutputItemParam {
        call_id: call.call_id.clone(),
        output: FunctionCallOutput::Text(output.clone()),
        id: None,
        status: None,
    };
    let trace = ToolCallTrace {
        call_id: call.call_id.clone(),
        name: call.name.clone(),
        output,
        error,
    };
    (item, trace)
}

fn extract_usage_from_raw(raw: &Value) -> Option<LlmUsage> {
    let usage = raw.get("usage")?.as_object()?;
    let input_tokens = usage
        .get("input_tokens")
        .and_then(|value| value.as_i64())
        .or_else(|| usage.get("prompt_tokens").and_then(|value| value.as_i64()));
    let output_tokens = usage
        .get("output_tokens")
        .and_then(|value| value.as_i64())
        .or_else(|| {
            usage
                .get("completion_tokens")
                .and_then(|value| value.as_i64())
        });
    let total_tokens = usage.get("total_tokens").and_then(|value| value.as_i64());
    let reasoning_tokens = usage
        .get("output_tokens_details")
        .and_then(|value| value.as_object())
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(|value| value.as_i64());
    let cached_input_tokens = usage
        .get("input_tokens_details")
        .and_then(|value| value.as_object())
        .and_then(|details| details.get("cached_tokens"))
        .and_then(|value| value.as_i64());
    if input_tokens.is_none()
        && output_tokens.is_none()
        && total_tokens.is_none()
        && reasoning_tokens.is_none()
        && cached_input_tokens.is_none()
    {
        return None;
    }
    Some(LlmUsage {
        input_tokens,
        output_tokens,
        total_tokens,
        reasoning_tokens,
        cached_input_tokens,
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;

    struct StubTransport {
        responses: Mutex<VecDeque<Result<ProviderResponse, String>>>,
        previous_response_ids: Mutex<Vec<Option<String>>>,
    }

    impl StubTransport {
        fn new(responses: Vec<Result<ProviderResponse, String>>) -> Self {
            Self {
                responses: Mutex::new(responses.into()),
                previous_response_ids: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl ResponseApiTransport for StubTransport {
        async fn create_response(
            &self,
            _config: &ResponseApiConfig,
            _input: InputParam,
            previous_response_id: Option<String>,
        ) -> Result<ProviderResponse, LlmError> {
            self.previous_response_ids
                .lock()
                .expect("lock")
                .push(previous_response_id);
            self.responses
                .lock()
                .expect("lock")
                .pop_front()
                .expect("test must provide a response")
                .map_err(LlmError::new)
        }
    }

    struct StubToolHandler;

    impl ToolHandler for StubToolHandler {
        fn handle(&self, tool_name: &str, arguments: &str) -> Result<String, ToolError> {
            Ok(format!("tool={} arguments={}", tool_name, arguments))
        }
    }

    struct RecordingUsageRecorder {
        records: Mutex<Vec<(String, LlmUsage)>>,
        failure: Option<String>,
    }

    #[async_trait]
    impl LlmUsageRecorder for RecordingUsageRecorder {
        async fn record_usage(
            &self,
            response_id: &str,
            usage: &LlmUsage,
            _context: &LlmUsageContext,
        ) -> Result<(), String> {
            self.records
                .lock()
                .expect("lock")
                .push((response_id.to_string(), usage.clone()));
            match &self.failure {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }
    }

    fn test_config(
        handler: Option<Arc<dyn ToolHandler>>,
        recorder: Option<Arc<dyn LlmUsageRecorder>>,
    ) -> ResponseApiConfig {
        ResponseApiConfig {
            model: "test-model".to_string(),
            instructions: "test instructions".to_string(),
            temperature: None,
            max_output_tokens: None,
            tools: Vec::new(),
            tool_handler: handler,
            usage_recorder: recorder,
            usage_context: Some(LlmUsageContext::new("test-user", "test-agent")),
            max_tool_rounds: 1,
        }
    }

    fn function_call() -> FunctionToolCall {
        FunctionToolCall {
            arguments: r#"{"target":"moon"}"#.to_string(),
            call_id: "call-1".to_string(),
            name: "inspect_moon".to_string(),
            id: None,
            status: None,
        }
    }

    fn provider_response(
        response_id: &str,
        text: &str,
        usage: Value,
        function_calls: Vec<FunctionToolCall>,
    ) -> ProviderResponse {
        ProviderResponse {
            response_id: response_id.to_string(),
            text: text.to_string(),
            raw: json!({ "usage": usage }),
            function_calls,
        }
    }

    #[tokio::test]
    async fn response_api_records_each_tool_loop_provider_call_and_usage() {
        let transport = Arc::new(StubTransport::new(vec![
            Ok(provider_response(
                "response-1",
                "",
                json!({
                    "input_tokens": 10,
                    "output_tokens": 2,
                    "total_tokens": 12,
                    "output_tokens_details": { "reasoning_tokens": 1 },
                    "input_tokens_details": { "cached_tokens": 3 }
                }),
                vec![function_call()],
            )),
            Ok(provider_response(
                "response-2",
                "done",
                json!({
                    "input_tokens": 4,
                    "output_tokens": 6,
                    "total_tokens": 10,
                    "output_tokens_details": { "reasoning_tokens": 2 },
                    "input_tokens_details": { "cached_tokens": 1 }
                }),
                Vec::new(),
            )),
        ]));
        let recorder = Arc::new(RecordingUsageRecorder {
            records: Mutex::new(Vec::new()),
            failure: None,
        });
        let adapter = ResponseApiAdapter::with_transport(
            test_config(Some(Arc::new(StubToolHandler)), Some(recorder.clone())),
            transport.clone(),
        );

        let response = adapter
            .respond(LlmRequest {
                input: "observe the moon".to_string(),
            })
            .await
            .expect("tool loop must complete");

        assert_eq!(response.text, "done");
        assert_eq!(response.provider_calls.len(), 2);
        assert_eq!(response.provider_calls[0].ordinal, 1);
        assert_eq!(
            response.provider_calls[0].provider_response_id.as_deref(),
            Some("response-1")
        );
        assert_eq!(response.provider_calls[1].ordinal, 2);
        assert_eq!(
            response.provider_calls[1].provider_response_id.as_deref(),
            Some("response-2")
        );
        assert_eq!(response.usage_stat_id.as_deref(), Some("response-2"));
        assert_eq!(
            response.usage,
            Some(LlmUsage {
                input_tokens: Some(14),
                output_tokens: Some(8),
                total_tokens: Some(22),
                reasoning_tokens: Some(3),
                cached_input_tokens: Some(4),
            })
        );
        assert_eq!(response.tool_calls.len(), 1);
        let records = recorder.records.lock().expect("lock");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].0, "response-1");
        assert_eq!(records[1].0, "response-2");
        let previous_response_ids = transport
            .previous_response_ids
            .lock()
            .expect("lock")
            .clone();
        assert_eq!(
            previous_response_ids,
            vec![None, Some("response-1".to_string())]
        );
    }

    #[tokio::test]
    async fn aggregate_usage_remains_partial_when_any_provider_call_is_unknown() {
        let transport = Arc::new(StubTransport::new(vec![
            Ok(provider_response(
                "response-1",
                "",
                json!({ "input_tokens": 10 }),
                vec![function_call()],
            )),
            Ok(provider_response(
                "response-2",
                "done",
                json!({ "input_tokens": 4, "output_tokens": 6, "total_tokens": 10 }),
                Vec::new(),
            )),
        ]));
        let adapter = ResponseApiAdapter::with_transport(
            test_config(Some(Arc::new(StubToolHandler)), None),
            transport,
        );

        let response = adapter
            .respond(LlmRequest {
                input: "observe the moon".to_string(),
            })
            .await
            .expect("tool loop must complete");

        assert_eq!(
            response.usage,
            Some(LlmUsage {
                input_tokens: Some(14),
                output_tokens: None,
                total_tokens: None,
                reasoning_tokens: None,
                cached_input_tokens: None,
            })
        );
        assert!(response
            .provider_calls
            .iter()
            .all(|call| call.error.is_none()));
    }

    #[tokio::test]
    async fn failed_followup_retains_successful_and_failed_provider_observations() {
        let transport = Arc::new(StubTransport::new(vec![
            Ok(provider_response(
                "response-1",
                "",
                json!({ "input_tokens": 10, "output_tokens": 2, "total_tokens": 12 }),
                vec![function_call()],
            )),
            Err("followup unavailable".to_string()),
        ]));
        let recorder = Arc::new(RecordingUsageRecorder {
            records: Mutex::new(Vec::new()),
            failure: None,
        });
        let adapter = ResponseApiAdapter::with_transport(
            test_config(Some(Arc::new(StubToolHandler)), Some(recorder.clone())),
            transport,
        );

        let error = adapter
            .respond(LlmRequest {
                input: "observe the moon".to_string(),
            })
            .await
            .expect_err("follow-up failure must fail adapter");

        assert_eq!(error.provider_calls().len(), 2);
        assert_eq!(
            error.provider_calls()[0].provider_response_id.as_deref(),
            Some("response-1")
        );
        assert!(error.provider_calls()[0].error.is_none());
        assert_eq!(error.provider_calls()[1].ordinal, 2);
        assert!(error.provider_calls()[1].provider_response_id.is_none());
        assert_eq!(
            error.provider_calls()[1].error.as_deref(),
            Some("followup unavailable")
        );
        assert_eq!(recorder.records.lock().expect("lock").len(), 1);
    }

    #[tokio::test]
    async fn recorder_failure_keeps_successful_provider_observation() {
        let transport = Arc::new(StubTransport::new(vec![Ok(provider_response(
            "response-1",
            "done",
            json!({ "input_tokens": 4, "output_tokens": 6, "total_tokens": 10 }),
            Vec::new(),
        ))]));
        let recorder = Arc::new(RecordingUsageRecorder {
            records: Mutex::new(Vec::new()),
            failure: Some("usage db unavailable".to_string()),
        });
        let adapter = ResponseApiAdapter::with_transport(
            test_config(None, Some(recorder.clone())),
            transport,
        );

        let response = adapter
            .respond(LlmRequest {
                input: "observe the moon".to_string(),
            })
            .await
            .expect("recorder failures must not erase the response");

        assert_eq!(response.provider_calls.len(), 1);
        assert!(response.provider_calls[0].usage.is_some());
        assert!(response.provider_calls[0].usage_stat_id.is_none());
        assert!(response.provider_calls[0].error.is_none());
        assert_eq!(recorder.records.lock().expect("lock").len(), 1);
    }

    #[tokio::test]
    async fn tool_loop_refusal_happens_before_the_exhausted_followup_transport() {
        use crate::provider_request_budget::ProviderRequestBudgetDeclaration;

        let transport = Arc::new(StubTransport::new(vec![
            Ok(provider_response(
                "response-1",
                "",
                json!({ "input_tokens": 10 }),
                vec![function_call()],
            )),
            Ok(provider_response(
                "response-2-must-not-be-used",
                "done",
                json!({ "input_tokens": 4 }),
                Vec::new(),
            )),
        ]));
        let budget =
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1));
        let adapter = ResponseApiAdapter::with_transport_and_budget(
            test_config(Some(Arc::new(StubToolHandler)), None),
            transport.clone(),
            budget.clone(),
        );

        let error = adapter
            .respond(LlmRequest {
                input: "observe the moon".to_string(),
            })
            .await
            .expect_err("second provider request must be refused before transport");

        assert_eq!(
            transport
                .previous_response_ids
                .lock()
                .expect("lock")
                .as_slice(),
            [None]
        );
        assert_eq!(error.provider_calls().len(), 2);
        assert!(error.provider_calls()[0].error.is_none());
        assert_eq!(error.provider_calls()[1].ordinal, 2);
        assert!(error.provider_calls()[1].provider_response_id.is_none());
        assert_eq!(error.provider_calls()[1].elapsed_ms, 0);
        assert!(error.provider_calls()[1]
            .error
            .as_deref()
            .expect("budget refusal observation must retain an error")
            .contains("provider request budget refused before transport"));
        assert_eq!(budget.snapshot().consumed, 1);
        assert_eq!(budget.snapshot().remaining, 0);
    }
}
