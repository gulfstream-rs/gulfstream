//! Ad breaks and ad events reported by the player.

use axum::{extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};

use crate::{
    application::ads::{self, AdDecision},
    domain::ads::{AdEventKind, AdPlacement},
    error::AppError,
    http::{
        client::ClientAddress,
        extract::{ApiJson, ApiPath, ApiQuery},
    },
    state::AppState,
};

/// Signature issued by the server together with the identifier in the path.
#[derive(Debug, Deserialize)]
pub struct SignatureQuery {
    pub signature: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdBreakRequest {
    pub placement: AdPlacement,
}

#[derive(Debug, Serialize)]
pub struct AdBreakResponse {
    /// `null` when the break should be skipped.
    pub ad: Option<AdDecision>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdEventRequest {
    pub kind: AdEventKind,
}

pub async fn request(
    State(state): State<AppState>,
    ApiPath(session_id): ApiPath<String>,
    ApiQuery(query): ApiQuery<SignatureQuery>,
    client: ClientAddress,
    ApiJson(request): ApiJson<AdBreakRequest>,
) -> Result<ApiJson<AdBreakResponse>, AppError> {
    if !state
        .auth
        .verify_playback_session(&session_id, &query.signature)
    {
        return Err(AppError::Unauthorized);
    }
    let ad = ads::decide(&state, &session_id, request.placement, client.key()).await?;
    Ok(ApiJson(AdBreakResponse { ad }))
}

pub async fn event(
    State(state): State<AppState>,
    ApiPath(impression_id): ApiPath<String>,
    ApiQuery(query): ApiQuery<SignatureQuery>,
    ApiJson(request): ApiJson<AdEventRequest>,
) -> Result<StatusCode, AppError> {
    if !state
        .auth
        .verify_impression(&impression_id, &query.signature)
    {
        return Err(AppError::Unauthorized);
    }
    ads::record_event(&state, &impression_id, request.kind).await?;
    Ok(StatusCode::NO_CONTENT)
}
