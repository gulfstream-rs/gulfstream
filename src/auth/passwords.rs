use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};

use crate::{config::BrowserAuthConfig, error::AppError};

use super::AuthService;

impl AuthService {
    pub async fn hash_account_password(&self, password: &str) -> Result<String, AppError> {
        let password = password.to_owned();
        self.compute(move |argon2| {
            argon2
                .hash_password(password.as_bytes())
                .map(|hash| hash.to_string())
                .map_err(|error| anyhow::anyhow!("hash password: {error}"))
        })
        .await
    }

    /// Verifies a password. Without a stored hash the same work is done and
    /// `false` returned, so response times do not reveal which emails exist.
    pub async fn verify_account_password(
        &self,
        password: &str,
        expected_hash: Option<&str>,
    ) -> Result<bool, AppError> {
        let Some(expected_hash) = expected_hash.map(str::to_owned) else {
            self.hash_account_password(password).await?;
            return Ok(false);
        };
        let password = password.to_owned();
        self.compute(move |argon2| {
            let hash = PasswordHash::new(&expected_hash)
                .map_err(|error| anyhow::anyhow!("parse stored password hash: {error}"))?;
            Ok(argon2.verify_password(password.as_bytes(), &hash).is_ok())
        })
        .await
    }

    /// Runs memory-hard hashing outside the async worker threads.
    async fn compute<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Argon2<'_>) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<T, AppError> {
        let browser = self.browser.clone();
        tokio::task::spawn_blocking(move || operation(&hasher(&browser)?))
            .await
            .map_err(AppError::internal)?
            .map_err(AppError::internal)
    }
}

fn hasher(config: &BrowserAuthConfig) -> anyhow::Result<Argon2<'_>> {
    let params = Params::new(
        config.password_argon2_memory_kib,
        config.password_argon2_iterations,
        config.password_argon2_parallelism,
        None,
    )
    .map_err(|error| anyhow::anyhow!("invalid Argon2 parameters: {error}"))?;
    Argon2::new_with_secret(
        config.password_pepper.as_bytes(),
        Algorithm::Argon2id,
        Version::V0x13,
        params,
    )
    .map_err(|error| anyhow::anyhow!("invalid password pepper: {error}"))
}
