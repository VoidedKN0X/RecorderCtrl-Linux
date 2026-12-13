// SPDX-License-Identifier: GPL-3.0-only
//! The bridge between GTK's main loop, worker threads and the small Tokio runtime the keyring
//! client (oo7) needs. GTK widgets live on the main thread; heavy work (files, GStreamer
//! scans, whisper) runs on worker threads with [`spawn`], and the result comes back to the
//! main loop.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::Runtime;

static RT: OnceLock<Runtime> = OnceLock::new();

pub fn rt() -> &'static Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("recorderctrl-rt").enable_all().build().expect("could not start the Tokio runtime"))
}

/// Runs `fut` on Tokio and returns its output to whoever awaits this (usually the GTK main loop).
pub async fn run<F, T>(fut: F) -> T
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    match rt().spawn(fut).await {
        Ok(v) => v,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

/// Runs `fut` to the end from a worker thread (never from the main thread or inside Tokio).
pub fn block_on<F: Future>(fut: F) -> F::Output {
    rt().block_on(fut)
}

/// Spawns a future on the GTK main loop (for code that touches widgets).
pub fn spawn_local<F: Future<Output = ()> + 'static>(fut: F) {
    gtk::glib::MainContext::default().spawn_local(fut);
}

/// Runs `work` on a worker thread and hands its result to `done` on the GTK main thread.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = async_channel::bounded::<T>(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    spawn_local(async move {
        if let Ok(v) = rx.recv().await {
            done(v);
        }
    });
}
