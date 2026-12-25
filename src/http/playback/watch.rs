use axum::{
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ensure_ready, is_owner, original_exposed};
use crate::{
    application::{
        analytics::{self, SessionContext},
        media::{self, MediaRecord},
    },
    auth::PlaybackTokenKind,
    cookie::{self, SetCookie},
    domain::{
        analytics::{PlaybackEventKind, PlaybackSurface},
        media::Visibility,
    },
    error::AppError,
    http::{
        ads::SignatureQuery,
        client::ClientAddress,
        extract::{ApiJson, ApiPath, ApiQuery},
        template::{html_escape, script_json, substitute},
    },
    infrastructure::audience,
    state::AppState,
    util::{percent_encode, time::today},
};

/// Placeholders every player template must contain.
pub const PLAYER_MARKERS: &[&str] = &[
    "{{TITLE}}",
    "{{HEAD_TAGS}}",
    "{{HLS_SCRIPT}}",
    "{{PLAYER_CONFIG_JSON}}",
];

/// Query string of the watch page.
///
/// Unknown parameters are tolerated on purpose: shared links routinely carry
/// tracking parameters (for example `utm_*`) and must not fail with 400. Only
/// `token` and the start offset (`t` or `start`) are read.
#[derive(Debug, Deserialize)]
pub struct WatchQuery {
    pub token: Option<String>,
    pub t: Option<String>,
    pub start: Option<String>,
}

/// Query string of the embed player. Values are parsed leniently so that a
/// malformed option never breaks an embed on a third-party page.
#[derive(Debug, Default, Deserialize)]
pub struct EmbedQuery {
    pub autoplay: Option<String>,
    pub muted: Option<String>,
    #[serde(rename = "loop")]
    pub loop_playback: Option<String>,
    pub start: Option<String>,
    pub t: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaybackEventRequest {
    pub kind: PlaybackEventKind,
    pub position_ms: i64,
    pub watched_delta_ms: i64,
}

/// Everything the player script needs (`{{PLAYER_CONFIG_JSON}}`).
#[derive(Debug, Serialize)]
struct PlayerConfig<'a> {
    surface: PlaybackSurface,
    title: &'a str,
    site_name: &'a str,
    source: Source,
    poster_url: Option<String>,
    duration_seconds: Option<f64>,
    autoplay: bool,
    muted: bool,
    #[serde(rename = "loop")]
    loop_playback: bool,
    start_seconds: f64,
    /// Where playback events are reported; `null` when this visit is not
    /// counted.
    event_url: Option<String>,
    heartbeat_seconds: u64,
    ads: Option<AdConfig>,
    /// Canonical public watch link; `null` for private media.
    watch_url: Option<String>,
    /// Public embed URL; `null` when embedding is unavailable.
    embed_url: Option<String>,
}

#[derive(Debug, Serialize)]
struct Source {
    /// `hls` or `file`.
    mode: &'static str,
    url: String,
    /// Original file for browsers that cannot play the HLS renditions.
    fallback_url: Option<String>,
}

#[derive(Debug, Serialize)]
struct AdConfig {
    /// Asked for an ad before every break.
    request_url: String,
    /// `0` disables mid-roll breaks.
    mid_roll_interval_seconds: u64,
    load_timeout_seconds: u64,
    /// Time on screen after which an ad counts as an impression.
    viewable_seconds: u64,
}

/// Session of a visit that is counted.
struct TrackedVisit {
    session_id: String,
    event_url: String,
    ads: Option<AdConfig>,
    new_visitor: Option<String>,
}

#[derive(Debug, Default)]
struct EmbedOptions {
    autoplay: bool,
    muted: bool,
    loop_playback: bool,
    start_seconds: f64,
}

impl EmbedOptions {
    fn from_query(query: &EmbedQuery) -> Self {
        let autoplay = flag(query.autoplay.as_deref());
        Self {
            autoplay,
            // Browsers only allow unmuted autoplay after user engagement, so
            // autoplaying embeds start muted unless `muted=0` is explicit.
            muted: query
                .muted
                .as_deref()
                .map_or(autoplay, |value| flag(Some(value))),
            loop_playback: flag(query.loop_playback.as_deref()),
            start_seconds: query
                .start
                .as_deref()
                .or(query.t.as_deref())
                .and_then(parse_offset)
                .unwrap_or(0.0),
        }
    }
}

pub async fn watch(
    State(state): State<AppState>,
    ApiPath(media_id): ApiPath<String>,
    ApiQuery(query): ApiQuery<WatchQuery>,
    client: ClientAddress,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let record = media::get_record(&state, &media_id).await?;
    let owner = is_owner(&state, &record, &headers).await;
    let offset = query.start.as_deref().or(query.t.as_deref());
    let mut asset_token = None;
    if record.is_private() {
        if let Some(token) = query.token.as_deref()
            && state
                .auth
                .verify_playback_token(
                    PlaybackTokenKind::Link,
                    token,
                    &record.id,
                    &record.account_id,
                )
                .is_ok()
        {
            return redeem_link(&state, &record, offset);
        }
        if owner {
            asset_token = Some(sign_session_token(&state, &record)?);
        } else {
            authorize_viewer(&state, &record, &headers)?;
        }
    }
    ensure_ready(&record)?;
    let options = EmbedOptions {
        start_seconds: offset.and_then(parse_offset).unwrap_or(0.0),
        ..EmbedOptions::default()
    };
    let visit = Visit {
        headers: &headers,
        client,
        surface: PlaybackSurface::Watch,
        counted: method == Method::GET && (!owner || state.config.analytics.count_owner_views),
    };
    let mut response = render_player(&state, &record, &visit, &options).await?;
    if let Some(token) = asset_token {
        append_playback_cookie(
            &mut response,
            &state,
            &token,
            &asset_cookie_path(&state, &record.id),
        )?;
    }
    // The watch page itself may only be framed by this site (the dashboard
    // preview); third-party sites use the dedicated embed route.
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'self'"),
    );
    Ok(response)
}

/// Exchanges a shared link for a viewing cookie and removes the token from
/// the address bar.
fn redeem_link(
    state: &AppState,
    record: &MediaRecord,
    offset: Option<&str>,
) -> Result<Response, AppError> {
    let watch_path = watch_cookie_path(state, &record.id);
    let location = offset.map_or_else(
        || watch_path.clone(),
        |offset| format!("{watch_path}?t={}", percent_encode(offset)),
    );
    let token = sign_session_token(state, record)?;
    let mut response = (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, location),
            (
                header::CACHE_CONTROL,
                state.config.streaming.token_redirect_cache_control.clone(),
            ),
        ],
    )
        .into_response();
    // One cookie authorizes the page, the other the files; neither is sent to
    // other media.
    for path in [watch_path, asset_cookie_path(state, &record.id)] {
        append_playback_cookie(&mut response, state, &token, &path)?;
    }
    Ok(response)
}

/// Chromeless player for `<iframe>` embedding on other sites.
///
/// Only public and unlisted media can be embedded: private media relies on
/// cookies scoped to this site, which browsers withhold in third-party frames.
pub async fn embed(
    State(state): State<AppState>,
    ApiPath(media_id): ApiPath<String>,
    ApiQuery(query): ApiQuery<EmbedQuery>,
    client: ClientAddress,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if !state.config.embed.enabled {
        return Err(AppError::NotFound("embedding is disabled".to_owned()));
    }
    let record = media::get_record(&state, &media_id).await?;
    if record.is_private() {
        return Err(AppError::Forbidden(
            "private media cannot be embedded".to_owned(),
        ));
    }
    ensure_ready(&record)?;
    let counted = method == Method::GET
        && (state.config.analytics.count_owner_views || !is_owner(&state, &record, &headers).await);
    let visit = Visit {
        headers: &headers,
        client,
        surface: PlaybackSurface::Embed,
        counted,
    };
    let mut response =
        render_player(&state, &record, &visit, &EmbedOptions::from_query(&query)).await?;
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        header_value(&frame_ancestors(&state.config.embed.allowed_origins))?,
    );
    Ok(response)
}

/// Request attributes of a page load.
struct Visit<'a> {
    headers: &'a HeaderMap,
    client: ClientAddress,
    surface: PlaybackSurface,
    counted: bool,
}

async fn render_player(
    state: &AppState,
    record: &MediaRecord,
    visit: &Visit<'_>,
    options: &EmbedOptions,
) -> Result<Response, AppError> {
    state.protection.admit_session(visit.client.key())?;
    let source = playback_source(state, record).await?;
    let tracked = track(state, record, visit).await?;
    let base = &state.config.server.public_base_url;
    let routes = &state.config.routes;
    let public = !record.is_private();
    let watch_url = public.then(|| format!("{base}{}/{}", routes.watch, record.id));
    let embed_url = (public && state.config.embed.enabled)
        .then(|| format!("{base}{}/{}", routes.embed, record.id));
    let poster_path = record
        .poster_object_key
        .is_some()
        .then(|| format!("{}/{}/poster", routes.stream, record.id));
    let head_tags = head_tags(
        state,
        record,
        visit.surface,
        watch_url.as_deref(),
        embed_url.as_deref(),
        poster_path.as_deref(),
    );
    let hls_script = if source.mode == "hls" {
        hls_script(state)
    } else {
        String::new()
    };
    let (session, event_url, ads) = match tracked {
        Some(visit) => (
            Some((visit.session_id, visit.new_visitor)),
            Some(visit.event_url),
            visit.ads,
        ),
        None => (None, None, None),
    };
    #[allow(clippy::cast_precision_loss)]
    let duration_seconds = record.duration_ms.map(|duration| duration as f64 / 1000.0);
    let config = script_json(&PlayerConfig {
        surface: visit.surface,
        title: &record.title,
        site_name: &state.config.web.site_name,
        source,
        poster_url: poster_path,
        duration_seconds,
        autoplay: options.autoplay,
        muted: options.muted,
        loop_playback: options.loop_playback,
        start_seconds: options.start_seconds,
        event_url,
        heartbeat_seconds: state.config.analytics.heartbeat_interval_seconds,
        ads,
        watch_url,
        embed_url,
    })?;
    // Single-pass substitution: user-controlled title/description text that
    // contains `{{...}}` is never rescanned for other markers.
    let html = substitute(
        &state.player_template,
        &[
            ("{{TITLE}}", &html_escape(&record.title)),
            ("{{DESCRIPTION}}", &html_escape(&record.description)),
            ("{{SITE_NAME}}", &html_escape(&state.config.web.site_name)),
            (
                "{{BRAND_COLOR}}",
                &html_escape(&state.config.web.brand_color),
            ),
            ("{{HEAD_TAGS}}", &head_tags),
            ("{{HLS_SCRIPT}}", &hls_script),
            ("{{PLAYER_CONFIG_JSON}}", &config),
        ],
    );
    let mut response = Html(html).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header_value(&state.config.streaming.player_cache_control)?,
    );
    if let Some((session_id, new_visitor)) = session {
        let analytics = &state.config.analytics;
        if let Some(visitor) = new_visitor {
            append_cookie(
                &mut response,
                state,
                &analytics.visitor_cookie_name,
                &visitor,
                &analytics.visitor_cookie_path,
                analytics.visitor_cookie_max_age_seconds,
            )?;
        }
        append_cookie(
            &mut response,
            state,
            &analytics.playback_session_cookie_name,
            &session_id,
            &analytics.playback_session_cookie_path,
            state.config.security.playback_session_ttl_seconds,
        )?;
    }
    Ok(response)
}

async fn playback_source(state: &AppState, record: &MediaRecord) -> Result<Source, AppError> {
    let variants: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM media_variants WHERE media_id = ?")
            .bind(&record.id)
            .fetch_one(&state.pool)
            .await?;
    let stream = format!("{}/{}", state.config.routes.stream, record.id);
    let original = record
        .original_object_key
        .is_some()
        .then(|| format!("{stream}/source"));
    if variants > 0 {
        Ok(Source {
            mode: "hls",
            url: format!("{stream}/master.m3u8"),
            fallback_url: original.filter(|_| original_exposed(state, true)),
        })
    } else {
        Ok(Source {
            mode: "file",
            url: original.ok_or(AppError::MediaNotReady)?,
            fallback_url: None,
        })
    }
}

/// Starts a playback session unless this visit must not be counted.
async fn track(
    state: &AppState,
    record: &MediaRecord,
    visit: &Visit<'_>,
) -> Result<Option<TrackedVisit>, AppError> {
    let settings = &state.config.analytics;
    let user_agent = audience::user_agent(visit.headers);
    if !settings.enabled
        || !visit.counted
        || audience::is_excluded(user_agent, &settings.excluded_user_agents)
    {
        return Ok(None);
    }
    let existing_visitor = cookie::read(visit.headers, &settings.visitor_cookie_name);
    let mut new_visitor = None;
    let visitor_identifier = match (existing_visitor, visit.surface, visit.client.ip) {
        (Some(visitor), _, _) => visitor,
        // Third-party frames frequently drop cookies; a daily-rotating
        // address/agent fingerprint keeps unique-viewer counts meaningful
        // without storing either value (it is hashed with a secret key).
        (None, PlaybackSurface::Embed, Some(ip)) => format!("embed:{}:{ip}:{user_agent}", today()),
        (None, _, _) => {
            let visitor = Uuid::new_v4().to_string();
            new_visitor = Some(visitor.clone());
            visitor
        }
    };
    let country_code = state.geolocation.country(visit.headers, visit.client);
    let session_id = analytics::start_session(
        state,
        &record.account_id,
        &record.id,
        &SessionContext {
            visitor_identifier: &visitor_identifier,
            country_code: &country_code,
            device: audience::device_class(user_agent),
            referrer: &audience::referrer(visit.headers, &state.config.server.public_base_url),
            surface: visit.surface,
        },
    )
    .await?;
    let signature = state.auth.sign_playback_session(&session_id)?;
    let endpoint = |name: &str| {
        format!(
            "{}/playback/{session_id}/{name}?signature={signature}",
            state.config.routes.api
        )
    };
    Ok(Some(TrackedVisit {
        event_url: endpoint("events"),
        ads: ads_possible(state, record).then(|| {
            let settings = &state.config.monetization;
            AdConfig {
                request_url: endpoint("ads"),
                mid_roll_interval_seconds: settings.mid_roll_interval_seconds,
                load_timeout_seconds: settings.ad_load_timeout_seconds,
                viewable_seconds: settings.viewable_seconds,
            }
        }),
        session_id,
        new_visitor,
    }))
}

/// Cheap check that spares the player pointless requests; the ad decision
/// itself is made per break.
fn ads_possible(state: &AppState, record: &MediaRecord) -> bool {
    let settings = &state.config.monetization;
    settings.enabled
        && record.ads_enabled
        && !record.is_private()
        && record.duration_ms.is_none_or(|duration| {
            u64::try_from(duration / 1000).unwrap_or(0) >= settings.minimum_media_seconds
        })
}

fn hls_script(state: &AppState) -> String {
    let player = &state.config.player;
    let Some(url) = player.hls_javascript_url.as_deref() else {
        return String::new();
    };
    let integrity = player
        .hls_javascript_integrity
        .as_deref()
        .map(|value| {
            format!(
                " integrity=\"{}\" crossorigin=\"anonymous\"",
                html_escape(value)
            )
        })
        .unwrap_or_default();
    format!("<script src=\"{}\"{integrity}></script>", html_escape(url))
}

/// Discovery and link-preview metadata. Private media reveals nothing.
fn head_tags(
    state: &AppState,
    record: &MediaRecord,
    surface: PlaybackSurface,
    watch_url: Option<&str>,
    embed_url: Option<&str>,
    poster_path: Option<&str>,
) -> String {
    let base = &state.config.server.public_base_url;
    let title = html_escape(&record.title);
    let mut tags = String::new();
    if surface == PlaybackSurface::Embed || record.visibility != Visibility::Public.as_str() {
        // Embeds duplicate the watch page; unlisted and private media must
        // not be discoverable through search engines.
        tags.push_str("<meta name=\"robots\" content=\"noindex\">");
    }
    let Some(watch_url) = watch_url else {
        return tags;
    };
    tags.push_str(&format!(
        "<link rel=\"canonical\" href=\"{}\">",
        html_escape(watch_url)
    ));
    if embed_url.is_some() {
        tags.push_str(&format!(
            "<link rel=\"alternate\" type=\"application/json+oembed\" href=\"{}\" title=\"{title}\">",
            html_escape(&format!(
                "{base}{}?format=json&url={}",
                state.config.routes.oembed,
                percent_encode(watch_url)
            )),
        ));
    }
    let image = poster_path.map(|path| format!("{base}{path}"));
    let properties = [
        ("og:type", Some("video.other")),
        ("og:site_name", Some(state.config.web.site_name.as_str())),
        ("og:title", Some(record.title.as_str())),
        ("og:description", Some(record.description.as_str())),
        ("og:url", Some(watch_url)),
        ("og:image", image.as_deref()),
        ("og:video:url", embed_url),
        ("og:video:type", embed_url.map(|_| "text/html")),
        (
            "twitter:card",
            Some(if image.is_some() {
                "summary_large_image"
            } else {
                "summary"
            }),
        ),
    ];
    for (property, value) in properties {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            tags.push_str(&format!(
                "<meta property=\"{property}\" content=\"{}\">",
                html_escape(value)
            ));
        }
    }
    tags
}

pub async fn playback_event(
    State(state): State<AppState>,
    ApiPath(session_id): ApiPath<String>,
    ApiQuery(query): ApiQuery<SignatureQuery>,
    ApiJson(request): ApiJson<PlaybackEventRequest>,
) -> Result<StatusCode, AppError> {
    if !state
        .auth
        .verify_playback_session(&session_id, &query.signature)
    {
        return Err(AppError::Unauthorized);
    }
    analytics::record_playback_event(
        &state,
        &session_id,
        request.kind,
        request.position_ms,
        request.watched_delta_ms,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Checks the cookie of a viewer who opened a shared link earlier.
fn authorize_viewer(
    state: &AppState,
    record: &MediaRecord,
    headers: &HeaderMap,
) -> Result<(), AppError> {
    let token = cookie::read(headers, &state.config.analytics.playback_cookie_name)
        .ok_or(AppError::Unauthorized)?;
    state.auth.verify_playback_token(
        PlaybackTokenKind::Session,
        &token,
        &record.id,
        &record.account_id,
    )
}

fn sign_session_token(state: &AppState, record: &MediaRecord) -> Result<String, AppError> {
    state
        .auth
        .sign_playback_token(PlaybackTokenKind::Session, &record.id, &record.account_id)
}

fn watch_cookie_path(state: &AppState, media_id: &str) -> String {
    format!("{}/{media_id}", state.config.routes.watch)
}

fn asset_cookie_path(state: &AppState, media_id: &str) -> String {
    format!("{}/{media_id}/", state.config.routes.stream)
}

fn append_playback_cookie(
    response: &mut Response,
    state: &AppState,
    token: &str,
    path: &str,
) -> Result<(), AppError> {
    append_cookie(
        response,
        state,
        &state.config.analytics.playback_cookie_name,
        token,
        path,
        state.config.security.playback_session_ttl_seconds,
    )
}

fn append_cookie(
    response: &mut Response,
    state: &AppState,
    name: &str,
    value: &str,
    path: &str,
    max_age_seconds: i64,
) -> Result<(), AppError> {
    cookie::append(
        response.headers_mut(),
        SetCookie {
            name,
            value,
            path,
            domain: None,
            max_age_seconds: Some(max_age_seconds),
            http_only: true,
            secure: state.config.analytics.cookie_secure,
            same_site: state.config.analytics.cookie_same_site.as_cookie_value(),
        },
    )
}

fn header_value(value: &str) -> Result<HeaderValue, AppError> {
    value.parse().map_err(AppError::internal)
}

/// `Content-Security-Policy` value restricting who may frame the embed.
fn frame_ancestors(origins: &[String]) -> String {
    if origins.iter().any(|origin| origin == "*") {
        // Any web origin; `*` alone would not match `https:` pages in all
        // browsers' CSP implementations.
        "frame-ancestors * https: http:".to_owned()
    } else {
        format!("frame-ancestors 'self' {}", origins.join(" "))
    }
}

fn flag(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes" | "on" | "")
    )
}

/// Parses `90`, `90.5`, `1m30s`, `1h2m3s` or `2:30` into seconds.
fn parse_offset(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<f64>() {
        return (seconds.is_finite() && seconds >= 0.0).then_some(seconds);
    }
    if value.contains(':') {
        let mut total = 0.0;
        for part in value.split(':') {
            let number = part.parse::<u32>().ok()?;
            total = total * 60.0 + f64::from(number);
        }
        return Some(total);
    }
    let mut total = 0.0;
    let mut number = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() {
            number.push(character);
            continue;
        }
        let amount = f64::from(number.parse::<u32>().ok()?);
        number.clear();
        total += amount
            * match character.to_ascii_lowercase() {
                'h' => 3600.0,
                'm' => 60.0,
                's' => 1.0,
                _ => return None,
            };
    }
    if !number.is_empty() {
        total += f64::from(number.parse::<u32>().ok()?);
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embed_options_parse_leniently() {
        let options = EmbedOptions::from_query(&EmbedQuery {
            autoplay: Some("1".to_owned()),
            muted: None,
            loop_playback: Some("true".to_owned()),
            start: None,
            t: Some("1m30s".to_owned()),
        });
        assert!(options.autoplay);
        assert!(options.muted, "autoplay implies muted by default");
        assert!(options.loop_playback);
        assert!((options.start_seconds - 90.0).abs() < f64::EPSILON);

        let explicit = EmbedOptions::from_query(&EmbedQuery {
            autoplay: Some("1".to_owned()),
            muted: Some("0".to_owned()),
            start: Some("bogus".to_owned()),
            ..EmbedQuery::default()
        });
        assert!(!explicit.muted);
        assert!(explicit.start_seconds.abs() < f64::EPSILON);
    }

    #[test]
    fn timestamps_accept_common_formats() {
        assert_eq!(parse_offset("90"), Some(90.0));
        assert_eq!(parse_offset("2:30"), Some(150.0));
        assert_eq!(parse_offset("1h2m3s"), Some(3723.0));
        assert_eq!(parse_offset("-4"), None);
        assert_eq!(parse_offset("1x"), None);
    }

    #[test]
    fn frame_ancestors_reflect_configuration() {
        assert_eq!(
            frame_ancestors(&["*".to_owned()]),
            "frame-ancestors * https: http:"
        );
        assert_eq!(
            frame_ancestors(&["https://a.example".to_owned()]),
            "frame-ancestors 'self' https://a.example"
        );
    }
}
