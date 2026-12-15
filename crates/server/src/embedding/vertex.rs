use std::time::Duration;

use async_trait::async_trait;
use core_rs::embedding::{quantize_f32_to_i8, EMBEDDING_DIM};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::json;

use crate::embedding::{EmbeddingClient, EmbeddingTaskType};
use crate::error::{ServerError, ServerResult};
use crate::gcp_auth::GcpAccessTokenProvider;

/// Vertex AI Online Prediction client for `gemini-embedding-001` (`outputDimensionality = 256`).
#[derive(Clone)]
pub struct VertexAiEmbeddingClient {
    http: Client,
    endpoint_url: String,
    token_provider: GcpAccessTokenProvider,
}

impl VertexAiEmbeddingClient {
    pub fn new(
        project_id: &str,
        location: &str,
        model: &str,
        token_provider: GcpAccessTokenProvider,
    ) -> ServerResult<Self> {
        let project = project_id.trim();
        let loc = location.trim();
        let mdl = model.trim();
        if project.is_empty() {
            return Err(ServerError::Internal(
                "GCP_PROJECT_ID must be set when using Vertex AI embedding backend".into(),
            ));
        }
        if loc.is_empty() || mdl.is_empty() {
            return Err(ServerError::Internal(
                "VERTEX_AI_LOCATION and VERTEX_AI_EMBEDDING_MODEL cannot be empty".into(),
            ));
        }
        let endpoint_url = format!(
            "https://{loc}-aiplatform.googleapis.com/v1/projects/{project}/locations/{loc}/publishers/google/models/{mdl}:predict"
        );
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(6))
            .build()
            .map_err(|e| {
                ServerError::Internal(format!("failed to build Vertex AI HTTP client: {e}"))
            })?;
        Ok(Self {
            http,
            endpoint_url,
            token_provider,
        })
    }

    pub fn endpoint_url(&self) -> &str {
        &self.endpoint_url
    }
}

#[derive(Deserialize)]
struct VertexPredictResponse {
    #[serde(default)]
    predictions: Vec<VertexPrediction>,
}

#[derive(Deserialize)]
struct VertexPrediction {
    embeddings: VertexEmbeddingValues,
}

#[derive(Deserialize)]
struct VertexEmbeddingValues {
    values: Vec<f32>,
}

#[async_trait]
impl EmbeddingClient for VertexAiEmbeddingClient {
    async fn embed_one(&self, text: &str, task: EmbeddingTaskType) -> ServerResult<Vec<u8>> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ServerError::BadRequest(
                "cannot embed empty text".into(),
            ));
        }

        let body = json!({
            "instances": [
                {
                    "content": trimmed,
                    "task_type": task.as_vertex_str(),
                }
            ],
            "parameters": {
                "outputDimensionality": EMBEDDING_DIM,
                "autoTruncate": true,
            }
        });

        let mut refreshed_on_401 = false;
        let mut retry_count = 0u32;

        loop {
            let token = self.token_provider.get_token().await?;
            let resp = match self
                .http
                .post(&self.endpoint_url)
                .bearer_auth(&token)
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) if retry_count < 2 => {
                    retry_count += 1;
                    tokio::time::sleep(Duration::from_millis(120 * retry_count as u64)).await;
                    tracing::warn!(error = %e, retry = retry_count, "Vertex AI request error, retrying");
                    continue;
                }
                Err(e) => {
                    return Err(ServerError::Upstream(format!(
                        "Vertex AI embed request failed: {e}"
                    )));
                }
            };

            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !refreshed_on_401 {
                refreshed_on_401 = true;
                self.token_provider.invalidate_token().await;
                continue;
            }
            if matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::GATEWAY_TIMEOUT
            ) && retry_count < 2
            {
                retry_count += 1;
                tokio::time::sleep(Duration::from_millis(200 * retry_count as u64)).await;
                continue;
            }

            if !status.is_success() {
                let err_body = resp.text().await.unwrap_or_default();
                let preview: String = err_body.chars().take(512).collect();
                let msg = format!("Vertex AI embed HTTP {}: {}", status.as_u16(), preview);
                // 400 means Vertex rejected this particular input: retrying the same text cannot
                // succeed, so report it as a permanent per-memo failure (see flush retry cap).
                return Err(if status == StatusCode::BAD_REQUEST {
                    ServerError::BadRequest(msg)
                } else {
                    ServerError::Upstream(msg)
                });
            }

            let parsed: VertexPredictResponse = resp.json().await.map_err(|e| {
                ServerError::Upstream(format!("invalid Vertex AI predict JSON: {e}"))
            })?;
            let first = parsed.predictions.into_iter().next().ok_or_else(|| {
                ServerError::Upstream("Vertex AI response missing predictions[0]".into())
            })?;

            let quantized = quantize_f32_to_i8(&first.embeddings.values).map_err(|e| {
                ServerError::BadRequest(format!("Vertex AI returned invalid embedding: {e}"))
            })?;
            return Ok(quantized);
        }
    }
}
