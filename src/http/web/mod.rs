//! Server-rendered shell of the web interface. The pages themselves are
//! rendered in the browser from the public API.

mod runtime;

use axum::{
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};

use crate::{
    error::AppError,
    http::template::{html_escape, script_json, substitute},
    state::AppState,
};

/// Placeholders every web template must contain.
pub const SHELL_MARKERS: &[&str] = &[
    "{{PAGE_TITLE}}",
    "{{PAGE_ID_JSON}}",
    "{{SITE_NAME}}",
    "{{ASSET_BASE}}",
    "{{RUNTIME_CONFIG_JSON}}",
];

/// The shell loads scripts and styles only from this server and cannot be
/// framed.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; img-src 'self' data: blob:; \
     object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// A page of the web interface.
#[derive(Debug)]
pub struct WebPage {
    pub path: &'static str,
    pub title: &'static str,
    /// Selects the page module in the browser.
    pub id: &'static str,
}

const fn page(path: &'static str, title: &'static str, id: &'static str) -> WebPage {
    WebPage { path, title, id }
}

pub const PAGES: &[WebPage] = &[
    page("/", "Dashboard", "dashboard"),
    page("/register", "Create account", "register"),
    page("/login", "Sign in", "login"),
    page("/upload", "Upload", "upload"),
    page("/media", "Library", "media"),
    page("/media/{media_id}", "Video", "media_detail"),
    page("/jobs", "Processing", "jobs"),
    page("/analytics", "Analytics", "analytics"),
    page("/monetization", "Monetization", "monetization"),
    page("/account", "Account", "account"),
    page("/admin", "Administration", "admin"),
    page("/admin/accounts", "Accounts", "admin_accounts"),
    page("/admin/campaigns", "Campaigns", "admin_campaigns"),
    page("/admin/payouts", "Payouts", "admin_payouts"),
];

pub async fn root(State(state): State<AppState>) -> Response {
    let destination = if state.config.web.enabled {
        &state.config.routes.web
    } else {
        &state.config.routes.openapi
    };
    (StatusCode::SEE_OTHER, [(header::LOCATION, destination)]).into_response()
}

pub fn render(State(state): State<AppState>, page: &WebPage) -> Result<Response, AppError> {
    let web = &state.config.web;
    let asset_base = format!("{}{}", state.config.routes.web, web.assets_route);
    let html = substitute(
        &state.web_template,
        &[
            ("{{PAGE_TITLE}}", &html_escape(page.title)),
            ("{{PAGE_ID_JSON}}", &script_json(page.id)?),
            ("{{SITE_NAME}}", &html_escape(&web.site_name)),
            ("{{TAGLINE}}", &html_escape(&web.tagline)),
            ("{{ASSET_BASE}}", &html_escape(&asset_base)),
            (
                "{{RUNTIME_CONFIG_JSON}}",
                &script_json(&runtime::build(&state))?,
            ),
        ],
    );
    let mut response = Html(html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        web.cache_control
            .parse::<HeaderValue>()
            .map_err(AppError::internal)?,
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    Ok(response)
}
