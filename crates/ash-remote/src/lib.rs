//! Calls of other systems over HTTP.
//!
//! A [`Remote`] is one other system: where it is, how long to wait for it, how often to try again, and when to leave
//! it alone for a while. Make one for each system, and keep it for the whole time of the process:
//!
//! ```no_run
//! use ash_remote::Remote;
//! use serde_json::json;
//! use std::sync::LazyLock;
//! use std::time::Duration;
//!
//! static PAYMENTS: LazyLock<Remote> = LazyLock::new(|| {
//!     Remote::new("payments", "https://api.example.com").timeout(Duration::from_secs(5)).retries(2)
//! });
//!
//! # fn main() -> ash::Result<()> {
//! # let key = "";
//! let answer = PAYMENTS.post("/charges").bearer(key).json(&json!({"amount": 1200}))?.send()?;
//! println!("{} {}", answer.status(), answer.json()?["id"]);
//! # Ok(())
//! # }
//! ```
//!
//! All calls block. In async code, make them in `tokio::task::spawn_blocking`.
//!
//! * Only answers with a status from 200 to 299 are `Ok`. [`Answer::of`] gives the answer that an error is about.
//! * What is the fault of the other system or of the network is an [`AshError::unavailable`], which the APIs of Ash
//!   answer with 503.
//! * Errors and `Debug` never show addresses, headers or contents, because these can be secrets.
//! * [`Remote::fake`] answers calls in tests.

mod answer;
mod breaker;
mod call;
mod fake;
mod public;

pub use answer::{Answer, Download};
pub use call::Call;
pub use fake::{Asked, Fake};
pub use public::is_public;

use ash::{AshError, Result};
use breaker::Breaker;
use std::fmt::{self, Write};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::Agent;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::DefaultConnector;

/// Another system that is called over HTTP. Cheap to clone; clones share their connections.
#[derive(Clone)]
pub struct Remote {
    pub(crate) name: String,
    /// Without a `/` at the end. Empty when every call has an address of its own.
    pub(crate) base: String,
    pub(crate) settings: Settings,
    pub(crate) breaker: Arc<Breaker>,
    agent: Arc<OnceLock<Agent>>,
}
#[derive(Clone)]
pub(crate) struct Settings {
    pub timeout: Duration,
    connect_timeout: Duration,
    pub retries: u32,
    pub max_size: u64,
    pub most_failures: u32,
    pub pause: Duration,
    public_only: bool,
    redirects: u32,
}
impl Remote {
    /// `name` is what errors call it. The paths of the calls are added to `base`, such as
    /// `https://api.example.com/v1`.
    pub fn new(name: &str, base: &str) -> Remote {
        let settings = Settings {
            timeout: Duration::from_secs(10),
            connect_timeout: Duration::from_secs(5),
            retries: 0,
            max_size: 10 * 1024 * 1024,
            most_failures: 5,
            pause: Duration::from_secs(30),
            public_only: false,
            redirects: 0,
        };
        let base = base.trim_end_matches('/').to_owned();
        let (breaker, agent) = Default::default();
        Remote { name: name.to_owned(), base, settings, breaker, agent }
    }
    /// For addresses that come from users, such as webhooks: each call has a whole address, which has to be
    /// [public](Remote::public_only). A system that does not work does not stop the calls of the others.
    pub fn anywhere(name: &str) -> Remote {
        Remote::new(name, "").public_only().pause_after(0, Duration::ZERO)
    }
    fn change(mut self, change: impl FnOnce(&mut Settings)) -> Remote {
        change(&mut self.settings);
        self.agent = Arc::default();
        self
    }
    /// The most time that a call takes, with all its retries. 10 seconds by default. For [`Call::open`] it is the
    /// time until the answer begins, and then for each part of it.
    pub fn timeout(self, timeout: Duration) -> Remote {
        self.change(|settings| settings.timeout = timeout)
    }
    /// The most time until there is a connection. 5 seconds by default.
    pub fn connect_timeout(self, timeout: Duration) -> Remote {
        self.change(|settings| settings.connect_timeout = timeout)
    }
    /// How often a call is made again when there was no connection, or the answer was 429, 502, 503 or 504. 0 by
    /// default.
    ///
    /// Only calls that can be repeated: GET, HEAD, PUT and DELETE, those with an `Idempotency-Key`, and those that are
    /// marked as [`Call::repeatable`]. The pauses in between grow, unless the answer says how long to wait. There
    /// is no other try when the `timeout` would be over before it.
    pub fn retries(self, retries: u32) -> Remote {
        self.change(|settings| settings.retries = retries)
    }
    /// The most bytes of an answer, after it was unpacked. 10 MB by default. There is no limit for [`Call::open`].
    pub fn max_size(self, bytes: u64) -> Remote {
        self.change(|settings| settings.max_size = bytes)
    }
    /// After so many calls in a row that have failed, all calls fail at once for the time of the `pause`. Then one
    /// is made, and decides how it goes on. 5 and 30 seconds by default, and 0 for never.
    ///
    /// No answer and a status from 500 count as failures. Each process counts on its own.
    pub fn pause_after(self, failures: u32, pause: Duration) -> Remote {
        self.change(|settings| (settings.most_failures, settings.pause) = (failures, pause))
    }
    /// Refuses to connect to this computer and to the networks around it, see [`is_public`]. Use it for all
    /// addresses that come from users. Proxies of the environment (`HTTPS_PROXY`) are not used then.
    pub fn public_only(self) -> Remote {
        self.change(|settings| settings.public_only = true)
    }
    /// How many redirects to follow. None by default, and then they are errors. `Authorization` is not sent to
    /// the next address, but all other headers are.
    pub fn redirects(self, most: u32) -> Remote {
        self.change(|settings| settings.redirects = most)
    }

    /// `path` is added to the address of the remote. Use [`encode`] for the parts of it that come from others.
    pub fn get(&self, path: &str) -> Call<'_> {
        self.call("GET", path)
    }
    pub fn post(&self, path: &str) -> Call<'_> {
        self.call("POST", path)
    }
    pub fn put(&self, path: &str) -> Call<'_> {
        self.call("PUT", path)
    }
    pub fn patch(&self, path: &str) -> Call<'_> {
        self.call("PATCH", path)
    }
    pub fn delete(&self, path: &str) -> Call<'_> {
        self.call("DELETE", path)
    }
    pub fn head(&self, path: &str) -> Call<'_> {
        self.call("HEAD", path)
    }

    /// The whole address of a path. A whole address stays as it is, but has to lead to the same system.
    pub(crate) fn url(&self, path: &str) -> Result<String> {
        let is_whole = path.starts_with("https://") || path.starts_with("http://");
        let path = path.split('#').next().unwrap_or(path);
        let url = match (self.base.is_empty(), is_whole) {
            (true, false) => return Err(self.bad_address("has to begin with https://")),
            (_, true) => path.to_owned(),
            (false, false) if path.is_empty() => self.base.clone(),
            (false, false) => format!("{}/{}", self.base, path.strip_prefix('/').unwrap_or(path)),
        };
        let parse = |url: &str| url.parse::<Uri>().ok().filter(|uri| uri.host().is_some());
        let parsed = parse(&url).ok_or_else(|| self.bad_address("is not a valid address"))?;
        if is_whole && !self.base.is_empty() {
            let place = |uri: &Uri| (uri.scheme().cloned(), uri.authority().cloned());
            if parse(&self.base).as_ref().map(place) != Some(place(&parsed)) {
                return Err(self.bad_address("leads to another system than this `Remote`"));
            }
        }
        Ok(url)
    }
    pub(crate) fn bad_address(&self, problem: &str) -> AshError {
        match self.base.is_empty() {
            true => AshError::invalid_argument("url", problem),
            false => {
                AshError::framework(format!("the address of a call of `{}` {problem}", self.name))
            }
        }
    }

    pub(crate) fn agent(&self) -> &Agent {
        self.agent.get_or_init(|| {
            let settings = &self.settings;
            // The other provider of `rustls`, which it prefers for algorithms against quantum computers, needs C.
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            let tls = TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .root_certs(RootCerts::WebPki)
                .unversioned_rustls_crypto_provider(Arc::new(provider))
                .build();
            let config = Agent::config_builder()
                .tls_config(tls)
                .http_status_as_error(false)
                .timeout_connect(Some(settings.connect_timeout))
                .max_redirects(settings.redirects)
                .user_agent("ash-remote");
            if settings.public_only {
                let config = config.proxy(None).build();
                let resolver = public::PublicOnly::default();
                return Agent::with_parts(config, DefaultConnector::default(), resolver);
            }
            let resolver = DefaultResolver::default();
            Agent::with_parts(config.build(), DefaultConnector::default(), resolver)
        })
    }
}
impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Remote({:?})", self.name)
    }
}

/// Encodes a text for one part of a path, or for a query: `a b/c` becomes `a%20b%2Fc`.
pub fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte.into());
            }
            _ => write!(encoded, "%{byte:02X}").expect("writing to a string always works"),
        }
    }
    encoded
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/remote.md")]
struct Guide;
