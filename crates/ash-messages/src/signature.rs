use ash::{AshError, Result};
use axum::http::HeaderMap;
use base64::prelude::*;
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// How another system signs what it sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    /// [Standard Webhooks](https://www.standardwebhooks.com), as [`Webhook`](crate::Webhook) sends them. Many systems do.
    Standard,
    /// `X-Hub-Signature-256`. It does not say when something was sent.
    Github,
    /// `Stripe-Signature`
    Stripe,
    /// `X-Slack-Signature`
    Slack,
}
/// What a message says about itself, once its signature was found to be right.
#[derive(Debug, PartialEq)]
pub(crate) struct Signed {
    /// The same when the same message arrives again. Always something that is signed.
    pub id: String,
}
impl Scheme {
    pub(crate) const NAMES: [&str; 4] = ["standard", "github", "stripe", "slack"];
    pub(crate) fn from_name(name: &str) -> Option<Scheme> {
        match name {
            "standard" => Some(Scheme::Standard),
            "github" => Some(Scheme::Github),
            "stripe" => Some(Scheme::Stripe),
            "slack" => Some(Scheme::Slack),
            _ => None,
        }
    }

    /// `now` is in seconds since 1970. The error says what is wrong, for the log.
    pub(crate) fn check(
        self,
        secret: &str,
        headers: &HeaderMap,
        body: &[u8],
        now: i64,
    ) -> Result<Signed, &'static str> {
        let header = |name: &str| {
            let value = headers.get(name).and_then(|value| value.to_str().ok());
            value.ok_or("a header of the signature is missing")
        };
        match self {
            Scheme::Standard => {
                let id = header("webhook-id")?;
                let time = header("webhook-timestamp")?;
                let signatures = header("webhook-signature")?;
                let key = standard_key(secret).map_err(|_| "the secret is not valid")?;
                let mac = mac(&key, &[id.as_bytes(), b".", time.as_bytes(), b".", body]);
                let given =
                    signatures.split(' ').filter_map(|signature| signature.strip_prefix("v1,"));
                verify(&mac, given.filter_map(|text| BASE64_STANDARD.decode(text).ok()))?;
                check_age(time, now)?;
                Ok(Signed { id: id.to_owned() })
            }
            Scheme::Github => {
                let signature = header("x-hub-signature-256")?;
                let mac = mac(secret.as_bytes(), &[body]);
                let given = signature.strip_prefix("sha256=").and_then(from_hex);
                verify(&mac, given.into_iter())?;
                // `X-GitHub-Delivery` is not signed, so anybody could change it and send the message again.
                Ok(Signed { id: signature.to_owned() })
            }
            Scheme::Stripe => {
                let header = header("stripe-signature")?;
                let pairs = || header.split(',').filter_map(|pair| pair.trim().split_once('='));
                let time = pairs().find(|(name, _)| *name == "t").map(|(_, time)| time);
                let time = time.ok_or("the signature has no time")?;
                let mac = mac(secret.as_bytes(), &[time.as_bytes(), b".", body]);
                let given = pairs().filter(|(name, _)| *name == "v1");
                verify(&mac, given.filter_map(|(_, text)| from_hex(text)))?;
                check_age(time, now)?;
                Ok(Signed { id: id_in(body, "id").unwrap_or_else(|| hex(mac)) })
            }
            Scheme::Slack => {
                let time = header("x-slack-request-timestamp")?;
                let signature = header("x-slack-signature")?;
                let mac = mac(secret.as_bytes(), &[b"v0:", time.as_bytes(), b":", body]);
                let given = signature.strip_prefix("v0=").and_then(from_hex);
                verify(&mac, given.into_iter())?;
                check_age(time, now)?;
                Ok(Signed { id: id_in(body, "event_id").unwrap_or_else(|| hex(mac)) })
            }
        }
    }
}

const MOST_SECONDS: u64 = 5 * 60;
fn check_age(time: &str, now: i64) -> Result<(), &'static str> {
    let time: i64 = time.parse().map_err(|_| "the time of the signature is not valid")?;
    match time.abs_diff(now) <= MOST_SECONDS {
        true => Ok(()),
        false => Err("the signature is older than 5 minutes, or the clocks differ"),
    }
}
fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    for part in parts {
        mac.update(part);
    }
    mac
}
/// Compares in constant time, so that nobody can guess a signature bit by bit.
fn verify(
    mac: &Hmac<Sha256>,
    mut given: impl Iterator<Item = Vec<u8>>,
) -> Result<(), &'static str> {
    match given.any(|given| mac.clone().verify_slice(&given).is_ok()) {
        true => Ok(()),
        false => Err("the signature is wrong"),
    }
}
fn hex(mac: Hmac<Sha256>) -> String {
    mac.finalize().into_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}
fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> =
        text.chars().map(|digit| Some(digit.to_digit(16)? as u8)).collect();
    let digits = digits.filter(|digits| digits.len() % 2 == 0)?;
    Some(digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect())
}
fn id_in(body: &[u8], name: &str) -> Option<String> {
    let body: serde_json::Value = serde_json::from_slice(body).ok()?;
    Some(body.get(name)?.as_str()?.to_owned())
}

pub(crate) const STANDARD_PREFIX: &str = "whsec_";
pub(crate) fn standard_key(secret: &str) -> Result<Vec<u8>> {
    let key = secret.strip_prefix(STANDARD_PREFIX).unwrap_or(secret);
    let key = BASE64_STANDARD.decode(key).ok().filter(|key| key.len() >= 16);
    key.ok_or_else(|| {
        AshError::framework(
            "the secret of a webhook has to be `whsec_` and at least 16 bytes in base64: make one with \
             `Webhook::new_secret`",
        )
    })
}
pub(crate) fn sign_standard(secret: &str, id: &str, time: i64, body: &[u8]) -> Result<String> {
    let key = standard_key(secret)?;
    let mac = mac(&key, &[id.as_bytes(), b".", time.to_string().as_bytes(), b".", body]);
    Ok(format!("v1,{}", BASE64_STANDARD.encode(mac.finalize().into_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(
        scheme: Scheme,
        secret: &str,
        headers: &[(&'static str, &str)],
        body: &str,
        now: i64,
    ) -> Result<Signed, &'static str> {
        let headers = headers.iter().map(|(name, value)| {
            (axum::http::HeaderName::from_static(name), value.parse().unwrap())
        });
        scheme.check(secret, &headers.collect(), body.as_bytes(), now)
    }

    /// The examples that the authors of each scheme have published.
    #[test]
    fn published_signatures_are_right() {
        let secret = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let (id, time) = ("msg_p5jXN8AQM9LWM0D4loKWxJek", 1_614_265_330);
        let body = r#"{"test": 2432232314}"#;
        let signature = sign_standard(secret, id, time, body.as_bytes()).unwrap();
        assert_eq!(signature, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
        let several = format!("v1,AAAA {signature}");
        let headers = [
            ("webhook-id", id),
            ("webhook-timestamp", "1614265330"),
            ("webhook-signature", several.as_str()),
        ];
        let result = |body, now| check(Scheme::Standard, secret, &headers, body, now);
        assert_eq!(result(body, time + 300), Ok(Signed { id: id.to_owned() }));
        assert!(result(body, time + 301).is_err() && result("{}", time).is_err());

        let github = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        let headers = [("x-hub-signature-256", github)];
        let result = |body| check(Scheme::Github, "It's a Secret to Everybody", &headers, body, 0);
        assert!(result("Hello, World!").is_ok() && result("Hello, World").is_err());

        let body = "token=xyzz0WbapA4vBCDEFasx0q6G&team_id=T1DC2JH3J&team_domain=testteamnow&channel_id=\
                    G8PSS9T3V&channel_name=foobar&user_id=U2CERLKJA&user_name=roadrunner&command=%2F\
                    webhook-collect&text=&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2FT1DC\
                    2JH3J%2F397700885554%2F96rGlfmibIGlgcZRskXaIFfN&trigger_id=398738663015.4744562912\
                    1.803a0bc887a14d10d2c447fce8b6703c";
        let slack = "v0=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503";
        let headers = [("x-slack-request-timestamp", "1531420618"), ("x-slack-signature", slack)];
        let secret = "8f742231b10e8888abcd99yyyzzz85a5";
        let result = |now| check(Scheme::Slack, secret, &headers, body, now);
        assert!(result(1_531_420_618).is_ok() && result(1_531_430_000).is_err());
    }
}
