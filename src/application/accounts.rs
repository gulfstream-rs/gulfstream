use axum::http::HeaderMap;
use serde::Deserialize;
use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use crate::{
    config::RegistrationMode,
    domain::{
        account::{
            Account, AccountRole, AccountStatus, ApiKeySummary, AuthenticatedAccount,
            AuthenticationMethod, IssuedApiKey,
        },
        monetization::MonetizationStatus,
    },
    error::AppError,
    state::AppState,
    util::time::now_text,
};

/// Columns of [`Account`]; append `WHERE` and friends.
pub const SELECT_ACCOUNT: &str = "SELECT accounts.id, accounts.email, accounts.display_name, \
        accounts.role, accounts.status, accounts.monetization_status, \
        accounts.storage_quota_bytes, accounts.created_at, accounts.updated_at, \
        (SELECT COALESCE(SUM(storage_bytes), 0) FROM media_files \
         WHERE media_files.account_id = accounts.id) AS storage_used_bytes \
     FROM accounts";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterAccount {
    pub email: String,
    pub display_name: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAccount {
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateApiKey {
    pub name: String,
}

pub async fn register(
    state: &AppState,
    headers: &HeaderMap,
    request: RegisterAccount,
) -> Result<Account, AppError> {
    authorize_registration(state, headers)?;
    let email = normalized_email(
        &request.email,
        state.config.registration.maximum_email_bytes,
    )?;
    let display_name = normalized_required(
        &request.display_name,
        "display_name",
        state.config.registration.maximum_display_name_bytes,
    )?;
    validate_password(state, &request.password)?;
    let password_hash = state.auth.hash_account_password(&request.password).await?;
    let id = Uuid::new_v4().to_string();
    let timestamp = now_text();
    let quota = i64::try_from(state.config.registration.default_storage_quota_bytes)
        .map_err(AppError::internal)?;
    sqlx::query(
        "INSERT INTO accounts \
         (id, email, display_name, password_hash, status, storage_quota_bytes, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&email)
    .bind(&display_name)
    .bind(password_hash)
    .bind(AccountStatus::Active.as_str())
    .bind(quota)
    .bind(&timestamp)
    .bind(&timestamp)
    .execute(&state.pool)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|database| database.is_unique_violation())
        {
            AppError::Conflict("an account with this email already exists".to_owned())
        } else {
            error.into()
        }
    })?;
    Ok(Account {
        id,
        email,
        display_name,
        role: AccountRole::Member.to_string(),
        status: AccountStatus::Active.to_string(),
        monetization_status: MonetizationStatus::Disabled.to_string(),
        storage_quota_bytes: quota,
        storage_used_bytes: 0,
        created_at: timestamp.clone(),
        updated_at: timestamp,
    })
}

pub async fn get_account(state: &AppState, account_id: &str) -> Result<Account, AppError> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT_ACCOUNT} WHERE accounts.id = ?"
    )))
    .bind(account_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("account not found".to_owned()))?;
    Ok(account_from_row(&row))
}

pub fn account_from_row(row: &SqliteRow) -> Account {
    Account {
        id: row.get("id"),
        email: row.get("email"),
        display_name: row.get("display_name"),
        role: row.get("role"),
        status: row.get("status"),
        monetization_status: row.get("monetization_status"),
        storage_quota_bytes: row.get("storage_quota_bytes"),
        storage_used_bytes: row.get("storage_used_bytes"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

pub async fn update(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: UpdateAccount,
) -> Result<Account, AppError> {
    let display_name = normalized_required(
        &request.display_name,
        "display_name",
        state.config.registration.maximum_display_name_bytes,
    )?;
    sqlx::query("UPDATE accounts SET display_name = ?, updated_at = ? WHERE id = ?")
        .bind(display_name)
        .bind(now_text())
        .bind(&authenticated.account_id)
        .execute(&state.pool)
        .await?;
    get_account(state, &authenticated.account_id).await
}

/// Changes the password and signs out every other browser session.
pub async fn change_password(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: ChangePassword,
) -> Result<(), AppError> {
    let AuthenticationMethod::BrowserSession { session_id } = &authenticated.method else {
        return Err(AppError::Forbidden(
            "passwords can only be changed from a browser session".to_owned(),
        ));
    };
    validate_password(state, &request.new_password)?;
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM accounts WHERE id = ?")
        .bind(&authenticated.account_id)
        .fetch_one(&state.pool)
        .await?;
    if request.current_password.len() > state.config.browser_auth.maximum_password_bytes
        || !state
            .auth
            .verify_account_password(&request.current_password, Some(&stored))
            .await?
    {
        return Err(AppError::Forbidden(
            "the current password is incorrect".to_owned(),
        ));
    }
    let password_hash = state
        .auth
        .hash_account_password(&request.new_password)
        .await?;
    sqlx::query("UPDATE accounts SET password_hash = ?, updated_at = ? WHERE id = ?")
        .bind(password_hash)
        .bind(now_text())
        .bind(&authenticated.account_id)
        .execute(&state.pool)
        .await?;
    state
        .auth
        .revoke_other_sessions(&authenticated.account_id, Some(session_id))
        .await
}

pub async fn list_api_keys(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
) -> Result<Vec<ApiKeySummary>, AppError> {
    let rows = sqlx::query(
        "SELECT id, name, created_at, last_used_at, revoked_at \
         FROM api_keys WHERE account_id = ? ORDER BY created_at DESC",
    )
    .bind(&authenticated.account_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| ApiKeySummary {
            id: row.get("id"),
            name: row.get("name"),
            created_at: row.get("created_at"),
            last_used_at: row.get("last_used_at"),
            revoked_at: row.get("revoked_at"),
        })
        .collect())
}

pub async fn create_api_key(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    request: CreateApiKey,
) -> Result<IssuedApiKey, AppError> {
    let name = normalized_required(
        &request.name,
        "name",
        state.config.registration.maximum_api_key_name_bytes,
    )?;
    state
        .auth
        .issue_api_key(&authenticated.account_id, &name)
        .await
}

pub async fn revoke_api_key(
    state: &AppState,
    authenticated: &AuthenticatedAccount,
    api_key_id: &str,
) -> Result<(), AppError> {
    let result = sqlx::query(
        "UPDATE api_keys SET revoked_at = ? WHERE id = ? AND account_id = ? AND revoked_at IS NULL",
    )
    .bind(now_text())
    .bind(api_key_id)
    .bind(&authenticated.account_id)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("API key not found".to_owned()));
    }
    Ok(())
}

pub fn normalized_email(value: &str, maximum_bytes: usize) -> Result<String, AppError> {
    let email = normalized_required(value, "email", maximum_bytes)?.to_lowercase();
    if !is_valid_email(&email) {
        return Err(AppError::BadRequest(
            "email must be syntactically valid".to_owned(),
        ));
    }
    Ok(email)
}

/// Trims a required text and enforces its byte limit.
pub fn normalized_required(
    value: &str,
    field: &str,
    maximum_bytes: usize,
) -> Result<String, AppError> {
    let normalized = value.trim();
    if normalized.is_empty() {
        return Err(AppError::BadRequest(format!("{field} is required")));
    }
    if normalized.len() > maximum_bytes {
        return Err(AppError::BadRequest(format!(
            "{field} exceeds the configured limit of {maximum_bytes} bytes"
        )));
    }
    Ok(normalized.to_owned())
}

fn authorize_registration(state: &AppState, headers: &HeaderMap) -> Result<(), AppError> {
    let registration = &state.config.registration;
    match registration.mode {
        RegistrationMode::Open => Ok(()),
        RegistrationMode::Disabled => {
            Err(AppError::Forbidden("registration is disabled".to_owned()))
        }
        RegistrationMode::AdminToken => {
            let supplied = headers
                .get(registration.admin_header_name.as_str())
                .and_then(|value| value.to_str().ok());
            match (registration.admin_token.as_deref(), supplied) {
                (Some(expected), Some(supplied))
                    if state.auth.admin_token_matches(expected, supplied) =>
                {
                    Ok(())
                }
                _ => Err(AppError::Forbidden(
                    "a valid registration token is required".to_owned(),
                )),
            }
        }
    }
}

fn validate_password(state: &AppState, password: &str) -> Result<(), AppError> {
    let limits = &state.config.browser_auth;
    if !(limits.minimum_password_bytes..=limits.maximum_password_bytes).contains(&password.len()) {
        return Err(AppError::BadRequest(format!(
            "password must contain between {} and {} bytes",
            limits.minimum_password_bytes, limits.maximum_password_bytes
        )));
    }
    Ok(())
}

fn is_valid_email(value: &str) -> bool {
    if value
        .bytes()
        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return false;
    }
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !local.contains('@')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}
