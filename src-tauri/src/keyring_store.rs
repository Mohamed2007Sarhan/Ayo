//! Secret Service (GNOME Keyring / KWallet) backed `SecretStore`.
use ayo_core::security::SecretStore;
use ayo_core::{AyoError, Result};

const SERVICE: &str = "ayo-linux";

pub struct KeyringSecretStore;

fn entry(name: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, name).map_err(|e| AyoError::Io(format!("keyring unavailable: {e}")))
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        match entry(name)?.get_password() {
            Ok(v) if !v.trim().is_empty() => Ok(Some(v)),
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AyoError::Io(format!("could not read the system keyring: {e}"))),
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        entry(name)?.set_password(value).map_err(|e| AyoError::Io(format!(
            "could not save to the system keyring ({e}). Is a Secret Service provider such as GNOME Keyring running? \
             Alternatively set the NVIDIA_API_KEY environment variable.")))
    }
    fn delete(&self, name: &str) -> Result<()> {
        match entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AyoError::Io(format!("could not remove the key from the keyring: {e}"))),
        }
    }
}
