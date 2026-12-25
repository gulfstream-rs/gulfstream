//! Administration API. Every route requires an administrator account.

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
};
use jiff::civil::Date;
use serde::Deserialize;

use crate::{
    application::{
        admin::{
            self, AccountDetails, AccountFilter, CreateAdjustment, Overview, UpdateAccountAccess,
        },
        analytics,
        campaigns::{self, CampaignFilter, CampaignInput},
        monetization::{self, AdDimension, AdReport},
        page::Page,
    },
    domain::{
        account::{Account, AccountRole, AccountStatus},
        ads::{Campaign, CampaignStatus},
        monetization::{MonetizationStatus, Payout, PayoutStatus},
    },
    error::AppError,
    http::{
        extract::{ApiJson, ApiPath, ApiQuery},
        monetization::{AdBreakdown, ListPayoutsQuery},
        pagination::Pagination,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaysQuery {
    pub from: Option<Date>,
    pub to: Option<Date>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdBreakdownQuery {
    pub dimension: AdDimension,
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListAccountsQuery {
    pub search: Option<String>,
    pub status: Option<AccountStatus>,
    pub role: Option<AccountRole>,
    pub monetization_status: Option<MonetizationStatus>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCampaignsQuery {
    pub status: Option<CampaignStatus>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

/// Outcome of a payout request.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayoutResolution {
    Paid,
    Rejected,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvePayout {
    pub status: PayoutResolution,
    /// Transfer reference shown to the publisher.
    pub reference: Option<String>,
    pub note: Option<String>,
}

pub async fn overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<DaysQuery>,
) -> Result<ApiJson<Overview>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    let range = analytics::reporting_range(&state, query.from, query.to, None)?;
    Ok(ApiJson(admin::overview(&state, &range).await?))
}

pub async fn list_accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListAccountsQuery>,
) -> Result<ApiJson<Page<Account>>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    let filter = AccountFilter {
        search: query.search,
        status: query.status,
        role: query.role,
        monetization_status: query.monetization_status,
        page: pagination.page,
        page_size: pagination.page_size,
        offset: pagination.offset(),
    };
    Ok(ApiJson(admin::list_accounts(&state, filter).await?))
}

pub async fn account(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(account_id): ApiPath<String>,
) -> Result<ApiJson<AccountDetails>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    Ok(ApiJson(admin::account(&state, &account_id).await?))
}

pub async fn update_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(account_id): ApiPath<String>,
    ApiJson(request): ApiJson<UpdateAccountAccess>,
) -> Result<ApiJson<AccountDetails>, AppError> {
    let administrator = state.auth.authenticate_admin_for_write(&headers).await?;
    Ok(ApiJson(
        admin::update_account(&state, &administrator, &account_id, request).await?,
    ))
}

pub async fn adjust(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(account_id): ApiPath<String>,
    ApiJson(request): ApiJson<CreateAdjustment>,
) -> Result<(StatusCode, ApiJson<AccountDetails>), AppError> {
    let administrator = state.auth.authenticate_admin_for_write(&headers).await?;
    let account = admin::adjust(&state, &administrator, &account_id, request).await?;
    Ok((StatusCode::CREATED, ApiJson(account)))
}

pub async fn list_campaigns(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListCampaignsQuery>,
) -> Result<ApiJson<Page<Campaign>>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    monetization::enabled(&state)?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    let filter = CampaignFilter {
        status: query.status,
        page: pagination.page,
        page_size: pagination.page_size,
        offset: pagination.offset(),
    };
    Ok(ApiJson(campaigns::list(&state, filter).await?))
}

pub async fn campaign(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(campaign_id): ApiPath<String>,
) -> Result<ApiJson<Campaign>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    monetization::enabled(&state)?;
    Ok(ApiJson(campaigns::get(&state, &campaign_id).await?))
}

pub async fn create_campaign(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(input): ApiJson<CampaignInput>,
) -> Result<(StatusCode, ApiJson<Campaign>), AppError> {
    state.auth.authenticate_admin_for_write(&headers).await?;
    monetization::enabled(&state)?;
    let campaign = campaigns::create(&state, input).await?;
    Ok((StatusCode::CREATED, ApiJson(campaign)))
}

pub async fn replace_campaign(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(campaign_id): ApiPath<String>,
    ApiJson(input): ApiJson<CampaignInput>,
) -> Result<ApiJson<Campaign>, AppError> {
    state.auth.authenticate_admin_for_write(&headers).await?;
    monetization::enabled(&state)?;
    Ok(ApiJson(
        campaigns::replace(&state, &campaign_id, input).await?,
    ))
}

pub async fn ad_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<DaysQuery>,
) -> Result<ApiJson<AdReport>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    let range = analytics::reporting_range(&state, query.from, query.to, None)?;
    Ok(ApiJson(monetization::report(&state, None, &range).await?))
}

pub async fn ad_breakdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<AdBreakdownQuery>,
) -> Result<ApiJson<AdBreakdown>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    monetization::enabled(&state)?;
    let range = analytics::reporting_range(&state, query.from, query.to, None)?;
    let limit = Pagination::limit(query.limit, &state.config.api);
    let items = monetization::ad_breakdown(&state, None, &range, query.dimension, limit).await?;
    Ok(ApiJson(AdBreakdown {
        from: range.from,
        to: range.to,
        items,
    }))
}

pub async fn list_payouts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListPayoutsQuery>,
) -> Result<ApiJson<Page<Payout>>, AppError> {
    state.auth.authenticate_admin(&headers).await?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    Ok(ApiJson(
        monetization::payouts(
            &state,
            None,
            query.status,
            pagination.page,
            pagination.page_size,
            pagination.offset(),
        )
        .await?,
    ))
}

pub async fn resolve_payout(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiPath(payout_id): ApiPath<String>,
    ApiJson(request): ApiJson<ResolvePayout>,
) -> Result<ApiJson<Payout>, AppError> {
    let administrator = state.auth.authenticate_admin_for_write(&headers).await?;
    let status = match request.status {
        PayoutResolution::Paid => PayoutStatus::Paid,
        PayoutResolution::Rejected => PayoutStatus::Rejected,
    };
    Ok(ApiJson(
        monetization::resolve_payout(
            &state,
            &administrator,
            &payout_id,
            status,
            request.reference,
            request.note,
        )
        .await?,
    ))
}
