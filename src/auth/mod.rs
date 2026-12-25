mod api_keys;
mod passwords;
mod playback;
mod sessions;

use std::sync::Arc;

use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use sha2::Sha256;
use sqlx::SqlitePool;
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub use playback::PlaybackTokenKind;

use crate::{
    config::{BrowserAuthConfig, SecurityConfig},
    error::AppError,
    util::time::{format_timestamp, parse_timestamp},
};

type HmacSha256 = Hmac<Sha256>;

/// Last-use times are informational; writing them on every request would turn
/// reads into database writes.
const LAST_USED_RESOLUTION_SECONDS: i64 = 60;

#[derive(Clone, Debug)]
pub struct AuthService {
    pool: SqlitePool,
    security: Arc<SecurityConfig>,
    browser: Arc<BrowserAuthConfig>,
}

#[derive(Clone, Debug)]
pub struct BrowserSessionIssue {
    pub account_id: String,
    pub session_token: String,
    pub csrf_token: String,
    pub expires_at: String,
}

impl AuthService {
    #[must_use]
    pub fn new(pool: SqlitePool, security: SecurityConfig, browser: BrowserAuthConfig) -> Self {
        Self {
            pool,
            security: Arc::new(security),
            browser: Arc::new(browser),
        }
    }

    #[must_use]
    pub fn admin_token_matches(&self, expected: &str, supplied: &str) -> bool {
        expected.as_bytes().ct_eq(supplied.as_bytes()).into()
    }
}

/// Keyed HMAC-SHA-256 with domain separation by `purpose`.
pub fn keyed_hash(key: &[u8], purpose: &[u8], value: &str) -> Result<String, AppError> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).map_err(AppError::internal)?;
    mac.update(purpose);
    mac.update(&[0]);
    mac.update(value.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// 244 bits of randomness as hexadecimal text.
fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Returns the value to store when a last-use time is worth refreshing.
fn refreshed_last_use(previous: Option<&str>, now: Timestamp) -> Result<Option<String>, AppError> {
    let stale = match previous {
        Some(previous) => {
            now.duration_since(parse_timestamp(previous)?).as_secs() >= LAST_USED_RESOLUTION_SECONDS
        }
        None => true,
    };
    Ok(stale.then(|| format_timestamp(now)))
}
