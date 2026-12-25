//! Request identity, admission control, deadlines and error presentation.

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, header},
    middleware::Next,
    response::{Html, IntoResponse, Response},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    error::{AppError, ErrorDetail, REQUEST_ID},
    http::{client::ClientAddress, template::html_escape},
    state::AppState,
};

/// Correlates a response, its log lines and its error body.
pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

const MAXIMUM_REQUEST_ID_BYTES: usize = 128;

/// Request identifier available to the tracing layer.
#[derive(Clone, Debug)]
pub struct RequestId(pub String);

/// Accepts a well-formed `X-Request-Id` from the client or creates one, and
/// returns it with every response.
pub async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| is_valid_request_id(value))
        .map_or_else(|| Uuid::new_v4().to_string(), str::to_owned);
    request.extensions_mut().insert(RequestId(id.clone()));
    let mut response = REQUEST_ID.scope(id.clone(), next.run(request)).await;
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    response
}

fn is_valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAXIMUM_REQUEST_ID_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

/// Sheds load instead of queueing without bound.
pub async fn limit_concurrency(
    State(permits): State<Arc<Semaphore>>,
    request: Request,
    next: Next,
) -> Response {
    match permits.try_acquire() {
        Ok(_permit) => next.run(request).await,
        Err(_) => AppError::Overloaded.into_response(),
    }
}

/// Bounds the time until response headers are available.
pub async fn deadline(State(limit): State<Duration>, request: Request, next: Next) -> Response {
    tokio::time::timeout(limit, next.run(request))
        .await
        .unwrap_or_else(|_| AppError::Timeout.into_response())
}

/// Per-client rate limit of the JSON API.
pub async fn limit_api_rate(
    State(state): State<AppState>,
    client: ClientAddress,
    request: Request,
    next: Next,
) -> Response {
    match state.protection.admit_api(client.key()) {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}

/// Stricter per-client limit of login and registration attempts.
pub async fn limit_authentication_rate(
    State(state): State<AppState>,
    client: ClientAddress,
    request: Request,
    next: Next,
) -> Response {
    match state.protection.admit_authentication(client.key()) {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}

/// Renders errors as a page when a person opened the URL in a browser.
pub async fn html_errors(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let wants_html = matches!(*request.method(), Method::GET | Method::HEAD)
        && request
            .headers()
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|accept| accept.contains("text/html"));
    let response = next.run(request).await;
    if !wants_html {
        return response;
    }
    let Some(detail) = response.extensions().get::<ErrorDetail>().cloned() else {
        return response;
    };
    let status = response.status();
    let retry_after = response.headers().get(header::RETRY_AFTER).cloned();
    let mut page = (status, Html(error_page(&state, &detail))).into_response();
    let headers = page.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(value) = retry_after {
        headers.insert(header::RETRY_AFTER, value);
    }
    page
}

fn error_page(state: &AppState, detail: &ErrorDetail) -> String {
    let (title, text) = match detail.code {
        "not_found" => (
            "This page is not available",
            "The link may be broken, or the video may have been removed.",
        ),
        "media_not_ready" => (
            "This video is still being prepared",
            "Processing has not finished yet. Try again in a few minutes.",
        ),
        "unauthorized" => (
            "This video is private",
            "Ask its owner for a new link. Private links expire after a while.",
        ),
        "forbidden" | "account_suspended" => (
            "You cannot open this page",
            "The owner does not allow access from here.",
        ),
        "rate_limited" | "overloaded" | "timeout" => (
            "Too many requests right now",
            "Wait a few seconds, then reload the page.",
        ),
        _ => (
            "Something went wrong",
            "The request could not be completed. Try again shortly.",
        ),
    };
    let request_id = detail.request_id.as_deref().map_or_else(String::new, |id| {
        format!("<small>Request {}</small>", html_escape(id))
    });
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex\"><meta name=\"color-scheme\" content=\"dark light\">\
         <title>{title} · {site}</title><style>\
         body{{margin:0;min-height:100dvh;display:grid;place-items:center;padding:24px;box-sizing:border-box;\
         font:16px/1.5 system-ui,sans-serif;background:Canvas;color:CanvasText;text-align:center}}\
         main{{max-width:26rem}}h1{{font-size:1.5rem;line-height:1.25;margin:0 0 .5rem}}p{{margin:0 0 1.5rem;opacity:.75}}\
         small{{opacity:.55;overflow-wrap:anywhere}}</style></head>\
         <body><main><h1>{title}</h1><p>{text}</p>{request_id}</main></body></html>",
        site = html_escape(&state.config.web.site_name),
    )
}

#[cfg(test)]
mod tests {
    use super::is_valid_request_id;

    #[test]
    fn request_ids_are_restricted_to_safe_characters() {
        assert!(is_valid_request_id("a1b2-c3_d4.e5:f6"));
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("line\nbreak"));
        assert!(!is_valid_request_id(&"x".repeat(129)));
    }
}
