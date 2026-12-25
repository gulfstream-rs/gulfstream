use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
};
use serde::{Deserialize, Serialize};

use crate::{
    application::media::{self, ListMediaFilter, MediaPage, UpdateMedia},
    auth::PlaybackTokenKind,
    domain::media::{Media, MediaJob, MediaStatus, Visibility},
    error::AppError,
    http::{
        extract::{ApiJson, ApiPath, ApiQuery},
        pagination::Pagination,
        playback,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListMediaQuery {
    pub status: Option<MediaStatus>,
    pub visibility: Option<Visibility>,
    pub search: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct PlaybackTokenResponse {
    pub token: String,
    pub expires_in_seconds: i64,
    pub watch_url: String,
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListMediaQuery>,
) -> Result<ApiJson<MediaPage>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    Ok(ApiJson(
        media::list(
            &state,
            &authenticated,
            ListMediaFilter {
                status: query.status,
                visibility: query.visibility,
                search: query.search,
                page: pagination.page,
                page_size: pagination.page_size,
                offset: pagination.offset(),
            },
        )
        .await?,
    ))
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<ApiJson<Media>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(
        media::get_owned(&state, &authenticated, &media_id).await?,
    ))
}

pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
    ApiJson(request): ApiJson<UpdateMedia>,
) -> Result<ApiJson<Media>, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    Ok(ApiJson(
        media::update(&state, &authenticated, &media_id, request).await?,
    ))
}

pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<StatusCode, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    media::delete(&state, &authenticated, &media_id).await?;
    Ok(StatusCode::ACCEPTED)
}

pub async fn retry(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<StatusCode, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    media::retry(&state, &authenticated, &media_id).await?;
    Ok(StatusCode::ACCEPTED)
}

pub async fn jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<ApiJson<Vec<MediaJob>>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(
        media::jobs(&state, &authenticated, &media_id).await?,
    ))
}

pub async fn playback_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<ApiJson<PlaybackTokenResponse>, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    media::assert_account_owns_media(&state.pool, &authenticated.account_id, &media_id).await?;
    let token = state.auth.sign_playback_token(
        PlaybackTokenKind::Link,
        &media_id,
        &authenticated.account_id,
    )?;
    Ok(ApiJson(PlaybackTokenResponse {
        watch_url: format!(
            "{}{}/{media_id}?token={token}",
            state.config.server.public_base_url, state.config.routes.watch
        ),
        expires_in_seconds: state.auth.playback_ttl_seconds(PlaybackTokenKind::Link),
        token,
    }))
}

/// Still image for the owner, also while the media is not public.
pub async fn poster(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(media_id): ApiPath<String>,
) -> Result<Response, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    media::assert_account_owns_media(&state.pool, &authenticated.account_id, &media_id).await?;
    let record = media::get_record(&state, &media_id).await?;
    playback::serve_poster(
        &state,
        &record,
        &headers,
        &state.config.streaming.private_asset_cache_control,
    )
    .await
}
