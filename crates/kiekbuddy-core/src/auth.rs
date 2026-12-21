//! Worker PIN hashing and verification (Argon2id).
//!
//! The PIN is a worker gate, not a security boundary: it keeps the client out
//! of the settings screens. Five wrong attempts lock the gate for 60 seconds
//! (state is tracked in `AppService`).

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rand_core::OsRng;

use crate::{CoreError, CoreResult};

/// Hash a PIN with Argon2id (PHC string).
pub fn hash_pin(pin: &str) -> CoreResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| CoreError::Other(format!("pin hash failed: {e}")))
}

/// Verify a PIN against a stored PHC hash.
pub fn verify_pin(pin: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(pin.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// PIN rules: 4–8 digits only.
pub fn validate_pin(pin: &str) -> CoreResult<()> {
    if (4..=8).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit()) {
        Ok(())
    } else {
        Err(CoreError::InvalidInput(
            "PIN must be 4 to 8 digits".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash_pin("2468").unwrap();
        assert!(verify_pin("2468", &h));
        assert!(!verify_pin("0000", &h));
        assert!(!verify_pin("2468", "not-a-hash"));
        assert!(validate_pin("1234").is_ok());
        assert!(validate_pin("12345678").is_ok());
        assert!(validate_pin("123").is_err());
        assert!(validate_pin("12ab").is_err());
        assert!(validate_pin("123456789").is_err());
    }
}
