use std::{
    io::SeekFrom,
    path::{Component, Path as FsPath},
};

use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::Response,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use super::{ensure_ready, is_owner, original_exposed, range::parse_range, stream::CountedStream};
use crate::{
    application::{
        delivery::DeliveryKey,
        media::{self, MediaRecord},
    },
    auth::PlaybackTokenKind,
    cookie,
    error::AppError,
    http::{client::ClientAddress, extract::ApiPath},
    infrastructure::protection::{AssetClass, PacedStream, StreamPermit},
    state::AppState,
};

/// Read size for stream bodies; also the pacing granularity.
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

pub async fn master_playlist(
    State(state): State<AppState>,
    ApiPath(media_id): ApiPath<String>,
    client: ClientAddress,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let permit = admit(&state, client, &headers)?;
    let record = media::get_record(&state, &media_id).await?;
    ensure_ready(&record)?;
    authorize_stream(&state, &record, &headers).await?;
    let path = state
        .storage
        .stream_directory(&record.account_id, &record.id)
        .join(&state.config.transcoding.master_playlist_filename);
    serve_path(
        &state,
        &record,
        &headers,
        &path,
        "application/vnd.apple.mpegurl",
        cache_control(
            &state,
            &record,
            &state.config.streaming.playlist_cache_control,
        ),
        Delivery {
            class: AssetClass::Playlist,
            allow_ranges: false,
            permit,
        },
    )
    .await
}

pub async fn source(
    State(state): State<AppState>,
    ApiPath(media_id): ApiPath<String>,
    client: ClientAddress,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let permit = admit(&state, client, &headers)?;
    let record = media::get_record(&state, &media_id).await?;
    ensure_ready(&record)?;
    authorize_stream(&state, &record, &headers).await?;
    if !state.config.protection.expose_original_with_hls {
        let variants: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM media_variants WHERE media_id = ?")
                .bind(&record.id)
                .fetch_one(&state.pool)
                .await?;
        if !original_exposed(&state, variants > 0) && !is_owner(&state, &record, &headers).await {
            return Err(AppError::NotFound(
                "the original file is not available for playback".to_owned(),
            ));
        }
    }
    let object_key = record
        .original_object_key
        .as_deref()
        .ok_or(AppError::MediaNotReady)?;
    let path = state
        .storage
        .object_path(object_key)
        .map_err(AppError::internal)?;
    let mime = record
        .source_mime_type
        .as_deref()
        .unwrap_or("application/octet-stream");
    let cache_control = cache_control(
        &state,
        &record,
        &state.config.streaming.source_cache_control,
    );
    serve_path(
        &state,
        &record,
        &headers,
        &path,
        mime,
        cache_control,
        Delivery {
            class: AssetClass::Source,
            allow_ranges: state.config.streaming.enable_range_requests,
            permit,
        },
    )
    .await
}

pub async fn variant_asset(
    State(state): State<AppState>,
    ApiPath((media_id, variant, asset)): ApiPath<(String, String, String)>,
    client: ClientAddress,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    validate_component(&variant)?;
    validate_component(&asset)?;
    let permit = admit(&state, client, &headers)?;
    let record = media::get_record(&state, &media_id).await?;
    ensure_ready(&record)?;
    authorize_stream(&state, &record, &headers).await?;
    let playlist_object_key: String = sqlx::query_scalar(
        "SELECT playlist_object_key FROM media_variants WHERE media_id = ? AND name = ?",
    )
    .bind(&media_id)
    .bind(&variant)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("media variant not found".to_owned()))?;
    let playlist_path = state
        .storage
        .object_path(&playlist_object_key)
        .map_err(AppError::internal)?;
    let directory = playlist_path.parent().ok_or_else(|| {
        AppError::internal(anyhow::anyhow!("variant playlist has no parent directory"))
    })?;
    let path = directory.join(&asset);
    let mime = content_type_for_asset(&asset);
    let is_playlist = asset.ends_with(".m3u8");
    let configured_cache = if is_playlist {
        &state.config.streaming.playlist_cache_control
    } else {
        &state.config.streaming.segment_cache_control
    };
    let cache_control = cache_control(&state, &record, configured_cache);
    serve_path(
        &state,
        &record,
        &headers,
        &path,
        mime,
        cache_control,
        Delivery {
            class: if is_playlist {
                AssetClass::Playlist
            } else {
                AssetClass::Segment
            },
            allow_ranges: state.config.streaming.enable_range_requests && !is_playlist,
            permit,
        },
    )
    .await
}

/// Applies hotlink protection and per-client limits before any work.
fn admit(
    state: &AppState,
    client: ClientAddress,
    headers: &HeaderMap,
) -> Result<Option<StreamPermit>, AppError> {
    if state.config.protection.block_cross_site_requests
        && headers
            .get("sec-fetch-site")
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"cross-site"))
    {
        return Err(AppError::Forbidden(
            "streams cannot be loaded from other sites; use the embed player".to_owned(),
        ));
    }
    state.protection.admit_stream(client.key())
}

struct Delivery {
    class: AssetClass,
    allow_ranges: bool,
    permit: Option<StreamPermit>,
}

async fn authorize_stream(
    state: &AppState,
    record: &MediaRecord,
    headers: &HeaderMap,
) -> Result<(), AppError> {
    if !record.is_private() {
        return Ok(());
    }
    if let Some(token) = cookie::read(headers, &state.config.analytics.playback_cookie_name)
        && state
            .auth
            .verify_playback_token(
                PlaybackTokenKind::Session,
                &token,
                &record.id,
                &record.account_id,
            )
            .is_ok()
    {
        return Ok(());
    }
    if is_owner(state, record, headers).await {
        return Ok(());
    }
    Err(AppError::Unauthorized)
}

/// Serves the generated still image.
pub(in crate::http) async fn serve_poster(
    state: &AppState,
    record: &MediaRecord,
    headers: &HeaderMap,
    cache_control: &str,
) -> Result<Response, AppError> {
    let object_key = record
        .poster_object_key
        .as_deref()
        .ok_or_else(|| AppError::NotFound("this media has no poster".to_owned()))?;
    let path = state
        .storage
        .object_path(object_key)
        .map_err(AppError::internal)?;
    serve_path(
        state,
        record,
        headers,
        &path,
        content_type_for_asset(object_key),
        cache_control,
        Delivery {
            class: AssetClass::Playlist,
            allow_ranges: false,
            permit: None,
        },
    )
    .await
}

/// Public still image. Link previews and other sites may load it.
pub async fn poster(
    State(state): State<AppState>,
    ApiPath(media_id): ApiPath<String>,
    client: ClientAddress,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let _permit = state.protection.admit_stream(client.key())?;
    let record = media::get_record(&state, &media_id).await?;
    ensure_ready(&record)?;
    authorize_stream(&state, &record, &headers).await?;
    let cache_control = cache_control(
        &state,
        &record,
        &state.config.streaming.source_cache_control,
    );
    serve_poster(&state, &record, &headers, cache_control).await
}

async fn serve_path(
    state: &AppState,
    record: &MediaRecord,
    headers: &HeaderMap,
    path: &FsPath,
    mime: &str,
    cache_control: &str,
    delivery: Delivery,
) -> Result<Response, AppError> {
    let allow_ranges = delivery.allow_ranges;
    let metadata = tokio::fs::metadata(path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound("media asset not found".to_owned())
        } else {
            AppError::Io(error)
        }
    })?;
    if !metadata.is_file() {
        return Err(AppError::NotFound("media asset not found".to_owned()));
    }
    let total = metadata.len();
    let etag = entity_tag(&metadata, delivery.class);
    if is_fresh(headers, &etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, cache_control)
            .body(Body::empty())
            .map_err(AppError::internal);
    }
    // A range of an outdated copy must not be combined with the new file.
    let same_version = headers
        .get(header::IF_RANGE)
        .is_none_or(|value| value.as_bytes() == etag.as_bytes());
    let selected_range = if allow_ranges && same_version {
        parse_range(headers.get(header::RANGE), total)?
    } else {
        None
    };
    let (start, length, status) = selected_range
        .map_or((0, total, StatusCode::OK), |(start, end)| {
            (start, end - start + 1, StatusCode::PARTIAL_CONTENT)
        });
    let mut file = tokio::fs::File::open(path).await?;
    file.seek(SeekFrom::Start(start)).await?;
    let session_id = cookie::read(
        headers,
        &state.config.analytics.playback_session_cookie_name,
    );
    let stream = CountedStream::new(
        ReaderStream::with_capacity(file.take(length), STREAM_CHUNK_BYTES),
        state.delivery.clone(),
        DeliveryKey {
            account_id: record.account_id.clone(),
            media_id: record.id.clone(),
            session_id,
        },
    );
    let body = Body::from_stream(PacedStream::new(
        stream,
        state.protection.clone(),
        state.protection.pacing(delivery.class),
        delivery.permit,
    ));
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, length)
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, cache_control);
    if allow_ranges {
        builder = builder.header(header::ACCEPT_RANGES, "bytes");
    }
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{total}", start + length - 1),
        );
    }
    builder.body(body).map_err(AppError::internal)
}

/// Published files never change in place, so size and modification time
/// identify a version. Playlists may be compressed on the way, which only a
/// weak tag permits.
fn entity_tag(metadata: &std::fs::Metadata, class: AssetClass) -> String {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis());
    let weak = if matches!(class, AssetClass::Playlist) {
        "W/"
    } else {
        ""
    };
    format!("{weak}\"{:x}-{modified:x}\"", metadata.len())
}

fn is_fresh(headers: &HeaderMap, etag: &str) -> bool {
    let opaque = |tag: &str| tag.trim().trim_start_matches("W/").to_owned();
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.trim() == "*" || value.split(',').any(|tag| opaque(tag) == opaque(etag))
        })
}

fn validate_component(value: &str) -> Result<(), AppError> {
    let path = FsPath::new(value);
    if value.is_empty()
        || path.is_absolute()
        || path.components().count() != 1
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(AppError::BadRequest("invalid media asset path".to_owned()));
    }
    Ok(())
}

fn content_type_for_asset(asset: &str) -> &'static str {
    if asset.ends_with(".m3u8") {
        "application/vnd.apple.mpegurl"
    } else if asset.ends_with(".m4s") {
        "video/iso.segment"
    } else if asset.ends_with(".ts") {
        "video/mp2t"
    } else if asset.ends_with(".mp4") {
        "video/mp4"
    } else if asset.ends_with(".jpg") || asset.ends_with(".jpeg") {
        "image/jpeg"
    } else if asset.ends_with(".webp") {
        "image/webp"
    } else if asset.ends_with(".png") {
        "image/png"
    } else {
        "application/octet-stream"
    }
}

fn cache_control<'a>(state: &'a AppState, record: &MediaRecord, configured: &'a str) -> &'a str {
    if record.is_private() {
        &state.config.streaming.private_asset_cache_control
    } else {
        configured
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn conditional_requests_compare_weakly() {
        let mut headers = HeaderMap::new();
        assert!(!is_fresh(&headers, "\"a-1\""));
        headers.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"x\", W/\"a-1\""),
        );
        assert!(is_fresh(&headers, "\"a-1\""));
        assert!(!is_fresh(&headers, "\"a-2\""));
    }

    #[test]
    fn asset_names_cannot_leave_their_directory() {
        assert!(validate_component("segment-1.m4s").is_ok());
        for value in ["", "..", "a/b", "/etc"] {
            assert!(validate_component(value).is_err(), "{value}");
        }
    }
}
