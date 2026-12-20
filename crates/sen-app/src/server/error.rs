//! How API handlers fail: each error is one status and a message for the page.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug)]
pub enum ApiError {
    /// The request itself is wrong (400).
    BadRequest(String),
    /// What it names does not exist (404).
    NotFound(String),
    /// Understood, but it could not be done, say a review that no longer opens (422). The
    /// message is for the reader.
    Unprocessable(String),
    /// Anything else (500), logged.
    Internal(eyre::Report),
}

impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self {
        ApiError::BadRequest(msg.into())
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        ApiError::NotFound(msg.into())
    }

    /// For work whose failure the reader should see as is: opening or checking a review.
    pub fn unprocessable(e: ApiError) -> Self {
        match e {
            ApiError::Internal(e) => ApiError::Unprocessable(format!("{e:#}")),
            other => other,
        }
    }
}

impl From<eyre::Report> for ApiError {
    fn from(e: eyre::Report) -> Self {
        ApiError::Internal(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m).into_response(),
            ApiError::NotFound(m) => (StatusCode::NOT_FOUND, m).into_response(),
            ApiError::Unprocessable(m) => (StatusCode::UNPROCESSABLE_ENTITY, m).into_response(),
            ApiError::Internal(e) => {
                eprintln!("error: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response()
            }
        }
    }
}
