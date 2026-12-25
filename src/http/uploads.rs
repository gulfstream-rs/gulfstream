use axum::{
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{AppendHeaders, IntoResponse, Response},
};

use crate::{
    application::uploads::{self, CreatedMedia, CreationContext, RemoteImportRequest},
    error::AppError,
    http::extract::{ApiJson, ApiMultipart},
    state::AppState,
};

/// Makes retries of a creation request safe.
pub const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";

pub async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiMultipart(multipart): ApiMultipart,
) -> Result<Response, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    let context = creation_context(&headers)?;
    let media = uploads::create_from_multipart(&state, &authenticated, context, multipart).await?;
    Ok(accepted(&state, media))
}

pub async fn remote_import(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<RemoteImportRequest>,
) -> Result<Response, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    let context = creation_context(&headers)?;
    let media = uploads::create_remote_import(&state, &authenticated, context, request).await?;
    Ok(accepted(&state, media))
}

fn creation_context(headers: &HeaderMap) -> Result<CreationContext<'_>, AppError> {
    let idempotency_key = headers
        .get(IDEMPOTENCY_KEY_HEADER)
        .map(|value| {
            value.to_str().map_err(|_| {
                AppError::BadRequest("Idempotency-Key must be printable ASCII".to_owned())
            })
        })
        .transpose()?;
    Ok(CreationContext {
        idempotency_key,
        content_length: headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok()),
    })
}

/// Processing continues in the background; `Location` names the resource to
/// poll.
fn accepted(state: &AppState, media: CreatedMedia) -> Response {
    let location = format!("{}/media/{}", state.config.routes.api, media.id);
    (
        StatusCode::ACCEPTED,
        AppendHeaders([(header::LOCATION, location)]),
        ApiJson(media),
    )
        .into_response()
}
