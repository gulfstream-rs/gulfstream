use axum::{extract::State, http::HeaderMap};
use serde::Deserialize;

use crate::{
    application::jobs::{self, JobFilter, JobPage},
    domain::media::{JobKind, JobStatus},
    error::AppError,
    http::{
        extract::{ApiJson, ApiQuery},
        pagination::Pagination,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListJobsQuery {
    pub status: Option<JobStatus>,
    pub kind: Option<JobKind>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListJobsQuery>,
) -> Result<ApiJson<JobPage>, AppError> {
    let authenticated = state.auth.authenticate(&headers).await?;
    let pagination = Pagination::from_query(query.page, query.page_size, &state.config.api);
    let filter = JobFilter {
        status: query.status,
        kind: query.kind,
        page: pagination.page,
        page_size: pagination.page_size,
        offset: pagination.offset(),
    };
    Ok(ApiJson(jobs::list(&state, &authenticated, filter).await?))
}
