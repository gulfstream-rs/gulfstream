use axum::http::HeaderMap;
use jiff::Timestamp;
use sqlx::{Row, sqlite::SqliteRow};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{
    cookie,
    domain::account::{AccountRole, AccountStatus, AuthenticatedAccount, AuthenticationMethod},
    error::AppError,
    util::time::{format_timestamp, now_text, parse_timestamp, shift_seconds},
};

use super::{
    AuthService, BrowserSessionIssue, api_keys::has_authorization_header, keyed_hash, random_token,
    refreshed_last_use,
};

impl AuthService {
    pub async fn authenticate(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedAccount, AppError> {
        if has_authorization_header(headers) {
            self.authenticate_api_key(headers).await
        } else {
            self.authenticate_session(headers, false).await
        }
    }

    pub async fn authenticate_for_write(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedAccount, AppError> {
        if has_authorization_header(headers) {
            self.authenticate_api_key(headers).await
        } else {
            self.authenticate_session(headers, true).await
        }
    }

    /// Authenticates an administrator reading data.
    pub async fn authenticate_admin(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedAccount, AppError> {
        require_admin(self.authenticate(headers).await?)
    }

    /// Authenticates an administrator changing data.
    pub async fn authenticate_admin_for_write(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedAccount, AppError> {
        require_admin(self.authenticate_for_write(headers).await?)
    }

    /// Returns the current browser session with its CSRF token. The token is
    /// derived from the session, so every open tab holds the same valid one.
    pub async fn current_browser_session(
        &self,
        headers: &HeaderMap,
    ) -> Result<BrowserSessionIssue, AppError> {
        let session_token = cookie::read(headers, &self.browser.session_cookie_name)
            .ok_or(AppError::Unauthorized)?;
        let authenticated = self.authenticate_session(headers, false).await?;
        let AuthenticationMethod::BrowserSession { session_id } = authenticated.method else {
            return Err(AppError::Unauthorized);
        };
        let expires_at: String =
            sqlx::query_scalar("SELECT expires_at FROM browser_sessions WHERE id = ?")
                .bind(&session_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(AppError::Unauthorized)?;
        Ok(BrowserSessionIssue {
            account_id: authenticated.account_id,
            csrf_token: self.csrf_token(&session_token)?,
            session_token,
            expires_at,
        })
    }

    pub async fn issue_browser_session(
        &self,
        account_id: &str,
    ) -> Result<BrowserSessionIssue, AppError> {
        let session_token = random_token();
        let now = Timestamp::now();
        let timestamp = format_timestamp(now);
        let expires_at = format_timestamp(shift_seconds(now, self.browser.session_ttl_seconds));
        let mut transaction = self.pool.begin().await?;
        sqlx::query("DELETE FROM browser_sessions WHERE expires_at <= ?")
            .bind(&timestamp)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "INSERT INTO browser_sessions \
             (id, account_id, token_hash, created_at, last_used_at, expires_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(account_id)
        .bind(self.session_hash(&session_token)?)
        .bind(&timestamp)
        .bind(&timestamp)
        .bind(&expires_at)
        .execute(&mut *transaction)
        .await?;
        // Signing in beyond the limit ends the oldest sessions.
        sqlx::query(
            "DELETE FROM browser_sessions WHERE id IN ( \
                SELECT id FROM browser_sessions WHERE account_id = ? \
                ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?)",
        )
        .bind(account_id)
        .bind(i64::from(self.browser.maximum_sessions_per_account))
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(BrowserSessionIssue {
            account_id: account_id.to_owned(),
            csrf_token: self.csrf_token(&session_token)?,
            session_token,
            expires_at,
        })
    }

    pub async fn revoke_browser_session(
        &self,
        session_id: &str,
        account_id: &str,
    ) -> Result<(), AppError> {
        sqlx::query("DELETE FROM browser_sessions WHERE id = ? AND account_id = ?")
            .bind(session_id)
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Ends every session of an account except, optionally, the current one.
    pub async fn revoke_other_sessions(
        &self,
        account_id: &str,
        keep_session_id: Option<&str>,
    ) -> Result<(), AppError> {
        sqlx::query("DELETE FROM browser_sessions WHERE account_id = ? AND id IS NOT ?")
            .bind(account_id)
            .bind(keep_session_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Removes sessions past their absolute or idle deadline.
    pub async fn purge_expired_browser_sessions(&self) -> Result<u64, AppError> {
        let idle_since =
            shift_seconds(Timestamp::now(), -self.browser.session_idle_timeout_seconds);
        let result =
            sqlx::query("DELETE FROM browser_sessions WHERE expires_at <= ? OR last_used_at <= ?")
                .bind(now_text())
                .bind(format_timestamp(idle_since))
                .execute(&self.pool)
                .await?;
        Ok(result.rows_affected())
    }

    async fn authenticate_session(
        &self,
        headers: &HeaderMap,
        require_csrf: bool,
    ) -> Result<AuthenticatedAccount, AppError> {
        let token = cookie::read(headers, &self.browser.session_cookie_name)
            .ok_or(AppError::Unauthorized)?;
        let row = sqlx::query(
            "SELECT browser_sessions.id, browser_sessions.account_id, \
                    browser_sessions.last_used_at, browser_sessions.expires_at, \
                    accounts.status, accounts.role \
             FROM browser_sessions JOIN accounts ON accounts.id = browser_sessions.account_id \
             WHERE browser_sessions.token_hash = ?",
        )
        .bind(self.session_hash(&token)?)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AppError::Unauthorized)?;
        let session_id: String = row.get("id");
        let account_id: String = row.get("account_id");
        let role = account_access(&row)?;
        let now = Timestamp::now();
        let last_used_at: String = row.get("last_used_at");
        let idle_deadline = shift_seconds(
            parse_timestamp(&last_used_at)?,
            self.browser.session_idle_timeout_seconds,
        );
        if now >= parse_timestamp(&row.get::<String, _>("expires_at"))? || now >= idle_deadline {
            self.revoke_browser_session(&session_id, &account_id)
                .await?;
            return Err(AppError::Unauthorized);
        }
        if require_csrf {
            let supplied = headers
                .get(self.browser.csrf_header_name.as_str())
                .map(|value| value.as_bytes())
                .unwrap_or_default();
            if !bool::from(supplied.ct_eq(self.csrf_token(&token)?.as_bytes())) {
                return Err(AppError::CsrfRejected);
            }
        }
        if let Some(refreshed) = refreshed_last_use(Some(&last_used_at), now)? {
            sqlx::query("UPDATE browser_sessions SET last_used_at = ? WHERE id = ?")
                .bind(refreshed)
                .bind(&session_id)
                .execute(&self.pool)
                .await?;
        }
        Ok(AuthenticatedAccount {
            account_id,
            role,
            method: AuthenticationMethod::BrowserSession { session_id },
        })
    }

    fn session_hash(&self, token: &str) -> Result<String, AppError> {
        keyed_hash(
            self.browser.session_signing_key.as_bytes(),
            b"session",
            token,
        )
    }

    fn csrf_token(&self, session_token: &str) -> Result<String, AppError> {
        keyed_hash(
            self.browser.session_signing_key.as_bytes(),
            b"csrf",
            session_token,
        )
    }
}

/// Reads the role of an authenticated row and rejects suspended accounts.
pub(super) fn account_access(row: &SqliteRow) -> Result<AccountRole, AppError> {
    if row.get::<String, _>("status") != AccountStatus::Active.as_str() {
        return Err(AppError::AccountSuspended);
    }
    row.get::<String, _>("role")
        .parse()
        .map_err(|()| AppError::internal(anyhow::anyhow!("database contains an unknown role")))
}

fn require_admin(account: AuthenticatedAccount) -> Result<AuthenticatedAccount, AppError> {
    if account.role == AccountRole::Admin {
        Ok(account)
    } else {
        Err(AppError::Forbidden(
            "this operation requires an administrator account".to_owned(),
        ))
    }
}
