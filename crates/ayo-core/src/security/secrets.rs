//! Secret storage abstraction.
//!
//! The core never writes secrets to disk itself. Production builds plug in the
//! desktop Secret Service (GNOME Keyring) implementation from the Tauri layer;
//! the core ships an environment-variable store and an in-memory store (tests).
use crate::{AyoError, Result};
use std::collections::HashMap;
use std::sync::Mutex;

pub const NVIDIA_KEY_NAME: &str = "NVIDIA_API_KEY";

pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
}

/// Read-only store backed by process environment variables.
pub struct EnvSecretStore;

impl SecretStore for EnvSecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
    }
    fn set(&self, _: &str, _: &str) -> Result<()> {
        Err(AyoError::InvalidInput("environment variables are read-only; use the system keyring store".into()))
    }
    fn delete(&self, _: &str) -> Result<()> {
        Err(AyoError::InvalidInput("environment variables are read-only".into()))
    }
}

#[derive(Default)]
pub struct MemorySecretStore(Mutex<HashMap<String, String>>);

impl MemorySecretStore {
    pub fn new() -> Self { Self::default() }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

/// Tries stores in order; writes go to the first writable store.
pub struct ChainedSecretStore(pub Vec<Box<dyn SecretStore>>);

impl SecretStore for ChainedSecretStore {
    /// A store that errors (e.g. no keyring daemon running) must not hide a value held by a later
    /// store (e.g. the environment). The first error is reported only if nothing was found.
    fn get(&self, name: &str) -> Result<Option<String>> {
        let mut first_err = None;
        for s in &self.0 {
            match s.get(name) {
                Ok(Some(v)) => return Ok(Some(v)),
                Ok(None) => {}
                Err(e) => { first_err.get_or_insert(e); }
            }
        }
        match first_err { Some(e) => Err(e), None => Ok(None) }
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        let mut last = AyoError::InvalidInput("no writable secret store".into());
        for s in &self.0 {
            match s.set(name, value) {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
    fn delete(&self, name: &str) -> Result<()> {
        for s in &self.0 {
            let _ = s.delete(name);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip() {
        let s = MemorySecretStore::new();
        assert_eq!(s.get("k").unwrap(), None);
        s.set("k", "v").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("v"));
        s.delete("k").unwrap();
        assert_eq!(s.get("k").unwrap(), None);
    }

    #[test]
    fn env_store_is_read_only_and_trims() {
        std::env::set_var("AYO_TEST_SECRET_X", "  abc  ");
        assert_eq!(EnvSecretStore.get("AYO_TEST_SECRET_X").unwrap().as_deref(), Some("abc"));
        assert!(EnvSecretStore.set("AYO_TEST_SECRET_X", "z").is_err());
        std::env::set_var("AYO_TEST_SECRET_EMPTY", "   ");
        assert_eq!(EnvSecretStore.get("AYO_TEST_SECRET_EMPTY").unwrap(), None);
    }

    struct Broken;
    impl SecretStore for Broken {
        fn get(&self, _: &str) -> Result<Option<String>> { Err(AyoError::Io("no secret service".into())) }
        fn set(&self, _: &str, _: &str) -> Result<()> { Err(AyoError::Io("no secret service".into())) }
        fn delete(&self, _: &str) -> Result<()> { Err(AyoError::Io("no secret service".into())) }
    }

    #[test]
    fn broken_store_does_not_hide_later_stores() {
        std::env::set_var("AYO_CHAIN_FALLBACK", "from-env");
        let chain = ChainedSecretStore(vec![Box::new(Broken), Box::new(EnvSecretStore)]);
        assert_eq!(chain.get("AYO_CHAIN_FALLBACK").unwrap().as_deref(), Some("from-env"));
        assert!(chain.get("AYO_CHAIN_MISSING_XYZ").is_err(), "error surfaces when nothing is found");
        assert!(chain.set("k", "v").is_err(), "no writable store: error is reported, not swallowed");
        chain.delete("k").unwrap();
    }

    #[test]
    fn chain_prefers_first_hit_and_skips_readonly_for_writes() {
        let chain = ChainedSecretStore(vec![Box::new(EnvSecretStore), Box::new(MemorySecretStore::new())]);
        chain.set("AYO_CHAIN_K", "stored").unwrap();
        assert_eq!(chain.get("AYO_CHAIN_K").unwrap().as_deref(), Some("stored"));
    }
}
