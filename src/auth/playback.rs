use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{KeyInit, Mac};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::AppError;

use super::{AuthService, HmacSha256};

/// Purpose of a private-playback token.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackTokenKind {
    /// Short-lived token inside a shared URL.
    Link,
    /// Viewing authorization stored in an HttpOnly cookie. It cannot be used
    /// as a link, which would extend the lifetime chosen by the owner.
    Session,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaybackClaims {
    kind: PlaybackTokenKind,
    media_id: String,
    account_id: String,
    expires_at: i64,
}

/// Domain separation of signatures made with the playback key.
const TOKEN_CONTEXT: &[u8] = b"gulfstream:playback-token:v2\0";
const SESSION_CONTEXT: &[u8] = b"gulfstream:playback-session:v1\0";
const IMPRESSION_CONTEXT: &[u8] = b"gulfstream:ad-impression:v1\0";

impl AuthService {
    /// Seconds for which a token of this kind is valid.
    #[must_use]
    pub fn playback_ttl_seconds(&self, kind: PlaybackTokenKind) -> i64 {
        match kind {
            PlaybackTokenKind::Link => self.security.playback_token_ttl_seconds,
            PlaybackTokenKind::Session => self.security.playback_session_ttl_seconds,
        }
    }

    pub fn sign_playback_token(
        &self,
        kind: PlaybackTokenKind,
        media_id: &str,
        account_id: &str,
    ) -> Result<String, AppError> {
        let claims = PlaybackClaims {
            kind,
            media_id: media_id.to_owned(),
            account_id: account_id.to_owned(),
            expires_at: Timestamp::now()
                .as_second()
                .saturating_add(self.playback_ttl_seconds(kind)),
        };
        let encoded =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).map_err(AppError::internal)?);
        let signature = self.sign(TOKEN_CONTEXT, &encoded)?;
        Ok(format!("{encoded}.{signature}"))
    }

    pub fn verify_playback_token(
        &self,
        kind: PlaybackTokenKind,
        token: &str,
        media_id: &str,
        account_id: &str,
    ) -> Result<(), AppError> {
        let (encoded, signature) = token.split_once('.').ok_or(AppError::Unauthorized)?;
        if !self.verify(TOKEN_CONTEXT, encoded, signature) {
            return Err(AppError::Unauthorized);
        }
        let claims = URL_SAFE_NO_PAD
            .decode(encoded)
            .ok()
            .and_then(|payload| serde_json::from_slice::<PlaybackClaims>(&payload).ok())
            .ok_or(AppError::Unauthorized)?;
        if claims.kind != kind
            || claims.media_id != media_id
            || claims.account_id != account_id
            || claims.expires_at < Timestamp::now().as_second()
        {
            return Err(AppError::Unauthorized);
        }
        Ok(())
    }

    /// Signs a playback session identifier so analytics events can be
    /// authorized without cookies (third-party embeds often cannot use them).
    pub fn sign_playback_session(&self, session_id: &str) -> Result<String, AppError> {
        self.sign(SESSION_CONTEXT, session_id)
    }

    #[must_use]
    pub fn verify_playback_session(&self, session_id: &str, signature: &str) -> bool {
        self.verify(SESSION_CONTEXT, session_id, signature)
    }

    /// Signs an ad impression so only the player that received it can report
    /// its events.
    pub fn sign_impression(&self, impression_id: &str) -> Result<String, AppError> {
        self.sign(IMPRESSION_CONTEXT, impression_id)
    }

    #[must_use]
    pub fn verify_impression(&self, impression_id: &str, signature: &str) -> bool {
        self.verify(IMPRESSION_CONTEXT, impression_id, signature)
    }

    fn mac(&self, context: &[u8], value: &str) -> Result<HmacSha256, AppError> {
        let mut mac =
            <HmacSha256 as KeyInit>::new_from_slice(self.security.playback_signing_key.as_bytes())
                .map_err(AppError::internal)?;
        mac.update(context);
        mac.update(value.as_bytes());
        Ok(mac)
    }

    fn sign(&self, context: &[u8], value: &str) -> Result<String, AppError> {
        Ok(URL_SAFE_NO_PAD.encode(self.mac(context, value)?.finalize().into_bytes()))
    }

    fn verify(&self, context: &[u8], value: &str, signature: &str) -> bool {
        let Ok(supplied) = URL_SAFE_NO_PAD.decode(signature) else {
            return false;
        };
        self.mac(context, value)
            .is_ok_and(|mac| mac.verify_slice(&supplied).is_ok())
    }
}
