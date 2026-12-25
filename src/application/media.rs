use std::collections::HashMap;

use serde::Deserialize;
use sqlx::{AssertSqlSafe, Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    application::page::Page,
    domain::{
        account::AuthenticatedAccount,
        media::{JobKind, JobStatus, Media, MediaJob, MediaStatus, MediaVariant, Visibility},
    },
    error::AppError,
    state::AppState,
    util::time::now_text,
};

/// Playable media as seen by the player and stream routes.
#[derive(Clone, Debug)]
pub struct MediaRecord {
    pub id: String,
    pub account_id: String,
    pub original_object_key: Option<String>,
    pub source_mime_type: Option<String>,
    pub poster_object_key: Option<String>,
    pub title: String,
    pub description: String,
    pub visibility: String,
    pub status: String,
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub ads_enabled: bool,
}

impl MediaRecord {
    #[must_use]
    pub fn is_private(&self) -> bool {
        self.visibility == Visibility::Private.as_str()
    }
}

const SELECT_MEDIA: &str = "SELECT id, source_filename, source_mime_type, source_size_bytes, \
        storage_bytes, sha256, title, description, visibility, status, ads_enabled, duration_ms, \
        width, height, video_codec, audio_codec, error_message, poster_object_key, created_at, \
        updated_at, published_at \
     FROM media_files";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateMedia {
    pub title: Option<String>,
    pub description: Option<String>,
    pub visibility: Option<Visibility>,
    pub ads_enabled: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct ListMediaFilter {
    pub status: Option<MediaStatus>,
    pub visibility: Option<Visibility>,
    pub search: Option<String>,
    pub page: u32,
    pub page_size: u32,
    pub offset: i64,
}

pub type MediaPage = Page<Media>;

pub async fn get_owned(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    media_id: &str,
) -> Result<Media, AppError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_MEDIA} WHERE id = ? AND account_id = ? AND deleted_at IS NULL"
    )))
    .bind(media_id)
    .bind(&authenticated.account_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(not_found)?;
    let mut items = with_variants(state, &[row]).await?;
    items.pop().ok_or_else(not_found)
}

/// Loads media for playback. Media of suspended accounts is unavailable.
pub async fn get_record(state: &AppState, media_id: &str) -> Result<MediaRecord, AppError> {
    let row = sqlx::query(
        "SELECT media.id, media.account_id, media.original_object_key, media.source_mime_type, \
                media.poster_object_key, media.title, media.description, media.visibility, \
                media.status, media.duration_ms, media.width, media.height, media.ads_enabled \
         FROM media_files AS media JOIN accounts ON accounts.id = media.account_id \
         WHERE media.id = ? AND media.deleted_at IS NULL AND accounts.status = 'active'",
    )
    .bind(media_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(not_found)?;
    Ok(MediaRecord {
        id: row.get("id"),
        account_id: row.get("account_id"),
        original_object_key: row.get("original_object_key"),
        source_mime_type: row.get("source_mime_type"),
        poster_object_key: row.get("poster_object_key"),
        title: row.get("title"),
        description: row.get("description"),
        visibility: row.get("visibility"),
        status: row.get("status"),
        duration_ms: row.get("duration_ms"),
        width: row.get("width"),
        height: row.get("height"),
        ads_enabled: row.get("ads_enabled"),
    })
}

pub async fn list(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    filter: ListMediaFilter,
) -> Result<MediaPage, AppError> {
    let search = filter
        .search
        .as_ref()
        .map(|value| format!("%{}%", escape_like_pattern(value.trim())));
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM media_files \
         WHERE account_id = ? AND deleted_at IS NULL \
           AND (? IS NULL OR status = ?) \
           AND (? IS NULL OR visibility = ?) \
           AND (? IS NULL OR title LIKE ? ESCAPE '\\')",
    )
    .bind(&authenticated.account_id)
    .bind(filter.status.map(MediaStatus::as_str))
    .bind(filter.status.map(MediaStatus::as_str))
    .bind(filter.visibility.map(Visibility::as_str))
    .bind(filter.visibility.map(Visibility::as_str))
    .bind(search.as_deref())
    .bind(search.as_deref())
    .fetch_one(&state.pool)
    .await?;
    let rows = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_MEDIA} \
         WHERE account_id = ? AND deleted_at IS NULL \
           AND (? IS NULL OR status = ?) \
           AND (? IS NULL OR visibility = ?) \
           AND (? IS NULL OR title LIKE ? ESCAPE '\\') \
         ORDER BY created_at DESC, id LIMIT ? OFFSET ?"
    )))
    .bind(&authenticated.account_id)
    .bind(filter.status.map(MediaStatus::as_str))
    .bind(filter.status.map(MediaStatus::as_str))
    .bind(filter.visibility.map(Visibility::as_str))
    .bind(filter.visibility.map(Visibility::as_str))
    .bind(search.as_deref())
    .bind(search.as_deref())
    .bind(i64::from(filter.page_size))
    .bind(filter.offset)
    .fetch_all(&state.pool)
    .await?;
    let items = with_variants(state, &rows).await?;
    Ok(Page::new(items, filter.page, filter.page_size, total))
}

pub async fn update(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    media_id: &str,
    request: UpdateMedia,
) -> Result<Media, AppError> {
    if request.title.is_none()
        && request.description.is_none()
        && request.visibility.is_none()
        && request.ads_enabled.is_none()
    {
        return Err(AppError::BadRequest(
            "at least one field must be provided".to_owned(),
        ));
    }
    if request
        .title
        .as_ref()
        .is_some_and(|value| value.len() > state.config.uploads.maximum_text_field_bytes)
        || request
            .description
            .as_ref()
            .is_some_and(|value| value.len() > state.config.uploads.maximum_text_field_bytes)
    {
        return Err(AppError::PayloadTooLarge(format!(
            "media metadata exceeds the configured limit of {} bytes",
            state.config.uploads.maximum_text_field_bytes
        )));
    }
    let title = request
        .title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if request.title.is_some() && title.is_none() {
        return Err(AppError::BadRequest("title cannot be empty".to_owned()));
    }
    let result = sqlx::query(
        "UPDATE media_files SET \
            title = COALESCE(?, title), \
            description = COALESCE(?, description), \
            visibility = COALESCE(?, visibility), \
            ads_enabled = COALESCE(?, ads_enabled), \
            updated_at = ? \
         WHERE id = ? AND account_id = ? AND deleted_at IS NULL",
    )
    .bind(title)
    .bind(request.description.as_deref())
    .bind(request.visibility.map(Visibility::as_str))
    .bind(request.ads_enabled)
    .bind(now_text())
    .bind(media_id)
    .bind(&authenticated.account_id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(not_found());
    }
    get_owned(state, authenticated, media_id).await
}

pub async fn delete(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    media_id: &str,
) -> Result<(), AppError> {
    let mut transaction = state.pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE media_files SET status = ?, deleted_at = ?, updated_at = ? \
         WHERE id = ? AND account_id = ? AND deleted_at IS NULL",
    )
    .bind(MediaStatus::Deleting.as_str())
    .bind(now_text())
    .bind(now_text())
    .bind(media_id)
    .bind(&authenticated.account_id)
    .execute(&mut *transaction)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(not_found());
    }
    sqlx::query(
        "UPDATE media_jobs SET status = ?, locked_at = NULL, locked_by = NULL, updated_at = ? \
         WHERE media_id = ? AND kind != ? AND status = ?",
    )
    .bind(JobStatus::Cancelled.as_str())
    .bind(now_text())
    .bind(media_id)
    .bind(JobKind::Delete.as_str())
    .bind(JobStatus::Queued.as_str())
    .execute(&mut *transaction)
    .await?;
    insert_job(
        &mut transaction,
        media_id,
        JobKind::Delete,
        "{}",
        state.config.jobs.maximum_attempts,
    )
    .await?;
    transaction.commit().await?;
    state.jobs_available.notify_one();
    Ok(())
}

/// Queues failed media again.
pub async fn retry(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    media_id: &str,
) -> Result<(), AppError> {
    // The write lock makes concurrent retries see each other's status change.
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query(
        "SELECT status, original_object_key, source_url FROM media_files \
         WHERE id = ? AND account_id = ? AND deleted_at IS NULL",
    )
    .bind(media_id)
    .bind(&authenticated.account_id)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(not_found)?;
    if row.get::<String, _>("status") != MediaStatus::Failed.as_str() {
        return Err(AppError::Conflict(
            "only failed media can be retried".to_owned(),
        ));
    }
    let (kind, status, payload) = if row
        .get::<Option<String>, _>("original_object_key")
        .is_some()
    {
        (JobKind::Transcode, MediaStatus::Queued, "{}".to_owned())
    } else {
        let source_url = row
            .get::<Option<String>, _>("source_url")
            .ok_or_else(|| AppError::Conflict("the source of this media is gone".to_owned()))?;
        let payload = serde_json::json!({ "url": source_url }).to_string();
        (JobKind::RemoteImport, MediaStatus::Importing, payload)
    };
    sqlx::query(
        "UPDATE media_files SET status = ?, error_message = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(status.as_str())
    .bind(now_text())
    .bind(media_id)
    .execute(&mut *transaction)
    .await?;
    insert_job(
        &mut transaction,
        media_id,
        kind,
        &payload,
        state.config.jobs.maximum_attempts,
    )
    .await?;
    transaction.commit().await?;
    state.jobs_available.notify_one();
    Ok(())
}

pub async fn jobs(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    media_id: &str,
) -> Result<Vec<MediaJob>, AppError> {
    assert_account_owns_media(&state.pool, &authenticated.account_id, media_id).await?;
    let rows = sqlx::query(
        "SELECT id, kind, status, attempts, maximum_attempts, run_after, error_message, created_at, updated_at \
         FROM media_jobs WHERE media_id = ? ORDER BY created_at DESC",
    )
    .bind(media_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MediaJob {
            id: row.get("id"),
            kind: row.get("kind"),
            status: row.get("status"),
            attempts: row.get("attempts"),
            maximum_attempts: row.get("maximum_attempts"),
            run_after: row.get("run_after"),
            error_message: row.get("error_message"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        })
        .collect())
}

pub async fn assert_account_owns_media(
    pool: &SqlitePool,
    account_id: &str,
    media_id: &str,
) -> Result<(), AppError> {
    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM media_files WHERE id = ? AND account_id = ? AND deleted_at IS NULL",
    )
    .bind(media_id)
    .bind(account_id)
    .fetch_optional(pool)
    .await?;
    if exists.is_some() {
        Ok(())
    } else {
        Err(not_found())
    }
}

pub async fn insert_job(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    media_id: &str,
    kind: JobKind,
    payload_json: &str,
    maximum_attempts: i64,
) -> Result<String, AppError> {
    let id = Uuid::new_v4().to_string();
    let timestamp = now_text();
    sqlx::query(
        "INSERT INTO media_jobs \
         (id, media_id, kind, status, payload_json, maximum_attempts, run_after, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(media_id)
    .bind(kind.as_str())
    .bind(JobStatus::Queued.as_str())
    .bind(payload_json)
    .bind(maximum_attempts)
    .bind(&timestamp)
    .bind(&timestamp)
    .bind(&timestamp)
    .execute(&mut **transaction)
    .await?;
    Ok(id)
}

/// Builds API representations, loading the renditions of all rows at once.
async fn with_variants(state: &AppState, rows: &[SqliteRow]) -> Result<Vec<Media>, AppError> {
    let ids = rows
        .iter()
        .map(|row| row.get::<String, _>("id"))
        .collect::<Vec<_>>();
    let variant_rows = sqlx::query(
        "SELECT media_id, name, width, height, bandwidth_bps, codecs FROM media_variants \
         WHERE media_id IN (SELECT value FROM json_each(?)) ORDER BY height ASC, width ASC",
    )
    .bind(serde_json::to_string(&ids).map_err(AppError::internal)?)
    .fetch_all(&state.pool)
    .await?;
    let mut variants = HashMap::<String, Vec<MediaVariant>>::new();
    for row in variant_rows {
        variants
            .entry(row.get("media_id"))
            .or_default()
            .push(MediaVariant {
                name: row.get("name"),
                width: row.get("width"),
                height: row.get("height"),
                bandwidth_bps: row.get("bandwidth_bps"),
                codecs: row.get("codecs"),
            });
    }
    let base = &state.config.server.public_base_url;
    let routes = &state.config.routes;
    Ok(rows
        .iter()
        .zip(ids)
        .map(|(row, id)| {
            let visibility: String = row.get("visibility");
            let embeddable =
                state.config.embed.enabled && visibility != Visibility::Private.as_str();
            Media {
                source_filename: row.get("source_filename"),
                source_mime_type: row.get("source_mime_type"),
                source_size_bytes: row.get("source_size_bytes"),
                storage_bytes: row.get("storage_bytes"),
                sha256: row.get("sha256"),
                title: row.get("title"),
                description: row.get("description"),
                visibility,
                status: row.get("status"),
                ads_enabled: row.get("ads_enabled"),
                duration_ms: row.get("duration_ms"),
                width: row.get("width"),
                height: row.get("height"),
                video_codec: row.get("video_codec"),
                audio_codec: row.get("audio_codec"),
                error_message: row.get("error_message"),
                poster_url: row
                    .get::<Option<String>, _>("poster_object_key")
                    .map(|_| format!("{base}{}/media/{id}/poster", routes.api)),
                watch_url: format!("{base}{}/{id}", routes.watch),
                embed_url: embeddable.then(|| format!("{base}{}/{id}", routes.embed)),
                created_at: row.get("created_at"),
                updated_at: row.get("updated_at"),
                published_at: row.get("published_at"),
                variants: variants.remove(&id).unwrap_or_default(),
                id,
            }
        })
        .collect())
}

fn not_found() -> AppError {
    AppError::NotFound("media not found".to_owned())
}

pub fn escape_like_pattern(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
