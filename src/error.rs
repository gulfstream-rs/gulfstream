use axum::{
    Json,
    extract::{
        multipart::{MultipartError, MultipartRejection},
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use thiserror::Error;

tokio::task_local! {
    /// Identifier of the HTTP request being handled, included in errors.
    pub static REQUEST_ID: String;
}

#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("authentication is required")]
    Unauthorized,
    #[error("the email address or password is incorrect")]
    InvalidCredentials,
    #[error("the CSRF token is missing or invalid; reload the session and retry")]
    CsrfRejected,
    #[error("this account is suspended")]
    AccountSuspended,
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("method {0} is not supported by this resource")]
    MethodNotAllowed(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    PayloadTooLarge(String),
    #[error("{0}")]
    UnsupportedMediaType(String),
    #[error("account storage quota would be exceeded")]
    StorageQuotaExceeded,
    #[error("requested byte range cannot be satisfied")]
    RangeNotSatisfiable { total: u64 },
    #[error("remote resource was rejected: {0}")]
    RemoteRejected(String),
    #[error("media is not ready for playback")]
    MediaNotReady,
    #[error("too many requests; retry in {retry_after_seconds} seconds")]
    TooManyRequests { retry_after_seconds: u64 },
    #[error("the server is busy; retry shortly")]
    Overloaded,
    #[error("the request took too long")]
    Timeout,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("internal server error")]
    Internal(#[source] anyhow::Error),
}

/// Machine-readable error attached to error responses so that outer layers
/// can render another representation (for example an HTML page).
#[derive(Clone, Debug, Serialize)]
pub struct ErrorDetail {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: ErrorDetail,
}

impl AppError {
    pub fn internal(error: impl Into<anyhow::Error>) -> Self {
        Self::Internal(error.into())
    }

    fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            Self::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::RemoteRejected(_) => (StatusCode::BAD_REQUEST, "remote_rejected"),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid_credentials"),
            Self::CsrfRejected => (StatusCode::FORBIDDEN, "csrf_rejected"),
            Self::AccountSuspended => (StatusCode::FORBIDDEN, "account_suspended"),
            Self::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            Self::MethodNotAllowed(_) => (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            Self::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            Self::MediaNotReady => (StatusCode::CONFLICT, "media_not_ready"),
            Self::PayloadTooLarge(_) => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            Self::StorageQuotaExceeded => (StatusCode::PAYLOAD_TOO_LARGE, "storage_quota_exceeded"),
            Self::UnsupportedMediaType(_) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type")
            }
            Self::RangeNotSatisfiable { .. } => {
                (StatusCode::RANGE_NOT_SATISFIABLE, "range_not_satisfiable")
            }
            Self::TooManyRequests { .. } => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::Overloaded => (StatusCode::SERVICE_UNAVAILABLE, "overloaded"),
            Self::Timeout => (StatusCode::SERVICE_UNAVAILABLE, "timeout"),
            Self::Database(error) if is_transient(error) => {
                (StatusCode::SERVICE_UNAVAILABLE, "overloaded")
            }
            Self::Database(_) | Self::Io(_) | Self::Internal(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
            }
        }
    }

    fn retry_after_seconds(&self, status: StatusCode) -> Option<u64> {
        match self {
            Self::TooManyRequests {
                retry_after_seconds,
            } => Some((*retry_after_seconds).max(1)),
            _ if status == StatusCode::SERVICE_UNAVAILABLE => Some(1),
            _ => None,
        }
    }
}

/// Lock contention and pool exhaustion are temporary, unlike other database
/// failures.
fn is_transient(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::PoolTimedOut => true,
        // Primary result codes SQLITE_BUSY (5) and SQLITE_LOCKED (6);
        // extended codes keep the primary code in the low byte.
        sqlx::Error::Database(database) => database
            .code()
            .and_then(|code| code.parse::<i32>().ok())
            .is_some_and(|code| matches!(code & 0xff, 5 | 6)),
        _ => false,
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        from_rejection(rejection.status(), rejection.body_text())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        from_rejection(rejection.status(), rejection.body_text())
    }
}

impl From<PathRejection> for AppError {
    fn from(rejection: PathRejection) -> Self {
        from_rejection(rejection.status(), rejection.body_text())
    }
}

impl From<MultipartRejection> for AppError {
    fn from(rejection: MultipartRejection) -> Self {
        from_rejection(rejection.status(), rejection.body_text())
    }
}

impl From<MultipartError> for AppError {
    fn from(error: MultipartError) -> Self {
        from_rejection(error.status(), error.body_text())
    }
}

fn from_rejection(status: StatusCode, message: String) -> AppError {
    match status {
        StatusCode::PAYLOAD_TOO_LARGE => {
            AppError::PayloadTooLarge("request body exceeds the configured limit".to_owned())
        }
        StatusCode::UNSUPPORTED_MEDIA_TYPE => AppError::UnsupportedMediaType(message),
        status if status.is_server_error() => AppError::Internal(anyhow::anyhow!(message)),
        _ => AppError::BadRequest(message),
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let retry_after = self.retry_after_seconds(status);
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!(error = ?self, "request failed");
        } else if status == StatusCode::SERVICE_UNAVAILABLE {
            tracing::warn!(error = ?self, "request could not be served");
        } else {
            tracing::debug!(error = %self, "request rejected");
        }
        let message = match status {
            StatusCode::INTERNAL_SERVER_ERROR => "internal server error".to_owned(),
            StatusCode::SERVICE_UNAVAILABLE if matches!(self, Self::Database(_)) => {
                Self::Overloaded.to_string()
            }
            _ => self.to_string(),
        };
        let detail = ErrorDetail {
            code,
            message,
            request_id: REQUEST_ID.try_with(Clone::clone).ok(),
        };
        let mut response = (
            status,
            Json(ErrorResponse {
                error: detail.clone(),
            }),
        )
            .into_response();
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(seconds) = retry_after {
            headers.insert(header::RETRY_AFTER, seconds.into());
        }
        match self {
            Self::Unauthorized => {
                headers.insert(
                    header::WWW_AUTHENTICATE,
                    HeaderValue::from_static("Bearer realm=\"gulfstream\""),
                );
            }
            Self::RangeNotSatisfiable { total } => {
                if let Ok(value) = format!("bytes */{total}").parse() {
                    headers.insert(header::CONTENT_RANGE, value);
                }
            }
            _ => {}
        }
        response.extensions_mut().insert(detail);
        response
    }
}
