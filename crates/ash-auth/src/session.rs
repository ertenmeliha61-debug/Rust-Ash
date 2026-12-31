//! Who is signed in, in the [store](ash_store). Nothing in there can be used to sign in, because it only has hashes.

use crate::token;
use crate::user::{Account, Owner};
use ash::{AshError, Result};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// No session is longer than that.
pub(crate) const YEAR: Duration = Duration::from_secs(366 * 24 * 60 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Session {
    pub user: Owner,
    /// See [`crate::password::stamp`].
    pub stamp: String,
    /// All sessions of a user have the same one, until the user signs out everywhere.
    generation: String,
    /// Seconds without a request until it ends.
    idle: u64,
    /// When it ends in any case, in seconds since 1970.
    until: u64,
}
/// When a session ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lifetime {
    pub idle: Duration,
    pub most: Duration,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
fn session_key(id: &str) -> String {
    format!("auth:session:{id}")
}
fn generation_key(user: &Owner) -> String {
    format!("auth:generation:{}", token::hash(&format!("{} {}", user.resource, user.key)))
}
impl Session {
    fn left(&self) -> Option<Duration> {
        let left = self.until.checked_sub(now())?.min(self.idle);
        (left > 0).then(|| Duration::from_secs(left))
    }
    fn to_bytes(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(AshError::from_std)
    }
}

pub(crate) fn begin(id: &str, account: &Account, lifetime: Lifetime) -> Result<()> {
    let user = account.owner();
    let session = Session {
        generation: generation(&user)?,
        stamp: account.stamp(),
        user,
        idle: lifetime.idle.as_secs().max(1),
        until: now() + lifetime.most.as_secs().max(1),
    };
    let time = session.left().unwrap_or(Duration::from_secs(1));
    ash_store::get().put(&session_key(id), &session.to_bytes()?, time)
}
fn generation(user: &Owner) -> Result<String> {
    let (store, key) = (ash_store::get(), generation_key(user));
    loop {
        if let Some(generation) = store.get(&key)?
            && store.renew(&key, &generation, YEAR)?
        {
            return Ok(String::from_utf8_lossy(&generation).into_owned());
        }
        let new = token::random();
        if store.put_new(&key, new.as_bytes(), YEAR)? {
            return Ok(new);
        }
    }
}

/// The session, if it has not ended. When there is no generation any more, it has.
pub(crate) fn find(id: &str) -> Result<Option<Session>> {
    let (store, key) = (ash_store::get(), session_key(id));
    let Some(bytes) = store.get(&key)? else { return Ok(None) };
    let Ok(session) = serde_json::from_slice::<Session>(&bytes) else { return Ok(None) };
    let generation = store.get(&generation_key(&session.user))?;
    let is_current = generation.as_deref() == Some(session.generation.as_bytes());
    Ok(Some(session).filter(|session| is_current && session.left().is_some()))
}
/// Somebody is still there. Does nothing when the session has ended in the meantime.
pub(crate) fn renew(id: &str, session: &Session) -> Result<()> {
    if let Some(left) = session.left() {
        ash_store::get().renew(&session_key(id), &session.to_bytes()?, left)?;
    }
    Ok(())
}
/// Lets a session go on after its user has set another password. All others end.
pub(crate) fn keep(id: &str, account: &Account) -> Result<()> {
    let Some(old) = find(id)?.filter(|session| session.user == account.owner()) else {
        return Ok(());
    };
    let (store, key) = (ash_store::get(), session_key(id));
    let new = Session { stamp: account.stamp(), ..old.clone() };
    if let Some(left) = new.left()
        && store.remove_if(&key, &old.to_bytes()?)?
    {
        store.put_new(&key, &new.to_bytes()?, left)?;
    }
    Ok(())
}
pub(crate) fn end(id: &str) -> Result<()> {
    ash_store::get().remove(&session_key(id)).map(|_| ())
}
/// Ends all sessions of a user, also those of apps.
pub(crate) fn end_all(user: &Owner) -> Result<()> {
    ash_store::get().put(&generation_key(user), token::random().as_bytes(), YEAR)
}

/// What an app gets in place of a cookie.
pub(crate) struct Tokens {
    pub access: String,
    pub refresh: String,
}
pub(crate) const ACCESS: &str = "at_";
const REFRESH: &str = "rt_";

/// New tokens for the session of an app.
pub(crate) fn give_tokens(id: &str, access_time: Duration, idle: Duration) -> Result<Tokens> {
    let store = ash_store::get();
    let access = format!("{ACCESS}{}", token::random());
    let refresh = format!("{REFRESH}{}", token::random());
    store.put(&format!("auth:access:{}", token::hash(&access)), id.as_bytes(), access_time)?;
    store.put(&format!("auth:refresh:{}", token::hash(&refresh)), id.as_bytes(), idle)?;
    Ok(Tokens { access, refresh })
}
/// The session of an access token.
pub(crate) fn of_access(access: &str) -> Result<Option<String>> {
    let id = ash_store::get().get(&format!("auth:access:{}", token::hash(access)))?;
    Ok(id.and_then(|id| String::from_utf8(id).ok()))
}
/// The session of a refresh token, which can only be used once. When it comes a second time, somebody has a copy of
/// it. Nobody knows who of them is the right one, so the session ends.
pub(crate) fn use_refresh(refresh: &str, idle: Duration) -> Result<Option<String>> {
    let (store, hash) = (ash_store::get(), token::hash(refresh));
    let Some(id) = store.get(&format!("auth:refresh:{hash}"))? else { return Ok(None) };
    let Ok(id) = String::from_utf8(id) else { return Ok(None) };
    let (uses, _) = store.add(&format!("auth:used:{hash}"), 1, idle)?;
    if uses > 1 {
        end(&id)?;
        return Ok(None);
    }
    Ok(Some(id))
}

/// What a mail for a new password refers to.
#[derive(Serialize, Deserialize)]
pub(crate) struct Reset {
    pub user: Owner,
    /// The token is worth nothing when the password or the address have changed.
    pub stamp: String,
    pub address: String,
}
fn reset_key(token: &str) -> String {
    format!("auth:reset:{}", token::hash(token))
}
pub(crate) fn begin_reset(reset: &Reset) -> Result<String> {
    let token = token::random();
    let bytes = serde_json::to_vec(reset).map_err(AshError::from_std)?;
    ash_store::get().put(&reset_key(&token), &bytes, HOUR)?;
    Ok(token)
}
/// Works once, also when two requests come at the same moment.
pub(crate) fn use_reset(token: &str) -> Result<Option<Reset>> {
    let (store, key) = (ash_store::get(), reset_key(token));
    let Some(bytes) = store.get(&key)? else { return Ok(None) };
    if !store.remove_if(&key, &bytes)? {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&bytes).ok())
}
