//! A wrapper that keeps credentials out of logs and error messages.

use std::fmt;

use serde::{Deserialize, Deserializer};

/// A sensitive string (password, API key, token).
///
/// The value can only be read through [`Secret::expose`], and `Debug` prints a
/// placeholder, so a secret cannot end up in output by accident. There is
/// deliberately no `Display`, `Clone` or `Serialize` implementation.
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The raw value. Call this only where the secret is sent to its owner.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Lets tokens be read straight out of an auth response.
impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn debug_never_shows_the_value() {
        let secret = Secret::new("hunter2".to_owned());
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert_eq!(secret.expose(), "hunter2");
    }
}
