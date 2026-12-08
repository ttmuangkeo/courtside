//! API error type: maps failures to JSON `{"error": ...}` responses.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use courtside_store::StoreError;
use serde_json::json;

/// A handler failure. Internal details are logged, never sent to the client.
#[derive(Debug)]
pub enum ApiError {
    /// 400 with the message in the body.
    BadRequest(String),
    /// 404.
    NotFound,
    /// 500; the cause is logged.
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            Self::Internal(e) => {
                tracing::error!(error = ?e, "request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal".to_string())
            }
        };
        (status, Json(json!({ "error": msg }))).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        Self::Internal(e.into())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        Self::Internal(e)
    }
}
