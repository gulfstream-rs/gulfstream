use std::path::PathBuf;

use axum::extract::Multipart;
use serde::Deserialize;
use sqlx::Row;
use uuid::Uuid;

use crate::{
    application::media::insert_job,
    domain::{
        account::AuthenticatedAccount,
        media::{JobKind, MediaStatus, Visibility},
    },
    error::AppError,
    state::AppState,
    util::{
        CleanupPath, clean_filename, normalize_mime_type, read_text_field, time::now_text,
        title_from_filename, validate_remote_url, write_upload_field,
    },
};

/// Room for multipart framing around the file when comparing the announced
/// request size with the remaining quota.
const MULTIPART_OVERHEAD_BYTES: u64 = 64 * 1024;
const MAXIMUM_IDEMPOTENCY_KEY_BYTES: usize = 255;

#[derive(Debug, serde::Serialize)]
pub struct CreatedMedia {
    pub id: String,
    pub status: String,
}

/// Client context of a creation request.
#[derive(Clone, Copy, Debug, Default)]
pub struct CreationContext<'a> {
    /// `Idempotency-Key` header: repeating a request returns the media created
    /// by the first one.
    pub idempotency_key: Option<&'a str>,
    /// `Content-Length`, to reject hopeless uploads before reading them.
    pub content_length: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteImportRequest {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub visibility: Option<Visibility>,
}

struct PendingUpload {
    path: PathBuf,
    filename: String,
    mime_type: String,
    size: u64,
    sha256: String,
}

#[derive(Default)]
struct UploadMetadata {
    title: Option<String>,
    description: String,
    visibility: Option<Visibility>,
}

pub async fn create_from_multipart(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    context: CreationContext<'_>,
    mut multipart: Multipart,
) -> Result<CreatedMedia, AppError> {
    if let Some(existing) = find_repeated(state, authenticated, context).await? {
        return Ok(existing);
    }
    ensure_quota(state, authenticated, context.content_length).await?;
    let temporary_id = Uuid::new_v4().to_string();
    let temporary_path = state
        .storage
        .temporary_file(&format!("upload-{temporary_id}"));
    let mut temporary_cleanup = CleanupPath::file(&temporary_path);
    let mut pending: Option<PendingUpload> = None;
    let mut metadata = UploadMetadata::default();
    while let Some(field) = multipart.next_field().await? {
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            "file" => {
                if pending.is_some() {
                    return Err(AppError::BadRequest(
                        "exactly one file is accepted per media upload".to_owned(),
                    ));
                }
                let filename = clean_filename(
                    field
                        .file_name()
                        .unwrap_or(state.config.uploads.default_filename.as_str()),
                    &state.config.uploads.default_filename,
                    state.config.uploads.maximum_filename_bytes,
                );
                let mime_type = field
                    .content_type()
                    .and_then(normalize_mime_type)
                    .unwrap_or_else(|| state.config.uploads.default_content_type.clone());
                if !is_accepted_type(state, &mime_type) {
                    return Err(AppError::UnsupportedMediaType(format!(
                        "content type {mime_type} is not accepted"
                    )));
                }
                let (size, sha256) = write_upload_field(
                    field,
                    &temporary_path,
                    state.config.uploads.maximum_source_bytes,
                )
                .await?;
                if size < state.config.uploads.minimum_source_bytes {
                    return Err(AppError::BadRequest(format!(
                        "source must contain at least {} bytes",
                        state.config.uploads.minimum_source_bytes
                    )));
                }
                pending = Some(PendingUpload {
                    path: temporary_path.clone(),
                    filename,
                    mime_type,
                    size,
                    sha256,
                });
            }
            "title" => {
                metadata.title = non_empty(
                    read_text_field(field, state.config.uploads.maximum_text_field_bytes).await?,
                );
            }
            "description" => {
                metadata.description =
                    read_text_field(field, state.config.uploads.maximum_text_field_bytes).await?;
            }
            "visibility" => {
                let value =
                    read_text_field(field, state.config.uploads.maximum_text_field_bytes).await?;
                metadata.visibility = Some(parse_visibility(&value)?);
            }
            _ => {
                return Err(AppError::BadRequest(format!(
                    "unknown multipart field: {name}"
                )));
            }
        }
    }
    let pending = pending.ok_or_else(|| AppError::BadRequest("file is required".to_owned()))?;
    let size = i64::try_from(pending.size)
        .map_err(|_| AppError::PayloadTooLarge("source size exceeds database limits".to_owned()))?;
    let media_id = Uuid::new_v4().to_string();
    let original_directory = state
        .storage
        .original_directory(&authenticated.account_id, &media_id);
    tokio::fs::create_dir_all(&original_directory).await?;
    let destination = original_directory.join(&pending.filename);
    let media_root = state
        .storage
        .media_root(&authenticated.account_id, &media_id);
    let mut media_cleanup = CleanupPath::directory(&media_root);
    tokio::fs::rename(&pending.path, &destination).await?;
    temporary_cleanup.disarm();
    let object_key = state
        .storage
        .object_key(&destination)
        .map_err(AppError::internal)?;
    let title = metadata
        .title
        .unwrap_or_else(|| title_from_filename(&pending.filename));
    let visibility = metadata
        .visibility
        .unwrap_or(state.config.uploads.default_visibility);
    let status = if state.config.transcoding.enabled {
        MediaStatus::Queued
    } else {
        MediaStatus::Ready
    };
    let timestamp = now_text();
    let mut transaction = state.pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO media_files \
         (id, account_id, source_filename, original_object_key, source_mime_type, source_size_bytes, \
          storage_bytes, sha256, title, description, visibility, status, created_at, updated_at, \
          published_at, idempotency_key) \
         SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ? \
         WHERE (SELECT storage_quota_bytes FROM accounts WHERE id = ?) >= \
               ((SELECT COALESCE(SUM(storage_bytes), 0) FROM media_files WHERE account_id = ?) + ?)",
    )
    .bind(&media_id)
    .bind(&authenticated.account_id)
    .bind(&pending.filename)
    .bind(&object_key)
    .bind(&pending.mime_type)
    .bind(size)
    .bind(size)
    .bind(&pending.sha256)
    .bind(&title)
    .bind(&metadata.description)
    .bind(visibility.as_str())
    .bind(status.as_str())
    .bind(&timestamp)
    .bind(&timestamp)
    .bind((status == MediaStatus::Ready).then_some(timestamp.as_str()))
    .bind(context.idempotency_key)
    .bind(&authenticated.account_id)
    .bind(&authenticated.account_id)
    .bind(size)
    .execute(&mut *transaction)
    .await;
    let inserted = match inserted {
        Ok(inserted) => inserted,
        Err(error) => {
            transaction.rollback().await?;
            return recover_repeated(state, authenticated, context, error).await;
        }
    };
    if inserted.rows_affected() == 0 {
        transaction.rollback().await?;
        return Err(AppError::StorageQuotaExceeded);
    }
    if state.config.transcoding.enabled {
        insert_job(
            &mut transaction,
            &media_id,
            JobKind::Transcode,
            "{}",
            state.config.jobs.maximum_attempts,
        )
        .await?;
    }
    transaction.commit().await?;
    media_cleanup.disarm();
    if state.config.transcoding.enabled {
        state.jobs_available.notify_one();
    }
    Ok(CreatedMedia {
        id: media_id,
        status: status.to_string(),
    })
}

pub async fn create_remote_import(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    context: CreationContext<'_>,
    request: RemoteImportRequest,
) -> Result<CreatedMedia, AppError> {
    if !state.config.remote_imports.enabled {
        return Err(AppError::Forbidden(
            "remote imports are disabled on this server".to_owned(),
        ));
    }
    if let Some(existing) = find_repeated(state, authenticated, context).await? {
        return Ok(existing);
    }
    ensure_quota(state, authenticated, None).await?;
    let url = reqwest::Url::parse(request.url.trim())
        .map_err(|error| AppError::BadRequest(format!("invalid URL: {error}")))?;
    validate_remote_url(&url, state.config.remote_imports.allow_private_networks).await?;
    let filename = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|value| !value.is_empty())
        .map(|value| {
            clean_filename(
                value,
                &state.config.uploads.default_remote_filename,
                state.config.uploads.maximum_filename_bytes,
            )
        })
        .unwrap_or_else(|| state.config.uploads.default_remote_filename.clone());
    let title = request
        .title
        .and_then(non_empty)
        .unwrap_or_else(|| title_from_filename(&filename));
    validate_text_size(
        &title,
        state.config.uploads.maximum_text_field_bytes,
        "title",
    )?;
    let description = request.description.unwrap_or_default();
    validate_text_size(
        &description,
        state.config.uploads.maximum_text_field_bytes,
        "description",
    )?;
    let visibility = request
        .visibility
        .unwrap_or(state.config.uploads.default_visibility);
    let media_id = Uuid::new_v4().to_string();
    let timestamp = now_text();
    let payload = serde_json::to_string(&serde_json::json!({ "url": url.as_str() }))
        .map_err(AppError::internal)?;
    let mut transaction = state.pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO media_files \
         (id, account_id, source_filename, source_url, title, description, visibility, status, created_at, \
          updated_at, idempotency_key) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&media_id)
    .bind(&authenticated.account_id)
    .bind(&filename)
    .bind(url.as_str())
    .bind(title)
    .bind(description)
    .bind(visibility.as_str())
    .bind(MediaStatus::Importing.as_str())
    .bind(&timestamp)
    .bind(&timestamp)
    .bind(context.idempotency_key)
    .execute(&mut *transaction)
    .await;
    if let Err(error) = inserted {
        transaction.rollback().await?;
        return recover_repeated(state, authenticated, context, error).await;
    }
    insert_job(
        &mut transaction,
        &media_id,
        JobKind::RemoteImport,
        &payload,
        state.config.jobs.maximum_attempts,
    )
    .await?;
    transaction.commit().await?;
    state.jobs_available.notify_one();
    Ok(CreatedMedia {
        id: media_id,
        status: MediaStatus::Importing.to_string(),
    })
}

/// Whether a normalized media type may be stored.
pub fn is_accepted_type(state: &AppState, mime_type: &str) -> bool {
    state
        .config
        .uploads
        .accepted_content_types
        .iter()
        .any(|accepted| accepted.eq_ignore_ascii_case(mime_type))
}

/// Finds media created earlier with the same idempotency key.
async fn find_repeated(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    context: CreationContext<'_>,
) -> Result<Option<CreatedMedia>, AppError> {
    let Some(key) = context.idempotency_key else {
        return Ok(None);
    };
    if key.trim().is_empty() || key.len() > MAXIMUM_IDEMPOTENCY_KEY_BYTES {
        return Err(AppError::BadRequest(format!(
            "Idempotency-Key must contain between 1 and {MAXIMUM_IDEMPOTENCY_KEY_BYTES} bytes"
        )));
    }
    let row = sqlx::query(
        "SELECT id, status FROM media_files WHERE account_id = ? AND idempotency_key = ?",
    )
    .bind(&authenticated.account_id)
    .bind(key)
    .fetch_optional(&state.pool)
    .await?;
    Ok(row.map(|row| CreatedMedia {
        id: row.get("id"),
        status: row.get("status"),
    }))
}

/// Resolves the race of two simultaneous requests with one idempotency key.
async fn recover_repeated(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    context: CreationContext<'_>,
    error: sqlx::Error,
) -> Result<CreatedMedia, AppError> {
    let duplicate = error
        .as_database_error()
        .is_some_and(|database| database.is_unique_violation());
    if duplicate && let Some(existing) = find_repeated(state, authenticated, context).await? {
        return Ok(existing);
    }
    Err(error.into())
}

/// Rejects work that cannot fit the quota before any data is transferred.
/// The authoritative check happens when the media row is written.
async fn ensure_quota(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    content_length: Option<u64>,
) -> Result<(), AppError> {
    let remaining: i64 = sqlx::query_scalar(
        "SELECT storage_quota_bytes - (SELECT COALESCE(SUM(storage_bytes), 0) \
                FROM media_files WHERE account_id = accounts.id) \
         FROM accounts WHERE id = ?",
    )
    .bind(&authenticated.account_id)
    .fetch_one(&state.pool)
    .await?;
    let remaining = u64::try_from(remaining).unwrap_or(0);
    let overhead = MULTIPART_OVERHEAD_BYTES
        .saturating_add(2 * state.config.uploads.maximum_text_field_bytes as u64);
    let announced = content_length.unwrap_or(0).saturating_sub(overhead);
    if remaining == 0 || announced > remaining {
        return Err(AppError::StorageQuotaExceeded);
    }
    Ok(())
}

fn validate_text_size(value: &str, maximum_bytes: usize, field: &str) -> Result<(), AppError> {
    if value.len() > maximum_bytes {
        return Err(AppError::PayloadTooLarge(format!(
            "{field} exceeds the configured limit of {maximum_bytes} bytes"
        )));
    }
    Ok(())
}

fn parse_visibility(value: &str) -> Result<Visibility, AppError> {
    value.trim().to_ascii_lowercase().parse().map_err(|()| {
        AppError::BadRequest("visibility must be private, unlisted, or public".to_owned())
    })
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
