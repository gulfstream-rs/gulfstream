//! Revenue-share program as seen by a publisher.

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::{
    application::{
        monetization::{
            self, AdDimension, AdReport, Application, MonetizationProfile, RequestPayout,
            UpdatePayoutDestination,
        },
        page::Page,
    },
    domain::{
        ads::AdBreakdownEntry,
        monetization::{Adjustment, Payout, PayoutStatus},
    },
    error::AppError,
    http::{
        analytics::{RangeQuery, authorize},
        extract::{ApiJson, ApiQuery},
        pagination::Pagination,
    },
    state::AppState,
};

/// Attributes a publisher may break earnings down by.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarningsDimension {
    Media,
    Country,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarningsBreakdownQuery {
    pub dimension: EarningsDimension,
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub media_id: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListPayoutsQuery {
    pub status: Option<PayoutStatus>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct AdBreakdown {
    pub from: Date,
    pub to: Date,
    pub items: Vec<AdBreakdownEntry>,
}

pub async fn profile(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<MonetizationProfile>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    Ok(ApiJson(
        monetization::profile(&state, &authenticated.account_id).await?,
    ))
}

pub async fn apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<Application>,
) -> Result<ApiJson<MonetizationProfile>, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    Ok(ApiJson(
        monetization::apply(&state, &authenticated, request).await?,
    ))
}

pub async fn update_payout_method(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<UpdatePayoutDestination>,
) -> Result<ApiJson<MonetizationProfile>, AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    Ok(ApiJson(
        monetization::update_destination(&state, &authenticated, request).await?,
    ))
}

pub async fn earnings(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<RangeQuery>,
) -> Result<ApiJson<AdReport>, AppError> {
    let (account_id, range) = authorize(&state, &headers, query).await?;
    Ok(ApiJson(
        monetization::report(&state, Some(&account_id), &range).await?,
    ))
}

pub async fn earnings_breakdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<EarningsBreakdownQuery>,
) -> Result<ApiJson<AdBreakdown>, AppError> {
    monetization::enabled(&state)?;
    let range = RangeQuery {
        from: query.from,
        to: query.to,
        media_id: query.media_id,
    };
    let (account_id, range) = authorize(&state, &headers, range).await?;
    let dimension = match query.dimension {
        EarningsDimension::Media => AdDimension::Media,
        EarningsDimension::Country => AdDimension::Country,
    };
    let items = monetization::ad_breakdown(
        &state,
        Some(&account_id),
        &range,
        dimension,
        Pagination::limit(query.limit, &state.config.api),
    )
    .await?;
    Ok(ApiJson(AdBreakdown {
        from: range.from,
        to: range.to,
        items,
    }))
}

pub async fn adjustments(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<ApiJson<Vec<Adjustment>>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    monetization::enabled(&state)?;
    Ok(ApiJson(
        monetization::adjustments(&state, &authenticated.account_id).await?,
    ))
}

pub async fn payouts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListPayoutsQuery>,
) -> Result<ApiJson<Page<Payout>>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    Ok(ApiJson(
        monetization::payouts(
            &state,
            Some(&authenticated.account_id),
            query.status,
            pagination.page,
            pagination.page_size,
            pagination.offset(),
        )
        .await?,
    ))
}

pub async fn request_payout(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<RequestPayout>,
) -> Result<(StatusCode, ApiJson<Payout>), AppError> {
    let authenticated = state.auth.authenticate_for_write(&headers).await?;
    let payout = monetization::request_payout(&state, &authenticated, request).await?;
    Ok((StatusCode::CREATED, ApiJson(payout)))
}
