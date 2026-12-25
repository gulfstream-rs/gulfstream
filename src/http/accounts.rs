use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
};

use crate::{
    application::accounts::{self, ChangePassword, CreateApiKey, RegisterAccount, UpdateAccount},
    domain::account::{Account, ApiKeySummary, IssuedApiKey},
    error::AppError,
    http::extract::{ApiJson, ApiPath},
    state::AppState,
};

pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<RegisterAccount>,
) -> Result<(StatusCode, ApiJson<Account>), AppError> {
    let account = accounts::register(&state, &headers, request).await?;
    Ok((StatusCode::CREATED, ApiJson(account)))
}

pub async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<Account>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(
        accounts::get_account(&state, &authenticated.account_id).await?,
    ))
}

pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<UpdateAccount>,
) -> Result<ApiJson<Account>, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    Ok(ApiJson(
        accounts::update(&state, &authenticated, request).await?,
    ))
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<ChangePassword>,
) -> Result<StatusCode, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    accounts::change_password(&state, &authenticated, request).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_api_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<Vec<ApiKeySummary>>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(
        accounts::list_api_keys(&state, &authenticated).await?,
    ))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<CreateApiKey>,
) -> Result<(StatusCode, ApiJson<IssuedApiKey>), AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    let key = accounts::create_api_key(&state, &authenticated, request).await?;
    Ok((StatusCode::CREATED, ApiJson(key)))
}

pub async fn revoke_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(api_key_id): ApiPath<String>,
) -> Result<StatusCode, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    accounts::revoke_api_key(&state, &authenticated, &api_key_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
