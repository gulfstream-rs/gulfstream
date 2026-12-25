//! Revenue-share program: enrollment, earnings, balances and payouts.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, Row, Sqlite, Transaction, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    application::{
        accounts::normalized_required,
        analytics::{ReportingRange, fill_days},
        campaigns::totals_from_row,
        page::Page,
    },
    config::MonetizationConfig,
    domain::{
        account::AuthenticatedAccount,
        ads::{AdBreakdownEntry, AdPoint, AdTotals},
        monetization::{Adjustment, Balance, MonetizationStatus, Payout, PayoutStatus},
    },
    error::AppError,
    state::AppState,
    util::time::{format_timestamp, now_text, shift_days, today},
};

const MAXIMUM_PAYOUT_DETAILS_BYTES: usize = 1000;

#[derive(Debug, Serialize)]
pub struct Program {
    pub currency: String,
    pub terms_url: Option<String>,
    pub hold_days: i64,
    pub minimum_payout_micros: i64,
    pub payout_methods: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct PayoutDestination {
    pub method: String,
    pub details: String,
}

#[derive(Debug, Serialize)]
pub struct MonetizationProfile {
    pub status: String,
    /// Publisher share in basis points (5500 = 55 %).
    pub revenue_share_bps: i64,
    pub payout_destination: Option<PayoutDestination>,
    pub balance: Balance,
    pub program: Program,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Application {
    pub accept_terms: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePayoutDestination {
    pub method: String,
    pub details: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestPayout {
    /// Omit to withdraw everything available.
    pub amount_micros: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdDimension {
    Media,
    Campaign,
    Country,
    Account,
}

#[derive(Debug, Serialize)]
pub struct AdReport {
    pub from: String,
    pub to: String,
    pub currency: String,
    pub totals: AdTotals,
    pub points: Vec<AdPoint>,
}

pub async fn profile(state: &AppState, account_id: &str) -> Result<MonetizationProfile, AppError> {
    let settings = enabled(state)?;
    let row = sqlx::query(
        "SELECT monetization_status, revenue_share_bps, payout_method, payout_details \
         FROM accounts WHERE id = ?",
    )
    .bind(account_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("account not found".to_owned()))?;
    let destination = row
        .get::<Option<String>, _>("payout_method")
        .zip(row.get::<Option<String>, _>("payout_details"))
        .map(|(method, details)| PayoutDestination { method, details });
    let mut connection = state.pool.begin().await?;
    let balance = balance(&mut connection, account_id, settings.hold_days).await?;
    Ok(MonetizationProfile {
        status: row.get("monetization_status"),
        revenue_share_bps: row
            .get::<Option<i64>, _>("revenue_share_bps")
            .unwrap_or_else(|| i64::from(settings.default_revenue_share_bps)),
        payout_destination: destination,
        balance,
        program: Program {
            currency: settings.currency.clone(),
            terms_url: settings.terms_url.clone(),
            hold_days: settings.hold_days,
            minimum_payout_micros: settings.minimum_payout_micros,
            payout_methods: settings.payout_methods.clone(),
        },
    })
}

/// Applies for the program. Repeating an application changes nothing.
pub async fn apply(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: Application,
) -> Result<MonetizationProfile, AppError> {
    let settings = enabled(state)?;
    if !request.accept_terms {
        return Err(AppError::BadRequest(
            "accept_terms must be true to join the program".to_owned(),
        ));
    }
    let status = if settings.auto_approve {
        MonetizationStatus::Approved
    } else {
        MonetizationStatus::Pending
    };
    let updated = sqlx::query(
        "UPDATE accounts SET monetization_status = ?1, terms_accepted_at = ?2, updated_at = ?2 \
         WHERE id = ?3 AND monetization_status = 'disabled'",
    )
    .bind(status.as_str())
    .bind(now_text())
    .bind(&authenticated.account_id)
    .execute(&state.pool)
    .await?;
    let profile = profile(state, &authenticated.account_id).await?;
    if updated.rows_affected() == 0 && profile.status == MonetizationStatus::Rejected.as_str() {
        return Err(AppError::Conflict(
            "this application was declined; contact the site operator".to_owned(),
        ));
    }
    Ok(profile)
}

pub async fn update_destination(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: UpdatePayoutDestination,
) -> Result<MonetizationProfile, AppError> {
    let settings = enabled(state)?;
    if !settings.payout_methods.contains(&request.method) {
        return Err(AppError::BadRequest(format!(
            "method must be one of: {}",
            settings.payout_methods.join(", ")
        )));
    }
    let details = normalized_required(&request.details, "details", MAXIMUM_PAYOUT_DETAILS_BYTES)?;
    sqlx::query(
        "UPDATE accounts SET payout_method = ?, payout_details = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&request.method)
    .bind(details)
    .bind(now_text())
    .bind(&authenticated.account_id)
    .execute(&state.pool)
    .await?;
    profile(state, &authenticated.account_id).await
}

/// Reserves money for a payout, which an administrator then transfers.
pub async fn request_payout(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: RequestPayout,
) -> Result<Payout, AppError> {
    let settings = enabled(state)?;
    let account_id = &authenticated.account_id;
    // The write lock covers the balance check and the reservation.
    let mut transaction = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let account = sqlx::query(
        "SELECT monetization_status, payout_method, payout_details, \
                EXISTS(SELECT 1 FROM payouts \
                       WHERE account_id = accounts.id AND status = 'requested') AS open \
         FROM accounts WHERE id = ?",
    )
    .bind(account_id)
    .fetch_one(&mut *transaction)
    .await?;
    if account.get::<String, _>("monetization_status") != MonetizationStatus::Approved.as_str() {
        return Err(AppError::Forbidden(
            "payouts require an approved publisher account".to_owned(),
        ));
    }
    if account.get::<bool, _>("open") {
        return Err(AppError::Conflict(
            "a payout request is already open".to_owned(),
        ));
    }
    let (Some(method), Some(details)) = (
        account.get::<Option<String>, _>("payout_method"),
        account.get::<Option<String>, _>("payout_details"),
    ) else {
        return Err(AppError::Conflict(
            "add a payout method before requesting a payout".to_owned(),
        ));
    };
    let available = balance(&mut transaction, account_id, settings.hold_days)
        .await?
        .available_micros;
    let amount = request.amount_micros.unwrap_or(available);
    if amount < settings.minimum_payout_micros {
        return Err(AppError::Conflict(format!(
            "the minimum payout is {} {}",
            format_amount(settings.minimum_payout_micros),
            settings.currency
        )));
    }
    if amount > available {
        return Err(AppError::Conflict(
            "the amount exceeds the available balance".to_owned(),
        ));
    }
    let id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO payouts \
         (id, account_id, amount_micros, currency, method, details, status, requested_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(account_id)
    .bind(amount)
    .bind(&settings.currency)
    .bind(method)
    .bind(details)
    .bind(PayoutStatus::Requested.as_str())
    .bind(now_text())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    payout(state, &id).await
}

/// Lists payouts of one account or, for administrators, of all accounts.
pub async fn payouts(
    state: &AppState,
    account_id: Option<&str>,
    status: Option<PayoutStatus>,
    page: u32,
    page_size: u32,
    offset: i64,
) -> Result<Page<Payout>, AppError> {
    enabled(state)?;
    let status = status.map(PayoutStatus::as_str);
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payouts \
         WHERE (?1 IS NULL OR account_id = ?1) AND (?2 IS NULL OR status = ?2)",
    )
    .bind(account_id)
    .bind(status)
    .fetch_one(&state.pool)
    .await?;
    let rows = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_PAYOUT} \
         WHERE (?1 IS NULL OR payouts.account_id = ?1) AND (?2 IS NULL OR payouts.status = ?2) \
         ORDER BY payouts.requested_at DESC, payouts.id LIMIT ?3 OFFSET ?4"
    )))
    .bind(account_id)
    .bind(status)
    .bind(page_size)
    .bind(offset)
    .fetch_all(&state.pool)
    .await?;
    Ok(Page::new(
        rows.iter().map(payout_from_row).collect(),
        page,
        page_size,
        total,
    ))
}

const SELECT_PAYOUT: &str = "SELECT payouts.*, accounts.email AS account_email \
     FROM payouts JOIN accounts ON accounts.id = payouts.account_id";

pub async fn payout(state: &AppState, payout_id: &str) -> Result<Payout, AppError> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_PAYOUT} WHERE payouts.id = ?"
    )))
    .bind(payout_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("payout not found".to_owned()))?;
    Ok(payout_from_row(&row))
}

fn payout_from_row(row: &SqliteRow) -> Payout {
    Payout {
        id: row.get("id"),
        account_id: row.get("account_id"),
        account_email: row.get("account_email"),
        amount_micros: row.get("amount_micros"),
        currency: row.get("currency"),
        method: row.get("method"),
        details: row.get("details"),
        status: row.get("status"),
        reference: row.get("reference"),
        note: row.get("note"),
        requested_at: row.get("requested_at"),
        resolved_at: row.get("resolved_at"),
    }
}

pub async fn adjustments(state: &AppState, account_id: &str) -> Result<Vec<Adjustment>, AppError> {
    let rows = sqlx::query(
        "SELECT id, amount_micros, reason, created_at FROM account_adjustments \
         WHERE account_id = ? ORDER BY created_at DESC, id",
    )
    .bind(account_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Adjustment {
            id: row.get("id"),
            amount_micros: row.get("amount_micros"),
            reason: row.get("reason"),
            created_at: row.get("created_at"),
        })
        .collect())
}

/// Derives a balance from the accounting records; no running total is stored
/// that could drift from them.
pub async fn balance(
    transaction: &mut Transaction<'_, Sqlite>,
    account_id: &str,
    hold_days: i64,
) -> Result<Balance, AppError> {
    // Earnings of the last `hold_days` days are pending.
    let matured_before = shift_days(today(), 1 - hold_days).unwrap_or_else(today);
    let row = sqlx::query(
        "SELECT \
            (SELECT COALESCE(SUM(publisher_micros), 0) FROM daily_ad_stats \
             WHERE account_id = ?1) AS earned, \
            (SELECT COALESCE(SUM(publisher_micros), 0) FROM daily_ad_stats \
             WHERE account_id = ?1 AND day >= ?2) AS pending, \
            (SELECT COALESCE(SUM(amount_micros), 0) FROM account_adjustments \
             WHERE account_id = ?1) AS adjustments, \
            (SELECT COALESCE(SUM(amount_micros), 0) FROM payouts \
             WHERE account_id = ?1 AND status = 'paid') AS paid, \
            (SELECT COALESCE(SUM(amount_micros), 0) FROM payouts \
             WHERE account_id = ?1 AND status = 'requested') AS requested",
    )
    .bind(account_id)
    .bind(matured_before.to_string())
    .fetch_one(&mut **transaction)
    .await?;
    let earned: i64 = row.get("earned");
    let pending = if hold_days == 0 {
        0
    } else {
        row.get("pending")
    };
    let adjustments: i64 = row.get("adjustments");
    let paid: i64 = row.get("paid");
    let requested: i64 = row.get("requested");
    Ok(Balance {
        earned_micros: earned,
        adjustments_micros: adjustments,
        paid_micros: paid,
        requested_micros: requested,
        pending_micros: pending,
        available_micros: earned - pending + adjustments - paid - requested,
    })
}

/// Daily ad delivery and revenue of an account, or of the whole server.
pub async fn report(
    state: &AppState,
    account_id: Option<&str>,
    range: &ReportingRange,
) -> Result<AdReport, AppError> {
    let settings = enabled(state)?;
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT day, {AD_SUMS} FROM daily_ad_stats \
         WHERE (?1 IS NULL OR account_id = ?1) AND day BETWEEN ?2 AND ?3 \
           AND (?4 IS NULL OR media_id = ?4) \
         GROUP BY day"
    )))
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(range.media_id.as_deref())
    .fetch_all(&state.pool)
    .await?;
    let mut totals = AdTotals::default();
    let mut days = BTreeMap::new();
    for row in &rows {
        let day = totals_from_row(row);
        totals.starts += day.starts;
        totals.impressions += day.impressions;
        totals.completes += day.completes;
        totals.skips += day.skips;
        totals.clicks += day.clicks;
        totals.errors += day.errors;
        totals.gross_micros += day.gross_micros;
        totals.publisher_micros += day.publisher_micros;
        days.insert(row.get::<String, _>("day"), day);
    }
    Ok(AdReport {
        from: range.from.to_string(),
        to: range.to.to_string(),
        currency: settings.currency.clone(),
        totals,
        points: fill_days(range, days)
            .into_iter()
            .map(|(day, totals)| AdPoint { day, totals })
            .collect(),
    })
}

const AD_SUMS: &str = "SUM(starts) AS starts, SUM(impressions) AS impressions, \
     SUM(completes) AS completes, SUM(skips) AS skips, SUM(clicks) AS clicks, \
     SUM(errors) AS errors, SUM(gross_micros) AS gross_micros, \
     SUM(publisher_micros) AS publisher_micros";

/// Ad delivery by one attribute, highest revenue first.
pub async fn ad_breakdown(
    state: &AppState,
    account_id: Option<&str>,
    range: &ReportingRange,
    dimension: AdDimension,
    limit: u32,
) -> Result<Vec<AdBreakdownEntry>, AppError> {
    let (key, label) = match dimension {
        AdDimension::Media => (
            "media_id",
            "(SELECT title FROM media_files WHERE id = daily_ad_stats.media_id)",
        ),
        AdDimension::Campaign => (
            "campaign_id",
            "(SELECT name FROM ad_campaigns WHERE id = daily_ad_stats.campaign_id)",
        ),
        AdDimension::Country => ("country_code", "country_code"),
        AdDimension::Account => (
            "account_id",
            "(SELECT email FROM accounts WHERE id = daily_ad_stats.account_id)",
        ),
    };
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT {key} AS id, {label} AS label, {AD_SUMS} FROM daily_ad_stats \
         WHERE (?1 IS NULL OR account_id = ?1) AND day BETWEEN ?2 AND ?3 \
           AND (?4 IS NULL OR media_id = ?4) \
         GROUP BY {key} \
         ORDER BY SUM(gross_micros) DESC, SUM(impressions) DESC, {key} LIMIT ?5"
    )))
    .bind(account_id)
    .bind(range.from.to_string())
    .bind(range.to.to_string())
    .bind(range.media_id.as_deref())
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .iter()
        .map(|row| AdBreakdownEntry {
            id: row.get("id"),
            label: row.get("label"),
            totals: totals_from_row(row),
        })
        .collect())
}

/// Settings of the program, or `404` when it is switched off.
pub fn enabled(state: &AppState) -> Result<&MonetizationConfig, AppError> {
    let settings = &state.config.monetization;
    if settings.enabled {
        Ok(settings)
    } else {
        Err(AppError::NotFound(
            "monetization is disabled on this server".to_owned(),
        ))
    }
}

/// Formats micros with two decimals for messages.
fn format_amount(micros: i64) -> String {
    let cents = micros / 10_000;
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// Settles an open payout request.
pub async fn resolve_payout(
    state: &AppState,
    administrator: &AuthenticatedAccount,
    payout_id: &str,
    status: PayoutStatus,
    reference: Option<String>,
    note: Option<String>,
) -> Result<Payout, AppError> {
    enabled(state)?;
    let updated = sqlx::query(
        "UPDATE payouts SET status = ?, reference = ?, note = ?, resolved_at = ?, \
                resolved_by = ? \
         WHERE id = ? AND status = 'requested'",
    )
    .bind(status.as_str())
    .bind(reference)
    .bind(note)
    .bind(format_timestamp(Timestamp::now()))
    .bind(&administrator.account_id)
    .bind(payout_id)
    .execute(&state.pool)
    .await?;
    let payout = payout(state, payout_id).await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::Conflict(format!(
            "this payout is already {}",
            payout.status
        )));
    }
    tracing::info!(
        %payout_id,
        status = %payout.status,
        administrator = %administrator.account_id,
        "payout resolved"
    );
    Ok(payout)
}

#[cfg(test)]
mod tests {
    use super::format_amount;

    #[test]
    fn amounts_are_formatted_with_cents() {
        assert_eq!(format_amount(50_000_000), "50.00");
        assert_eq!(format_amount(1_239_999), "1.23");
    }
}
