use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use axum::body::Bytes;
use futures_util::Stream;
use tokio_util::io::ReaderStream;

use crate::application::delivery::{DeliveryKey, DeliveryLedger};

/// Counts the bytes handed to the connection, also when the client leaves
/// early.
pub(super) struct CountedStream {
    inner: ReaderStream<tokio::io::Take<tokio::fs::File>>,
    ledger: Arc<DeliveryLedger>,
    key: Option<DeliveryKey>,
    bytes: u64,
}

impl CountedStream {
    pub(super) fn new(
        inner: ReaderStream<tokio::io::Take<tokio::fs::File>>,
        ledger: Arc<DeliveryLedger>,
        key: DeliveryKey,
    ) -> Self {
        Self {
            inner,
            ledger,
            key: Some(key),
            bytes: 0,
        }
    }
}

impl Stream for CountedStream {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let next = Pin::new(&mut self.inner).poll_next(context);
        if let Poll::Ready(Some(Ok(bytes))) = &next {
            self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        }
        next
    }
}

impl Drop for CountedStream {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.ledger.add(key, self.bytes);
        }
    }
}
