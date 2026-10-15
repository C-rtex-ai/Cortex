//! What the Core persists about the OAuth clients of the MCP endpoint (ADR
//! 0009): the clients the user approved and their refresh tokens. Everything
//! else the authorization server keeps (pending requests, codes, access
//! tokens) is short-lived and stays in memory.

use crate::error::CortexError;
use crate::ids::CorrelationId;
use crate::secret::Secret;
use crate::time::Timestamp;

/// How a client proves who it is at the token endpoint (RFC 7591
/// `token_endpoint_auth_method`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAuthMethod {
    /// A public client: it has no secret and relies on PKCE.
    None,
    /// The secret travels in the form body.
    ClientSecretPost,
    /// The secret travels in `Authorization: Basic`.
    ClientSecretBasic,
}

impl ClientAuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ClientSecretPost => "client_secret_post",
            Self::ClientSecretBasic => "client_secret_basic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "client_secret_post" => Some(Self::ClientSecretPost),
            "client_secret_basic" => Some(Self::ClientSecretBasic),
            _ => None,
        }
    }

    /// Whether a client of this method has a secret.
    pub fn has_secret(self) -> bool {
        self != Self::None
    }
}

/// A client the user approved in the Cortex window.
#[derive(Debug, Clone)]
pub struct ApprovedClient {
    pub client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub auth_method: ClientAuthMethod,
    /// Present exactly when `auth_method` has a secret.
    pub client_secret: Option<Secret>,
    pub authorized_at: Timestamp,
}

/// A refresh token, valid until `expires_at` or until it is exchanged.
#[derive(Debug, Clone)]
pub struct RefreshGrant {
    pub token: Secret,
    pub client_id: String,
    pub expires_at: Timestamp,
}

/// Everything the store holds.
#[derive(Debug, Clone, Default)]
pub struct OAuthRecords {
    pub clients: Vec<ApprovedClient>,
    pub refresh_tokens: Vec<RefreshGrant>,
}

/// Durable store of the OAuth records. The Core is the only writer and
/// serializes its writes, so `save` replaces the whole content.
pub trait OAuthStore: Send + Sync {
    /// The stored records; empty when nothing was stored yet. A record that
    /// is not valid is an error that says which file to delete: nothing is
    /// guessed, since a repaired record could re-authorize a client.
    fn load(&self, correlation_id: &CorrelationId) -> Result<OAuthRecords, CortexError>;

    /// Replaces the stored records, atomically.
    fn save(
        &self,
        records: &OAuthRecords,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_methods_round_trip_through_their_registered_names() {
        for method in [
            ClientAuthMethod::None,
            ClientAuthMethod::ClientSecretPost,
            ClientAuthMethod::ClientSecretBasic,
        ] {
            assert_eq!(ClientAuthMethod::parse(method.as_str()), Some(method));
        }
        assert_eq!(ClientAuthMethod::parse("private_key_jwt"), None);
        assert_eq!(ClientAuthMethod::parse("None"), None);
        assert!(!ClientAuthMethod::None.has_secret());
        assert!(ClientAuthMethod::ClientSecretPost.has_secret());
        assert!(ClientAuthMethod::ClientSecretBasic.has_secret());
    }

    #[test]
    fn a_grant_and_a_client_never_show_their_secrets() {
        let grant = RefreshGrant {
            token: Secret::new("refresh-value"),
            client_id: "client-1".to_owned(),
            expires_at: Timestamp::from_unix_millis(1),
        };
        let client = ApprovedClient {
            client_id: "client-1".to_owned(),
            client_name: "Client".to_owned(),
            redirect_uris: vec!["https://client.example/callback".to_owned()],
            auth_method: ClientAuthMethod::ClientSecretPost,
            client_secret: Some(Secret::new("secret-value")),
            authorized_at: Timestamp::from_unix_millis(1),
        };

        let shown = format!("{grant:?} {client:?}");

        assert!(!shown.contains("refresh-value"));
        assert!(!shown.contains("secret-value"));
    }
}
