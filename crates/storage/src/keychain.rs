use forge_common::{ForgeError, ForgeResult};
use std::fmt;

/// Wrapper for secret strings that never prints its contents in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue([REDACTED])")
    }
}

/// Trait abstracting OS credential storage so domain logic stays testable.
pub trait KeychainStore: Send + Sync {
    fn set_secret(&self, account: &str, secret: &SecretValue) -> ForgeResult<()>;
    fn get_secret(&self, account: &str) -> ForgeResult<Option<SecretValue>>;
    fn delete_secret(&self, account: &str) -> ForgeResult<()>;
}

/// Operating-system keychain backed by `keyring` (Secret Service on Linux).
pub struct OsKeychainStore {
    service: String,
}

impl OsKeychainStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    pub fn forge_default() -> Self {
        Self::new("dev.forge.ide")
    }
}

impl KeychainStore for OsKeychainStore {
    fn set_secret(&self, account: &str, secret: &SecretValue) -> ForgeResult<()> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|e| ForgeError::Keychain(e.to_string()))?;
        entry
            .set_password(secret.expose())
            .map_err(|e| ForgeError::Keychain(e.to_string()))
    }

    fn get_secret(&self, account: &str) -> ForgeResult<Option<SecretValue>> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|e| ForgeError::Keychain(e.to_string()))?;
        match entry.get_password() {
            Ok(v) => Ok(Some(SecretValue::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(ForgeError::Keychain(e.to_string())),
        }
    }

    fn delete_secret(&self, account: &str) -> ForgeResult<()> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|e| ForgeError::Keychain(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(ForgeError::Keychain(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_value_redacts_debug() {
        let s = SecretValue::new("sk-super-secret-123");
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("sk-super-secret-123"));
        assert!(dbg.contains("REDACTED"));
    }
}
