use std::fmt;

/// A sensitive value (token, API key, password). It is never shown by `Debug`
/// and becomes `LogValue::Redacted` when logged; reading it requires an
/// explicit [`Secret::expose`].
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether `candidate` is this secret. Values of the same length are
    /// compared in constant time, so the answer does not reveal how many
    /// leading bytes were right; a different length is told apart at once,
    /// which only discloses the length of a secret that has a fixed one.
    pub fn matches(&self, candidate: &str) -> bool {
        let (secret, candidate) = (self.0.as_bytes(), candidate.as_bytes());
        if secret.len() != candidate.len() {
            return false;
        }
        let difference = secret
            .iter()
            .zip(candidate)
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b));
        std::hint::black_box(difference) == 0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_never_contains_the_value() {
        let secret = Secret::new("sk-live-123");

        assert_eq!(format!("{secret:?}"), "Secret([REDACTED])");
        assert_eq!(secret.expose(), "sk-live-123");
    }

    #[test]
    fn matches_only_the_exact_value() {
        let secret = Secret::new("sk-live-123");

        assert!(secret.matches("sk-live-123"));
        assert!(!secret.matches("sk-live-124"));
        assert!(!secret.matches("Sk-live-123"));
        assert!(!secret.matches("sk-live-12"));
        assert!(!secret.matches("sk-live-1234"));
        assert!(!secret.matches(""));
    }

    #[test]
    fn a_clone_is_the_same_secret_and_stays_redacted() {
        let secret = Secret::new("sk-live-123");
        let copy = secret.clone();

        assert!(copy.matches(secret.expose()));
        assert_eq!(format!("{copy:?}"), "Secret([REDACTED])");
    }
}
