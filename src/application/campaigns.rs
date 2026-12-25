//! Administration of ad campaigns.

use serde::{Deserialize, de::DeserializeOwned};
use sqlx::{AssertSqlSafe, Row, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    application::{accounts::normalized_required, page::Page},
    domain::{
        ads::{AdPlacement, AdTotals, Campaign, CampaignKind, CampaignStatus},
        analytics::DeviceClass,
    },
    error::AppError,
    infrastructure::geolocation::normalize_country,
    state::AppState,
    util::time::{format_timestamp, now_text},
};

const MAXIMUM_TEXT_BYTES: usize = 200;
const MAXIMUM_URL_BYTES: usize = 4096;
/// One impression costs a thousandth of the CPM; whole micros need a CPM that
/// is a multiple of this.
const IMPRESSIONS_PER_CPM: i64 = 1000;

/// Complete campaign definition; updates replace it as a whole.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignInput {
    pub name: String,
    pub advertiser: String,
    pub kind: CampaignKind,
    pub status: CampaignStatus,
    pub placements: Vec<AdPlacement>,
    pub creative_url: Option<String>,
    pub click_url: Option<String>,
    pub vast_url: Option<String>,
    pub cpm_micros: i64,
    pub budget_micros: Option<i64>,
    pub daily_budget_micros: Option<i64>,
    pub frequency_cap_per_day: Option<i64>,
    pub skip_after_seconds: Option<i64>,
    #[serde(default)]
    pub countries: Vec<String>,
    #[serde(default)]
    pub devices: Vec<DeviceClass>,
    #[serde(default = "default_weight")]
    pub weight: i64,
    pub starts_at: Option<jiff::Timestamp>,
    pub ends_at: Option<jiff::Timestamp>,
}

const fn default_weight() -> i64 {
    1
}

#[derive(Debug)]
pub struct CampaignFilter {
    pub status: Option<CampaignStatus>,
    pub page: u32,
    pub page_size: u32,
    pub offset: i64,
}

const SELECT_CAMPAIGN: &str = "SELECT campaigns.*, \
        COALESCE(SUM(stats.starts), 0) AS starts, \
        COALESCE(SUM(stats.impressions), 0) AS impressions, \
        COALESCE(SUM(stats.completes), 0) AS completes, \
        COALESCE(SUM(stats.skips), 0) AS skips, \
        COALESCE(SUM(stats.clicks), 0) AS clicks, \
        COALESCE(SUM(stats.errors), 0) AS errors, \
        COALESCE(SUM(stats.gross_micros), 0) AS gross_micros, \
        COALESCE(SUM(stats.publisher_micros), 0) AS publisher_micros \
     FROM ad_campaigns AS campaigns \
     LEFT JOIN daily_ad_stats AS stats ON stats.campaign_id = campaigns.id";

pub async fn list(state: &AppState, filter: CampaignFilter) -> Result<Page<Campaign>, AppError> {
    let status = filter.status.map(CampaignStatus::as_str);
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ad_campaigns \
         WHERE status = ?1 OR (?1 IS NULL AND status != 'archived')",
    )
    .bind(status)
    .fetch_one(&state.pool)
    .await?;
    let rows = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_CAMPAIGN} \
         WHERE campaigns.status = ?1 OR (?1 IS NULL AND campaigns.status != 'archived') \
         GROUP BY campaigns.id ORDER BY campaigns.created_at DESC, campaigns.id LIMIT ?2 OFFSET ?3"
    )))
    .bind(status)
    .bind(filter.page_size)
    .bind(filter.offset)
    .fetch_all(&state.pool)
    .await?;
    let items = rows
        .iter()
        .map(campaign_from_row)
        .collect::<Result<_, _>>()?;
    Ok(Page::new(items, filter.page, filter.page_size, total))
}

pub async fn get(state: &AppState, campaign_id: &str) -> Result<Campaign, AppError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_CAMPAIGN} WHERE campaigns.id = ? GROUP BY campaigns.id"
    )))
    .bind(campaign_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(not_found)?;
    campaign_from_row(&row)
}

pub async fn create(state: &AppState, input: CampaignInput) -> Result<Campaign, AppError> {
    let id = Uuid::new_v4().to_string();
    save(state, &id, input, true).await?;
    get(state, &id).await
}

pub async fn replace(
    state: &AppState,
    campaign_id: &str,
    input: CampaignInput,
) -> Result<Campaign, AppError> {
    save(state, campaign_id, input, false).await?;
    get(state, campaign_id).await
}

async fn save(
    state: &AppState,
    id: &str,
    input: CampaignInput,
    create: bool,
) -> Result<(), AppError> {
    let input = validate(input)?;
    let statement = if create {
        "INSERT INTO ad_campaigns \
         (id, name, advertiser, kind, status, placements_json, countries_json, devices_json, \
          creative_url, click_url, vast_url, cpm_micros, budget_micros, daily_budget_micros, \
          frequency_cap_per_day, skip_after_seconds, weight, starts_at, ends_at, created_at, \
          updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
                 ?18, ?19, ?20, ?20)"
    } else {
        "UPDATE ad_campaigns SET name = ?2, advertiser = ?3, kind = ?4, status = ?5, \
                placements_json = ?6, countries_json = ?7, devices_json = ?8, creative_url = ?9, \
                click_url = ?10, vast_url = ?11, cpm_micros = ?12, budget_micros = ?13, \
                daily_budget_micros = ?14, frequency_cap_per_day = ?15, skip_after_seconds = ?16, \
                weight = ?17, starts_at = ?18, ends_at = ?19, updated_at = ?20 \
         WHERE id = ?1"
    };
    let result = sqlx::query(statement)
        .bind(id)
        .bind(&input.name)
        .bind(&input.advertiser)
        .bind(input.kind.as_str())
        .bind(input.status.as_str())
        .bind(to_json(&input.placements)?)
        .bind(to_json(&input.countries)?)
        .bind(to_json(&input.devices)?)
        .bind(&input.creative_url)
        .bind(&input.click_url)
        .bind(&input.vast_url)
        .bind(input.cpm_micros)
        .bind(input.budget_micros)
        .bind(input.daily_budget_micros)
        .bind(input.frequency_cap_per_day)
        .bind(input.skip_after_seconds)
        .bind(input.weight)
        .bind(input.starts_at.map(format_timestamp))
        .bind(input.ends_at.map(format_timestamp))
        .bind(now_text())
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(not_found());
    }
    Ok(())
}

fn validate(mut input: CampaignInput) -> Result<CampaignInput, AppError> {
    input.name = normalized_required(&input.name, "name", MAXIMUM_TEXT_BYTES)?;
    input.advertiser = normalized_required(&input.advertiser, "advertiser", MAXIMUM_TEXT_BYTES)?;
    if input.placements.is_empty() {
        return Err(AppError::BadRequest(
            "placements must list at least one placement".to_owned(),
        ));
    }
    match input.kind {
        CampaignKind::Direct => {
            input.vast_url = None;
            if input.creative_url.is_none() {
                return Err(AppError::BadRequest(
                    "creative_url is required for direct campaigns".to_owned(),
                ));
            }
        }
        CampaignKind::Vast => {
            input.creative_url = None;
            input.click_url = None;
            if input.vast_url.is_none() {
                return Err(AppError::BadRequest(
                    "vast_url is required for VAST campaigns".to_owned(),
                ));
            }
        }
    }
    for (value, field) in [
        (&input.creative_url, "creative_url"),
        (&input.click_url, "click_url"),
        (&input.vast_url, "vast_url"),
    ] {
        if let Some(url) = value {
            validate_url(url, field)?;
        }
    }
    if input.cpm_micros < 0 || input.cpm_micros % IMPRESSIONS_PER_CPM != 0 {
        return Err(AppError::BadRequest(format!(
            "cpm_micros must be a non-negative multiple of {IMPRESSIONS_PER_CPM}"
        )));
    }
    for (value, field) in [
        (input.budget_micros, "budget_micros"),
        (input.daily_budget_micros, "daily_budget_micros"),
        (input.frequency_cap_per_day, "frequency_cap_per_day"),
        (Some(input.weight), "weight"),
    ] {
        if value.is_some_and(|value| value <= 0) {
            return Err(AppError::BadRequest(format!("{field} must be positive")));
        }
    }
    if input.skip_after_seconds.is_some_and(|seconds| seconds < 0) {
        return Err(AppError::BadRequest(
            "skip_after_seconds cannot be negative".to_owned(),
        ));
    }
    for country in &mut input.countries {
        *country = normalize_country(country).ok_or_else(|| {
            AppError::BadRequest(format!(
                "{country} is not an ISO 3166-1 alpha-2 country code"
            ))
        })?;
    }
    input.countries.sort_unstable();
    input.countries.dedup();
    if let (Some(starts_at), Some(ends_at)) = (input.starts_at, input.ends_at)
        && starts_at >= ends_at
    {
        return Err(AppError::BadRequest(
            "ends_at must be after starts_at".to_owned(),
        ));
    }
    Ok(input)
}

fn validate_url(value: &str, field: &str) -> Result<(), AppError> {
    let valid = value.len() <= MAXIMUM_URL_BYTES
        && reqwest::Url::parse(value)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some());
    if valid {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!(
            "{field} must be an absolute HTTP or HTTPS URL"
        )))
    }
}

fn campaign_from_row(row: &SqliteRow) -> Result<Campaign, AppError> {
    Ok(Campaign {
        id: row.get("id"),
        name: row.get("name"),
        advertiser: row.get("advertiser"),
        kind: row.get("kind"),
        status: row.get("status"),
        placements: from_json(row, "placements_json")?,
        creative_url: row.get("creative_url"),
        click_url: row.get("click_url"),
        vast_url: row.get("vast_url"),
        cpm_micros: row.get("cpm_micros"),
        budget_micros: row.get("budget_micros"),
        daily_budget_micros: row.get("daily_budget_micros"),
        frequency_cap_per_day: row.get("frequency_cap_per_day"),
        skip_after_seconds: row.get("skip_after_seconds"),
        countries: from_json(row, "countries_json")?,
        devices: from_json(row, "devices_json")?,
        weight: row.get("weight"),
        starts_at: row.get("starts_at"),
        ends_at: row.get("ends_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        delivery: totals_from_row(row),
    })
}

/// Reads the aggregate columns shared by every ad report.
pub fn totals_from_row(row: &SqliteRow) -> AdTotals {
    AdTotals {
        starts: row.get("starts"),
        impressions: row.get("impressions"),
        completes: row.get("completes"),
        skips: row.get("skips"),
        clicks: row.get("clicks"),
        errors: row.get("errors"),
        gross_micros: row.get("gross_micros"),
        publisher_micros: row.get("publisher_micros"),
    }
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(AppError::internal)
}

/// Decodes a JSON column.
pub fn from_json<T: DeserializeOwned>(row: &SqliteRow, column: &str) -> Result<T, AppError> {
    serde_json::from_str(&row.get::<String, _>(column)).map_err(AppError::internal)
}

fn not_found() -> AppError {
    AppError::NotFound("campaign not found".to_owned())
}
