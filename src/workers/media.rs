use std::{future::Future, path::Path, time::Duration};

use anyhow::{Context, bail};
use futures_util::StreamExt;
use jiff::Timestamp;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::Row;
use tokio::{io::AsyncWriteExt, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    application::{media::insert_job, uploads::is_accepted_type},
    domain::media::JobKind,
    error::AppError,
    infrastructure::{ffmpeg, storage::directory_size},
    state::AppState,
    util::{
        CleanupPath, clean_filename, normalize_mime_type,
        time::{format_timestamp, now_text, shift_seconds},
        validate_remote_url,
    },
};

/// Longest error text stored for the owner of a media item.
const MAXIMUM_ERROR_BYTES: usize = 600;

#[derive(Clone, Debug)]
struct ClaimedJob {
    id: String,
    media_id: String,
    kind: JobKind,
    payload_json: String,
    attempts: i64,
    maximum_attempts: i64,
    locked_by: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemotePayload {
    url: String,
}

/// The job was stopped from outside: shutdown, deletion or a lost lease.
#[derive(Debug, thiserror::Error)]
#[error("media job was interrupted")]
struct Interrupted;

/// Processes jobs one at a time until shutdown.
pub async fn run(state: AppState, index: usize) {
    let worker_id = format!("{}-{index}", Uuid::new_v4());
    let poll = Duration::from_millis(state.config.jobs.poll_interval_ms);
    while !state.cancellation.is_cancelled() {
        match claim_job(&state, &worker_id).await {
            Ok(Some(job)) => {
                let interruption = state.cancellation.child_token();
                let heartbeat = spawn_lease_heartbeat(
                    state.clone(),
                    job.id.clone(),
                    worker_id.clone(),
                    interruption.clone(),
                );
                let result = process_job(&state, &job, &interruption).await;
                heartbeat.abort();
                if let Err(error) = finish_job(&state, &job, result).await {
                    tracing::error!(%error, job_id = %job.id, "failed to finalize media job");
                }
            }
            Ok(None) => {
                tokio::select! {
                    () = state.cancellation.cancelled() => return,
                    () = state.jobs_available.notified() => {},
                    () = tokio::time::sleep(poll) => {},
                }
            }
            Err(error) => {
                tracing::error!(%error, %worker_id, "failed to claim media job");
                tokio::select! {
                    () = state.cancellation.cancelled() => return,
                    () = tokio::time::sleep(poll) => {},
                }
            }
        }
    }
}

/// Renews the lease of a job and interrupts it when the lease was lost or its
/// media was deleted.
fn spawn_lease_heartbeat(
    state: AppState,
    job_id: String,
    worker_id: String,
    interruption: CancellationToken,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let interval = Duration::from_secs(state.config.jobs.lease_renewal_interval_seconds);
        loop {
            tokio::time::sleep(interval).await;
            let result = sqlx::query(
                "UPDATE media_jobs SET locked_at = ?1, updated_at = ?1 \
                 WHERE id = ?2 AND status = 'running' AND locked_by = ?3 \
                   AND (kind = 'delete' OR EXISTS ( \
                        SELECT 1 FROM media_files \
                        WHERE media_files.id = media_jobs.media_id AND deleted_at IS NULL))",
            )
            .bind(now_text())
            .bind(&job_id)
            .bind(&worker_id)
            .execute(&state.pool)
            .await;
            match result {
                Ok(result) if result.rows_affected() == 0 => {
                    interruption.cancel();
                    return;
                }
                Ok(_) => {}
                Err(error) => tracing::error!(%error, %job_id, "failed to renew job lease"),
            }
        }
    })
}

/// Awaits long-running work that is safe to abandon at any point.
async fn interruptible<T>(
    interruption: &CancellationToken,
    work: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::select! {
        biased;
        () = interruption.cancelled() => Err(Interrupted.into()),
        result = work => result,
    }
}

async fn claim_job(state: &AppState, worker_id: &str) -> anyhow::Result<Option<ClaimedJob>> {
    let now = Timestamp::now();
    let now_text = format_timestamp(now);
    let stale_before = format_timestamp(shift_seconds(now, -state.config.jobs.lease_seconds));
    let mut transaction = state.pool.begin().await?;

    sqlx::query(
        "UPDATE media_jobs SET status = 'cancelled', locked_at = NULL, locked_by = NULL, \
                error_message = NULL, updated_at = ? \
         WHERE status = 'running' AND locked_at < ? AND kind != 'delete' \
           AND EXISTS (SELECT 1 FROM media_files WHERE media_files.id = media_jobs.media_id \
                       AND media_files.deleted_at IS NOT NULL)",
    )
    .bind(&now_text)
    .bind(&stale_before)
    .execute(&mut *transaction)
    .await?;

    let exhausted = sqlx::query(
        "UPDATE media_jobs SET status = 'failed', locked_at = NULL, locked_by = NULL, \
                error_message = 'worker lease expired after the final attempt', updated_at = ? \
         WHERE status = 'running' AND locked_at < ? AND attempts >= maximum_attempts \
         RETURNING media_id, kind",
    )
    .bind(&now_text)
    .bind(&stale_before)
    .fetch_all(&mut *transaction)
    .await?;
    for row in exhausted {
        let kind: String = row.get("kind");
        if kind != JobKind::Delete.as_str() {
            sqlx::query(
                "UPDATE media_files SET status = 'failed', \
                        error_message = 'worker lease expired after the final attempt', updated_at = ? \
                 WHERE id = ? AND deleted_at IS NULL",
            )
            .bind(&now_text)
            .bind(row.get::<String, _>("media_id"))
            .execute(&mut *transaction)
            .await?;
        }
    }

    sqlx::query(
        "UPDATE media_jobs SET status = 'queued', locked_at = NULL, locked_by = NULL, updated_at = ? \
         WHERE status = 'running' AND locked_at < ? AND attempts < maximum_attempts",
    )
    .bind(&now_text)
    .bind(&stale_before)
    .execute(&mut *transaction)
    .await?;

    let row = sqlx::query(
        "UPDATE media_jobs SET status = 'running', attempts = attempts + 1, locked_at = ?, \
                locked_by = ?, error_message = NULL, updated_at = ? \
         WHERE id = ( \
             SELECT candidate.id FROM media_jobs AS candidate \
             WHERE candidate.status = 'queued' AND candidate.run_after <= ? \
               AND NOT EXISTS ( \
                   SELECT 1 FROM media_jobs AS active \
                   WHERE active.media_id = candidate.media_id AND active.status = 'running' \
               ) \
             ORDER BY candidate.run_after ASC, candidate.created_at ASC LIMIT 1 \
         ) AND status = 'queued' \
         RETURNING id, media_id, kind, payload_json, attempts, maximum_attempts",
    )
    .bind(&now_text)
    .bind(worker_id)
    .bind(&now_text)
    .bind(&now_text)
    .fetch_optional(&mut *transaction)
    .await?;
    transaction.commit().await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let kind = row
        .get::<String, _>("kind")
        .parse::<JobKind>()
        .map_err(|()| anyhow::anyhow!("database contains an unsupported media job kind"))?;
    Ok(Some(ClaimedJob {
        id: row.get("id"),
        media_id: row.get("media_id"),
        kind,
        payload_json: row.get("payload_json"),
        attempts: row.get("attempts"),
        maximum_attempts: row.get("maximum_attempts"),
        locked_by: worker_id.to_owned(),
    }))
}

async fn process_job(
    state: &AppState,
    job: &ClaimedJob,
    interruption: &CancellationToken,
) -> anyhow::Result<()> {
    match job.kind {
        JobKind::RemoteImport => process_remote_import(state, job, interruption).await,
        JobKind::Transcode => process_transcode(state, job, interruption).await,
        JobKind::Delete => process_delete(state, job).await,
    }
}

async fn process_remote_import(
    state: &AppState,
    job: &ClaimedJob,
    interruption: &CancellationToken,
) -> anyhow::Result<()> {
    let payload: RemotePayload =
        serde_json::from_str(&job.payload_json).context("parse remote import job")?;
    let url = reqwest::Url::parse(&payload.url).context("parse remote import URL")?;
    let row = sqlx::query(
        "SELECT account_id, source_filename, original_object_key, status \
         FROM media_files WHERE id = ?",
    )
    .bind(&job.media_id)
    .fetch_optional(&state.pool)
    .await?
    .context("remote import media is missing")?;
    let account_id: String = row.get("account_id");
    let source_filename: String = row.get("source_filename");
    let original_object_key: Option<String> = row.get("original_object_key");
    let media_status: String = row.get("status");
    if original_object_key.is_some()
        && matches!(media_status.as_str(), "queued" | "processing" | "ready")
    {
        return Ok(());
    }
    if media_status != "importing" {
        bail!("remote import media has invalid status {media_status}");
    }
    let temporary_path = state
        .storage
        .temporary_file(&format!("remote-{}-{}", job.id, job.locked_by));
    let mut temporary_cleanup = CleanupPath::file(&temporary_path);
    let download = interruptible(interruption, download(state, url, &temporary_path)).await?;
    let source_size =
        i64::try_from(download.size).context("remote source size exceeds SQLite limits")?;
    assert_job_lease(state, job).await?;
    let filename = clean_filename(
        &source_filename,
        &state.config.uploads.default_remote_filename,
        state.config.uploads.maximum_filename_bytes,
    );
    let media_root = state.storage.media_root(&account_id, &job.media_id);
    let mut media_cleanup = CleanupPath::directory(&media_root);
    let original_directory = state.storage.original_directory(&account_id, &job.media_id);
    tokio::fs::create_dir_all(&original_directory).await?;
    let destination = original_directory.join(filename);
    tokio::fs::rename(&temporary_path, &destination).await?;
    temporary_cleanup.disarm();
    let object_key = state.storage.object_key(&destination)?;
    let timestamp = now_text();
    let next_status = if state.config.transcoding.enabled {
        "queued"
    } else {
        "ready"
    };
    let mut transaction = state.pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE media_files SET original_object_key = ?, source_mime_type = ?, \
                source_size_bytes = ?, storage_bytes = ?, sha256 = ?, status = ?, error_message = NULL, \
                updated_at = ?, published_at = ? \
         WHERE id = ? AND status = 'importing' AND deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM media_jobs
                       WHERE media_jobs.id = ? AND media_jobs.status = 'running'
                         AND media_jobs.locked_by = ?)
           AND (SELECT storage_quota_bytes FROM accounts WHERE id = media_files.account_id) >=
               ((SELECT COALESCE(SUM(storage_bytes), 0) FROM media_files AS quota_media
                 WHERE quota_media.account_id = media_files.account_id) + ?)",
    )
    .bind(&object_key)
    .bind(download.mime_type)
    .bind(source_size)
    .bind(source_size)
    .bind(download.sha256)
    .bind(next_status)
    .bind(&timestamp)
    .bind((next_status == "ready").then_some(timestamp.as_str()))
    .bind(&job.media_id)
    .bind(&job.id)
    .bind(&job.locked_by)
    .bind(source_size)
    .execute(&mut *transaction)
    .await?;
    if updated.rows_affected() == 0 {
        transaction.rollback().await?;
        let still_importing: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM media_files WHERE id = ? AND status = 'importing' AND deleted_at IS NULL)",
        )
        .bind(&job.media_id)
        .fetch_one(&state.pool)
        .await?;
        if still_importing {
            return Err(AppError::StorageQuotaExceeded.into());
        }
        return Ok(());
    }
    if state.config.transcoding.enabled {
        insert_job(
            &mut transaction,
            &job.media_id,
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
    Ok(())
}

struct Download {
    size: u64,
    sha256: String,
    mime_type: String,
}

/// Fetches a remote source, validating the address of every redirect hop.
async fn download(
    state: &AppState,
    mut url: reqwest::Url,
    destination: &Path,
) -> anyhow::Result<Download> {
    let settings = &state.config.remote_imports;
    let mut redirects = 0_usize;
    let response = loop {
        let addresses = validate_remote_url(&url, settings.allow_private_networks).await?;
        let host = url.host_str().context("remote URL has no host")?;
        let mut client_builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(&settings.user_agent)
            .timeout(Duration::from_secs(settings.request_timeout_seconds))
            .resolve_to_addrs(host, &addresses);
        if !settings.use_system_proxy {
            client_builder = client_builder.no_proxy();
        }
        let response = client_builder.build()?.get(url.clone()).send().await?;
        if !response.status().is_redirection() {
            break response;
        }
        if redirects >= settings.maximum_redirects {
            bail!("remote import exceeded the configured redirect limit");
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .context("remote redirect has no valid Location header")?;
        url = url.join(location).context("resolve remote redirect")?;
        redirects += 1;
    };
    if !response.status().is_success() {
        bail!("remote server returned HTTP {}", response.status());
    }
    let too_large = "remote source exceeds the configured size limit";
    if response
        .content_length()
        .is_some_and(|length| length > settings.maximum_source_bytes)
    {
        bail!(too_large);
    }
    let mime_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(normalize_mime_type)
        .unwrap_or_else(|| state.config.uploads.default_content_type.clone());
    if !is_accepted_type(state, &mime_type) {
        bail!("remote source content type {mime_type} is not accepted");
    }
    let mut output = tokio::fs::File::create(destination).await?;
    let mut stream = response.bytes_stream();
    let mut size = 0_u64;
    let mut digest = Sha256::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        size = size.saturating_add(chunk.len() as u64);
        if size > settings.maximum_source_bytes {
            bail!(too_large);
        }
        digest.update(&chunk);
        output.write_all(&chunk).await?;
    }
    output.flush().await?;
    output.sync_all().await?;
    if size < state.config.uploads.minimum_source_bytes {
        bail!(
            "remote source must contain at least {} bytes",
            state.config.uploads.minimum_source_bytes
        );
    }
    Ok(Download {
        size,
        sha256: hex::encode(digest.finalize()),
        mime_type,
    })
}

async fn process_transcode(
    state: &AppState,
    job: &ClaimedJob,
    interruption: &CancellationToken,
) -> anyhow::Result<()> {
    let row = sqlx::query(
        "SELECT account_id, original_object_key, source_size_bytes, status \
         FROM media_files WHERE id = ?",
    )
    .bind(&job.media_id)
    .fetch_optional(&state.pool)
    .await?
    .context("transcode media is missing")?;
    let account_id: String = row.get("account_id");
    let status: String = row.get("status");
    if status == "ready" {
        let variant_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM media_variants WHERE media_id = ?")
                .bind(&job.media_id)
                .fetch_one(&state.pool)
                .await?;
        if variant_count > 0 {
            return Ok(());
        }
    } else if !matches!(status.as_str(), "queued" | "failed" | "processing") {
        bail!("transcode media has invalid status {status}");
    }
    let object_key: String = row
        .get::<Option<String>, _>("original_object_key")
        .context("media has no source object")?;
    let source_size: i64 = row.get("source_size_bytes");
    let claimed_media = sqlx::query(
        "UPDATE media_files SET status = 'processing', error_message = NULL, updated_at = ? \
         WHERE id = ? AND deleted_at IS NULL AND status IN ('queued', 'failed', 'processing', 'ready')",
    )
    .bind(now_text())
    .bind(&job.media_id)
    .execute(&state.pool)
    .await?;
    if claimed_media.rows_affected() == 0 {
        return Ok(());
    }
    let source_path = state.storage.object_path(&object_key)?;
    let staging = state
        .storage
        .stream_staging_directory(&format!("{}-{}", job.id, job.locked_by));
    if tokio::fs::metadata(&staging).await.is_ok() {
        tokio::fs::remove_dir_all(&staging).await?;
    }
    let mut staging_cleanup = CleanupPath::directory(&staging);
    let transcoding = &state.config.transcoding;
    let (probe, variants, has_poster) = interruptible(interruption, async {
        let probe = ffmpeg::probe(&source_path, transcoding).await?;
        let variants = ffmpeg::generate_hls(&source_path, &staging, &probe, transcoding).await?;
        let has_poster = transcoding.poster_enabled
            && ffmpeg::generate_poster(
                &source_path,
                &staging.join(&transcoding.poster_filename),
                &probe,
                transcoding,
            )
            .await
            .unwrap_or_else(|error| {
                // A missing still must not fail an otherwise playable video.
                tracing::warn!(media_id = %job.media_id, ?error, "poster generation failed");
                false
            });
        Ok((probe, variants, has_poster))
    })
    .await?;
    let generated_size_u64 = directory_size(&staging).await?;
    let generated_size =
        i64::try_from(generated_size_u64).context("generated media size exceeds SQLite limits")?;
    assert_job_lease(state, job).await?;
    let retained_source = if state.config.transcoding.retain_original {
        source_size
    } else {
        0
    };
    let target_storage = retained_source.saturating_add(generated_size);
    let final_stream = state.storage.stream_directory(&account_id, &job.media_id);
    if tokio::fs::metadata(&final_stream).await.is_ok() {
        tokio::fs::remove_dir_all(&final_stream).await?;
    }
    if let Some(parent) = final_stream.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(&staging, &final_stream).await?;
    staging_cleanup.disarm();
    let mut final_stream_cleanup = CleanupPath::directory(&final_stream);
    let poster_object_key = has_poster
        .then(|| {
            state
                .storage
                .object_key(&final_stream.join(&transcoding.poster_filename))
        })
        .transpose()?;
    let timestamp = now_text();
    let mut transaction = state.pool.begin().await?;
    sqlx::query("DELETE FROM media_variants WHERE media_id = ?")
        .bind(&job.media_id)
        .execute(&mut *transaction)
        .await?;
    for variant in variants {
        let relative_playlist = final_stream.join(&variant.name).join(
            variant
                .playlist_path
                .file_name()
                .context("variant playlist has no filename")?,
        );
        let playlist_object_key = state.storage.object_key(&relative_playlist)?;
        let variant_directory_size = directory_size(&final_stream.join(&variant.name)).await?;
        sqlx::query(
            "INSERT INTO media_variants \
             (id, media_id, name, width, height, bandwidth_bps, codecs, playlist_object_key, storage_bytes, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&job.media_id)
        .bind(&variant.name)
        .bind(i64::from(variant.width))
        .bind(i64::from(variant.height))
        .bind(i64::try_from(variant.bandwidth_bps).context("variant bandwidth overflow")?)
        .bind(&variant.codecs)
        .bind(playlist_object_key)
        .bind(i64::try_from(variant_directory_size).context("variant storage size overflow")?)
        .bind(&timestamp)
        .execute(&mut *transaction)
        .await?;
    }
    let updated = sqlx::query(
        "UPDATE media_files SET status = 'ready', duration_ms = ?, width = ?, height = ?, \
                video_codec = ?, audio_codec = ?, poster_object_key = ?, storage_bytes = ?, \
                error_message = NULL, \
                updated_at = ?, published_at = COALESCE(published_at, ?), \
                original_object_key = CASE WHEN ? THEN original_object_key ELSE NULL END \
         WHERE id = ? AND status = 'processing' AND deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM media_jobs
                       WHERE media_jobs.id = ? AND media_jobs.status = 'running'
                         AND media_jobs.locked_by = ?)
           AND (SELECT storage_quota_bytes FROM accounts WHERE id = media_files.account_id) >=
               ((SELECT COALESCE(SUM(storage_bytes), 0) FROM media_files AS quota_media
                 WHERE quota_media.account_id = media_files.account_id)
                - media_files.storage_bytes + ?)",
    )
    .bind(probe.duration_ms)
    .bind(probe.width.map(i64::from))
    .bind(probe.height.map(i64::from))
    .bind(probe.video_codec)
    .bind(probe.audio_codec)
    .bind(poster_object_key)
    .bind(target_storage)
    .bind(&timestamp)
    .bind(&timestamp)
    .bind(transcoding.retain_original)
    .bind(&job.media_id)
    .bind(&job.id)
    .bind(&job.locked_by)
    .bind(target_storage)
    .execute(&mut *transaction)
    .await?;
    if updated.rows_affected() == 0 {
        transaction.rollback().await?;
        let still_processing: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM media_files WHERE id = ? AND status = 'processing' AND deleted_at IS NULL)",
        )
        .bind(&job.media_id)
        .fetch_one(&state.pool)
        .await?;
        if still_processing {
            return Err(AppError::StorageQuotaExceeded.into());
        }
        return Ok(());
    }
    transaction.commit().await?;
    final_stream_cleanup.disarm();
    if !state.config.transcoding.retain_original {
        if let Some(parent) = source_path.parent() {
            let _ = tokio::fs::remove_dir_all(parent).await;
        } else {
            let _ = tokio::fs::remove_file(&source_path).await;
        }
    }
    Ok(())
}

async fn process_delete(state: &AppState, job: &ClaimedJob) -> anyhow::Result<()> {
    assert_job_lease(state, job).await?;
    let row = sqlx::query("SELECT account_id FROM media_files WHERE id = ?")
        .bind(&job.media_id)
        .fetch_optional(&state.pool)
        .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let account_id: String = row.get("account_id");
    let storage_bytes = if state.config.storage.preserve_deleted_media {
        state
            .storage
            .move_to_trash(&account_id, &job.media_id)
            .await?;
        sqlx::query_scalar::<_, i64>("SELECT storage_bytes FROM media_files WHERE id = ?")
            .bind(&job.media_id)
            .fetch_one(&state.pool)
            .await?
    } else {
        let path = state.storage.media_root(&account_id, &job.media_id);
        if tokio::fs::metadata(&path).await.is_ok() {
            tokio::fs::remove_dir_all(path).await?;
        }
        0
    };
    sqlx::query(
        "UPDATE media_files SET status = 'deleted', storage_bytes = ?, updated_at = ? \
         WHERE id = ? AND EXISTS (SELECT 1 FROM media_jobs \
             WHERE media_jobs.id = ? AND media_jobs.status = 'running' AND media_jobs.locked_by = ?)",
    )
    .bind(storage_bytes)
    .bind(now_text())
    .bind(&job.media_id)
    .bind(&job.id)
    .bind(&job.locked_by)
    .execute(&state.pool)
    .await?;
    Ok(())
}

async fn assert_job_lease(state: &AppState, job: &ClaimedJob) -> anyhow::Result<()> {
    let fresh_after = format_timestamp(shift_seconds(
        Timestamp::now(),
        -state.config.jobs.lease_seconds,
    ));
    let lease_is_current: bool = sqlx::query_scalar(
        "SELECT EXISTS( \
            SELECT 1 FROM media_jobs \
            WHERE id = ? AND status = 'running' AND locked_by = ? AND locked_at >= ? \
              AND (kind = 'delete' OR EXISTS ( \
                  SELECT 1 FROM media_files \
                  WHERE media_files.id = media_jobs.media_id AND media_files.deleted_at IS NULL \
              )) \
        )",
    )
    .bind(&job.id)
    .bind(&job.locked_by)
    .bind(fresh_after)
    .fetch_one(&state.pool)
    .await?;
    if !lease_is_current {
        return Err(Interrupted.into());
    }
    Ok(())
}

async fn finish_job(
    state: &AppState,
    job: &ClaimedJob,
    result: anyhow::Result<()>,
) -> anyhow::Result<()> {
    let now = Timestamp::now();
    let timestamp = format_timestamp(now);
    match result {
        Ok(()) => {
            sqlx::query(
                "UPDATE media_jobs SET status = 'succeeded', locked_at = NULL, locked_by = NULL, \
                        error_message = NULL, updated_at = ? \
                 WHERE id = ? AND status = 'running' AND locked_by = ?",
            )
            .bind(&timestamp)
            .bind(&job.id)
            .bind(&job.locked_by)
            .execute(&state.pool)
            .await?;
        }
        Err(error) => {
            let interrupted = error.is::<Interrupted>();
            if job.kind != JobKind::Delete {
                let deletion_requested: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM media_files WHERE id = ? AND deleted_at IS NOT NULL)",
                )
                .bind(&job.media_id)
                .fetch_one(&state.pool)
                .await?;
                if deletion_requested {
                    sqlx::query(
                        "UPDATE media_jobs SET status = 'cancelled', locked_at = NULL, locked_by = NULL, \
                                error_message = NULL, updated_at = ? \
                         WHERE id = ? AND status = 'running' AND locked_by = ?",
                    )
                    .bind(&timestamp)
                    .bind(&job.id)
                    .bind(&job.locked_by)
                    .execute(&state.pool)
                    .await?;
                    return Ok(());
                }
            }
            if interrupted {
                // Shutdown is not the job's fault: give the attempt back. A
                // job whose lease was lost belongs to another worker and does
                // not match.
                sqlx::query(
                    "UPDATE media_jobs SET status = 'queued', attempts = MAX(attempts - 1, 0), \
                            run_after = ?1, locked_at = NULL, locked_by = NULL, updated_at = ?1 \
                     WHERE id = ?2 AND status = 'running' AND locked_by = ?3",
                )
                .bind(&timestamp)
                .bind(&job.id)
                .bind(&job.locked_by)
                .execute(&state.pool)
                .await?;
                tracing::info!(job_id = %job.id, media_id = %job.media_id, "media job interrupted");
                return Ok(());
            }
            let message = public_message(state, &error);
            if job.attempts < job.maximum_attempts && !error.is::<ffmpeg::InvalidSource>() {
                let exponent = u32::try_from(job.attempts.saturating_sub(1))
                    .unwrap_or(u32::MAX)
                    .min(30);
                let multiplier = 2_i64.saturating_pow(exponent);
                let delay = state
                    .config
                    .jobs
                    .retry_base_delay_seconds
                    .saturating_mul(multiplier);
                let run_after = shift_seconds(now, delay);
                let updated = sqlx::query(
                    "UPDATE media_jobs SET status = 'queued', run_after = ?, locked_at = NULL, locked_by = NULL, \
                            error_message = ?, updated_at = ? \
                     WHERE id = ? AND status = 'running' AND locked_by = ?",
                )
                .bind(format_timestamp(run_after))
                .bind(&message)
                .bind(&timestamp)
                .bind(&job.id)
                .bind(&job.locked_by)
                .execute(&state.pool)
                .await?;
                if updated.rows_affected() == 1 {
                    state.jobs_available.notify_one();
                }
            } else {
                let updated = sqlx::query(
                    "UPDATE media_jobs SET status = 'failed', locked_at = NULL, locked_by = NULL, \
                            error_message = ?, updated_at = ? \
                     WHERE id = ? AND status = 'running' AND locked_by = ?",
                )
                .bind(&message)
                .bind(&timestamp)
                .bind(&job.id)
                .bind(&job.locked_by)
                .execute(&state.pool)
                .await?;
                if updated.rows_affected() == 1 && job.kind != JobKind::Delete {
                    sqlx::query(
                        "UPDATE media_files SET status = 'failed', error_message = ?, updated_at = ? \
                         WHERE id = ? AND deleted_at IS NULL",
                    )
                    .bind(&message)
                    .bind(&timestamp)
                    .bind(&job.media_id)
                    .execute(&state.pool)
                    .await?;
                }
            }
            tracing::warn!(job_id = %job.id, media_id = %job.media_id, ?error, "media job failed");
        }
    }
    Ok(())
}

/// Error text shown to the owner: without server paths and bounded.
fn public_message(state: &AppState, error: &anyhow::Error) -> String {
    let storage = &state.config.storage;
    redact(
        &format!("{error:#}"),
        &[&storage.temporary_root, &storage.root],
    )
}

fn redact(message: &str, roots: &[&Path]) -> String {
    let mut message = message.to_owned();
    for root in roots {
        let absolute = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
        for path in [absolute.as_path(), root] {
            let path = path.to_string_lossy();
            if !path.is_empty() {
                message = message.replace(path.as_ref(), "[storage]");
            }
        }
    }
    if message.len() > MAXIMUM_ERROR_BYTES {
        // Tools print the decisive line last.
        let start = message.ceil_char_boundary(message.len() - MAXIMUM_ERROR_BYTES);
        message = format!("…{}", &message[start..]);
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_errors_hide_server_paths_and_are_bounded() {
        let message = redact(
            "ffmpeg: /srv/video/storage/a/b.mp4: Invalid data",
            &[Path::new("/srv/video/tmp"), Path::new("/srv/video/storage")],
        );
        assert_eq!(message, "ffmpeg: [storage]/a/b.mp4: Invalid data");
        let long = redact(&format!("{}end", "é".repeat(1000)), &[]);
        assert!(long.len() <= MAXIMUM_ERROR_BYTES + '…'.len_utf8());
        assert!(long.ends_with("end"));
    }
}
