use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde::Serialize;

use crate::{
    application::{
        accounts,
        sessions::{self, LoginRequest},
    },
    cookie::{self, SetCookie},
    domain::account::{Account, AuthenticationMethod},
    error::AppError,
    http::extract::ApiJson,
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct SessionResponse {
    pub account: Account,
    pub csrf_token: String,
    pub expires_at: String,
}

pub async fn login(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<LoginRequest>,
) -> Result<(StatusCode, HeaderMap, ApiJson<SessionResponse>), AppError> {
    let (account, session) = sessions::login(&state, request).await?;
    let mut headers = HeaderMap::new();
    append_session_cookie(
        &state,
        &mut headers,
        &session.session_token,
        state.config.browser_auth.session_ttl_seconds,
    )?;
    Ok((
        StatusCode::OK,
        headers,
        ApiJson(SessionResponse {
            account,
            csrf_token: session.csrf_token,
            expires_at: session.expires_at,
        }),
    ))
}

pub async fn current(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<SessionResponse>, AppError> {
    let session = state.auth.current_browser_session(&headers).await?;
    let account = accounts::get_account(&state, &session.account_id).await?;
    Ok(ApiJson(SessionResponse {
        account,
        csrf_token: session.csrf_token,
        expires_at: session.expires_at,
    }))
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<(StatusCode, HeaderMap), AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    let AuthenticationMethod::BrowserSession { session_id } = authenticated.method else {
        return Err(AppError::Forbidden(
            "only browser sessions can sign out; revoke the API key instead".to_owned(),
        ));
    };
    state
        .auth
        .revoke_browser_session(&session_id, &authenticated.account_id)
        .await?;
    let mut response_headers = HeaderMap::new();
    append_session_cookie(&state, &mut response_headers, "", 0)?;
    Ok((StatusCode::NO_CONTENT, response_headers))
}

fn append_session_cookie(
    state: &AppState,
    headers: &mut HeaderMap,
    value: &str,
    max_age_seconds: i64,
) -> Result<(), AppError> {
    let settings = &state.config.browser_auth;
    cookie::append(
        headers,
        SetCookie {
            name: &settings.session_cookie_name,
            value,
            path: &settings.session_cookie_path,
            domain: settings.session_cookie_domain.as_deref(),
            max_age_seconds: Some(max_age_seconds),
            http_only: settings.session_cookie_http_only,
            secure: settings.session_cookie_secure,
            same_site: settings.session_cookie_same_site.as_cookie_value(),
        },
    )
}
