//! Hashes of passwords, with Argon2id.

use crate::token;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use ash::{AshError, Result};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::time::Duration;

/// How much work one guess is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cost {
    /// In KiB.
    pub memory: u32,
    pub passes: u32,
}
impl Cost {
    /// What [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) recommends.
    pub const RECOMMENDED: Cost = Cost { memory: 19_456, passes: 2 };

    /// The weakest of the recommended settings have about the same work, with more passes for less memory.
    pub fn is_enough(self) -> bool {
        self.memory >= 7_168 && u64::from(self.memory) * u64::from(self.passes) >= 35_840
    }
    fn hasher(self) -> Result<Argon2<'static>> {
        let params = Params::new(self.memory, self.passes, 1, None).map_err(broken)?;
        Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
    }
}
/// These errors never have anything of the password in them.
fn broken(error: impl std::fmt::Display) -> AshError {
    AshError::unknown(format!("a password could not be hashed: {error}"))
}

pub(crate) fn hash(password: &str, cost: Cost) -> Result<String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(broken)?;
    hash_with(password, cost, &salt)
}
fn hash_with(password: &str, cost: Cost, salt: &SaltString) -> Result<String> {
    let _turn = Turn::take()?;
    let hash = cost.hasher()?.hash_password(password.as_bytes(), salt).map_err(broken)?;
    Ok(hash.to_string())
}

/// Whether it is the password. Takes as long when there is none, so that nobody can find out who has an account.
pub(crate) fn is_right(password: &str, stored: Option<&str>, cost: Cost) -> Result<bool> {
    let Some(stored) = stored.and_then(|stored| PasswordHash::new(stored).ok()) else {
        hash(password, cost)?;
        return Ok(false);
    };
    let _turn = Turn::take()?;
    Ok(Argon2::default().verify_password(password.as_bytes(), &stored).is_ok())
}

/// A new hash of the same password, when the stored one was made with other settings. It has the same salt, because
/// the [`stamp`] should only change with the password.
pub(crate) fn renewed(password: &str, stored: &str, cost: Cost) -> Result<Option<String>> {
    let old = PasswordHash::new(stored).map_err(broken)?;
    let is_current = old.algorithm == Algorithm::Argon2id.ident()
        && Params::try_from(&old).is_ok_and(|params| {
            (params.m_cost(), params.t_cost(), params.p_cost()) == (cost.memory, cost.passes, 1)
        });
    let salt = old.salt.and_then(|salt| SaltString::from_b64(salt.as_str()).ok());
    match salt.filter(|_| !is_current) {
        Some(salt) => hash_with(password, cost, &salt).map(Some),
        None => Ok(None),
    }
}

/// Changes whenever a password is set, and says nothing about it. Sessions have it, so they end with the password
/// that they began with.
pub(crate) fn stamp(stored: Option<&str>) -> String {
    let hash = stored.and_then(|stored| PasswordHash::new(stored).ok());
    let salt = hash.and_then(|hash| hash.salt);
    token::hash(salt.map_or("", |salt| salt.as_str()))
}

/// Every hash needs a lot of memory, so there are never more of them at once than processors.
struct Turn;
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREE: Condvar = Condvar::new();
static MOST: LazyLock<usize> =
    LazyLock::new(|| std::thread::available_parallelism().map_or(2, |number| number.get()));
impl Turn {
    fn take() -> Result<Turn> {
        let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = FREE.wait_timeout_while(running, Duration::from_secs(10), |n| *n >= *MOST);
        let (mut running, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            return Err(AshError::unavailable("too many passwords are checked at the same time"));
        }
        *running += 1;
        Ok(Turn)
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        FREE.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_renewed_with_the_same_stamp() {
        let old = Cost { memory: 64, passes: 1 };
        let new = Cost { memory: 128, passes: 1 };
        let stored = hash("correct horse", old).unwrap();
        assert!(stored.starts_with("$argon2id$v=19$m=64,t=1,p=1$"));
        assert!(is_right("correct horse", Some(&stored), new).unwrap());
        assert!(!is_right("wrong", Some(&stored), new).unwrap());
        assert!(!is_right("correct horse", None, new).unwrap());
        assert_eq!(renewed("correct horse", &stored, old).unwrap(), None);
        let renewed = renewed("correct horse", &stored, new).unwrap().unwrap();
        assert!(
            renewed.contains("m=128") && is_right("correct horse", Some(&renewed), new).unwrap()
        );
        assert_eq!(stamp(Some(&renewed)), stamp(Some(&stored)));
        assert_ne!(stamp(Some(&hash("correct horse", old).unwrap())), stamp(Some(&stored)));
        assert!(Cost::RECOMMENDED.is_enough() && !new.is_enough());
    }
}
