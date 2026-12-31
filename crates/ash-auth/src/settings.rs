use crate::session::{Lifetime, YEAR};
use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Options of [`AuthRoutes`](crate::AuthRoutes).
#[derive(Clone)]
pub struct Settings {
    pub(crate) address: Option<String>,
    pub(crate) development: bool,
    pub(crate) cookie: String,
    pub(crate) browser: Lifetime,
    pub(crate) app: Lifetime,
    pub(crate) access_time: Duration,
    pub(crate) error_page: Option<String>,
    secrets: HashMap<String, String>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings::new()
    }
}
impl Settings {
    pub fn new() -> Settings {
        Settings {
            address: None,
            development: false,
            cookie: "session".to_owned(),
            browser: Lifetime { idle: DAY * 7, most: DAY * 30 },
            app: Lifetime { idle: DAY * 30, most: YEAR },
            access_time: Duration::from_secs(15 * 60),
            error_page: None,
            secrets: HashMap::new(),
        }
    }
    /// Where browsers find the routes, such as `https://shop.example/auth`. Needed for signing in with others: they
    /// send browsers back to `{address}/oauth/{provider}/callback`, which has to be registered there.
    pub fn address(mut self, address: &str) -> Settings {
        self.address = Some(address.trim_end_matches('/').to_owned());
        self
    }
    /// Lets cookies work without HTTPS. Only for a computer where somebody develops.
    pub fn development(mut self) -> Settings {
        self.development = true;
        self
    }
    /// The name of the cookie, without the `__Host-` that it gets. `session` by default.
    pub fn cookie(mut self, name: &str) -> Settings {
        self.cookie = name.to_owned();
        self
    }
    /// When the session of a browser ends: after so much time without a request, and in any case after `most`. 7 and
    /// 30 days by default, and at most a year.
    pub fn session_time(mut self, idle: Duration, most: Duration) -> Settings {
        self.browser = Lifetime { idle, most: most.min(YEAR) };
        self
    }
    /// How long an access token of an app works, and how long a refresh token can be used. 15 minutes and 30 days by
    /// default. An app has to sign in again after a year.
    pub fn token_time(mut self, access: Duration, refresh: Duration) -> Settings {
        self.access_time = access;
        self.app.idle = refresh.min(YEAR);
        self
    }
    /// A path of your site, such as `/sign-in`, for browsers that could not sign in with another service. It gets
    /// `?error=..` with the code of the problem. Without it, the answer is JSON.
    pub fn error_page(mut self, path: &str) -> Settings {
        self.error_page = Some(path.to_owned());
        self
    }
    /// A `client_id` or `client_secret` that does not come from the environment, by the name that the resource
    /// gives it.
    pub fn secret(mut self, name: &str, secret: &str) -> Settings {
        self.secrets.insert(name.to_owned(), secret.to_owned());
        self
    }
    pub(crate) fn find_secret(&self, name: &str) -> Option<String> {
        let secret = self.secrets.get(name).cloned().or_else(|| std::env::var(name).ok());
        secret.map(|secret| secret.trim().to_owned()).filter(|secret| !secret.is_empty())
    }
    pub(crate) fn cookie_name(&self, name: &str) -> String {
        if self.development { name.to_owned() } else { format!("__Host-{name}") }
    }
}
/// Without the secrets.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("address", &self.address)
            .field("development", &self.development)
            .field("cookie", &self.cookie)
            .finish_non_exhaustive()
    }
}
