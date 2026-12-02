use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

#[derive(Debug)]
pub struct AppError(pub StatusCode, pub String);
impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.0, self.1)
    }
}
impl std::error::Error for AppError {}
#[derive(Serialize)]
struct ErrorDto {
    detail: String,
}
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorDto { detail: self.1 })).into_response()
    }
}
impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        // PostgreSQL details can contain account data or invalid input values.
        tracing::error!(code = ?error.as_database_error().and_then(|e|e.code()), "database operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed".into(),
        )
    }
}
impl From<reqwest::Error> for AppError {
    fn from(_error: reqwest::Error) -> Self {
        Self(StatusCode::BAD_GATEWAY, "Upstream request failed".into())
    }
}
