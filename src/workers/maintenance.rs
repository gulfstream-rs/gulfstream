use std::{future::Future, time::Duration};

use jiff::Timestamp;
use tokio::time::MissedTickBehavior;

use crate::{
    application::{ads, delivery},
    error::AppError,
    state::AppState,
    util::time::{format_timestamp, shift_days, shift_seconds, today},
};

const SECONDS_PER_DAY: i64 = 86_400;

/// Runs periodic cleanup and write-back until shutdown.
pub async fn run(state: AppState) {
    let config = &state.config;
    let mut sessions = interval(config.browser_auth.maintenance_interval_seconds);
    let mut retention = interval(config.analytics.maintenance_interval_seconds);
    let mut delivery = interval(config.analytics.flush_interval_seconds);
    let mut geolocation = interval(config.geolocation.reload_interval_seconds);
    loop {
        tokio::select! {
            () = state.cancellation.cancelled() => return,
            _ = sessions.tick() => {
                report("browser session cleanup", state.auth.purge_expired_browser_sessions()).await;
            }
            _ = retention.tick() => {
                report("analytics retention", clean_analytics(&state)).await;
                report("ad impression retention", ads::purge(&state)).await;
            }
            _ = delivery.tick() => {
                report("served byte write-back", delivery::flush(&state)).await;
            }
            _ = geolocation.tick() => {
                let source = state.geolocation.clone();
                report("geolocation reload", async move {
                    tokio::task::spawn_blocking(move || source.reload_if_changed())
                        .await
                        .map_err(AppError::internal)?
                        .map_err(AppError::internal)
                })
                .await;
            }
        }
    }
}

fn interval(seconds: u64) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(Duration::from_secs(seconds));
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    interval
}

async fn report<T>(task: &str, work: impl Future<Output = Result<T, AppError>>) {
    if let Err(error) = work.await {
        tracing::error!(?error, task, "maintenance failed");
    }
}

async fn clean_analytics(state: &AppState) -> Result<(), AppError> {
    let config = &state.config.analytics;
    for (days, statement) in [
        (
            config.raw_event_retention_days,
            "DELETE FROM analytics_events WHERE occurred_at < ?",
        ),
        (
            config.playback_session_retention_days,
            "DELETE FROM playback_sessions WHERE last_event_at < ?",
        ),
    ] {
        if days == 0 {
            continue;
        }
        let seconds = i64::try_from(days)
            .unwrap_or(i64::MAX)
            .saturating_mul(SECONDS_PER_DAY);
        sqlx::query(statement)
            .bind(format_timestamp(shift_seconds(Timestamp::now(), -seconds)))
            .execute(&state.pool)
            .await?;
    }
    // Qualified-view de-duplication only needs the current day; one extra day
    // covers events around midnight UTC.
    if let Some(cutoff) = shift_days(today(), -2) {
        sqlx::query("DELETE FROM daily_qualified_viewers WHERE day < ?")
            .bind(cutoff.to_string())
            .execute(&state.pool)
            .await?;
    }
    Ok(())
}
