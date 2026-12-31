//! Signing in with another service: OAuth 2.1 with an authorization code and PKCE.

use crate::actions::Profile;
use crate::options::Provider;
use crate::settings::Settings;
use crate::token::{random, same};
use ash::config::{LogLevel, log};
use ash::{AshError, Resource, Result};
use ash_api::{ClientError, Problem, Status};
use ash_remote::{Remote, encode};
use base64::prelude::*;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long somebody can take at the other service.
pub(crate) const TIME: Duration = Duration::from_secs(10 * 60);

/// This application at another service.
pub(crate) struct Client {
    pub provider: Provider,
    id: String,
    secret: String,
    /// Where the service sends browsers back to.
    redirect: String,
    remote: Remote,
}
/// What the browser keeps until it comes back.
#[derive(Serialize, Deserialize)]
struct Flow {
    provider: String,
    state: String,
    verifier: String,
    return_to: String,
    /// In seconds since 1970.
    until: u64,
}
/// What the service adds to the address that it sends browsers back to.
#[derive(Deserialize)]
pub(crate) struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn refused(code: &'static str, message: &str) -> ClientError {
    ClientError::new(Status::Forbidden, Problem::new(code, message))
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Client {
    pub fn new(users: Resource, provider: &Provider, settings: &Settings) -> Result<Client> {
        let wrong = |message: String| users.error(&["auth", "oauth", &provider.name], message);
        let secret = |name: &str| {
            let missing = || wrong(format!("set the variable `{name}`"));
            settings.find_secret(name).ok_or_else(missing)
        };
        let address = settings.address.as_deref().ok_or_else(|| {
            wrong("say where the routes are, with `Settings::address(\"https://..\")`".to_owned())
        })?;
        Ok(Client {
            id: secret(&provider.client_id)?,
            secret: secret(&provider.client_secret)?,
            redirect: format!("{address}/oauth/{}/callback", provider.name),
            // Each call has a whole address, because services have several hosts.
            remote: Remote::new(&format!("auth_{}", provider.name), ""),
            provider: provider.clone(),
        })
    }

    /// Where to send the browser, and the cookie that it gets.
    pub fn start(&self, return_to: Option<&str>) -> Result<(String, String)> {
        let flow = Flow {
            provider: self.provider.name.to_string(),
            state: random(),
            verifier: random(),
            return_to: return_to.filter(|path| is_own_path(path)).unwrap_or("/").to_owned(),
            until: now() + TIME.as_secs(),
        };
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&flow.verifier));
        let parameters = [
            ("response_type", "code"),
            ("client_id", &self.id),
            ("redirect_uri", &self.redirect),
            ("scope", &self.provider.scope),
            ("state", &flow.state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        let parameters = parameters.map(|(name, value)| format!("{name}={}", encode(value)));
        let url = &self.provider.authorize_url;
        let separator = if url.contains('?') { '&' } else { '?' };
        Ok((format!("{url}{separator}{}", parameters.join("&")), self.sign(&flow)?))
    }

    /// Who came back, and where they wanted to go. The cookie shows that this browser has started it.
    pub fn finish(
        &self,
        cookie: Option<&str>,
        callback: Callback,
    ) -> Result<(Profile, String), ClientError> {
        let flow = cookie.and_then(|cookie| self.verify(cookie));
        let flow = flow.filter(|flow| {
            let is_same = callback.state.as_deref().is_some_and(|state| same(state, &flow.state));
            is_same && flow.provider == self.provider.name.as_str() && flow.until > now()
        });
        let flow =
            flow.ok_or_else(|| refused("invalid_state", "signing in took too long, try again"))?;
        let (Some(code), None) = (callback.code, callback.error) else {
            return Err(refused("sign_in_canceled", "signing in was canceled"));
        };
        let profile = match self.provider.is_github() {
            true => self.github_profile(&self.exchange(&code, &flow.verifier)?),
            false => self.profile(&self.exchange(&code, &flow.verifier)?),
        }?;
        Ok((profile, flow.return_to))
    }
    /// Gets an access token for the code.
    fn exchange(&self, code: &str, verifier: &str) -> Result<String, ClientError> {
        let call = self.remote.post(&self.provider.token_url).form([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.redirect.as_str()),
            ("client_id", self.id.as_str()),
            ("client_secret", self.secret.as_str()),
            ("code_verifier", verifier),
        ]);
        let answer = call.header("accept", "application/json").any_status().send()?;
        if answer.status() >= 500 {
            let message = format!("{} answered with {}", self.provider.title, answer.status());
            return Err(AshError::unavailable(message).into());
        }
        let answer = (answer.status(), answer.json().unwrap_or_default());
        let text = |name: &str| answer.1.get(name).and_then(Json::as_str);
        text("access_token").map(str::to_owned).ok_or_else(|| {
            // Such as `invalid_client`, when the secret is wrong.
            let reason = text("error").unwrap_or_default().chars();
            let reason: String =
                reason.filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect();
            let (title, status) = (&self.provider.title, answer.0);
            log(LogLevel::Warn, &format!("{title} refused a sign-in with {status} {reason}"));
            refused("sign_in_failed", "the other service did not accept it, try again")
        })
    }
    fn ask(&self, url: &str, token: &str) -> Result<Json> {
        self.remote.get(url).bearer(token).header("accept", "application/json").send()?.json()
    }
    /// The claims of OpenID Connect.
    fn profile(&self, token: &str) -> Result<Profile, ClientError> {
        let claims = self.ask(&self.provider.user_url, token)?;
        // Some services write it as a text.
        let verified = claims.get("email_verified");
        let is_verified = verified.is_some_and(|value| *value == true || *value == "true");
        self.profile_of(claims.get("sub").cloned(), claims, is_verified)
    }
    /// GitHub has a list of addresses, and says for each whether it is verified.
    fn github_profile(&self, token: &str) -> Result<Profile, ClientError> {
        let url = &self.provider.user_url;
        let mut claims = self.ask(url, token)?;
        let emails = self.ask(&format!("{url}/emails"), token)?;
        let is_primary = |email: &&Json| email["primary"] == true;
        let email = emails.as_array().and_then(|emails| emails.iter().find(is_primary));
        if let Some(claims) = claims.as_object_mut() {
            let email = email.map(|email| email["email"].clone()).unwrap_or_default();
            claims.insert("email".to_owned(), email);
        }
        let is_verified = email.is_some_and(|email| email["verified"] == true);
        self.profile_of(claims.get("id").cloned(), claims, is_verified)
    }
    fn profile_of(
        &self,
        subject: Option<Json>,
        claims: Json,
        is_verified: bool,
    ) -> Result<Profile, ClientError> {
        let subject = match subject {
            Some(Json::String(subject)) if !subject.is_empty() => subject,
            Some(Json::Number(subject)) => subject.to_string(),
            _ => {
                let message = format!("{} did not say who it is", self.provider.title);
                return Err(AshError::unavailable(message).into());
            }
        };
        let address = claims.get("email").and_then(Json::as_str).map(str::to_owned);
        Ok(Profile { subject, address, is_verified, claims })
    }

    /// The secret of the client is only known to the servers, so no other key is needed.
    fn mac(&self, content: &str) -> Hmac<Sha256> {
        let mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes());
        let mut mac = mac.expect("a key of any length works");
        mac.update(b"ash-auth cookie of a sign-in\0");
        mac.update(content.as_bytes());
        mac
    }
    fn sign(&self, flow: &Flow) -> Result<String> {
        let json = serde_json::to_vec(flow).map_err(AshError::from_std)?;
        let content = BASE64_URL_SAFE_NO_PAD.encode(json);
        let signature = self.mac(&content).finalize().into_bytes();
        Ok(format!("{content}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature)))
    }
    fn verify(&self, cookie: &str) -> Option<Flow> {
        let (content, signature) = cookie.split_once('.')?;
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
        self.mac(content).verify_slice(&signature).ok()?;
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(content).ok()?).ok()
    }
}

/// Only a path of this site. Browsers read `//evil.example`, `/\evil.example`, and the same with a tab or line break in it, as
/// another site.
fn is_own_path(path: &str) -> bool {
    let is_plain = path.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'\\');
    is_plain && path.len() <= 1024 && path.starts_with('/') && !path.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::is_own_path;

    #[test]
    fn only_paths_of_this_site() {
        assert!(is_own_path("/") && is_own_path("/orders?page=2#last"));
        let others = ["", "orders", "https://evil.example", "//evil.example", "/\\evil.example"];
        assert!(others.iter().all(|path| !is_own_path(path)));
        assert!(!is_own_path("/\t/evil.example") && !is_own_path("/a\r\nset-cookie: x"));
    }
}
