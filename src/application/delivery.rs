//! Aggregation of served bytes.
//!
//! A single viewer requests a segment every few seconds. Counting bytes in
//! memory and writing sums periodically keeps playback independent of the
//! database's single writer.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use jiff::Timestamp;

use crate::{
    error::AppError,
    state::AppState,
    util::time::{day_of, format_timestamp},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DeliveryKey {
    pub account_id: String,
    pub media_id: String,
    /// Session named by the client; verified when written.
    pub session_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct DeliveryLedger {
    entries: Mutex<HashMap<DeliveryKey, u64>>,
}

impl DeliveryLedger {
    pub fn add(&self, key: DeliveryKey, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let total = entries.entry(key).or_default();
        *total = total.saturating_add(bytes);
    }

    fn take(&self) -> HashMap<DeliveryKey, u64> {
        std::mem::take(&mut *self.entries.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Writes all pending counts. On failure they are kept for the next attempt.
pub async fn flush(state: &AppState) -> Result<(), AppError> {
    let entries = state.delivery.take();
    if entries.is_empty() {
        return Ok(());
    }
    let result = persist(state, &entries).await;
    if result.is_err() {
        for (key, bytes) in entries {
            state.delivery.add(key, bytes);
        }
    }
    result
}

async fn persist(state: &AppState, entries: &HashMap<DeliveryKey, u64>) -> Result<(), AppError> {
    let now = Timestamp::now();
    let timestamp = format_timestamp(now);
    let day = day_of(now).to_string();
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    for (key, bytes) in entries {
        let bytes = i64::try_from(*bytes).unwrap_or(i64::MAX);
        let mut session_id = None;
        if let Some(candidate) = key.session_id.as_deref() {
            let updated = sqlx::query(
                "UPDATE playback_sessions SET bytes_served = bytes_served + ? \
                 WHERE id = ? AND media_id = ? AND account_id = ?",
            )
            .bind(bytes)
            .bind(candidate)
            .bind(&key.media_id)
            .bind(&key.account_id)
            .execute(&mut *transaction)
            .await?;
            session_id = (updated.rows_affected() == 1).then_some(candidate);
        }
        if state.config.analytics.record_byte_events {
            sqlx::query(
                "INSERT INTO analytics_events \
                 (account_id, media_id, session_id, kind, bytes, occurred_at) \
                 VALUES (?, ?, ?, 'bytes_served', ?, ?)",
            )
            .bind(&key.account_id)
            .bind(&key.media_id)
            .bind(session_id)
            .bind(bytes)
            .bind(&timestamp)
            .execute(&mut *transaction)
            .await?;
        }
        sqlx::query(
            "INSERT INTO daily_stats (day, account_id, media_id, bytes_served) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT(day, media_id) DO UPDATE SET \
                bytes_served = bytes_served + excluded.bytes_served",
        )
        .bind(&day)
        .bind(&key.account_id)
        .bind(&key.media_id)
        .bind(bytes)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}
