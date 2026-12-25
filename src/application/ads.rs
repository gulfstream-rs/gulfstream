//! Ad decisions and billing.
//!
//! The server decides which ad runs, and an impression is billed only when
//! the ad stayed on screen for the configured time by the server's clock.
//! Every transition is recorded once, so replayed events change nothing.

use jiff::Timestamp;
use serde::Serialize;
use sqlx::{Row, Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    application::campaigns::from_json,
    auth::keyed_hash,
    domain::{
        ads::{AdEventKind, AdPlacement, CampaignKind},
        analytics::DeviceClass,
        media::Visibility,
        monetization::MonetizationStatus,
    },
    error::AppError,
    infrastructure::protection::ClientKey,
    state::AppState,
    util::time::{day_of, format_timestamp, parse_timestamp, shift_seconds},
};

const BASIS_POINTS: i64 = 10_000;
const IMPRESSIONS_PER_CPM: i64 = 1000;

/// Ad selected for one break, as consumed by the player.
#[derive(Debug, Serialize)]
pub struct AdDecision {
    pub impression_id: String,
    pub kind: CampaignKind,
    pub placement: AdPlacement,
    pub advertiser: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creative_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click_url: Option<String>,
    /// Tag with its cache-busting and page macros already filled in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vast_url: Option<String>,
    pub skip_after_seconds: Option<i64>,
    /// Where the player reports the events of this impression.
    pub event_url: String,
}

/// Attributes of a playback session that decide which ads qualify.
struct Audience {
    account_id: String,
    media_id: String,
    viewer_hash: String,
    country_code: String,
    device: DeviceClass,
    share_bps: i64,
}

struct Candidate {
    id: String,
    kind: CampaignKind,
    advertiser: String,
    creative_url: Option<String>,
    click_url: Option<String>,
    vast_url: Option<String>,
    skip_after_seconds: Option<i64>,
    cpm_micros: i64,
    weight: u64,
}

/// Selects an ad for a break of a playback session, or `None` when the break
/// should be skipped.
pub async fn decide(
    state: &AppState,
    session_id: &str,
    placement: AdPlacement,
    client: Option<ClientKey>,
) -> Result<Option<AdDecision>, AppError> {
    if !state.config.monetization.enabled {
        return Ok(None);
    }
    let now = Timestamp::now();
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(audience) = eligible_audience(state, &mut transaction, session_id, placement).await?
    else {
        return Ok(None);
    };
    let candidates = candidates(&mut transaction, &audience, placement, now).await?;
    let Some(campaign) = pick(candidates, Uuid::new_v4().as_u128()) else {
        return Ok(None);
    };
    let impression_id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO ad_impressions \
         (id, campaign_id, account_id, media_id, session_id, viewer_hash, network_hash, \
          placement, country_code, cpm_micros, share_bps, requested_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&impression_id)
    .bind(&campaign.id)
    .bind(&audience.account_id)
    .bind(&audience.media_id)
    .bind(session_id)
    .bind(&audience.viewer_hash)
    .bind(network_hash(state, client, now)?)
    .bind(placement.as_str())
    .bind(&audience.country_code)
    .bind(campaign.cpm_micros)
    .bind(audience.share_bps)
    .bind(format_timestamp(now))
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;

    let page_url = format!(
        "{}{}/{}",
        state.config.server.public_base_url, state.config.routes.watch, audience.media_id
    );
    let signature = state.auth.sign_impression(&impression_id)?;
    Ok(Some(AdDecision {
        event_url: format!(
            "{}/ads/{impression_id}/events?signature={signature}",
            state.config.routes.api
        ),
        vast_url: campaign
            .vast_url
            .map(|url| fill_macros(&url, &impression_id, &page_url, now)),
        impression_id,
        kind: campaign.kind,
        placement,
        advertiser: campaign.advertiser,
        creative_url: campaign.creative_url,
        click_url: campaign.click_url,
        skip_after_seconds: campaign.skip_after_seconds,
    }))
}

async fn eligible_audience(
    state: &AppState,
    transaction: &mut Transaction<'_, Sqlite>,
    session_id: &str,
    placement: AdPlacement,
) -> Result<Option<Audience>, AppError> {
    let settings = &state.config.monetization;
    let row = sqlx::query(
        "SELECT sessions.account_id, sessions.media_id, sessions.viewer_hash, \
                sessions.country_code, sessions.device, sessions.watched_ms, \
                media.visibility, media.ads_enabled, media.duration_ms, \
                accounts.monetization_status, accounts.revenue_share_bps, accounts.status, \
                (SELECT COUNT(*) FROM ad_impressions \
                 WHERE session_id = sessions.id AND placement = ?) AS served \
         FROM playback_sessions AS sessions \
         JOIN media_files AS media ON media.id = sessions.media_id \
         JOIN accounts ON accounts.id = sessions.account_id \
         WHERE sessions.id = ? AND media.deleted_at IS NULL",
    )
    .bind(placement.as_str())
    .bind(session_id)
    .fetch_optional(&mut **transaction)
    .await?
    .ok_or_else(|| AppError::NotFound("playback session not found".to_owned()))?;

    let enrolled =
        row.get::<String, _>("monetization_status") == MonetizationStatus::Approved.as_str();
    let long_enough = row
        .get::<Option<i64>, _>("duration_ms")
        .is_none_or(|duration| duration / 1000 >= as_i64(settings.minimum_media_seconds));
    if row.get::<String, _>("status") != "active"
        || row.get::<String, _>("visibility") == Visibility::Private.as_str()
        || !row.get::<bool, _>("ads_enabled")
        || !long_enough
        || !(enrolled || settings.serve_on_unenrolled_accounts)
    {
        return Ok(None);
    }
    let served: i64 = row.get("served");
    let allowed = match placement {
        AdPlacement::PreRoll => 1,
        AdPlacement::MidRoll if settings.mid_roll_interval_seconds == 0 => 0,
        AdPlacement::MidRoll => {
            // The server learns about watch time with up to one heartbeat of
            // delay.
            let watched_ms = row
                .get::<i64, _>("watched_ms")
                .saturating_add(state.config.analytics.maximum_heartbeat_delta_ms);
            watched_ms / 1000 / as_i64(settings.mid_roll_interval_seconds)
        }
    };
    if served >= allowed {
        return Ok(None);
    }
    let share_bps = if enrolled {
        row.get::<Option<i64>, _>("revenue_share_bps")
            .unwrap_or_else(|| i64::from(settings.default_revenue_share_bps))
    } else {
        0
    };
    Ok(Some(Audience {
        account_id: row.get("account_id"),
        media_id: row.get("media_id"),
        viewer_hash: row.get("viewer_hash"),
        country_code: row.get("country_code"),
        device: row
            .get::<String, _>("device")
            .parse()
            .unwrap_or(DeviceClass::Unknown),
        share_bps,
    }))
}

async fn candidates(
    transaction: &mut Transaction<'_, Sqlite>,
    audience: &Audience,
    placement: AdPlacement,
    now: Timestamp,
) -> Result<Vec<Candidate>, AppError> {
    let day = day_of(now).to_string();
    let rows = sqlx::query(
        "SELECT campaigns.* FROM ad_campaigns AS campaigns \
         WHERE campaigns.status = 'active' \
           AND (campaigns.starts_at IS NULL OR campaigns.starts_at <= ?1) \
           AND (campaigns.ends_at IS NULL OR campaigns.ends_at > ?1) \
           AND (campaigns.budget_micros IS NULL \
                OR campaigns.spent_micros + campaigns.cpm_micros / 1000 <= campaigns.budget_micros) \
           AND (campaigns.daily_budget_micros IS NULL \
                OR (SELECT COALESCE(SUM(gross_micros), 0) FROM daily_ad_stats \
                    WHERE campaign_id = campaigns.id AND day = ?2) \
                   + campaigns.cpm_micros / 1000 <= campaigns.daily_budget_micros) \
           AND (campaigns.frequency_cap_per_day IS NULL \
                OR (SELECT COUNT(*) FROM ad_impressions \
                    WHERE viewer_hash = ?3 AND requested_at >= ?2 AND campaign_id = campaigns.id \
                      AND started_at IS NOT NULL) < campaigns.frequency_cap_per_day)",
    )
    .bind(format_timestamp(now))
    // A day is a prefix of its timestamps, so it sorts before all of them.
    .bind(&day)
    .bind(&audience.viewer_hash)
    .fetch_all(&mut **transaction)
    .await?;
    let mut candidates = Vec::new();
    for row in &rows {
        let placements: Vec<AdPlacement> = from_json(row, "placements_json")?;
        let countries: Vec<String> = from_json(row, "countries_json")?;
        let devices: Vec<DeviceClass> = from_json(row, "devices_json")?;
        if placements.contains(&placement)
            && (countries.is_empty() || countries.contains(&audience.country_code))
            && (devices.is_empty() || devices.contains(&audience.device))
        {
            candidates.push(candidate_from_row(row)?);
        }
    }
    Ok(candidates)
}

fn candidate_from_row(row: &SqliteRow) -> Result<Candidate, AppError> {
    Ok(Candidate {
        id: row.get("id"),
        kind: row
            .get::<String, _>("kind")
            .parse()
            .map_err(|()| AppError::internal(anyhow::anyhow!("unknown campaign kind")))?,
        advertiser: row.get("advertiser"),
        creative_url: row.get("creative_url"),
        click_url: row.get("click_url"),
        vast_url: row.get("vast_url"),
        skip_after_seconds: row.get("skip_after_seconds"),
        cpm_micros: row.get("cpm_micros"),
        weight: u64::try_from(row.get::<i64, _>("weight")).unwrap_or(1),
    })
}

/// Chooses a campaign with probability proportional to its weight.
fn pick(candidates: Vec<Candidate>, random: u128) -> Option<Candidate> {
    let total: u128 = candidates
        .iter()
        .map(|candidate| u128::from(candidate.weight))
        .sum();
    let mut remaining = random.checked_rem(total)?;
    candidates.into_iter().find(|candidate| {
        let weight = u128::from(candidate.weight);
        if remaining < weight {
            true
        } else {
            remaining -= weight;
            false
        }
    })
}

/// Records an event of an impression and bills it when it becomes viewable.
pub async fn record_event(
    state: &AppState,
    impression_id: &str,
    kind: AdEventKind,
) -> Result<(), AppError> {
    let settings = &state.config.monetization;
    let now = Timestamp::now();
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT * FROM ad_impressions WHERE id = ?")
        .bind(impression_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(|| AppError::NotFound("ad impression not found".to_owned()))?;
    let requested_at = parse_timestamp(&row.get::<String, _>("requested_at"))?;
    if now >= shift_seconds(requested_at, as_i64(settings.impression_ttl_seconds)) {
        return Err(AppError::Conflict("the ad impression expired".to_owned()));
    }
    let started_at = row.get::<Option<String>, _>("started_at");
    let column = match kind {
        AdEventKind::Start => "started_at",
        AdEventKind::Impression => "viewed_at",
        AdEventKind::FirstQuartile => "first_quartile_at",
        AdEventKind::Midpoint => "midpoint_at",
        AdEventKind::ThirdQuartile => "third_quartile_at",
        AdEventKind::Complete => "completed_at",
        AdEventKind::Skip => "skipped_at",
        AdEventKind::Click => "clicked_at",
        AdEventKind::Error => "failed_at",
    };
    if row.get::<Option<String>, _>(column).is_some() {
        return Ok(());
    }
    match (kind, started_at.as_deref()) {
        (AdEventKind::Start | AdEventKind::Error, _) => {}
        (_, None) => {
            return Err(AppError::Conflict("the ad has not started".to_owned()));
        }
        (AdEventKind::Impression, Some(started_at)) => {
            let viewable_at = shift_seconds(
                parse_timestamp(started_at)?,
                as_i64(settings.viewable_seconds),
            );
            if now < viewable_at {
                return Err(AppError::Conflict(
                    "the ad was not on screen long enough".to_owned(),
                ));
            }
        }
        _ => {}
    }
    let (gross_micros, publisher_micros) = if kind == AdEventKind::Impression {
        bill(state, &mut transaction, &row, now).await?
    } else {
        (0, 0)
    };
    // `column` is one of the literals above.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE ad_impressions SET {column} = ?, gross_micros = gross_micros + ?, \
                publisher_micros = publisher_micros + ? WHERE id = ?"
    )))
    .bind(format_timestamp(now))
    .bind(gross_micros)
    .bind(publisher_micros)
    .bind(impression_id)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO daily_ad_stats \
         (day, account_id, media_id, campaign_id, country_code, starts, impressions, completes, \
          skips, clicks, errors, gross_micros, publisher_micros) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(day, media_id, campaign_id, country_code) DO UPDATE SET \
            starts = starts + excluded.starts, \
            impressions = impressions + excluded.impressions, \
            completes = completes + excluded.completes, \
            skips = skips + excluded.skips, \
            clicks = clicks + excluded.clicks, \
            errors = errors + excluded.errors, \
            gross_micros = gross_micros + excluded.gross_micros, \
            publisher_micros = publisher_micros + excluded.publisher_micros",
    )
    .bind(day_of(now).to_string())
    .bind(row.get::<String, _>("account_id"))
    .bind(row.get::<String, _>("media_id"))
    .bind(row.get::<String, _>("campaign_id"))
    .bind(row.get::<String, _>("country_code"))
    .bind(kind == AdEventKind::Start)
    .bind(kind == AdEventKind::Impression)
    .bind(kind == AdEventKind::Complete)
    .bind(kind == AdEventKind::Skip)
    .bind(kind == AdEventKind::Click)
    .bind(kind == AdEventKind::Error)
    .bind(gross_micros)
    .bind(publisher_micros)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Computes the revenue of a viewable impression as `(gross, publisher)` and
/// charges the campaign. Impressions beyond an abuse cap or a budget are
/// counted but free.
async fn bill(
    state: &AppState,
    transaction: &mut Transaction<'_, Sqlite>,
    impression: &SqliteRow,
    now: Timestamp,
) -> Result<(i64, i64), AppError> {
    let settings = &state.config.monetization;
    let gross_micros = impression.get::<i64, _>("cpm_micros") / IMPRESSIONS_PER_CPM;
    let share_bps: i64 = impression.get("share_bps");
    let day = day_of(now).to_string();
    let row = sqlx::query(
        "SELECT \
            (SELECT COUNT(*) FROM ad_impressions \
             WHERE viewer_hash = ? AND requested_at >= ? AND gross_micros > 0) AS by_viewer, \
            (SELECT COUNT(*) FROM ad_impressions \
             WHERE network_hash = ? AND viewed_at >= ? AND gross_micros > 0) AS by_network",
    )
    .bind(impression.get::<String, _>("viewer_hash"))
    .bind(&day)
    .bind(impression.get::<String, _>("network_hash"))
    .bind(&day)
    .fetch_one(&mut **transaction)
    .await?;
    if row.get::<i64, _>("by_viewer") >= settings.maximum_billable_impressions_per_viewer
        || row.get::<i64, _>("by_network") >= settings.maximum_billable_impressions_per_network
    {
        return Ok((0, 0));
    }
    let charged = sqlx::query(
        "UPDATE ad_campaigns SET spent_micros = spent_micros + ?1 \
         WHERE id = ?2 \
           AND (budget_micros IS NULL OR spent_micros + ?1 <= budget_micros) \
           AND (daily_budget_micros IS NULL \
                OR (SELECT COALESCE(SUM(gross_micros), 0) FROM daily_ad_stats \
                    WHERE campaign_id = ?2 AND day = ?3) + ?1 <= daily_budget_micros)",
    )
    .bind(gross_micros)
    .bind(impression.get::<String, _>("campaign_id"))
    .bind(&day)
    .execute(&mut **transaction)
    .await?;
    if charged.rows_affected() == 0 {
        return Ok((0, 0));
    }
    Ok((gross_micros, publisher_share(gross_micros, share_bps)))
}

/// Publisher part of an amount, rounded down.
const fn publisher_share(gross_micros: i64, share_bps: i64) -> i64 {
    gross_micros.saturating_mul(share_bps) / BASIS_POINTS
}

/// Pseudonymous client network that changes every day.
fn network_hash(
    state: &AppState,
    client: Option<ClientKey>,
    now: Timestamp,
) -> Result<String, AppError> {
    let network = client.map_or_else(|| "unknown".to_owned(), |client| client.to_string());
    keyed_hash(
        state.config.analytics.viewer_hash_key.as_bytes(),
        b"network",
        &format!("{}:{network}", day_of(now)),
    )
}

/// Fills the VAST macros that only this server knows.
fn fill_macros(url: &str, impression_id: &str, page_url: &str, now: Timestamp) -> String {
    let encode = crate::util::percent_encode;
    url.replace("[CACHEBUSTING]", &impression_id.replace('-', ""))
        .replace("[TIMESTAMP]", &encode(&format_timestamp(now)))
        .replace("[PAGEURL]", &encode(page_url))
}

/// Removes old individual impressions. Totals stay in `daily_ad_stats`.
pub async fn purge(state: &AppState) -> Result<u64, AppError> {
    let days = state.config.monetization.impression_retention_days;
    if days == 0 {
        return Ok(0);
    }
    let cutoff = shift_seconds(Timestamp::now(), -as_i64(days.saturating_mul(86_400)));
    let result = sqlx::query("DELETE FROM ad_impressions WHERE requested_at < ?")
        .bind(format_timestamp(cutoff))
        .execute(&state.pool)
        .await?;
    Ok(result.rows_affected())
}

fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, weight: u64) -> Candidate {
        Candidate {
            id: id.to_owned(),
            kind: CampaignKind::Direct,
            advertiser: String::new(),
            creative_url: None,
            click_url: None,
            vast_url: None,
            skip_after_seconds: None,
            cpm_micros: 0,
            weight,
        }
    }

    #[test]
    fn campaigns_are_picked_by_weight() {
        let picked = |random| {
            pick(vec![candidate("a", 1), candidate("b", 3)], random).map(|chosen| chosen.id)
        };
        assert_eq!(picked(0).as_deref(), Some("a"));
        for random in 1..4 {
            assert_eq!(picked(random).as_deref(), Some("b"));
        }
        assert_eq!(picked(4).as_deref(), Some("a"));
        assert!(pick(Vec::new(), 7).is_none());
    }

    #[test]
    fn publisher_share_is_rounded_down() {
        assert_eq!(publisher_share(2_000, 5_500), 1_100);
        assert_eq!(publisher_share(3, 5_000), 1);
        assert_eq!(publisher_share(2_000, 0), 0);
        assert_eq!(publisher_share(2_000, 10_000), 2_000);
    }

    #[test]
    fn vast_macros_are_encoded() {
        let now: Timestamp = "2026-01-02T03:04:05Z".parse().expect("timestamp");
        assert_eq!(
            fill_macros(
                "https://ads.test/tag?cb=[CACHEBUSTING]&u=[PAGEURL]&t=[TIMESTAMP]",
                "ab-cd",
                "https://v.test/watch/1",
                now
            ),
            "https://ads.test/tag?cb=abcd&u=https%3A%2F%2Fv.test%2Fwatch%2F1&t=2026-01-02T03%3A04%3A05.000Z"
        );
    }
}
