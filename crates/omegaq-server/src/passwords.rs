// SPDX-License-Identifier: GPL-3.0-or-later
//! Passwords and the tokens that follow them.

use std::sync::LazyLock;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use omegaq_core::{Error, Result};
use sha2::{Digest, Sha256};

/// Letters and digits that nobody takes for others when they are read out.
const PLAIN: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
/// The least and the most characters of a password.
const SHORTEST: usize = 10;
const LONGEST: usize = 200;

/// Bytes that nobody can guess.
///
/// # Errors
/// When the system gives none.
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|e| Error::new("server.trouble", &[&e]))?;
    Ok(out)
}

/// The way in after a sign-in, and what is kept of it.
///
/// # Errors
/// When the system gives no random bytes.
pub fn token() -> Result<(String, [u8; 32])> {
    let token = URL_SAFE_NO_PAD.encode(random::<32>()?);
    let kept = kept(&token);
    Ok((token, kept))
}

/// What is kept of a token.
#[must_use]
pub fn kept(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// A password for somebody else to change: four times four letters.
///
/// # Errors
/// When the system gives no random bytes.
pub fn made() -> Result<String> {
    let bytes = random::<16>()?;
    let mut out = String::new();
    for (i, b) in bytes.into_iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(PLAIN[usize::from(b) % PLAIN.len()]));
    }
    Ok(out)
}

/// Whether somebody may choose this password.
///
/// # Errors
/// When it is too short or too long, or it is the name.
pub fn fit(password: &str, user: &str) -> Result<()> {
    let n = password.chars().count();
    if !(SHORTEST..=LONGEST).contains(&n) {
        return Err(Error::new("server.password_length", &[&SHORTEST, &LONGEST]));
    }
    let mut kinds: Vec<char> = password.chars().collect();
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.len() < 4 || password.to_lowercase().contains(&user.to_lowercase()) {
        return Err(Error::new("server.password_easy", &[]));
    }
    Ok(())
}

/// What is kept of a password: Argon2id with 19 MiB and two passes, as OWASP says.
///
/// # Errors
/// When there is no memory for it.
pub fn hash(password: &str) -> Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| Error::new("server.trouble", &[&e]))
}

static NOBODY: LazyLock<String> = LazyLock::new(|| hash("nobody has this one").unwrap_or_default());

/// Whether it is the password. Without anybody it takes as long, so that nobody finds out who has an account.
#[must_use]
pub fn is_right(password: &str, hash: Option<&str>) -> bool {
    if password.chars().count() > LONGEST {
        return false;
    }
    let checked = PasswordHash::new(hash.unwrap_or(&NOBODY)).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    });
    checked && hash.is_some()
}
