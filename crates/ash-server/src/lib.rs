//! What a server of an Ash application needs in production: settings, limits, health, metrics and protection.
//!
//! ```no_run
//! use ash_server::{Server, Settings};
//! use axum::{Router, routing::get};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), ash_server::Error> {
//!     // config/default.toml, config/{APP_ENV}.toml, then variables like SHOP__DATABASE__URL
//!     let settings = Settings::load()?;
//!     let router = Router::new().route("/", get(|| async { "Hello" }));
//!     Server::new(&settings)
//!         .check("disk", || Ok(std::fs::metadata("/data").map(drop)?))
//!         .on_shutdown(|| println!("bye"))
//!         .router(router)
//!         .run()
//!         .await
//! }
//! ```
//!
//! * [`Settings`] are read from files and the environment.
//! * [`Server`] puts everything around a router that all requests need, and runs it until it is told to stop. What
//!   it does is written in the section `[server]` of the settings, see the guide `docs/server.md`.

mod address;
mod around;
mod health;
mod idempotency;
mod metrics;
mod options;
mod protect;
mod run;
mod settings;
mod traces;

pub use settings::{Settings, SettingsFrom};

use ash::AshError;
use ash_api::{ClientError, Problem, Status};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::http::header::RETRY_AFTER;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use health::{Check, Health};
use metrics::Metrics;
use options::Options;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// What is wrong with the settings, or why the server can not run. Never has a secret of the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(String);
impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Error {
        Error(message.into())
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

/// A router with everything around it that a server needs. See the [crate].
///
/// Actions get the address of the client and the id of the request, as `context[:shared][:client_ip]` and
/// `context[:shared][:request_id]`, when handlers use [`ash::http::RequestExt::scope`], as all interfaces of Ash do.
pub struct Server {
    options: Result<Options, Error>,
    router: Router,
    checks: Vec<Check>,
    on_shutdown: Vec<Box<dyn FnOnce() + Send>>,
}
/// What all requests share.
pub(crate) struct Shared {
    pub options: Options,
    pub health: Health,
    pub metrics: Option<Metrics>,
}
impl Server {
    /// Something wrong in the section `[server]` is an error when the server is started.
    pub fn new(settings: &Settings) -> Server {
        let checks = vec![Check::new("store", || ash_store::get().check())];
        let options = Options::read(settings);
        Server { options, router: Router::new(), checks, on_shutdown: vec![] }
    }
    /// Something that has to work before the server gets requests. It runs in a thread for blocking code, and has
    /// 5 seconds. The reason of an error is only in the log.
    pub fn check(
        mut self,
        name: impl Into<String>,
        run: impl Fn() -> ash::Result<()> + Send + Sync + 'static,
    ) -> Server {
        self.checks.push(Check::new(name, run));
        self
    }
    /// Runs after the last request, in the order in which they were added.
    pub fn on_shutdown(mut self, run: impl FnOnce() + Send + 'static) -> Server {
        self.on_shutdown.push(Box::new(run));
        self
    }
    /// What the server does. A second one is added to the first.
    pub fn router(mut self, router: Router) -> Server {
        self.router = self.router.merge(router);
        self
    }

    /// The router with everything around it, for tests, and for servers that listen in another way. These have to
    /// give it a [`ConnectInfo`](axum::extract::ConnectInfo) with the address of the client.
    pub fn into_router(self) -> Result<Router, Error> {
        Ok(self.build()?.0)
    }
    fn build(self) -> Result<(Router, Arc<Shared>), Error> {
        let options = self.options?;
        let health = Health::new(self.checks, Duration::from_secs(options.health_cache));
        let metrics = options.has_metrics().then(Metrics::new);
        if let Some(url) = &options.traces_url {
            traces::send_to(url, &options.service_name)?;
        }
        let shared = Arc::new(Shared { options, health, metrics });
        let options = &shared.options;
        let limit = match options.max_body {
            0 => DefaultBodyLimit::disable(),
            most => DefaultBodyLimit::max(most),
        };
        let around = axum::middleware::from_fn_with_state(shared.clone(), around::handle);
        let mut router = self.router.layer(limit).layer(around);
        if options.health {
            let state = shared.clone();
            let ready = move || async move { state.health.ready().await };
            router = router
                .route("/health/live", get(|| async { Health::live() }))
                .route("/health/ready", get(ready));
        }
        if options.metrics_address.is_none() && options.metrics_token.is_some() {
            // To merge a router here would replace the fallback with one that has nothing around it.
            router = router.route("/metrics", metrics::route(shared.clone()));
        }
        Ok((router, shared))
    }
}

/// An answer that did not come from a handler, in the form that the interfaces of Ash have.
pub(crate) fn refuse(status: StatusCode, code: &'static str, message: &str) -> Response {
    let error = ClientError::new(Status::Invalid, Problem::new(code, message));
    (status, axum::Json(error.to_json())).into_response()
}
pub(crate) fn answer_error(error: ClientError) -> Response {
    let status = StatusCode::from_u16(error.status.http_code());
    let status = status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = (status, axum::Json(error.to_json())).into_response();
    if let Some(after) = error.retry_after {
        response.headers_mut().insert(RETRY_AFTER, after.into());
    }
    response
}
/// Runs something that asks the store, which blocks unless the store is in memory.
pub(crate) async fn with_store<T: Send + 'static>(
    ask: impl FnOnce() -> ash::Result<T> + Send + 'static,
) -> ash::Result<T> {
    if ash_store::get().name() == "memory" {
        return ask();
    }
    let asked = tokio::task::spawn_blocking(ask).await;
    asked.unwrap_or_else(|error| Err(AshError::unknown(error.to_string())))
}

/// Compiles the examples of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/server.md")]
struct Guide;
