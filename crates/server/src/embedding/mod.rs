pub mod mock;
pub mod vertex;

use async_trait::async_trait;

use crate::error::{ServerError, ServerResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingTaskType {
    RetrievalDocument,
    RetrievalQuery,
}

impl EmbeddingTaskType {
    pub fn as_vertex_str(&self) -> &'static str {
        match self {
            EmbeddingTaskType::RetrievalDocument => "RETRIEVAL_DOCUMENT",
            EmbeddingTaskType::RetrievalQuery => "RETRIEVAL_QUERY",
        }
    }
}

#[async_trait]
pub trait EmbeddingClient: Send + Sync {
    /// Generate a 256-byte quantized `i8` embedding vector for `text`.
    async fn embed_one(&self, text: &str, task: EmbeddingTaskType) -> ServerResult<Vec<u8>>;

    /// Whether embedding generation is enabled on this server instance.
    fn is_enabled(&self) -> bool {
        true
    }
}

/// No-op client used when `EMBEDDING_BACKEND=disabled`.
#[derive(Debug, Default, Clone)]
pub struct DisabledEmbeddingClient;

#[async_trait]
impl EmbeddingClient for DisabledEmbeddingClient {
    async fn embed_one(&self, _text: &str, _task: EmbeddingTaskType) -> ServerResult<Vec<u8>> {
        Err(ServerError::ServiceUnavailable(
            "embedding backend is disabled".into(),
        ))
    }

    fn is_enabled(&self) -> bool {
        false
    }
}
