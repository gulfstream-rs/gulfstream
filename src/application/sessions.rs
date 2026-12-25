use serde::Deserialize;
use sqlx::Row;

use crate::{
    auth::BrowserSessionIssue,
    domain::account::{Account, AccountStatus},
    error::AppError,
    state::AppState,
};

use super::accounts;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

pub async fn login(
    state: &AppState,
    request: LoginRequest,
) -> Result<(Account, BrowserSessionIssue), AppError> {
    if request.password.is_empty()
        || request.password.len() > state.config.browser_auth.maximum_password_bytes
    {
        return Err(AppError::InvalidCredentials);
    }
    let email = accounts::normalized_email(
        &request.email,
        state.config.registration.maximum_email_bytes,
    )
    .map_err(|_| AppError::InvalidCredentials)?;
    let row = sqlx::query("SELECT id, password_hash, status FROM accounts WHERE email = ?")
        .bind(email)
        .fetch_optional(&state.pool)
        .await?;
    let password_hash = row
        .as_ref()
        .map(|row| row.get::<String, _>("password_hash"));
    let verified = state
        .auth
        .verify_account_password(&request.password, password_hash.as_deref())
        .await?;
    let Some(row) = row.filter(|_| verified) else {
        return Err(AppError::InvalidCredentials);
    };
    // Reported only to someone who knows the password.
    if row.get::<String, _>("status") != AccountStatus::Active.as_str() {
        return Err(AppError::AccountSuspended);
    }
    let account_id: String = row.get("id");
    let session = state.auth.issue_browser_session(&account_id).await?;
    let account = accounts::get_account(state, &account_id).await?;
    Ok((account, session))
}
