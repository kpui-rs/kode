// @author kongweiguang
#![deny(unsafe_code)]

//! Zeroizing Askpass credential bridge for `Network` lane Git operations.

use std::collections::HashSet;
use std::hint::black_box;
use std::sync::Mutex;

/// Ephemeral credential buffer whose bytes are zeroed deterministically on drop.
pub struct AskpassSecret {
    bytes: Vec<u8>,
}

impl AskpassSecret {
    /// Wraps a UTF-8 credential string inside a zeroizing buffer.
    #[must_use]
    pub fn from_string(secret: String) -> Self {
        Self {
            bytes: secret.into_bytes(),
        }
    }

    /// Borrows the secret bytes strictly for transmission to the child Git pipe.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns whether the secret is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl std::fmt::Debug for AskpassSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AskpassSecret([REDACTED])")
    }
}

impl Drop for AskpassSecret {
    fn drop(&mut self) {
        self.bytes.fill(0);
        black_box(&self.bytes);
        self.bytes.clear();
    }
}

/// Prompt delivered to the UI when a `Network` lane command requests credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskpassPrompt {
    /// Human-readable prompt issued by Git (never contains secrets).
    pub message: String,
    /// `true` when input should be masked as a password/token.
    pub is_secret: bool,
}

/// Result produced by the user in response to an [`AskpassPrompt`].
#[derive(Debug)]
pub enum AskpassResponse {
    /// User supplied a credential buffer (zeroed on drop).
    Secret(AskpassSecret),
    /// User cancelled authentication.
    Cancelled,
}

/// One-time token registry guarding local askpass IPC endpoints.
#[derive(Debug, Default)]
pub struct AskpassBridge {
    active_tokens: Mutex<HashSet<String>>,
}

impl AskpassBridge {
    /// Creates an empty askpass bridge.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a single-use token scoped strictly to one `Network` lane operation.
    pub fn register_token(&self, token: String) {
        if let Ok(mut set) = self.active_tokens.lock() {
            set.insert(token);
        }
    }

    /// Consumes a single-use token; returns `true` only once per registered token.
    #[must_use]
    pub fn consume_token(&self, token: &str) -> bool {
        self.active_tokens
            .lock()
            .is_ok_and(|mut set| set.remove(token))
    }

    /// Revokes all active tokens (e.g., on shutdown or cancel).
    pub fn revoke_all(&self) {
        if let Ok(mut set) = self.active_tokens.lock() {
            set.clear();
        }
    }
}
