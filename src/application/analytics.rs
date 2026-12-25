use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    auth::keyed_hash,
    domain::analytics::{
        AnalyticsPoint, AnalyticsTotals, BreakdownDimension, BreakdownEntry, DeviceClass,
        MediaRanking, PlaybackEventKind, PlaybackSurface,
    },
    error::AppError,
    state::AppState,
    util::time::{
        day_of, days_between, format_timestamp, now_text, parse_timestamp, shift_days, today,
    },
};

/// Viewer attributes captured when a session starts.
#[derive(Clone, Debug)]
pub struct SessionContext<'a> {
    pub visitor_identifier: &'a str,
    pub country_code: &'a str,
    pub device: DeviceClass,
    pub referrer: &'a str,
    pub surface: PlaybackSurface,
}

/// Inclusive range of UTC days, optionally limited to one media item.
#[derive(Clone, Debug)]
pub struct ReportingRange {
    pub from: Date,
    pub to: Date,
    pub media_id: Option<String>,
}

pub async fn start_session(
    state: &AppState,
    account_id: &str,
    media_id: &str,
    context: &SessionContext<'_>,
) -> Result<String, AppError> {
    let session_id = Uuid::new_v4().to_string();
    let viewer_hash = keyed_hash(
        state.config.analytics.viewer_hash_key.as_bytes(),
        b"viewer",
        context.visitor_identifier,
    )?;
    let timestamp = now_text();
    sqlx::query(
        "INSERT INTO playback_sessions \
         (id, media_id, account_id, viewer_hash, started_at, last_event_at, \
          country_code, device, referrer, surface) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&session_id)
    .bind(media_id)
    .bind(account_id)
    .bind(viewer_hash)
    .bind(&timestamp)
    .bind(&timestamp)
    .bind(context.country_code)
    .bind(context.device.as_str())
    .bind(context.referrer)
    .bind(context.surface.as_str())
    .execute(&state.pool)
    .await?;
    Ok(session_id)
}

pub async fn record_playback_event(
    state: &AppState,
    session_id: &str,
    kind: PlaybackEventKind,
    position_ms: i64,
    watched_delta_ms: i64,
) -> Result<(), AppError> {
    if !state.config.analytics.enabled {
        return Ok(());
    }
    if position_ms < 0 || watched_delta_ms < 0 {
        return Err(AppError::BadRequest(
            "playback positions and deltas cannot be negative".to_owned(),
        ));
    }
    let now = Timestamp::now();
    let timestamp = format_timestamp(now);
    let day = day_of(now).to_string();
    // The write lock serializes events of a session, so transitions such as
    // the first play are counted once.
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query(
        "SELECT sessions.account_id, sessions.media_id, sessions.viewer_hash, \
                sessions.last_event_at, sessions.last_position_ms, sessions.watched_ms, \
                sessions.play_started_at, sessions.completed_at, sessions.qualified_at, \
                sessions.country_code, sessions.device, sessions.referrer, sessions.surface, \
                media.duration_ms \
         FROM playback_sessions AS sessions \
         JOIN media_files AS media ON media.id = sessions.media_id \
         WHERE sessions.id = ?",
    )
    .bind(session_id)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(|| AppError::NotFound("playback session not found".to_owned()))?;
    let account_id: String = row.get("account_id");
    let media_id: String = row.get("media_id");
    let viewer_hash: String = row.get("viewer_hash");
    let duration_ms: Option<i64> = row.get("duration_ms");
    let is_set = |column: &str| row.get::<Option<String>, _>(column).is_some();

    let elapsed_ms = i64::try_from(
        now.duration_since(parse_timestamp(&row.get::<String, _>("last_event_at"))?)
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
    .max(0);
    let progressed_ms = position_ms
        .saturating_sub(row.get::<i64, _>("last_position_ms"))
        .max(0);
    // Watch time grows no faster than real time and playback progress.
    let delta = if matches!(
        kind,
        PlaybackEventKind::Heartbeat | PlaybackEventKind::Pause | PlaybackEventKind::Ended
    ) {
        watched_delta_ms
            .min(state.config.analytics.maximum_heartbeat_delta_ms)
            .min(elapsed_ms)
            .min(progressed_ms)
    } else {
        0
    };
    let watched_ms = row.get::<i64, _>("watched_ms").saturating_add(delta);
    let first_play = kind == PlaybackEventKind::Play && !is_set("play_started_at");
    let played = first_play || is_set("play_started_at");
    let completed = kind == PlaybackEventKind::Ended
        && played
        && !is_set("completed_at")
        && watched_ms >= completion_threshold_ms(state, duration_ms);
    let qualified = played
        && !is_set("qualified_at")
        && watched_ms >= qualified_threshold_ms(state, duration_ms);
    sqlx::query(
        "UPDATE playback_sessions SET last_event_at = ?, last_position_ms = ?, watched_ms = ?, \
                play_started_at = CASE WHEN ? THEN ? ELSE play_started_at END, \
                completed_at = CASE WHEN ? THEN ? ELSE completed_at END, \
                qualified_at = CASE WHEN ? THEN ? ELSE qualified_at END \
         WHERE id = ?",
    )
    .bind(&timestamp)
    .bind(position_ms)
    .bind(watched_ms)
    .bind(first_play)
    .bind(&timestamp)
    .bind(completed)
    .bind(&timestamp)
    .bind(qualified)
    .bind(&timestamp)
    .bind(session_id)
    .execute(&mut *transaction)
    .await?;

    // Only the first qualified session per viewer, media and day counts.
    let counted_qualified = qualified
        && sqlx::query(
            "INSERT OR IGNORE INTO daily_qualified_viewers (day, media_id, viewer_hash) \
             VALUES (?, ?, ?)",
        )
        .bind(&day)
        .bind(&media_id)
        .bind(&viewer_hash)
        .execute(&mut *transaction)
        .await?
        .rows_affected()
            == 1;
    let new_viewer = first_play
        && sqlx::query(
            "INSERT OR IGNORE INTO daily_viewers (day, account_id, media_id, viewer_hash) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(&day)
        .bind(&account_id)
        .bind(&media_id)
        .bind(&viewer_hash)
        .execute(&mut *transaction)
        .await?
        .rows_affected()
            == 1;
    let event_kinds: &[&str] = if first_play {
        &["view", kind.as_str()]
    } else {
        &[kind.as_str()]
    };
    for event_kind in event_kinds {
        sqlx::query(
            "INSERT INTO analytics_events \
             (account_id, media_id, session_id, kind, position_ms, watched_delta_ms, occurred_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&account_id)
        .bind(&media_id)
        .bind(session_id)
        .bind(event_kind)
        .bind(position_ms)
        .bind(delta)
        .bind(&timestamp)
        .execute(&mut *transaction)
        .await?;
    }
    if first_play || completed || counted_qualified || delta > 0 {
        sqlx::query(
            "INSERT INTO daily_stats \
             (day, account_id, media_id, views, play_starts, unique_viewers, completed_views, \
              watch_time_ms, qualified_views) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(day, media_id) DO UPDATE SET \
                views = views + excluded.views, \
                play_starts = play_starts + excluded.play_starts, \
                unique_viewers = unique_viewers + excluded.unique_viewers, \
                completed_views = completed_views + excluded.completed_views, \
                watch_time_ms = watch_time_ms + excluded.watch_time_ms, \
                qualified_views = qualified_views + excluded.qualified_views",
        )
        .bind(&day)
        .bind(&account_id)
        .bind(&media_id)
        .bind(i64::from(first_play))
        .bind(i64::from(first_play))
        .bind(i64::from(new_viewer))
        .bind(i64::from(completed))
        .bind(delta)
        .bind(i64::from(counted_qualified))
        .execute(&mut *transaction)
        .await?;
        for dimension in BreakdownDimension::ALL {
            let column = match dimension {
                BreakdownDimension::Country => "country_code",
                BreakdownDimension::Device => "device",
                BreakdownDimension::Referrer => "referrer",
                BreakdownDimension::Surface => "surface",
            };
            sqlx::query(
                "INSERT INTO daily_breakdown_stats \
                 (day, account_id, media_id, dimension, value, views, qualified_views, \
                  watch_time_ms) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(day, media_id, dimension, value) DO UPDATE SET \
                    views = views + excluded.views, \
                    qualified_views = qualified_views + excluded.qualified_views, \
                    watch_time_ms = watch_time_ms + excluded.watch_time_ms",
            )
            .bind(&day)
            .bind(&account_id)
            .bind(&media_id)
            .bind(dimension.as_str())
            .bind(row.get::<String, _>(column))
            .bind(i64::from(first_play))
            .bind(i64::from(counted_qualified))
            .bind(delta)
            .execute(&mut *transaction)
            .await?;
        }
    }
    transaction.commit().await?;
    Ok(())
}

pub fn reporting_range(
    state: &AppState,
    from: Option<Date>,
    to: Option<Date>,
    media_id: Option<String>,
) -> Result<ReportingRange, AppError> {
    let limits = &state.config.analytics;
    let to = to.unwrap_or_else(today);
    let from = match from {
        Some(from) => from,
        None => shift_days(to, 1 - limits.default_reporting_days)
            .ok_or_else(|| AppError::BadRequest("to is out of range".to_owned()))?,
    };
    if from > to {
        return Err(AppError::BadRequest("from must not be after to".to_owned()));
    }
    if days_between(from, to) >= limits.maximum_reporting_days {
        return Err(AppError::BadRequest(format!(
            "reporting range cannot exceed {} days",
            limits.maximum_reporting_days
        )));
    }
    Ok(ReportingRange { from, to, media_id })
}

/// Totals of one account, or of the whole server without `account_id`.
pub async fn totals(
    state: &AppState,
    account_id: Option<&str>,
    range: &ReportingRange,
) -> Result<AnalyticsTotals, AppError> {
    let row = sqlx::query(
        "SELECT \
            COALESCE(SUM(views), 0) AS views, \
            (SELECT COUNT(DISTINCT viewer_hash) FROM daily_viewers \
             WHERE (?1 IS NULL OR account_id = ?1) AND day BETWEEN ?2 AND ?3 \
               AND (?4 IS NULL OR media_id = ?4)) AS unique_viewers, \
            COALESCE(SUM(play_starts), 0) AS play_starts, \
            COALESCE(SUM(completed_views), 0) AS completed_views, \
            COALESCE(SUM(watch_time_ms), 0) AS watch_time_ms, \
            COALESCE(SUM(bytes_served), 0) AS bytes_served, \
            COALESCE(SUM(qualified_views), 0) AS qualified_views \
         FROM daily_stats \
         WHERE (?1 IS NULL OR account_id = ?1) AND day BETWEEN ?2 AND ?3 \
           AND (?4 IS NULL OR media_id = ?4)",
    )
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(range.media_id.as_deref())
    .fetch_one(&state.pool)
    .await?;
    Ok(totals_from_row(&row))
}

/// Views, qualified views and watch time by one attribute, most viewed first.
pub async fn breakdown(
    state: &AppState,
    account_id: Option<&str>,
    range: &ReportingRange,
    dimension: BreakdownDimension,
    limit: u32,
) -> Result<Vec<BreakdownEntry>, AppError> {
    let rows = sqlx::query(
        "SELECT value, SUM(views) AS views, SUM(qualified_views) AS qualified_views, \
                SUM(watch_time_ms) AS watch_time_ms \
         FROM daily_breakdown_stats \
         WHERE dimension = ?5 AND (?1 IS NULL OR account_id = ?1) AND day BETWEEN ?2 AND ?3 \
           AND (?4 IS NULL OR media_id = ?4) \
         GROUP BY value \
         ORDER BY SUM(views) DESC, SUM(watch_time_ms) DESC, value ASC LIMIT ?6",
    )
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(range.media_id.as_deref())
    .bind(dimension.as_str())
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| BreakdownEntry {
            value: row.get("value"),
            views: row.get("views"),
            qualified_views: row.get("qualified_views"),
            watch_time_ms: row.get("watch_time_ms"),
        })
        .collect())
}

/// Most viewed media of an account.
pub async fn top_media(
    state: &AppState,
    account_id: &str,
    range: &ReportingRange,
    limit: u32,
) -> Result<Vec<MediaRanking>, AppError> {
    let rows = sqlx::query(
        "SELECT stats.media_id, media.title, SUM(stats.views) AS views, \
                SUM(stats.qualified_views) AS qualified_views, \
                SUM(stats.watch_time_ms) AS watch_time_ms \
         FROM daily_stats AS stats JOIN media_files AS media ON media.id = stats.media_id \
         WHERE stats.account_id = ? AND stats.day BETWEEN ? AND ? AND media.deleted_at IS NULL \
         GROUP BY stats.media_id HAVING SUM(stats.views) > 0 \
         ORDER BY SUM(stats.views) DESC, SUM(stats.watch_time_ms) DESC LIMIT ?",
    )
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MediaRanking {
            media_id: row.get("media_id"),
            title: row.get("title"),
            views: row.get("views"),
            qualified_views: row.get("qualified_views"),
            watch_time_ms: row.get("watch_time_ms"),
        })
        .collect())
}

/// Watch time a session needs before its view qualifies.
fn qualified_threshold_ms(state: &AppState, duration_ms: Option<i64>) -> i64 {
    let analytics = &state.config.analytics;
    let configured =
        i64::try_from(analytics.qualified_view_seconds.saturating_mul(1000)).unwrap_or(i64::MAX);
    fraction_ms(duration_ms, analytics.qualified_view_minimum_fraction)
        .map_or(configured, |fraction| configured.min(fraction.max(1)))
}

/// Watch time a session needs before reaching the end counts as completion,
/// so seeking to the last second does not.
fn completion_threshold_ms(state: &AppState, duration_ms: Option<i64>) -> i64 {
    fraction_ms(
        duration_ms,
        state.config.analytics.completed_view_minimum_fraction,
    )
    .unwrap_or(0)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn fraction_ms(duration_ms: Option<i64>, fraction: f64) -> Option<i64> {
    duration_ms
        .filter(|duration| *duration > 0)
        .map(|duration| (duration as f64 * fraction) as i64)
}

pub async fn time_series(
    state: &AppState,
    account_id: Option<&str>,
    range: &ReportingRange,
) -> Result<Vec<AnalyticsPoint>, AppError> {
    let rows = sqlx::query(
        "SELECT stats.day, \
            SUM(stats.views) AS views, \
            (SELECT COUNT(DISTINCT viewers.viewer_hash) FROM daily_viewers AS viewers \
             WHERE (?1 IS NULL OR viewers.account_id = ?1) AND viewers.day = stats.day \
               AND (?4 IS NULL OR viewers.media_id = ?4)) AS unique_viewers, \
            SUM(stats.play_starts) AS play_starts, \
            SUM(stats.completed_views) AS completed_views, \
            SUM(stats.watch_time_ms) AS watch_time_ms, \
            SUM(stats.bytes_served) AS bytes_served, \
            SUM(stats.qualified_views) AS qualified_views \
         FROM daily_stats AS stats \
         WHERE (?1 IS NULL OR stats.account_id = ?1) AND stats.day BETWEEN ?2 AND ?3 \
           AND (?4 IS NULL OR stats.media_id = ?4) \
         GROUP BY stats.day ORDER BY stats.day ASC",
    )
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(range.media_id.as_deref())
    .fetch_all(&state.pool)
    .await?;
    let points = rows
        .into_iter()
        .map(|row| (row.get::<String, _>("day"), totals_from_row(&row)))
        .collect();
    Ok(fill_days(range, points)
        .into_iter()
        .map(|(day, totals)| AnalyticsPoint { day, totals })
        .collect())
}

fn totals_from_row(row: &sqlx::sqlite::SqliteRow) -> AnalyticsTotals {
    AnalyticsTotals {
        views: row.get("views"),
        unique_viewers: row.get("unique_viewers"),
        play_starts: row.get("play_starts"),
        completed_views: row.get("completed_views"),
        watch_time_ms: row.get("watch_time_ms"),
        bytes_served: row.get("bytes_served"),
        qualified_views: row.get("qualified_views"),
    }
}

/// Returns one entry per day of the range, using defaults for days without
/// activity.
pub fn fill_days<T: Default>(
    range: &ReportingRange,
    mut days: BTreeMap<String, T>,
) -> Vec<(String, T)> {
    (0..=days_between(range.from, range.to))
        .filter_map(|offset| shift_days(range.from, offset))
        .map(|date| {
            let day = date.to_string();
            let value = days.remove(&day).unwrap_or_default();
            (day, value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn days_without_activity_are_filled() {
        let range = ReportingRange {
            from: date(2026, 8, 4),
            to: date(2026, 8, 6),
            media_id: None,
        };
        let points = fill_days(&range, BTreeMap::from([("2026-08-05".to_owned(), 2)]));
        assert_eq!(
            points,
            [
                ("2026-08-04".to_owned(), 0),
                ("2026-08-05".to_owned(), 2),
                ("2026-08-06".to_owned(), 0),
            ]
        );
    }
}
