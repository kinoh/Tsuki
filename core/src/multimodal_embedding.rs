use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde::Serialize;
use std::sync::Arc;
use std::time::Instant;

use crate::input_ingress::{MediaAttachment, RouterInput};
use crate::provider_request_budget::ProviderRequestBudget;

const DEFAULT_GEMINI_API_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Debug, Clone)]
pub(crate) struct GeminiMultimodalEmbeddingConfig {
    pub(crate) enabled: bool,
    pub(crate) model: String,
    pub(crate) output_dimensionality: usize,
}

#[derive(Clone)]
pub(crate) struct GeminiMultimodalEmbeddingClient {
    transport: Arc<dyn GeminiEmbeddingTransport>,
    api_key: String,
    model: String,
    api_base_url: String,
    output_dimensionality: Option<usize>,
    provider_request_budget: Option<ProviderRequestBudget>,
}

#[async_trait]
trait GeminiEmbeddingTransport: Send + Sync {
    async fn embed(
        &self,
        url: &str,
        request: &GeminiEmbedContentRequest,
    ) -> Result<Vec<f64>, String>;
}

struct ReqwestGeminiEmbeddingTransport {
    client: Client,
}

pub(crate) enum EmbeddingTaskType {
    RetrievalQuery,
    RetrievalDocument,
}

/// A request-scoped capability supplied by execution orchestration. The
/// implementation owns the paid-request reservation and durable observation
/// boundary; Gemini never infers an execution identity from process state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddingRequestReservation {
    pub(crate) call_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct EmbeddingProviderObservation {
    pub(crate) call_id: String,
    pub(crate) model: String,
    pub(crate) elapsed_ms: u128,
    pub(crate) provider_response_id: Option<String>,
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) error: Option<String>,
}

#[async_trait]
pub(crate) trait EmbeddingRequestScope: Send + Sync {
    /// Reserves the request immediately before transport. An implementation
    /// must durably record a refusal before returning `Err`.
    async fn reserve_before_transport(
        &self,
        model: &str,
    ) -> Result<EmbeddingRequestReservation, String>;

    /// Durably records exactly one success or transport-failure observation
    /// for a reservation. Unknown provider usage stays `None`.
    async fn record_observation(
        &self,
        observation: EmbeddingProviderObservation,
    ) -> Result<(), String>;
}

impl EmbeddingTaskType {
    fn as_str(&self) -> &'static str {
        match self {
            Self::RetrievalQuery => "RETRIEVAL_QUERY",
            Self::RetrievalDocument => "RETRIEVAL_DOCUMENT",
        }
    }
}

impl GeminiMultimodalEmbeddingClient {
    pub(crate) fn from_env(
        config: &GeminiMultimodalEmbeddingConfig,
    ) -> Result<Option<Self>, String> {
        Self::from_env_with_budget(config, None)
    }

    /// Builds a Gemini embedding client for an explicit live experiment. The
    /// provided budget must be shared with every paid provider path it can use.
    pub(crate) fn from_env_for_experiment(
        config: &GeminiMultimodalEmbeddingConfig,
        provider_request_budget: ProviderRequestBudget,
    ) -> Result<Option<Self>, String> {
        Self::from_env_with_budget(config, Some(provider_request_budget))
    }

    fn from_env_with_budget(
        config: &GeminiMultimodalEmbeddingConfig,
        provider_request_budget: Option<ProviderRequestBudget>,
    ) -> Result<Option<Self>, String> {
        if !config.enabled {
            return Ok(None);
        }
        let api_key = std::env::var("GEMINI_API_KEY").map_err(|_| {
            "GEMINI_API_KEY is required when router.multimodal_embedding.enabled=true".to_string()
        })?;
        let client = Client::builder()
            .build()
            .map_err(|err| format!("gemini multimodal http client init failed: {}", err))?;
        let api_base_url = std::env::var("GEMINI_API_BASE_URL")
            .unwrap_or_else(|_| DEFAULT_GEMINI_API_BASE_URL.to_string());
        let output_dimensionality = if config.output_dimensionality == 0 {
            None
        } else {
            Some(config.output_dimensionality)
        };
        Ok(Some(Self {
            transport: Arc::new(ReqwestGeminiEmbeddingTransport { client }),
            api_key,
            model: config.model.clone(),
            api_base_url,
            output_dimensionality,
            provider_request_budget,
        }))
    }

    pub(crate) async fn embed_text(
        &self,
        text: &str,
        task_type: EmbeddingTaskType,
    ) -> Result<Vec<f64>, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let parts = vec![GeminiPart::Text {
            text: trimmed.to_string(),
        }];
        self.embed_parts(parts, task_type, None).await
    }

    pub(crate) async fn embed_router_input(&self, input: &RouterInput) -> Result<Vec<f64>, String> {
        let mut parts = Vec::<GeminiPart>::new();
        if !input.trimmed_text().is_empty() {
            parts.push(GeminiPart::Text {
                text: input.trimmed_text().to_string(),
            });
        }
        parts.extend(input.images.iter().cloned().map(Into::into));
        parts.extend(input.audio.iter().cloned().map(Into::into));
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        self.embed_parts(parts, EmbeddingTaskType::RetrievalQuery, None)
            .await
    }

    pub(crate) async fn embed_router_input_with_scope(
        &self,
        input: &RouterInput,
        scope: &dyn EmbeddingRequestScope,
    ) -> Result<Vec<f64>, String> {
        let mut parts = Vec::<GeminiPart>::new();
        if !input.trimmed_text().is_empty() {
            parts.push(GeminiPart::Text {
                text: input.trimmed_text().to_string(),
            });
        }
        parts.extend(input.images.iter().cloned().map(Into::into));
        parts.extend(input.audio.iter().cloned().map(Into::into));
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        self.embed_parts(parts, EmbeddingTaskType::RetrievalQuery, Some(scope))
            .await
    }

    async fn embed_parts(
        &self,
        parts: Vec<GeminiPart>,
        task_type: EmbeddingTaskType,
        scope: Option<&dyn EmbeddingRequestScope>,
    ) -> Result<Vec<f64>, String> {
        let url = format!(
            "{}/models/{}:embedContent?key={}",
            self.api_base_url.trim_end_matches('/'),
            self.model,
            self.api_key
        );
        let request = GeminiEmbedContentRequest {
            model: format!("models/{}", self.model),
            content: GeminiContent { parts },
            task_type: task_type.as_str().to_string(),
            output_dimensionality: self.output_dimensionality,
        };
        if let Some(scope) = scope {
            let reservation = scope.reserve_before_transport(&self.model).await?;
            let started = Instant::now();
            let result = self.transport.embed(&url, &request).await;
            let observation = EmbeddingProviderObservation {
                call_id: reservation.call_id,
                model: self.model.clone(),
                elapsed_ms: started.elapsed().as_millis(),
                provider_response_id: None,
                input_tokens: None,
                output_tokens: None,
                total_tokens: None,
                error: result.as_ref().err().cloned(),
            };
            scope
                .record_observation(observation)
                .await
                .map_err(|error| {
                    format!(
                        "gemini embedding observation persistence failed after transport: {error}"
                    )
                })?;
            return result;
        }
        if let Some(provider_request_budget) = &self.provider_request_budget {
            provider_request_budget.reserve().map_err(|exhausted| {
                format!(
                    "gemini embed provider request budget refused before transport: {}",
                    exhausted
                )
            })?;
        }
        self.transport.embed(&url, &request).await
    }

    #[cfg(test)]
    fn with_transport_and_budget(
        transport: Arc<dyn GeminiEmbeddingTransport>,
        provider_request_budget: ProviderRequestBudget,
    ) -> Self {
        Self {
            transport,
            api_key: "test-api-key".to_string(),
            model: "test-embedding-model".to_string(),
            api_base_url: "https://example.invalid".to_string(),
            output_dimensionality: None,
            provider_request_budget: Some(provider_request_budget),
        }
    }
}

#[async_trait]
impl GeminiEmbeddingTransport for ReqwestGeminiEmbeddingTransport {
    async fn embed(
        &self,
        url: &str,
        request: &GeminiEmbedContentRequest,
    ) -> Result<Vec<f64>, String> {
        let response = self
            .client
            .post(url)
            .json(request)
            .send()
            .await
            .map_err(|err| format!("gemini embed request failed: {}", err))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(format!(
                "gemini embed request failed with status {}: {}",
                status, body
            ));
        }
        let body = response
            .json::<GeminiEmbedContentResponse>()
            .await
            .map_err(|err| format!("gemini embed response decode failed: {}", err))?;
        Ok(body.embedding.values)
    }
}

#[derive(Serialize)]
struct GeminiEmbedContentRequest {
    model: String,
    content: GeminiContent,
    #[serde(rename = "taskType")]
    task_type: String,
    #[serde(
        rename = "outputDimensionality",
        skip_serializing_if = "Option::is_none"
    )]
    output_dimensionality: Option<usize>,
}

#[derive(Serialize)]
struct GeminiContent {
    parts: Vec<GeminiPart>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum GeminiPart {
    Text { text: String },
    InlineData(MediaAttachmentPart),
}

impl From<MediaAttachment> for MediaAttachmentPart {
    fn from(value: MediaAttachment) -> Self {
        Self {
            inline_data: GeminiInlineData {
                mime_type: value.mime_type,
                data: value.data,
            },
        }
    }
}

impl From<MediaAttachment> for GeminiPart {
    fn from(value: MediaAttachment) -> Self {
        Self::InlineData(value.into())
    }
}

#[derive(Serialize)]
struct MediaAttachmentPart {
    #[serde(rename = "inlineData")]
    inline_data: GeminiInlineData,
}

#[derive(Serialize)]
struct GeminiInlineData {
    #[serde(rename = "mimeType")]
    mime_type: String,
    data: String,
}

#[derive(Deserialize)]
struct GeminiEmbedContentResponse {
    embedding: GeminiEmbedding,
}

#[derive(Deserialize)]
struct GeminiEmbedding {
    values: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{
        LlmAdapter, LlmError, LlmRequest, ProviderResponse, ResponseApiAdapter, ResponseApiConfig,
        ResponseApiTransport,
    };
    use crate::provider_request_budget::{
        ProviderRequestBudgetDeclaration, ProviderRequestBudgetUnit,
    };
    use async_openai::types::responses::InputParam;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct StubGeminiTransport {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl GeminiEmbeddingTransport for StubGeminiTransport {
        async fn embed(
            &self,
            _url: &str,
            _request: &GeminiEmbedContentRequest,
        ) -> Result<Vec<f64>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![0.25, 0.75])
        }
    }

    struct StubResponseApiTransport {
        calls: AtomicUsize,
    }

    struct FailingGeminiTransport {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl GeminiEmbeddingTransport for FailingGeminiTransport {
        async fn embed(
            &self,
            _url: &str,
            _request: &GeminiEmbedContentRequest,
        ) -> Result<Vec<f64>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err("fixture embedding transport failure".to_string())
        }
    }

    #[derive(Default)]
    struct RecordingEmbeddingScope {
        next_call: AtomicUsize,
        observations: Mutex<Vec<EmbeddingProviderObservation>>,
        fail_recording: bool,
    }

    #[async_trait]
    impl EmbeddingRequestScope for RecordingEmbeddingScope {
        async fn reserve_before_transport(
            &self,
            _model: &str,
        ) -> Result<EmbeddingRequestReservation, String> {
            let ordinal = self.next_call.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(EmbeddingRequestReservation {
                call_id: format!("embedding-call-{ordinal}"),
            })
        }

        async fn record_observation(
            &self,
            observation: EmbeddingProviderObservation,
        ) -> Result<(), String> {
            self.observations
                .lock()
                .expect("observations lock")
                .push(observation);
            if self.fail_recording {
                Err("fixture durable observation failure".to_string())
            } else {
                Ok(())
            }
        }
    }

    #[derive(Default)]
    struct RefusingEmbeddingScope {
        observations: Mutex<Vec<EmbeddingProviderObservation>>,
    }

    #[async_trait]
    impl EmbeddingRequestScope for RefusingEmbeddingScope {
        async fn reserve_before_transport(
            &self,
            model: &str,
        ) -> Result<EmbeddingRequestReservation, String> {
            self.observations.lock().expect("observations lock").push(
                EmbeddingProviderObservation {
                    call_id: "embedding-refused".to_string(),
                    model: model.to_string(),
                    elapsed_ms: 0,
                    provider_response_id: None,
                    input_tokens: None,
                    output_tokens: None,
                    total_tokens: None,
                    error: Some(
                        "gemini embed provider request budget refused before transport".to_string(),
                    ),
                },
            );
            Err("gemini embed provider request budget refused before transport".to_string())
        }

        async fn record_observation(
            &self,
            _observation: EmbeddingProviderObservation,
        ) -> Result<(), String> {
            Err("refused request has no transport observation".to_string())
        }
    }

    #[async_trait]
    impl ResponseApiTransport for StubResponseApiTransport {
        async fn create_response(
            &self,
            _config: &ResponseApiConfig,
            _input: InputParam,
            _previous_response_id: Option<String>,
        ) -> Result<ProviderResponse, LlmError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ProviderResponse {
                response_id: "llm-response-1".to_string(),
                text: "done".to_string(),
                raw: json!({}),
                function_calls: Vec::new(),
            })
        }
    }

    fn test_llm_config() -> ResponseApiConfig {
        ResponseApiConfig {
            model: "test-model".to_string(),
            instructions: "test instructions".to_string(),
            temperature: None,
            max_output_tokens: None,
            tools: Vec::new(),
            tool_handler: None,
            usage_recorder: None,
            usage_context: None,
            max_tool_rounds: 0,
        }
    }

    #[tokio::test]
    async fn empty_embedding_input_consumes_no_provider_request() {
        let budget =
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1));
        let transport = Arc::new(StubGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let client = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            transport.clone(),
            budget.clone(),
        );

        assert_eq!(
            client
                .embed_text(" \n\t ", EmbeddingTaskType::RetrievalQuery)
                .await
                .expect("empty input must not require provider transport"),
            Vec::<f64>::new()
        );
        assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            budget.snapshot().unit,
            ProviderRequestBudgetUnit::PaidProviderRequest
        );
        assert_eq!(budget.snapshot().consumed, 0);
        assert_eq!(budget.snapshot().remaining, 1);
    }

    #[tokio::test]
    async fn llm_and_embedding_share_one_provider_request_budget() {
        let budget =
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1));
        let llm_transport = Arc::new(StubResponseApiTransport {
            calls: AtomicUsize::new(0),
        });
        let llm = ResponseApiAdapter::with_transport_and_budget(
            test_llm_config(),
            llm_transport.clone(),
            budget.clone(),
        );

        llm.respond(LlmRequest {
            input: "observe the moon".to_string(),
        })
        .await
        .expect("first shared budget reservation must allow the LLM request");

        let gemini_transport = Arc::new(StubGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let gemini = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            gemini_transport.clone(),
            budget.clone(),
        );
        let error = gemini
            .embed_text("moon", EmbeddingTaskType::RetrievalQuery)
            .await
            .expect_err("the shared budget must refuse the embedding before transport");

        assert_eq!(llm_transport.calls.load(Ordering::SeqCst), 1);
        assert_eq!(gemini_transport.calls.load(Ordering::SeqCst), 0);
        assert!(error.contains("provider request budget refused before transport"));
        assert_eq!(
            budget.snapshot(),
            crate::provider_request_budget::ProviderRequestBudgetSnapshot {
                unit: ProviderRequestBudgetUnit::PaidProviderRequest,
                limit: 1,
                consumed: 1,
                remaining: 0,
            }
        );
    }

    #[tokio::test]
    async fn scoped_embedding_records_success_with_unknown_usage() {
        let transport = Arc::new(StubGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let client = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            transport.clone(),
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1)),
        );
        let scope = RecordingEmbeddingScope::default();

        let embedding = client
            .embed_router_input_with_scope(&RouterInput::from_text("user", "moon"), &scope)
            .await
            .expect("scoped transport must succeed");

        assert_eq!(embedding, vec![0.25, 0.75]);
        assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
        let observations = scope.observations.lock().expect("observations lock");
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].call_id, "embedding-call-1");
        assert!(observations[0].error.is_none());
        assert!(observations[0].input_tokens.is_none());
        assert!(observations[0].provider_response_id.is_none());
    }

    #[tokio::test]
    async fn scoped_embedding_records_transport_failure() {
        let transport = Arc::new(FailingGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let client = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            transport.clone(),
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1)),
        );
        let scope = RecordingEmbeddingScope::default();

        let error = client
            .embed_router_input_with_scope(&RouterInput::from_text("user", "moon"), &scope)
            .await
            .expect_err("transport failure must be returned");

        assert_eq!(error, "fixture embedding transport failure");
        assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
        let observations = scope.observations.lock().expect("observations lock");
        assert_eq!(observations.len(), 1);
        assert_eq!(
            observations[0].error.as_deref(),
            Some("fixture embedding transport failure")
        );
    }

    #[tokio::test]
    async fn scoped_embedding_budget_refusal_records_before_transport() {
        let transport = Arc::new(StubGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let client = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            transport.clone(),
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1)),
        );
        let scope = RefusingEmbeddingScope::default();

        let error = client
            .embed_router_input_with_scope(&RouterInput::from_text("user", "moon"), &scope)
            .await
            .expect_err("scope must refuse before transport");

        assert!(error.contains("before transport"));
        assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            scope.observations.lock().expect("observations lock").len(),
            1
        );
    }

    #[tokio::test]
    async fn scoped_embedding_observation_persistence_failure_is_explicit_after_transport() {
        let transport = Arc::new(StubGeminiTransport {
            calls: AtomicUsize::new(0),
        });
        let client = GeminiMultimodalEmbeddingClient::with_transport_and_budget(
            transport.clone(),
            ProviderRequestBudget::new(ProviderRequestBudgetDeclaration::paid_provider_requests(1)),
        );
        let scope = RecordingEmbeddingScope {
            next_call: AtomicUsize::new(0),
            observations: Mutex::new(Vec::new()),
            fail_recording: true,
        };

        let error = client
            .embed_router_input_with_scope(&RouterInput::from_text("user", "moon"), &scope)
            .await
            .expect_err("durable observation failure must not look successful");

        assert!(error.contains("observation persistence failed after transport"));
        assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            scope.observations.lock().expect("observations lock").len(),
            1
        );
    }
}
