use axum::http::HeaderMap;
use jiff::Timestamp;
use sqlx::Row;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{
    domain::account::{AuthenticatedAccount, AuthenticationMethod, IssuedApiKey},
    error::AppError,
    util::time::now_text,
};

use super::{AuthService, keyed_hash, random_token, refreshed_last_use, sessions::account_access};

/// API secrets are 244 random bits, so a fast keyed hash is sufficient and
/// keeps authentication cheap; memory-hard hashing is for human passwords.
const API_KEY_PURPOSE: &[u8] = b"api-key";

impl AuthService {
    pub(super) async fn authenticate_api_key(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedAccount, AppError> {
        let token = bearer_token(headers).ok_or(AppError::Unauthorized)?;
        let (key_id, secret) = parse_api_key(token, &self.security.api_key_prefix)?;
        let row = sqlx::query(
            "SELECT api_keys.id, api_keys.account_id, api_keys.secret_hash, \
                    api_keys.last_used_at, accounts.status, accounts.role \
             FROM api_keys JOIN accounts ON accounts.id = api_keys.account_id \
             WHERE api_keys.key_id = ? AND api_keys.revoked_at IS NULL",
        )
        .bind(key_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AppError::Unauthorized)?;
        let expected: String = row.get("secret_hash");
        let supplied = self.api_key_hash(secret)?;
        if !bool::from(supplied.as_bytes().ct_eq(expected.as_bytes())) {
            return Err(AppError::Unauthorized);
        }
        let role = account_access(&row)?;
        let previous: Option<String> = row.get("last_used_at");
        if let Some(last_used_at) = refreshed_last_use(previous.as_deref(), Timestamp::now())? {
            sqlx::query("UPDATE api_keys SET last_used_at = ? WHERE id = ?")
                .bind(last_used_at)
                .bind(row.get::<String, _>("id"))
                .execute(&self.pool)
                .await?;
        }
        Ok(AuthenticatedAccount {
            account_id: row.get("account_id"),
            role,
            method: AuthenticationMethod::ApiKey,
        })
    }

    pub async fn issue_api_key(
        &self,
        account_id: &str,
        name: &str,
    ) -> Result<IssuedApiKey, AppError> {
        let id = Uuid::new_v4().to_string();
        let key_id = Uuid::new_v4().simple().to_string()[..16].to_owned();
        let secret = random_token();
        let created_at = now_text();
        sqlx::query(
            "INSERT INTO api_keys (id, account_id, key_id, name, secret_hash, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(account_id)
        .bind(&key_id)
        .bind(name)
        .bind(self.api_key_hash(&secret)?)
        .bind(&created_at)
        .execute(&self.pool)
        .await?;
        Ok(IssuedApiKey {
            id,
            name: name.to_owned(),
            api_key: format!("{}_{key_id}_{secret}", self.security.api_key_prefix),
            created_at,
        })
    }

    fn api_key_hash(&self, secret: &str) -> Result<String, AppError> {
        keyed_hash(
            self.security.api_key_pepper.as_bytes(),
            API_KEY_PURPOSE,
            secret,
        )
    }
}

pub(super) fn has_authorization_header(headers: &HeaderMap) -> bool {
    headers.contains_key(axum::http::header::AUTHORIZATION)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

fn parse_api_key<'a>(
    token: &'a str,
    expected_prefix: &str,
) -> Result<(&'a str, &'a str), AppError> {
    let mut parts = token.splitn(3, '_');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(prefix), Some(key_id), Some(secret))
            if prefix == expected_prefix && !key_id.is_empty() && !secret.is_empty() =>
        {
            Ok((key_id, secret))
        }
        _ => Err(AppError::Unauthorized),
    }
}
