use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, ensure};
use rand::{TryRng, rngs::SysRng};
use sha2::{Digest, Sha256};

pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("System clock is before 1970")
            .as_secs() as i64
    }
}

/// ASCII mailbox addresses only. Preserve spelling for delivery, compare case-insensitively.
/// Never strip provider-specific dots or plus tags.
pub fn email_address(value: &str) -> Result<(String, String)> {
    let email = value.trim();
    ensure!(
        email.is_ascii() && email.len() <= 254 && !email.contains(['\r', '\n']),
        "Invalid email"
    );
    let parsed: lettre::Address = email.parse()?;
    ensure!(
        parsed.user().len() <= 64 && parsed.domain().contains('.'),
        "Invalid email"
    );
    Ok((email.into(), email.to_ascii_lowercase()))
}

pub fn new_token() -> String {
    let mut bytes = [0_u8; 32];
    SysRng
        .try_fill_bytes(&mut bytes)
        .expect("OS randomness unavailable");
    hex::encode(bytes)
}

pub fn token_hash(value: &str) -> Option<String> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex::encode(Sha256::digest(value.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_policy_preserves_delivery_address_and_plus_tags() {
        assert_eq!(
            email_address(" Alice+News@Example.com ").unwrap(),
            (
                "Alice+News@Example.com".into(),
                "alice+news@example.com".into()
            )
        );
        for invalid in [
            "",
            "not an email",
            "a@localhost",
            "a@example.com\r\nBcc:x@y.com",
            "Display Name <a@example.com>",
            "é@example.com",
        ] {
            assert!(email_address(invalid).is_err(), "Accepted {invalid:?}");
        }
    }

    #[test]
    fn tokens_are_random_and_only_well_formed_tokens_can_be_hashed() {
        let a = new_token();
        let b = new_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(token_hash(&a).unwrap(), a);
        assert!(token_hash("invalid").is_none());
    }
}
