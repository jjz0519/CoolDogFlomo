use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("forbidden: {0}")]
    Forbidden(String),

    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("too many requests: {0}")]
    TooManyRequests(String),

    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),

    #[error("upstream error: {0}")]
    Upstream(String),

    #[error("internal error: {0}")]
    Internal(String),
}

pub type ServerResult<T> = Result<T, ServerError>;

impl From<core_rs::CoreError> for ServerError {
    fn from(err: core_rs::CoreError) -> Self {
        match err {
            core_rs::CoreError::InvalidArgument(m) => ServerError::BadRequest(m),
            core_rs::CoreError::NotFound(m) => ServerError::NotFound(m),
            other => ServerError::Internal(other.to_string()),
        }
    }
}

impl IntoResponse for ServerError {
    fn into_response(self) -> Response {
        let (status, code, public_message) = match &self {
            ServerError::Unauthorized(_) => {
                tracing::warn!(error = %self, "request rejected (401)");
                (StatusCode::UNAUTHORIZED, "unauthorized", self.to_string())
            }
            ServerError::Forbidden(_) => {
                tracing::warn!(error = %self, "request rejected (403)");
                (StatusCode::FORBIDDEN, "forbidden", self.to_string())
            }
            ServerError::BadRequest(_) => {
                tracing::warn!(error = %self, "bad request (400)");
                (StatusCode::BAD_REQUEST, "bad_request", self.to_string())
            }
            ServerError::NotFound(_) => {
                tracing::debug!(error = %self, "not found (404)");
                (StatusCode::NOT_FOUND, "not_found", self.to_string())
            }
            ServerError::Conflict(_) => {
                tracing::warn!(error = %self, "conflict (409)");
                (StatusCode::CONFLICT, "conflict", self.to_string())
            }
            ServerError::TooManyRequests(_) => {
                tracing::warn!(error = %self, "rate/quota limit reached (429)");
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    "too_many_requests",
                    self.to_string(),
                )
            }
            ServerError::ServiceUnavailable(_) => {
                tracing::warn!(error = %self, "service unavailable (503)");
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "service_unavailable",
                    self.to_string(),
                )
            }
            ServerError::Upstream(_) => {
                tracing::error!(error = %self, "upstream service error (502)");
                (
                    StatusCode::BAD_GATEWAY,
                    "upstream_error",
                    "upstream service temporarily unavailable".to_string(),
                )
            }
            ServerError::Internal(_) => {
                tracing::error!(error = %self, "internal server error (500)");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "internal server error".to_string(),
                )
            }
        };
        let body = Json(json!({
            "error": code,
            "message": public_message,
        }));
        (status, body).into_response()
    }
}
