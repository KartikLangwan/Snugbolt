//! API keys live in the operating system's keychain (Windows Credential Manager, macOS Keychain, the
//! Linux kernel keyring) and nowhere else: never in a settings file, never in the chat database, never in
//! logs. The UI can store and remove a key but can never read it back; only the request code does.

use std::collections::HashMap;
use std::sync::Mutex;

pub trait SecretStore: Send + Sync {
    fn get(&self, id: &str) -> Result<Option<String>, String>;
    fn set(&self, id: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, id: &str) -> Result<(), String>;
}

const SERVICE: &str = "snugbolt";

pub struct Keychain;

fn entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, id).map_err(|e| format!("The system keychain is not available: {e}"))
}

impl SecretStore for Keychain {
    fn get(&self, id: &str) -> Result<Option<String>, String> {
        match entry(id)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Could not read the key from the system keychain: {e}")),
        }
    }
    fn set(&self, id: &str, secret: &str) -> Result<(), String> {
        entry(id)?.set_password(secret).map_err(|e| format!("Could not save the key in the system keychain: {e}"))
    }
    fn delete(&self, id: &str) -> Result<(), String> {
        match entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not remove the key from the system keychain: {e}")),
        }
    }
}

/// For tests: keeps keys in memory only.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, id: &str) -> Result<Option<String>, String> { Ok(self.0.lock().unwrap().get(id).cloned()) }
    fn set(&self, id: &str, secret: &str) -> Result<(), String> { self.0.lock().unwrap().insert(id.into(), secret.into()); Ok(()) }
    fn delete(&self, id: &str) -> Result<(), String> { self.0.lock().unwrap().remove(id); Ok(()) }
}

/// Key name for a provider in the keychain.
pub fn provider_key_id(provider_id: &str) -> String {
    format!("provider:{provider_id}")
}

/// Keys pasted from a web page often carry spaces, newlines or quotes. Rejects what cannot be a key.
pub fn clean_key(raw: &str) -> Result<String, String> {
    let k = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if k.len() < 8 { return Err("That does not look like an API key (too short).".into()); }
    if k.len() > 400 || k.chars().any(|c| c.is_whitespace() || c.is_control()) { return Err("That does not look like an API key (it contains spaces or line breaks).".into()); }
    Ok(k.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryStore::default();
        assert_eq!(s.get("a").unwrap(), None);
        s.set("a", "secret").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("secret"));
        s.delete("a").unwrap();
        assert_eq!(s.get("a").unwrap(), None);
        s.delete("a").unwrap(); // deleting a missing key is fine
    }

    #[test]
    fn keys_are_cleaned_and_junk_is_refused() {
        assert_eq!(clean_key("  \"sk-abc12345\"\n").unwrap(), "sk-abc12345");
        assert!(clean_key("short").is_err());
        assert!(clean_key("sk-abc 12345 678").is_err());
        assert!(clean_key(&"x".repeat(500)).is_err());
        assert_eq!(provider_key_id("openai"), "provider:openai");
    }

    /// The real keychain, only where one exists (Windows, macOS, or a Linux session with a keyring).
    #[test]
    fn real_keychain_round_trip_if_available() {
        let k = Keychain;
        let id = format!("test:{}", std::process::id());
        match k.set(&id, "test-secret-value") {
            Ok(()) => {
                assert_eq!(k.get(&id).unwrap().as_deref(), Some("test-secret-value"));
                k.delete(&id).unwrap();
                assert_eq!(k.get(&id).unwrap(), None);
            }
            Err(e) => eprintln!("skipped: no system keychain here ({e})"),
        }
    }
}
