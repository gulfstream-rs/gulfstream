use axum::{extract::State, http::HeaderMap};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::{
    application::{
        analytics::{self, ReportingRange},
        media,
    },
    domain::analytics::{
        AnalyticsPoint, AnalyticsTotals, BreakdownDimension, BreakdownEntry, MediaRanking,
    },
    error::AppError,
    http::{
        extract::{ApiJson, ApiQuery},
        pagination::Pagination,
    },
    state::AppState,
};

/// Range of UTC days, by default the most recent reporting window.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeQuery {
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub media_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakdownQuery {
    pub dimension: BreakdownDimension,
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub media_id: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopMediaQuery {
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct AnalyticsSummary {
    pub from: Date,
    pub to: Date,
    pub media_id: Option<String>,
    pub totals: AnalyticsTotals,
}

#[derive(Debug, Serialize)]
pub struct AnalyticsTimeSeries {
    pub from: Date,
    pub to: Date,
    pub media_id: Option<String>,
    pub points: Vec<AnalyticsPoint>,
}

#[derive(Debug, Serialize)]
pub struct AnalyticsBreakdown {
    pub from: Date,
    pub to: Date,
    pub media_id: Option<String>,
    pub dimension: BreakdownDimension,
    /// Whether a country source (database or CDN header) is configured.
    pub geolocation_enabled: bool,
    pub items: Vec<BreakdownEntry>,
}

#[derive(Debug, Serialize)]
pub struct TopMedia {
    pub from: Date,
    pub to: Date,
    pub items: Vec<MediaRanking>,
}

pub async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<RangeQuery>,
) -> Result<ApiJson<AnalyticsSummary>, AppError> {
    let (account_id, range) = authorize(&state, &headers, query).await?;
    let totals = analytics::totals(&state, Some(&account_id), &range).await?;
    Ok(ApiJson(AnalyticsSummary {
        from: range.from,
        to: range.to,
        media_id: range.media_id,
        totals,
    }))
}

pub async fn time_series(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<RangeQuery>,
) -> Result<ApiJson<AnalyticsTimeSeries>, AppError> {
    let (account_id, range) = authorize(&state, &headers, query).await?;
    let points = analytics::time_series(&state, Some(&account_id), &range).await?;
    Ok(ApiJson(AnalyticsTimeSeries {
        from: range.from,
        to: range.to,
        media_id: range.media_id,
        points,
    }))
}

pub async fn breakdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<BreakdownQuery>,
) -> Result<ApiJson<AnalyticsBreakdown>, AppError> {
    let limit = Pagination::limit(query.limit, &state.config.api);
    let dimension = query.dimension;
    let range = RangeQuery {
        from: query.from,
        to: query.to,
        media_id: query.media_id,
    };
    let (account_id, range) = authorize(&state, &headers, range).await?;
    let items = analytics::breakdown(&state, Some(&account_id), &range, dimension, limit).await?;
    Ok(ApiJson(AnalyticsBreakdown {
        from: range.from,
        to: range.to,
        media_id: range.media_id,
        dimension,
        geolocation_enabled: state.geolocation.is_enabled(),
        items,
    }))
}

pub async fn top_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<TopMediaQuery>,
) -> Result<ApiJson<TopMedia>, AppError> {
    let limit = Pagination::limit(query.limit, &state.config.api);
    let range = RangeQuery {
        from: query.from,
        to: query.to,
        media_id: None,
    };
    let (account_id, range) = authorize(&state, &headers, range).await?;
    let items = analytics::top_media(&state, &account_id, &range, limit).await?;
    Ok(ApiJson(TopMedia {
        from: range.from,
        to: range.to,
        items,
    }))
}

/// Authenticates the caller, checks ownership of the filtered media and
/// resolves the reporting range.
pub(super) async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    query: RangeQuery,
) -> Result<(String, ReportingRange), AppError> {
    let authenticated = state.auth.authenticate(headers).await?;
    if let Some(media_id) = query.media_id.as_deref() {
        media::assert_account_owns_media(&state.pool, &authenticated.account_id, media_id).await?;
    }
    let range = analytics::reporting_range(state, query.from, query.to, query.media_id)?;
    Ok((authenticated.account_id, range))
}
