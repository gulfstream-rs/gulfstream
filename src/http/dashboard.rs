use axum::{extract::State, http::HeaderMap};

use crate::{
    application::dashboard::{self, Dashboard},
    error::AppError,
    http::extract::ApiJson,
    state::AppState,
};

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<Dashboard>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(dashboard::load(&state, &authenticated).await?))
}
