use std::{sync::Arc, time::Duration};

use anyhow::Context;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

use crate::{
    application::{accounts::normalized_email, delivery},
    auth::AuthService,
    config::Config,
    domain::account::AccountRole,
    http,
    infrastructure::{
        database, geolocation::Geolocation, protection::Protection, storage::Storage,
    },
    state::AppState,
    util::time::now_text,
    workers,
};

/// Runs Gulfstream until the process receives a shutdown signal.
///
/// The function initializes tracing, storage, the database, HTTP routes, and
/// background workers from the supplied validated configuration. On shutdown,
/// open requests get `server.shutdown_grace_seconds` to finish, interrupted
/// media jobs return to the queue and pending statistics are written.
pub async fn run(config: Config) -> anyhow::Result<()> {
    initialize_tracing(&config)?;
    let bind = config.server.bind;
    let grace = Duration::from_secs(config.server.shutdown_grace_seconds);
    let state = build_state(config).await?;
    let removed = state.storage.remove_stale_temporary_files().await?;
    if removed > 0 {
        tracing::info!(removed, "removed temporary files of an earlier run");
    }
    let app = http::router::build(state.clone())?;
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("bind HTTP listener to {bind}"))?;
    let workers = workers::spawn(state.clone());

    tracing::info!(%bind, "gulfstream started");
    let signal = state.cancellation.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        tracing::info!("shutting down");
        signal.cancel();
    });
    // Peer addresses feed per-client rate limits and geolocation.
    let service = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = axum::serve(listener, service)
        .with_graceful_shutdown(state.cancellation.clone().cancelled_owned())
        .into_future();
    let deadline = async {
        state.cancellation.cancelled().await;
        tokio::time::sleep(grace).await;
    };
    let result = tokio::select! {
        result = server => result.context("serve HTTP application"),
        () = deadline => {
            tracing::warn!("closing connections that outlived the shutdown grace period");
            Ok(())
        }
    };

    state.cancellation.cancel();
    if tokio::time::timeout(grace, workers.wait()).await.is_err() {
        tracing::warn!("workers did not stop within the configured grace period");
    }
    if let Err(error) = delivery::flush(&state).await {
        tracing::error!(?error, "failed to persist served byte counts");
    }
    state.pool.close().await;
    result
}

/// Grants or removes the administrator role of an existing account.
///
/// # Errors
///
/// Returns an error when the database is unavailable or no account uses the
/// email address.
pub async fn set_administrator(config: &Config, email: &str, enabled: bool) -> anyhow::Result<()> {
    let email = normalized_email(email, config.registration.maximum_email_bytes)?;
    let role = if enabled {
        AccountRole::Admin
    } else {
        AccountRole::Member
    };
    let pool = database::connect(&config.database).await?;
    let updated = sqlx::query("UPDATE accounts SET role = ?, updated_at = ? WHERE email = ?")
        .bind(role.as_str())
        .bind(now_text())
        .bind(&email)
        .execute(&pool)
        .await?;
    pool.close().await;
    anyhow::ensure!(
        updated.rows_affected() == 1,
        "no account uses the email address {email}; register it first"
    );
    Ok(())
}

pub(crate) async fn build_state(config: Config) -> anyhow::Result<AppState> {
    let pool = database::connect(&config.database).await?;
    let storage = Storage::initialize(config.storage.clone()).await?;
    let player_template = tokio::fs::read_to_string(&config.player.template_path)
        .await
        .with_context(|| {
            format!(
                "read player template {}",
                config.player.template_path.display()
            )
        })?;
    require_markers(
        "player template",
        &player_template,
        http::playback::PLAYER_MARKERS,
    )?;
    let web_template = if config.web.enabled {
        let template = tokio::fs::read_to_string(&config.web.template_path)
            .await
            .with_context(|| format!("read web template {}", config.web.template_path.display()))?;
        require_markers("web template", &template, http::web::SHELL_MARKERS)?;
        template
    } else {
        String::new()
    };
    let geolocation = Geolocation::load(&config.geolocation)?;
    let protection = Protection::new(config.protection.clone());
    let auth = AuthService::new(
        pool.clone(),
        config.security.clone(),
        config.browser_auth.clone(),
    );
    Ok(AppState {
        pool,
        config: Arc::new(config),
        storage,
        auth,
        jobs_available: Arc::new(Notify::new()),
        cancellation: CancellationToken::new(),
        player_template: Arc::new(player_template),
        web_template: Arc::new(web_template),
        protection,
        geolocation: Arc::new(geolocation),
        delivery: Arc::default(),
    })
}

fn initialize_tracing(config: &Config) -> anyhow::Result<()> {
    let filter = EnvFilter::try_new(&config.observability.log_filter)?;
    if config.observability.json_logs {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer().json())
            .try_init()?;
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .try_init()?;
    }
    Ok(())
}

async fn shutdown_signal() {
    let control_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to install Ctrl+C signal handler");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "failed to install termination signal handler");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = control_c => {},
        () = terminate => {},
    }
}

fn require_markers(name: &str, template: &str, markers: &[&str]) -> anyhow::Result<()> {
    for marker in markers {
        anyhow::ensure!(
            template.contains(marker),
            "{name} is missing required marker {marker}"
        );
    }
    Ok(())
}
