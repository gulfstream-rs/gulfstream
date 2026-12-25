//! Public watch page, playback analytics events and media streaming routes.

mod assets;
mod oembed;
mod range;
mod stream;
mod watch;

use axum::http::HeaderMap;

use crate::{application::media::MediaRecord, error::AppError, state::AppState};

pub(super) use assets::serve_poster;
pub use assets::{master_playlist, poster, source, variant_asset};
pub use oembed::oembed;
pub use watch::{PLAYER_MARKERS, embed, playback_event, watch};

fn ensure_ready(record: &MediaRecord) -> Result<(), AppError> {
    if record.status == "ready" {
        Ok(())
    } else {
        Err(AppError::MediaNotReady)
    }
}

/// Whether viewers may fetch the original upload. It is always available
/// when no HLS renditions exist, because it is then the only playable file.
fn original_exposed(state: &AppState, hls_available: bool) -> bool {
    !hls_available || state.config.protection.expose_original_with_hls
}

/// Whether the request carries credentials of the media owner.
async fn is_owner(state: &AppState, record: &MediaRecord, headers: &HeaderMap) -> bool {
    state
        .auth
        .authenticate(headers)
        .await
        .is_ok_and(|authenticated| authenticated.account_id == record.account_id)
}
