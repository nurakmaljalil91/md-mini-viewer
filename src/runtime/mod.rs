use std::future::Future;
use std::sync::Arc;

use gpui_kit::{App, Global};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::oneshot;

/// Shared multi-threaded Tokio runtime stored as a GPUI [`Global`].
///
/// All disk I/O and (in Phase 2) SSH/SFTP I/O execute on this runtime so the
/// GPUI main thread is never blocked.
#[derive(Clone)]
pub struct TokioRuntime {
    inner: Arc<Runtime>,
}

impl Global for TokioRuntime {}

impl TokioRuntime {
    pub fn init(cx: &mut App) {
        let rt = Builder::new_multi_thread()
            .enable_all()
            .thread_name("md-mini-viewer-io")
            .build()
            .expect("failed to create Tokio background runtime");
        cx.set_global(Self {
            inner: Arc::new(rt),
        });
    }

    pub fn global(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    /// Spawn a future on the Tokio runtime and return a future that can be
    /// `.await`ed from GPUI's `cx.spawn(...)`.
    pub fn spawn<F, T>(&self, fut: F) -> impl Future<Output = anyhow::Result<T>>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.inner.spawn(async move {
            let result = fut.await;
            let _ = tx.send(result);
        });
        async move {
            rx.await
                .map_err(|_| anyhow::anyhow!("background I/O task cancelled"))
        }
    }
}
