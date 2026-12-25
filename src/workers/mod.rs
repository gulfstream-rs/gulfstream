use std::{future::Future, time::Duration};

use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::state::AppState;

mod maintenance;
mod media;

/// Pause before a crashed worker starts again.
const RESTART_DELAY: Duration = Duration::from_secs(1);

/// Starts all background workers; wait on the tracker after cancelling
/// `state.cancellation`.
pub fn spawn(state: AppState) -> TaskTracker {
    let tracker = TaskTracker::new();
    for index in 0..state.config.jobs.worker_count {
        let worker = state.clone();
        supervise(&tracker, "media", state.cancellation.clone(), move || {
            media::run(worker.clone(), index)
        });
    }
    let worker = state.clone();
    supervise(
        &tracker,
        "maintenance",
        state.cancellation.clone(),
        move || maintenance::run(worker.clone()),
    );
    tracker.close();
    tracker
}

/// Restarts a worker that panicked, so one bad input cannot stop processing.
fn supervise<F, W>(
    tracker: &TaskTracker,
    name: &'static str,
    cancellation: CancellationToken,
    start: F,
) where
    F: Fn() -> W + Send + 'static,
    W: Future<Output = ()> + Send + 'static,
{
    tracker.spawn(async move {
        while let Err(error) = tokio::spawn(start()).await {
            tracing::error!(%error, worker = name, "worker crashed; restarting");
            tokio::select! {
                () = cancellation.cancelled() => return,
                () = tokio::time::sleep(RESTART_DELAY) => {},
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn crashed_workers_are_restarted() {
        let tracker = TaskTracker::new();
        let starts = Arc::new(AtomicU32::new(0));
        let counter = starts.clone();
        supervise(&tracker, "test", CancellationToken::new(), move || {
            let counter = counter.clone();
            async move {
                assert!(counter.fetch_add(1, Ordering::SeqCst) >= 2, "crash twice");
            }
        });
        tracker.close();
        tracker.wait().await;
        assert_eq!(starts.load(Ordering::SeqCst), 3);
    }
}
