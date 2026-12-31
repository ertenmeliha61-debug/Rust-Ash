//! The section `[server]` of the settings.

use crate::address::Network;
use crate::{Error, Settings};
use axum::http::HeaderValue;
use serde::Deserialize;

/// What can be written in `[server]`, with its defaults. `docs/server.md` explains all of it.
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Options {
    pub address: String,
    pub trusted_proxies: Vec<Network>,
    pub forwarded_header: ForwardedHeader,
    pub request_log: bool,
    /// In bytes. 0 is no limit.
    pub max_body: usize,
    /// In seconds, until the answer begins. 0 is no limit.
    pub timeout: u64,
    pub origins: Vec<String>,
    pub credentials: bool,
    pub check_site: bool,
    pub other_sites: Vec<String>,
    pub security_headers: bool,
    pub content_security_policy: Option<Header>,
    pub without_policy: Vec<String>,
    /// In seconds. 0 leaves the header out.
    pub https_only: u64,
    /// Calls per minute for each address. 0 is no limit.
    pub rate_limit: u64,
    pub idempotency: bool,
    pub idempotency_max_size: usize,
    pub session_cookie: Option<String>,
    pub health: bool,
    pub health_cache: u64,
    pub metrics_address: Option<String>,
    pub metrics_token: Option<String>,
    pub traces_url: Option<String>,
    pub service_name: String,
    pub shutdown_delay: u64,
    pub shutdown_timeout: u64,
}
impl Default for Options {
    fn default() -> Self {
        Options {
            address: "127.0.0.1:3000".to_owned(),
            trusted_proxies: vec![],
            forwarded_header: ForwardedHeader::XForwardedFor,
            request_log: true,
            max_body: 2 * 1024 * 1024,
            timeout: 60,
            origins: vec![],
            credentials: false,
            check_site: true,
            other_sites: vec![],
            security_headers: true,
            content_security_policy: None,
            without_policy: vec![],
            https_only: 0,
            rate_limit: 0,
            idempotency: true,
            idempotency_max_size: 1024 * 1024,
            session_cookie: None,
            health: true,
            health_cache: 2,
            metrics_address: None,
            metrics_token: None,
            traces_url: None,
            service_name: "ash".to_owned(),
            shutdown_delay: 0,
            shutdown_timeout: 30,
        }
    }
}
/// Only one of them counts. A proxy passes on the other one as the client has written it.
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ForwardedHeader {
    XForwardedFor,
    Forwarded,
}
#[derive(Clone)]
pub(crate) struct Header(pub HeaderValue);
impl<'de> Deserialize<'de> for Header {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value = HeaderValue::from_str(&text);
        value.map(Header).map_err(|_| serde::de::Error::custom("it can not be in a header"))
    }
}

impl Options {
    pub fn read(settings: &Settings) -> Result<Options, Error> {
        let options: Options = settings.section("server")?;
        let wrong = |key: &str, message: &str| Err(Error::new(format!("`server.{key}` {message}")));
        for origin in &options.origins {
            if origin == "*" && options.credentials {
                return wrong(
                    "origins",
                    "can not be `*` together with `credentials`. List the origins",
                );
            }
            if origin != "*" && !is_origin(origin) {
                return wrong(
                    "origins",
                    "has to be like `https://app.example.com`, without a path and a `/` at the end",
                );
            }
        }
        if options.metrics_token.as_deref() == Some("") {
            return wrong("metrics_token", "is empty");
        }
        Ok(options)
    }
    pub fn has_metrics(&self) -> bool {
        self.metrics_address.is_some() || self.metrics_token.is_some()
    }
}
fn is_origin(text: &str) -> bool {
    let host = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    let is_host = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.:[]".contains(c);
    host.is_some_and(|host| !host.is_empty() && host.chars().all(is_host))
}
/// Whether a path is one of these or below one of them.
pub(crate) fn is_below(path: &str, places: &[String]) -> bool {
    places.iter().any(|place| {
        let rest = path.strip_prefix(place.trim_end_matches('/'));
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}
