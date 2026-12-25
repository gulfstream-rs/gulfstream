use std::path::Path;

use axum::{
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{http::extract::ApiJson, state::AppState};

#[derive(Debug, Serialize)]
pub struct Liveness {
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Readiness {
    /// `ready`, or `unavailable` when a check failed.
    pub status: &'static str,
    pub checks: Checks,
}

/// Result per dependency: `ok`, `failed` or `disabled`.
#[derive(Debug, Serialize)]
pub struct Checks {
    pub database: &'static str,
    pub storage: &'static str,
    pub transcoder: &'static str,
}

const OK: &str = "ok";
const FAILED: &str = "failed";
const DISABLED: &str = "disabled";

pub async fn live() -> ApiJson<Liveness> {
    ApiJson(Liveness { status: OK })
}

/// Reports whether the dependencies work. Details of a failure are logged.
pub async fn ready(State(state): State<AppState>) -> Response {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.pool)
        .await;
    let storage = state.storage.check_writable().await;
    let transcoding = &state.config.transcoding;
    let transcoder = if transcoding.enabled {
        let mut result = OK;
        for path in [&transcoding.ffmpeg_path, &transcoding.ffprobe_path] {
            if !is_available(path).await {
                tracing::error!(path = %path.display(), "transcoding tool is missing");
                result = FAILED;
            }
        }
        result
    } else {
        DISABLED
    };
    let checks = Checks {
        database: outcome("database", database),
        storage: outcome("storage", storage),
        transcoder,
    };
    let healthy = [checks.database, checks.storage, checks.transcoder]
        .iter()
        .all(|check| *check != FAILED);
    let (status, text) = if healthy {
        (StatusCode::OK, "ready")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    };
    (
        status,
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        ApiJson(Readiness {
            status: text,
            checks,
        }),
    )
        .into_response()
}

fn outcome<T, E: std::fmt::Display>(name: &str, result: Result<T, E>) -> &'static str {
    match result {
        Ok(_) => OK,
        Err(error) => {
            tracing::error!(check = name, %error, "readiness check failed");
            FAILED
        }
    }
}

/// Resolves a tool the way the operating system does: a bare name is looked
/// up in `PATH`.
async fn is_available(tool: &Path) -> bool {
    if tool.components().count() > 1 {
        return is_file(tool).await;
    }
    for directory in std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
    {
        let candidate = directory.join(tool);
        if is_file(&candidate).await
            || is_file(&candidate.with_extension(std::env::consts::EXE_EXTENSION)).await
        {
            return true;
        }
    }
    false
}

async fn is_file(path: &Path) -> bool {
    tokio::fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.is_file())
}
