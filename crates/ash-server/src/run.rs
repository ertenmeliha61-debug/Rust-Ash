//! Listening, and stopping without breaking anything off.

use crate::{Error, Server, metrics, traces};
use ash::config::{LogLevel, log};
use axum::Router;
use std::future::IntoFuture;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

impl Server {
    /// Runs the server until the process gets `SIGTERM` or ctrl-c.
    ///
    /// Then `/health/ready` says so, `shutdown_delay` seconds later no new connections are accepted, open requests
    /// have `shutdown_timeout` seconds to end, and at last everything runs that was added with
    /// [`Server::on_shutdown`].
    pub async fn run(self) -> Result<(), Error> {
        self.run_until(signal()).await
    }
    /// Like [`Server::run`], but stops when a future ends.
    pub async fn run_until(
        mut self,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Error> {
        let on_shutdown = std::mem::take(&mut self.on_shutdown);
        let (router, shared) = self.build()?;
        let options = &shared.options;
        let listener = listen(&options.address, "address").await?;
        let watched = match &options.metrics_address {
            None => None,
            Some(address) => {
                let listener = listen(address, "metrics_address").await?;
                let router = Router::new().route("/metrics", metrics::route(shared.clone()));
                let server = axum::serve(listener, router).into_future();
                Some(tokio::spawn(server))
            }
        };

        let is_stopping = Arc::new(Notify::new());
        let (state, stopped) = (shared.clone(), is_stopping.clone());
        let delay = Duration::from_secs(options.shutdown_delay);
        let stop = async move {
            stop.await;
            state.health.stop();
            sleep(delay).await;
            stopped.notify_one();
        };
        let service = router.into_make_service_with_connect_info::<SocketAddr>();
        let server = axum::serve(listener, service).with_graceful_shutdown(stop).into_future();
        let mut server = tokio::spawn(server);
        is_stopping.notified().await;
        let limit = Duration::from_secs(options.shutdown_timeout);
        if timeout(limit, &mut server).await.is_err() {
            log(
                LogLevel::Warn,
                &format!("requests were still open after {limit:?}, and are cut off"),
            );
            server.abort();
        }
        if let Some(watched) = watched {
            watched.abort();
        }
        for run in on_shutdown {
            if tokio::task::spawn_blocking(run).await.is_err() {
                log(LogLevel::Error, "something panicked that runs at the end");
            }
        }
        let _ = tokio::task::spawn_blocking(traces::flush).await;
        Ok(())
    }
}
async fn listen(address: &str, key: &str) -> Result<TcpListener, Error> {
    let listener = TcpListener::bind(address).await;
    let listener = listener.map_err(|error| {
        Error::new(format!("the server can not listen on `{address}` (`server.{key}`): {error}"))
    })?;
    if let Ok(address) = listener.local_addr() {
        log(LogLevel::Info, &format!("listening on http://{address}"));
    }
    Ok(listener)
}

async fn signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
