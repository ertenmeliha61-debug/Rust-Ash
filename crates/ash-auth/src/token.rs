//! Secrets that are given out, and what is kept of them.

use base64::prelude::*;
use sha2::{Digest, Sha256};

/// 256 random bits, which nobody can guess. So a fast hash is enough to keep them.
pub(crate) fn random() -> String {
    BASE64_URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
/// What is stored in place of a secret: SHA-256 as hex.
pub(crate) fn hash(secret: &str) -> String {
    Sha256::digest(secret).iter().map(|byte| format!("{byte:02x}")).collect()
}
/// Compares without the time telling where the difference is.
pub(crate) fn same(left: &str, right: &str) -> bool {
    let (left, right) = (Sha256::digest(left), Sha256::digest(right));
    left.iter().zip(&right).fold(0, |all, (left, right)| all | (left ^ right)) == 0
}
