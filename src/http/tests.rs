//! End-to-end tests of the router with a temporary database and storage.

use std::path::Path;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    config::Config,
    runtime::{build_state, set_administrator},
    state::AppState,
};

const PASSWORD: &str = "correct-horse-battery";
const BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0";
const MEDIA_BYTES: &[u8] = b"0123456789";

struct Server {
    router: Router,
    state: AppState,
    _directory: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!("{error}: {:?}", String::from_utf8_lossy(&self.body));
        })
    }

    fn error_code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .expect("error code")
            .to_owned()
    }

    fn header(&self, name: impl header::AsHeaderName) -> &str {
        self.headers
            .get(name)
            .map(|value| value.to_str().expect("header text"))
            .unwrap_or_default()
    }

    /// Cookies in the form a browser would send them back.
    fn cookies(&self) -> String {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().expect("cookie").split(';').next())
            .map(Option::unwrap_or_default)
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Configuration that the player page passes to its script.
    fn player_config(&self) -> Value {
        let page = String::from_utf8_lossy(&self.body);
        let start = page
            .split("id=\"player-config\">")
            .nth(1)
            .expect("player configuration");
        serde_json::from_str(start.split("</script>").next().expect("script end"))
            .expect("player configuration is JSON")
    }
}

struct Member {
    id: String,
    email: String,
    api_key: String,
}

impl Server {
    async fn start() -> Self {
        Self::with(|_| {}).await
    }

    async fn with(change: impl FnOnce(&mut Config)) -> Self {
        let directory = tempfile::tempdir().expect("temporary directory");
        let config = configuration(directory.path(), change);
        let state = build_state(config).await.expect("application state");
        Self {
            router: super::router::build(state.clone()).expect("router"),
            state,
            _directory: directory,
        }
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("infallible service");
        let (parts, body) = response.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: body.collect().await.expect("body").to_bytes().to_vec(),
        }
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(request(Method::GET, path, headers, Body::empty()))
            .await
    }

    /// Sends JSON with an API key; an empty key sends no credentials.
    async fn call(&self, method: Method, path: &str, key: &str, body: Option<Value>) -> Reply {
        let authorization = format!("Bearer {key}");
        let mut headers = vec![("content-type", "application/json")];
        if !key.is_empty() {
            headers.push(("authorization", authorization.as_str()));
        }
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        self.send(request(method, path, &headers, body)).await
    }

    async fn login(&self, email: &str, password: &str) -> Reply {
        self.call(
            Method::POST,
            "/api/v1/auth/login",
            "",
            Some(json!({ "email": email, "password": password })),
        )
        .await
    }

    /// Registers an account and creates an API key in its browser session.
    async fn member(&self, name: &str) -> Member {
        let email = format!("{name}@example.com");
        let registered = self
            .call(
                Method::POST,
                "/api/v1/accounts",
                "",
                Some(json!({ "email": email, "display_name": name, "password": PASSWORD })),
            )
            .await;
        assert_eq!(registered.status, StatusCode::CREATED);
        let login = self.login(&email, PASSWORD).await;
        let session = login.json();
        let key = self
            .send(request(
                Method::POST,
                "/api/v1/account/api-keys",
                &[
                    ("cookie", &login.cookies()),
                    (
                        "x-gulfstream-csrf",
                        session["csrf_token"].as_str().expect("CSRF token"),
                    ),
                    ("content-type", "application/json"),
                ],
                Body::from(json!({ "name": "test" }).to_string()),
            ))
            .await;
        assert_eq!(key.status, StatusCode::CREATED);
        Member {
            id: session["account"]["id"].as_str().expect("id").to_owned(),
            email,
            api_key: key.json()["api_key"].as_str().expect("key").to_owned(),
        }
    }

    async fn administrator(&self, name: &str) -> Member {
        let member = self.member(name).await;
        set_administrator(&self.state.config, &member.email, true)
            .await
            .expect("grant administrator role");
        member
    }

    /// Stores a ready media item that is served as its original file.
    async fn ready_media(&self, owner: &Member, visibility: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let directory = self.state.storage.original_directory(&owner.id, &id);
        tokio::fs::create_dir_all(&directory)
            .await
            .expect("directory");
        let path = directory.join("source.mp4");
        tokio::fs::write(&path, MEDIA_BYTES).await.expect("file");
        sqlx::query(
            "INSERT INTO media_files (id, account_id, source_filename, original_object_key, \
             source_mime_type, title, description, visibility, status, duration_ms, width, height, \
             created_at, updated_at) \
             VALUES (?, ?, 'a.mp4', ?, 'video/mp4', '<Title> {{SITE_NAME}}', 'Text', ?, 'ready', \
                     600000, 1920, 1080, ?, ?)",
        )
        .bind(&id)
        .bind(&owner.id)
        .bind(self.state.storage.object_key(&path).expect("object key"))
        .bind(visibility)
        .bind(crate::util::time::now_text())
        .bind(crate::util::time::now_text())
        .execute(&self.state.pool)
        .await
        .expect("insert media");
        id
    }
}

fn configuration(directory: &Path, change: impl FnOnce(&mut Config)) -> Config {
    let mut text = include_str!("../../config/gulfstream.example.toml").to_owned();
    for secret in [
        "ADMIN_TOKEN",
        "PASSWORD_PEPPER",
        "SESSION_SIGNING_KEY",
        "API_KEY_PEPPER",
        "PLAYBACK_SIGNING_KEY",
        "VIEWER_HASH_KEY",
    ] {
        text = text.replace(
            &format!("${{GULFSTREAM_{secret}}}"),
            &format!("{secret:x<40}"),
        );
    }
    let path = directory.join("gulfstream.toml");
    std::fs::write(&path, text).expect("write configuration");
    let mut config = Config::load(&path).expect("example configuration");
    config.database.url = format!("sqlite://{}/test.db?mode=rwc", directory.display());
    config.storage.root = directory.join("storage");
    config.storage.temporary_root = directory.join("tmp");
    config.registration.mode = crate::config::RegistrationMode::Open;
    // The cheapest parameters keep the tests fast.
    config.browser_auth.password_argon2_memory_kib = 8;
    config.browser_auth.password_argon2_iterations = 1;
    change(&mut config);
    config
}

fn request(method: Method, path: &str, headers: &[(&str, &str)], body: Body) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(body).expect("request")
}

#[tokio::test]
async fn documented_operations_match_the_router() {
    let server = Server::start().await;
    let document = server.get("/openapi.yaml", &[]).await;
    assert_eq!(document.status, StatusCode::OK);
    let document = String::from_utf8(document.body).expect("UTF-8");
    assert!(!document.contains("{{"), "unresolved placeholder");

    let mut operations: Vec<(String, Vec<Method>)> = Vec::new();
    let mut in_paths = false;
    for line in document.lines() {
        if !line.starts_with(' ') {
            in_paths = line == "paths:";
        } else if in_paths && !line.starts_with("   ") {
            let path = line.trim().trim_end_matches(':').trim_matches('\'');
            operations.push((path.to_owned(), Vec::new()));
        } else if in_paths
            && !line.starts_with("     ")
            && let Ok(method) = line.trim().trim_end_matches(':').to_uppercase().parse()
            && matches!(
                method,
                Method::GET | Method::POST | Method::PUT | Method::PATCH | Method::DELETE
            )
        {
            operations.last_mut().expect("path").1.push(method);
        }
    }
    assert!(operations.len() > 40, "found {}", operations.len());
    for (path, documented) in operations {
        let concrete = path
            .split('/')
            .map(|part| if part.starts_with('{') { "id" } else { part })
            .collect::<Vec<_>>()
            .join("/");
        for method in [
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ] {
            let reply = server
                .call(method.clone(), &concrete, "", Some(json!({})))
                .await;
            let missing = String::from_utf8_lossy(&reply.body).contains("no resource exists");
            assert!(!missing, "{path} is documented but not routed");
            assert_eq!(
                reply.status != StatusCode::METHOD_NOT_ALLOWED,
                documented.contains(&method),
                "{method} {path}"
            );
        }
    }
}

#[tokio::test]
async fn errors_share_one_envelope() {
    let server = Server::start().await;
    let missing = server
        .get("/api/v1/nothing", &[("x-request-id", "trace-1")])
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.header("x-request-id"), "trace-1");
    assert_eq!(missing.header("x-content-type-options"), "nosniff");
    let error = &missing.json()["error"];
    assert_eq!(error["code"], "not_found");
    assert_eq!(error["request_id"], "trace-1");

    let method = server
        .call(Method::DELETE, "/api/v1/dashboard", "", None)
        .await;
    assert_eq!(method.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(method.error_code(), "method_not_allowed");
    assert!(method.header(header::ALLOW).contains("GET"));

    let anonymous = server.get("/api/v1/media", &[]).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert!(
        anonymous
            .header(header::WWW_AUTHENTICATE)
            .starts_with("Bearer")
    );

    let malformed = server
        .send(request(
            Method::POST,
            "/api/v1/auth/login",
            &[("content-type", "application/json")],
            Body::from("{"),
        ))
        .await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
    assert_eq!(malformed.error_code(), "bad_request");

    let limit = server.state.config.server.max_json_body_bytes;
    let large = server
        .call(
            Method::POST,
            "/api/v1/auth/login",
            "",
            Some(json!({ "email": "a@example.com", "password": "x".repeat(limit) })),
        )
        .await;
    assert_eq!(large.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(large.error_code(), "payload_too_large");

    let page = server
        .get("/watch/nothing", &[("accept", "text/html,*/*")])
        .await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    assert!(page.header(header::CONTENT_TYPE).starts_with("text/html"));
}

#[tokio::test]
async fn overload_is_shed_but_health_checks_answer() {
    let server = Server::with(|config| {
        config.server.max_in_flight_requests = 0;
        config.transcoding.ffmpeg_path = "/nonexistent/ffmpeg".into();
    })
    .await;
    let shed = server.get("/api/v1/media", &[]).await;
    assert_eq!(shed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(shed.error_code(), "overloaded");
    assert_eq!(shed.header(header::RETRY_AFTER), "1");
    assert_eq!(server.get("/health/live", &[]).await.status, StatusCode::OK);
    let ready = server.get("/health/ready", &[]).await;
    assert_eq!(ready.status, StatusCode::SERVICE_UNAVAILABLE);
    let checks = &ready.json()["checks"];
    assert_eq!(checks["database"], "ok");
    assert_eq!(checks["storage"], "ok");
    assert_eq!(checks["transcoder"], "failed");
}

#[tokio::test]
async fn browser_sessions_require_a_csrf_token_and_end_on_password_change() {
    let server = Server::start().await;
    server.member("viewer").await;
    let wrong = server
        .login("viewer@example.com", "wrong-password-here")
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.error_code(), "invalid_credentials");

    let first = server.login("viewer@example.com", PASSWORD).await;
    let second = server.login("viewer@example.com", PASSWORD).await;
    let cookie = first.cookies();
    let token = first.json()["csrf_token"]
        .as_str()
        .expect("token")
        .to_owned();
    let change = |csrf: String| {
        let cookie = cookie.clone();
        let server = &server;
        async move {
            let body =
                json!({ "current_password": PASSWORD, "new_password": "another-long-password" });
            server
                .send(request(
                    Method::PUT,
                    "/api/v1/account/password",
                    &[
                        ("cookie", &cookie),
                        ("x-gulfstream-csrf", &csrf),
                        ("content-type", "application/json"),
                    ],
                    Body::from(body.to_string()),
                ))
                .await
        }
    };
    let rejected = change("forged".to_owned()).await;
    assert_eq!(rejected.status, StatusCode::FORBIDDEN);
    assert_eq!(rejected.error_code(), "csrf_rejected");
    assert_eq!(change(token).await.status, StatusCode::NO_CONTENT);

    let session = |cookie: String| {
        let server = &server;
        async move {
            server
                .get("/api/v1/auth/session", &[("cookie", &cookie)])
                .await
                .status
        }
    };
    assert_eq!(session(first.cookies()).await, StatusCode::OK);
    assert_eq!(session(second.cookies()).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_attempts_are_limited_per_client() {
    let server = Server::with(|config| config.protection.auth_attempts_per_minute = 2).await;
    let attempt = || async {
        let mut attempt = request(
            Method::POST,
            "/api/v1/auth/login",
            &[("content-type", "application/json")],
            Body::from(json!({ "email": "a@example.com", "password": "x" }).to_string()),
        );
        let peer: std::net::SocketAddr = "203.0.113.9:4000".parse().expect("address");
        attempt
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(peer));
        server.send(attempt).await
    };
    assert_eq!(attempt().await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(attempt().await.status, StatusCode::UNAUTHORIZED);
    let limited = attempt().await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        limited
            .header(header::RETRY_AFTER)
            .parse::<u64>()
            .is_ok_and(|seconds| seconds > 0)
    );
}

#[tokio::test]
async fn uploads_are_idempotent_and_validated() {
    let server = Server::start().await;
    let owner = server.member("owner").await;
    let authorization = format!("Bearer {}", owner.api_key);
    let upload = |key: &'static str, mime: &'static str| {
        let body = format!(
            "--b\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nHoliday\r\n\
             --b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.mp4\"\r\n\
             Content-Type: {mime}\r\n\r\n0123456789\r\n--b--\r\n"
        );
        server.send(request(
            Method::POST,
            "/api/v1/media",
            &[
                ("authorization", &authorization),
                ("content-type", "multipart/form-data; boundary=b"),
                ("idempotency-key", key),
            ],
            Body::from(body),
        ))
    };
    let first = upload("k1", "video/mp4").await;
    assert_eq!(first.status, StatusCode::ACCEPTED, "{:?}", first.json());
    let id = first.json()["id"].as_str().expect("id").to_owned();
    assert_eq!(
        first.header(header::LOCATION),
        format!("/api/v1/media/{id}")
    );
    assert_eq!(upload("k1", "video/mp4").await.json()["id"], id.as_str());
    assert_ne!(upload("k2", "video/mp4").await.json()["id"], id.as_str());
    let unsupported = upload("k3", "text/plain").await;
    assert_eq!(unsupported.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let list = server
        .call(
            Method::GET,
            "/api/v1/media?page_size=1",
            &owner.api_key,
            None,
        )
        .await
        .json();
    assert_eq!(list["total"], 2);
    assert_eq!(list["total_pages"], 2);
    assert_eq!(list["items"][0]["title"], "Holiday");
    let invalid = server
        .call(
            Method::GET,
            "/api/v1/media?status=unknown",
            &owner.api_key,
            None,
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);

    let stranger = server.member("stranger").await;
    let foreign = server
        .call(
            Method::GET,
            &format!("/api/v1/media/{id}"),
            &stranger.api_key,
            None,
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn streams_support_ranges_and_revalidation() {
    let server = Server::start().await;
    let owner = server.member("owner").await;
    let id = server.ready_media(&owner, "public").await;
    let source = format!("/stream/{id}/source");

    let full = server.get(&source, &[]).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.body, MEDIA_BYTES);
    assert_eq!(full.header(header::ACCEPT_RANGES), "bytes");
    let etag = full.header(header::ETAG).to_owned();

    let range = server.get(&source, &[("range", "bytes=2-4")]).await;
    assert_eq!(range.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(range.header(header::CONTENT_RANGE), "bytes 2-4/10");
    assert_eq!(range.header(header::CONTENT_LENGTH), "3");
    assert_eq!(range.body, b"234");

    let outside = server.get(&source, &[("range", "bytes=50-")]).await;
    assert_eq!(outside.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(outside.header(header::CONTENT_RANGE), "bytes */10");

    let stale = server
        .get(&source, &[("range", "bytes=2-4"), ("if-range", "\"old\"")])
        .await;
    assert_eq!(stale.status, StatusCode::OK);

    let unchanged = server.get(&source, &[("if-none-match", &etag)]).await;
    assert_eq!(unchanged.status, StatusCode::NOT_MODIFIED);
    assert!(unchanged.body.is_empty());

    let hotlink = server
        .get(&source, &[("sec-fetch-site", "cross-site")])
        .await;
    assert_eq!(hotlink.status, StatusCode::FORBIDDEN);

    crate::application::delivery::flush(&server.state)
        .await
        .expect("flush");
    let summary = server
        .call(
            Method::GET,
            "/api/v1/analytics/summary",
            &owner.api_key,
            None,
        )
        .await
        .json();
    assert_eq!(summary["totals"]["bytes_served"], 23);
}

#[tokio::test]
async fn private_media_opens_with_a_signed_link_only() {
    let server = Server::start().await;
    let owner = server.member("owner").await;
    let id = server.ready_media(&owner, "private").await;
    let watch = format!("/watch/{id}");
    let source = format!("/stream/{id}/source");
    assert_eq!(
        server.get(&watch, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        server.get(&source, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        server.get(&format!("/embed/{id}"), &[]).await.status,
        StatusCode::FORBIDDEN
    );

    let link = server
        .call(
            Method::POST,
            &format!("/api/v1/media/{id}/playback-tokens"),
            &owner.api_key,
            None,
        )
        .await
        .json();
    let token = link["token"].as_str().expect("token");
    let redeemed = server
        .get(&format!("{watch}?token={token}&t=1m5s"), &[])
        .await;
    assert_eq!(redeemed.status, StatusCode::SEE_OTHER);
    assert_eq!(redeemed.header(header::LOCATION), format!("{watch}?t=1m5s"));
    let cookie = redeemed
        .cookies()
        .split("; ")
        .next()
        .expect("cookie")
        .to_owned();

    let page = server
        .get(
            &format!("{watch}?t=1m5s"),
            &[("cookie", &cookie), ("user-agent", BROWSER)],
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let config = page.player_config();
    assert_eq!(config["start_seconds"], 65.0);
    assert_eq!(config["watch_url"], Value::Null);
    assert_eq!(config["ads"], Value::Null);
    assert_eq!(config["title"], "<Title> {{SITE_NAME}}");
    assert_eq!(
        server.get(&source, &[("cookie", &cookie)]).await.status,
        StatusCode::OK
    );

    // The viewing cookie is not a shareable link, and vice versa.
    let value = cookie.split_once('=').expect("cookie value").1;
    let reused = server.get(&format!("{watch}?token={value}"), &[]).await;
    assert_eq!(reused.status, StatusCode::UNAUTHORIZED);
    let link_cookie = format!("gulfstream_playback={token}");
    let reused = server.get(&source, &[("cookie", &link_cookie)]).await;
    assert_eq!(reused.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn views_are_counted_once_and_only_for_people() {
    let server = Server::with(|config| {
        config.protection.trusted_proxies = vec!["192.0.2.1/32".parse().expect("network")];
        config.geolocation.country_header = Some("cf-ipcountry".to_owned());
    })
    .await;
    let owner = server.member("owner").await;
    let id = server.ready_media(&owner, "public").await;
    let watch = format!("/watch/{id}");
    let authorization = format!("Bearer {}", owner.api_key);

    for headers in [
        vec![("user-agent", "Googlebot/2.1")],
        vec![("user-agent", BROWSER), ("authorization", &authorization)],
    ] {
        let page = server.get(&watch, &headers).await;
        assert_eq!(page.status, StatusCode::OK);
        assert_eq!(page.player_config()["event_url"], Value::Null);
    }
    let head = server
        .send(request(
            Method::HEAD,
            &watch,
            &[("user-agent", BROWSER)],
            Body::empty(),
        ))
        .await;
    assert_eq!(head.status, StatusCode::OK);
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM playback_sessions")
        .fetch_one(&server.state.pool)
        .await
        .expect("count");
    assert_eq!(sessions, 0);

    let mut visit = request(
        Method::GET,
        &watch,
        &[
            (
                "user-agent",
                "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile Safari",
            ),
            ("referer", "https://www.blog.example/post?private=1"),
            ("cf-ipcountry", "PT"),
        ],
        Body::empty(),
    );
    let proxy: std::net::SocketAddr = "192.0.2.1:9000".parse().expect("address");
    visit
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(proxy));
    let config = server.send(visit).await.player_config();
    let events = config["event_url"].as_str().expect("event URL").to_owned();
    let play = json!({ "kind": "play", "position_ms": 0, "watched_delta_ms": 0 });
    for _ in 0..3 {
        let reply = server
            .call(Method::POST, &events, "", Some(play.clone()))
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    // Watch time that the clock does not support is not credited.
    let cheat = json!({ "kind": "heartbeat", "position_ms": 500_000, "watched_delta_ms": 500_000 });
    server.call(Method::POST, &events, "", Some(cheat)).await;
    let forged = format!(
        "{}signature=AAAA",
        events.split("signature").next().expect("prefix")
    );
    assert_eq!(
        server
            .call(Method::POST, &forged, "", Some(play))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    let summary = server
        .call(
            Method::GET,
            &format!("/api/v1/analytics/summary?media_id={id}"),
            &owner.api_key,
            None,
        )
        .await
        .json();
    assert_eq!(summary["totals"]["views"], 1);
    assert_eq!(summary["totals"]["unique_viewers"], 1);
    assert!(
        summary["totals"]["watch_time_ms"]
            .as_i64()
            .expect("watch time")
            < 10_000
    );
    for (dimension, expected) in [
        ("country", "PT"),
        ("device", "mobile"),
        ("referrer", "blog.example"),
        ("surface", "watch"),
    ] {
        let breakdown = server
            .call(
                Method::GET,
                &format!("/api/v1/analytics/breakdown?dimension={dimension}"),
                &owner.api_key,
                None,
            )
            .await
            .json();
        assert_eq!(breakdown["items"][0]["value"], expected, "{dimension}");
        assert_eq!(breakdown["items"][0]["views"], 1, "{dimension}");
    }
}

#[tokio::test]
async fn ad_revenue_is_shared_and_paid_out() {
    let server = Server::with(|config| {
        config.monetization.hold_days = 0;
        config.monetization.minimum_payout_micros = 1_000;
    })
    .await;
    let admin = server.administrator("admin").await;
    let owner = server.member("owner").await;
    let id = server.ready_media(&owner, "public").await;

    let campaign = json!({
        "name": "Spring", "advertiser": "Acme", "kind": "direct", "status": "active",
        "placements": ["pre_roll"], "creative_url": "https://ads.example/spot.mp4",
        "click_url": "https://acme.example/", "cpm_micros": 10_000_000, "skip_after_seconds": 5,
    });
    let denied = server
        .call(
            Method::POST,
            "/api/v1/admin/campaigns",
            &owner.api_key,
            Some(campaign.clone()),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let created = server
        .call(
            Method::POST,
            "/api/v1/admin/campaigns",
            &admin.api_key,
            Some(campaign),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.json());

    // Ads run only for approved publishers.
    let ad_url = |page: Reply| {
        page.player_config()["ads"]["request_url"]
            .as_str()
            .expect("ad URL")
            .to_owned()
    };
    let watch = format!("/watch/{id}");
    let viewer = [("user-agent", BROWSER)];
    let pre_roll = json!({ "placement": "pre_roll" });
    let url = ad_url(server.get(&watch, &viewer).await);
    let none = server
        .call(Method::POST, &url, "", Some(pre_roll.clone()))
        .await;
    assert_eq!(none.json()["ad"], Value::Null);
    let applied = server
        .call(
            Method::POST,
            "/api/v1/monetization/application",
            &owner.api_key,
            Some(json!({ "accept_terms": true })),
        )
        .await
        .json();
    assert_eq!(applied["status"], "pending");
    let approved = server
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/accounts/{}", owner.id),
            &admin.api_key,
            Some(json!({ "monetization_status": "approved", "revenue_share_bps": 6000 })),
        )
        .await;
    assert_eq!(approved.status, StatusCode::OK);

    let ad = server
        .call(Method::POST, &url, "", Some(pre_roll.clone()))
        .await
        .json()["ad"]
        .clone();
    assert_eq!(ad["creative_url"], "https://ads.example/spot.mp4");
    assert!(ad.get("vast_url").is_none());
    let repeated = server.call(Method::POST, &url, "", Some(pre_roll)).await;
    assert_eq!(
        repeated.json()["ad"],
        Value::Null,
        "one pre-roll per session"
    );

    let events = ad["event_url"].as_str().expect("event URL").to_owned();
    let report = |kind: &'static str| {
        let events = events.clone();
        let server = &server;
        async move {
            server
                .call(Method::POST, &events, "", Some(json!({ "kind": kind })))
                .await
                .status
        }
    };
    assert_eq!(report("impression").await, StatusCode::CONFLICT);
    assert_eq!(report("start").await, StatusCode::NO_CONTENT);
    assert_eq!(
        report("impression").await,
        StatusCode::CONFLICT,
        "not on screen long enough"
    );
    let viewable = server.state.config.monetization.viewable_seconds;
    tokio::time::sleep(std::time::Duration::from_secs(viewable)).await;
    for _ in 0..2 {
        assert_eq!(report("impression").await, StatusCode::NO_CONTENT);
    }
    assert_eq!(report("click").await, StatusCode::NO_CONTENT);

    // A 10.00 CPM earns 0.01 per impression, 60 % of it for the publisher.
    let earnings = server
        .call(
            Method::GET,
            "/api/v1/monetization/earnings",
            &owner.api_key,
            None,
        )
        .await
        .json();
    assert_eq!(earnings["totals"]["impressions"], 1);
    assert_eq!(earnings["totals"]["clicks"], 1);
    assert_eq!(earnings["totals"]["gross_micros"], 10_000);
    assert_eq!(earnings["totals"]["publisher_micros"], 6_000);
    let by_country = server
        .call(
            Method::GET,
            "/api/v1/monetization/earnings/breakdown?dimension=country",
            &owner.api_key,
            None,
        )
        .await
        .json();
    assert_eq!(by_country["items"][0]["id"], "ZZ");

    let payouts = "/api/v1/monetization/payouts";
    let early = server
        .call(Method::POST, payouts, &owner.api_key, Some(json!({})))
        .await;
    assert_eq!(early.status, StatusCode::CONFLICT, "no payout method");
    let method = server
        .call(
            Method::PUT,
            "/api/v1/monetization/payout-method",
            &owner.api_key,
            Some(json!({ "method": "paypal", "details": "owner@example.com" })),
        )
        .await;
    assert_eq!(method.status, StatusCode::OK);
    let payout = server
        .call(Method::POST, payouts, &owner.api_key, Some(json!({})))
        .await;
    assert_eq!(payout.status, StatusCode::CREATED, "{:?}", payout.json());
    assert_eq!(payout.json()["amount_micros"], 6_000);
    let resolve = format!(
        "/api/v1/admin/payouts/{}",
        payout.json()["id"].as_str().expect("id")
    );
    let paid = json!({ "status": "paid", "reference": "TX-1" });
    let resolved = server
        .call(Method::PATCH, &resolve, &admin.api_key, Some(paid.clone()))
        .await;
    assert_eq!(resolved.json()["status"], "paid");
    let twice = server
        .call(Method::PATCH, &resolve, &admin.api_key, Some(paid))
        .await;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    let balance = server
        .call(Method::GET, "/api/v1/monetization", &owner.api_key, None)
        .await
        .json()["balance"]
        .clone();
    assert_eq!(balance["paid_micros"], 6_000);
    assert_eq!(balance["available_micros"], 0);
}

#[tokio::test]
async fn web_pages_carry_their_configuration() {
    let server = Server::start().await;
    for page in super::web::PAGES {
        let path = format!("/app{}", page.path.trim_end_matches('/'));
        let reply = server.get(&path.replace("{media_id}", "id"), &[]).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(
            reply
                .header(header::CONTENT_SECURITY_POLICY)
                .contains("frame-ancestors 'none'")
        );
        let html = String::from_utf8_lossy(&reply.body);
        assert!(!html.contains("{{"), "{path} has an unresolved placeholder");
        assert!(html.contains(page.title), "{path}");
    }
    let asset = server.get("/app/assets/app.js", &[]).await;
    assert_eq!(asset.status, StatusCode::OK);
    assert_eq!(asset.header(header::CACHE_CONTROL), "no-cache");
}
