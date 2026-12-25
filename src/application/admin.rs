//! Administration of accounts and server-wide figures.

use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{AssertSqlSafe, Row};
use uuid::Uuid;

use crate::{
    application::{
        accounts::{SELECT_ACCOUNT, account_from_row, normalized_required},
        analytics::{self, ReportingRange},
        media::escape_like_pattern,
        monetization,
        page::Page,
    },
    domain::{
        account::{Account, AccountRole, AccountStatus, AuthenticatedAccount},
        analytics::{AnalyticsPoint, AnalyticsTotals},
        monetization::{Adjustment, Balance, MonetizationStatus},
    },
    error::AppError,
    state::AppState,
    util::time::now_text,
};

const MAXIMUM_REASON_BYTES: usize = 500;

#[derive(Debug, Serialize)]
pub struct Overview {
    pub accounts_total: i64,
    pub accounts_suspended: i64,
    pub applications_pending: i64,
    pub media_total: i64,
    pub media_failed: i64,
    pub jobs_active: i64,
    pub storage_bytes: i64,
    pub payouts_requested: i64,
    pub payouts_requested_micros: i64,
    pub campaigns_active: i64,
    pub from: String,
    pub to: String,
    pub totals: AnalyticsTotals,
    pub points: Vec<AnalyticsPoint>,
}

#[derive(Debug)]
pub struct AccountFilter {
    pub search: Option<String>,
    pub status: Option<AccountStatus>,
    pub role: Option<AccountRole>,
    pub monetization_status: Option<MonetizationStatus>,
    pub page: u32,
    pub page_size: u32,
    pub offset: i64,
}

#[derive(Debug, Serialize)]
pub struct AccountDetails {
    #[serde(flatten)]
    pub account: Account,
    /// Override of the default share; `null` follows the configuration.
    pub revenue_share_bps: Option<i64>,
    pub media_total: i64,
    pub balance: Balance,
    pub adjustments: Vec<Adjustment>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAccountAccess {
    pub status: Option<AccountStatus>,
    pub role: Option<AccountRole>,
    pub storage_quota_bytes: Option<i64>,
    pub monetization_status: Option<MonetizationStatus>,
    /// `null` returns to the configured default; absent keeps the value.
    #[serde(default, deserialize_with = "present")]
    pub revenue_share_bps: Option<Option<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateAdjustment {
    pub amount_micros: i64,
    pub reason: String,
}

/// Distinguishes `null` from an absent field.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub async fn overview(state: &AppState, range: &ReportingRange) -> Result<Overview, AppError> {
    let row = sqlx::query(
        "SELECT \
            (SELECT COUNT(*) FROM accounts) AS accounts_total, \
            (SELECT COUNT(*) FROM accounts WHERE status = 'suspended') AS accounts_suspended, \
            (SELECT COUNT(*) FROM accounts \
             WHERE monetization_status = 'pending') AS applications_pending, \
            (SELECT COUNT(*) FROM media_files WHERE deleted_at IS NULL) AS media_total, \
            (SELECT COUNT(*) FROM media_files \
             WHERE deleted_at IS NULL AND status = 'failed') AS media_failed, \
            (SELECT COUNT(*) FROM media_jobs \
             WHERE status IN ('queued', 'running')) AS jobs_active, \
            (SELECT COALESCE(SUM(storage_bytes), 0) FROM media_files) AS storage_bytes, \
            (SELECT COUNT(*) FROM payouts WHERE status = 'requested') AS payouts_requested, \
            (SELECT COALESCE(SUM(amount_micros), 0) FROM payouts \
             WHERE status = 'requested') AS payouts_requested_micros, \
            (SELECT COUNT(*) FROM ad_campaigns WHERE status = 'active') AS campaigns_active",
    )
    .fetch_one(&state.pool)
    .await?;
    Ok(Overview {
        accounts_total: row.get("accounts_total"),
        accounts_suspended: row.get("accounts_suspended"),
        applications_pending: row.get("applications_pending"),
        media_total: row.get("media_total"),
        media_failed: row.get("media_failed"),
        jobs_active: row.get("jobs_active"),
        storage_bytes: row.get("storage_bytes"),
        payouts_requested: row.get("payouts_requested"),
        payouts_requested_micros: row.get("payouts_requested_micros"),
        campaigns_active: row.get("campaigns_active"),
        from: range.from.to_string(),
        to: range.to.to_string(),
        totals: analytics::totals(state, None, range).await?,
        points: analytics::time_series(state, None, range).await?,
    })
}

pub async fn list_accounts(
    state: &AppState,
    filter: AccountFilter,
) -> Result<Page<Account>, AppError> {
    const CONDITIONS: &str = "(?1 IS NULL OR accounts.email LIKE ?1 ESCAPE '\\' \
             OR accounts.display_name LIKE ?1 ESCAPE '\\') \
         AND (?2 IS NULL OR accounts.status = ?2) \
         AND (?3 IS NULL OR accounts.role = ?3) \
         AND (?4 IS NULL OR accounts.monetization_status = ?4)";
    let search = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("%{}%", escape_like_pattern(value)));
    let status = filter.status.map(AccountStatus::as_str);
    let role = filter.role.map(AccountRole::as_str);
    let monetization = filter.monetization_status.map(MonetizationStatus::as_str);
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM accounts WHERE {CONDITIONS}"
    )))
    .bind(&search)
    .bind(status)
    .bind(role)
    .bind(monetization)
    .fetch_one(&state.pool)
    .await?;
    let rows = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_ACCOUNT} WHERE {CONDITIONS} \
         ORDER BY accounts.created_at DESC, accounts.id LIMIT ?5 OFFSET ?6"
    )))
    .bind(&search)
    .bind(status)
    .bind(role)
    .bind(monetization)
    .bind(filter.page_size)
    .bind(filter.offset)
    .fetch_all(&state.pool)
    .await?;
    Ok(Page::new(
        rows.iter().map(account_from_row).collect(),
        filter.page,
        filter.page_size,
        total,
    ))
}

pub async fn account(state: &AppState, account_id: &str) -> Result<AccountDetails, AppError> {
    let account = crate::application::accounts::get_account(state, account_id).await?;
    let row = sqlx::query(
        "SELECT revenue_share_bps, \
                (SELECT COUNT(*) FROM media_files \
                 WHERE account_id = accounts.id AND deleted_at IS NULL) AS media_total \
         FROM accounts WHERE id = ?",
    )
    .bind(account_id)
    .fetch_one(&state.pool)
    .await?;
    let mut transaction = state.pool.begin().await?;
    let balance = monetization::balance(
        &mut transaction,
        account_id,
        state.config.monetization.hold_days,
    )
    .await?;
    drop(transaction);
    Ok(AccountDetails {
        account,
        revenue_share_bps: row.get("revenue_share_bps"),
        media_total: row.get("media_total"),
        balance,
        adjustments: monetization::adjustments(state, account_id).await?,
    })
}

pub async fn update_account(
    state: &AppState,
    administrator: &AuthenticatedAccount,
    account_id: &str,
    request: UpdateAccountAccess,
) -> Result<AccountDetails, AppError> {
    if account_id == administrator.account_id
        && (request.status.is_some() || request.role.is_some())
    {
        return Err(AppError::Conflict(
            "administrators cannot change their own status or role".to_owned(),
        ));
    }
    if request.storage_quota_bytes.is_some_and(|quota| quota <= 0) {
        return Err(AppError::BadRequest(
            "storage_quota_bytes must be positive".to_owned(),
        ));
    }
    if let Some(Some(share)) = request.revenue_share_bps
        && !(0..=10_000).contains(&share)
    {
        return Err(AppError::BadRequest(
            "revenue_share_bps must be between 0 and 10000".to_owned(),
        ));
    }
    let updated = sqlx::query(
        "UPDATE accounts SET \
            status = COALESCE(?1, status), \
            role = COALESCE(?2, role), \
            storage_quota_bytes = COALESCE(?3, storage_quota_bytes), \
            monetization_status = COALESCE(?4, monetization_status), \
            revenue_share_bps = CASE WHEN ?5 THEN ?6 ELSE revenue_share_bps END, \
            updated_at = ?7 \
         WHERE id = ?8",
    )
    .bind(request.status.map(AccountStatus::as_str))
    .bind(request.role.map(AccountRole::as_str))
    .bind(request.storage_quota_bytes)
    .bind(request.monetization_status.map(MonetizationStatus::as_str))
    .bind(request.revenue_share_bps.is_some())
    .bind(request.revenue_share_bps.flatten())
    .bind(now_text())
    .bind(account_id)
    .execute(&state.pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound("account not found".to_owned()));
    }
    tracing::info!(
        %account_id,
        administrator = %administrator.account_id,
        change = ?request,
        "account updated by an administrator"
    );
    account(state, account_id).await
}

/// Books a manual correction, for example for invalid traffic or a
/// reconciled ad-network report.
pub async fn adjust(
    state: &AppState,
    administrator: &AuthenticatedAccount,
    account_id: &str,
    request: CreateAdjustment,
) -> Result<AccountDetails, AppError> {
    monetization::enabled(state)?;
    if request.amount_micros == 0 {
        return Err(AppError::BadRequest(
            "amount_micros cannot be zero".to_owned(),
        ));
    }
    let reason = normalized_required(&request.reason, "reason", MAXIMUM_REASON_BYTES)?;
    // Reports 404 before anything is written.
    crate::application::accounts::get_account(state, account_id).await?;
    sqlx::query(
        "INSERT INTO account_adjustments \
         (id, account_id, amount_micros, reason, created_by, created_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(account_id)
    .bind(request.amount_micros)
    .bind(reason)
    .bind(&administrator.account_id)
    .bind(now_text())
    .execute(&state.pool)
    .await?;
    account(state, account_id).await
}
