//! Texts that only this application can have made, and that end after some time.

use ash::{AshError, Result};
use base64::prelude::*;
use hmac::{Hmac, Mac};
use jiff::Timestamp;
use parking_lot::RwLock;
use serde_json::{Value as Json, json};
use sha2::Sha256;
use std::sync::LazyLock;
use std::time::Duration;

static SECRET: LazyLock<RwLock<Vec<u8>>> = LazyLock::new(|| {
    let random = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
    RwLock::new(random.iter().flat_map(|part| *part.as_bytes()).collect())
});

/// The secret that links and tickets are signed with: at least 32 random bytes, the same for all servers of the
/// application. Without one, each process has its own, and what it has signed ends with it.
pub fn set_secret(secret: impl Into<Vec<u8>>) -> Result<()> {
    let secret = secret.into();
    if secret.len() < 32 {
        let message =
            "the secret for files needs at least 32 bytes, such as `openssl rand -hex 32`";
        return Err(AshError::framework(message));
    }
    *SECRET.write() = secret;
    Ok(())
}

/// What a token is for. One for reading is not valid for anything else.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Purpose {
    Read,
    Write,
    /// To attach a file that was sent before.
    Ticket,
}

fn mac(purpose: Purpose, content: &str) -> Hmac<Sha256> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(&SECRET.read()).expect("a key can have any length");
    mac.update(format!("ash-files {purpose:?} {content}").as_bytes());
    mac
}
pub(crate) fn sign(purpose: Purpose, about: Json, time: Duration) -> String {
    let end = now().saturating_add(time.as_secs());
    let content = BASE64_URL_SAFE_NO_PAD.encode(json!([end, about]).to_string());
    let signature = mac(purpose, &content).finalize().into_bytes();
    format!("{content}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature))
}
/// What was signed, and for how many seconds it is still valid. `None` when it is not.
pub(crate) fn verify(purpose: Purpose, token: &str) -> Option<(Json, u64)> {
    let (content, signature) = token.split_once('.')?;
    let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
    mac(purpose, content).verify_slice(&signature).ok()?;
    let mut json: Json =
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(content).ok()?).ok()?;
    let left = json[0].as_u64()?.checked_sub(now()).filter(|left| *left > 0)?;
    Some((json[1].take(), left))
}
fn now() -> u64 {
    Timestamp::now().as_second().try_into().unwrap_or_default()
}
