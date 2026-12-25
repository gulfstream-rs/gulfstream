use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::DefaultBodyLimit,
    handler::Handler,
    http::{HeaderName, HeaderValue, Method, Request, Uri, header},
    middleware::{from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use tokio::sync::Semaphore;
use tower::ServiceBuilder;
use tower_http::{
    catch_panic::CatchPanicLayer,
    compression::{
        CompressionLayer,
        predicate::{DefaultPredicate, NotForContentType, Predicate},
    },
    cors::{AllowOrigin, Any, CorsLayer},
    services::ServeDir,
    set_header::SetResponseHeaderLayer,
    timeout::RequestBodyTimeoutLayer,
    trace::TraceLayer,
};

use crate::{
    error::AppError,
    http::{
        accounts, admin, ads, analytics, dashboard, health, jobs, media,
        middleware::{self, REQUEST_ID_HEADER, RequestId},
        monetization, openapi, playback, sessions, uploads, web,
    },
    state::AppState,
};

pub fn build(state: AppState) -> anyhow::Result<Router> {
    let config = state.config.clone();
    let deadline = Duration::from_secs(config.server.request_timeout_seconds);
    let permits = Arc::new(Semaphore::new(config.server.max_in_flight_requests));
    let html_errors = from_fn_with_state(state.clone(), middleware::html_errors);

    let pages = Router::new()
        .route("/", get(web::root))
        .nest(
            &config.routes.watch,
            Router::new().route("/{media_id}", get(playback::watch)),
        )
        .nest(
            &config.routes.embed,
            Router::new().route("/{media_id}", get(playback::embed)),
        );
    let pages = if config.web.enabled {
        pages.nest(&config.routes.web, web_routes(&state))
    } else {
        pages
    };
    let quick = Router::new()
        .nest(&config.routes.api, api_routes(&state))
        .route(&config.routes.openapi, get(openapi::serve))
        .route(&config.routes.oembed, get(playback::oembed))
        .nest(&config.routes.stream, stream_routes())
        .merge(pages.layer(html_errors.clone()))
        .layer(from_fn_with_state(deadline, middleware::deadline));

    // Uploads last as long as they make progress.
    let upload = Router::new().route(
        &format!("{}/media", config.routes.api),
        post(uploads::upload).layer(
            ServiceBuilder::new()
                .layer(from_fn_with_state(
                    state.clone(),
                    middleware::limit_api_rate,
                ))
                .layer(DefaultBodyLimit::max(config.server.max_request_body_bytes))
                .layer(RequestBodyTimeoutLayer::new(deadline)),
        ),
    );
    let limited = quick
        .merge(upload)
        .layer(from_fn_with_state(permits, middleware::limit_concurrency));

    // Health checks bypass load shedding, so an orchestrator can tell a busy
    // server from a broken one.
    let app = Router::new()
        .route(&config.routes.health_live, get(health::live))
        .route(&config.routes.health_ready, get(health::ready))
        .merge(limited)
        .fallback(not_found.layer(html_errors))
        .method_not_allowed_fallback(method_not_allowed);

    // The last layer is the outermost.
    Ok(app
        .layer(DefaultBodyLimit::max(config.server.max_json_body_bytes))
        .layer(compression_layer())
        .layer(CatchPanicLayer::custom(
            |_panic: Box<dyn std::any::Any + Send>| {
                AppError::internal(anyhow::anyhow!("request handler panicked")).into_response()
            },
        ))
        .layer(cors_layer(&state)?)
        .layer(response_header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(response_header(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &Request<_>| {
                let request_id = request
                    .extensions()
                    .get::<RequestId>()
                    .map(|id| id.0.as_str())
                    .unwrap_or_default();
                tracing::info_span!(
                    "http.request",
                    method = %request.method(),
                    path = %request.uri().path(),
                    request_id,
                )
            }),
        )
        .layer(from_fn(middleware::request_id))
        .with_state(state))
}

/// JSON API except the upload route, which has its own limits.
fn api_routes(state: &AppState) -> Router<AppState> {
    let credentials = Router::new()
        .route("/accounts", post(accounts::register))
        .route("/auth/login", post(sessions::login))
        .route("/account/password", put(accounts::change_password))
        .route_layer(from_fn_with_state(
            state.clone(),
            middleware::limit_authentication_rate,
        ));
    let administration = Router::new()
        .route("/overview", get(admin::overview))
        .route("/accounts", get(admin::list_accounts))
        .route(
            "/accounts/{account_id}",
            get(admin::account).patch(admin::update_account),
        )
        .route("/accounts/{account_id}/adjustments", post(admin::adjust))
        .route(
            "/campaigns",
            get(admin::list_campaigns).post(admin::create_campaign),
        )
        .route(
            "/campaigns/{campaign_id}",
            get(admin::campaign).put(admin::replace_campaign),
        )
        .route("/ads/report", get(admin::ad_report))
        .route("/ads/breakdown", get(admin::ad_breakdown))
        .route("/payouts", get(admin::list_payouts))
        .route("/payouts/{payout_id}", patch(admin::resolve_payout));
    let publisher = Router::new()
        .route("/", get(monetization::profile))
        .route("/application", post(monetization::apply))
        .route("/payout-method", put(monetization::update_payout_method))
        .route("/earnings", get(monetization::earnings))
        .route("/earnings/breakdown", get(monetization::earnings_breakdown))
        .route("/adjustments", get(monetization::adjustments))
        .route(
            "/payouts",
            get(monetization::payouts).post(monetization::request_payout),
        );
    Router::new()
        .merge(credentials)
        .route("/auth/session", get(sessions::current))
        .route("/auth/logout", post(sessions::logout))
        .route("/account", get(accounts::me).patch(accounts::update))
        .route(
            "/account/api-keys",
            get(accounts::list_api_keys).post(accounts::create_api_key),
        )
        .route(
            "/account/api-keys/{api_key_id}",
            delete(accounts::revoke_api_key),
        )
        .route("/dashboard", get(dashboard::get))
        .route("/media", get(media::list))
        .route("/media/imports", post(uploads::remote_import))
        .route(
            "/media/{media_id}",
            get(media::get).patch(media::update).delete(media::delete),
        )
        .route("/media/{media_id}/poster", get(media::poster))
        .route("/media/{media_id}/retry", post(media::retry))
        .route("/media/{media_id}/jobs", get(media::jobs))
        .route(
            "/media/{media_id}/playback-tokens",
            post(media::playback_token),
        )
        .route("/jobs", get(jobs::list))
        .route("/analytics/summary", get(analytics::summary))
        .route("/analytics/time-series", get(analytics::time_series))
        .route("/analytics/breakdown", get(analytics::breakdown))
        .route("/analytics/top-media", get(analytics::top_media))
        .route(
            "/playback/{session_id}/events",
            post(playback::playback_event),
        )
        .route("/playback/{session_id}/ads", post(ads::request))
        .route("/ads/{impression_id}/events", post(ads::event))
        .nest("/monetization", publisher)
        .nest("/admin", administration)
        .route_layer(from_fn_with_state(
            state.clone(),
            middleware::limit_api_rate,
        ))
}

fn stream_routes() -> Router<AppState> {
    Router::new()
        .route("/{media_id}/master.m3u8", get(playback::master_playlist))
        .route("/{media_id}/source", get(playback::source))
        .route("/{media_id}/poster", get(playback::poster))
        .route(
            "/{media_id}/{variant}/{asset}",
            get(playback::variant_asset),
        )
}

fn web_routes(state: &AppState) -> Router<AppState> {
    let mut router = Router::new();
    for page in web::PAGES {
        router = router.route(
            page.path,
            get(move |state| async move { web::render(state, page) }),
        );
    }
    router.nest_service(
        &state.config.web.assets_route,
        // Module scripts import each other by unversioned URL; without an
        // explicit policy browsers cache them heuristically and can mix stale
        // and fresh modules after an upgrade. `no-cache` keeps conditional
        // requests (304) cheap but always current.
        ServiceBuilder::new()
            .layer(response_header(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache"),
            ))
            .service(ServeDir::new(&state.config.web.assets_directory)),
    )
}

async fn not_found(uri: Uri) -> AppError {
    AppError::NotFound(format!("no resource exists at {}", uri.path()))
}

async fn method_not_allowed(method: Method) -> Response {
    AppError::MethodNotAllowed(method.to_string()).into_response()
}

fn response_header(name: HeaderName, value: HeaderValue) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::if_not_present(name, value)
}

/// Compresses text. Media is already compressed and served by byte range.
fn compression_layer() -> CompressionLayer<impl Predicate> {
    CompressionLayer::new().compress_when(
        DefaultPredicate::new()
            .and(NotForContentType::const_new("video/"))
            .and(NotForContentType::const_new("audio/"))
            .and(NotForContentType::const_new("application/octet-stream")),
    )
}

fn cors_layer(state: &AppState) -> anyhow::Result<CorsLayer> {
    let server = &state.config.server;
    let mut layer = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::RANGE,
            header::IF_NONE_MATCH,
            REQUEST_ID_HEADER,
            HeaderName::from_static(uploads::IDEMPOTENCY_KEY_HEADER),
            state.config.registration.admin_header_name.parse()?,
            state.config.browser_auth.csrf_header_name.parse()?,
        ])
        .expose_headers([
            REQUEST_ID_HEADER,
            header::RETRY_AFTER,
            header::LOCATION,
            header::ETAG,
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
        ]);
    if server
        .cors_allowed_origins
        .iter()
        .any(|origin| origin == "*")
    {
        layer = layer.allow_origin(Any);
    } else if !server.cors_allowed_origins.is_empty() {
        let origins = server
            .cors_allowed_origins
            .iter()
            .map(|origin| origin.parse::<HeaderValue>())
            .collect::<Result<Vec<_>, _>>()?;
        layer = layer.allow_origin(AllowOrigin::list(origins));
    }
    Ok(layer.allow_credentials(server.cors_allow_credentials))
}
