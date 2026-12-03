//! Credentials live in the macOS Keychain, never in JSON or logs.
//!
//! The Keychain is only read in two places: once at startup, off the UI
//! thread, to learn which providers have a key (the UI then asks this module's
//! in-memory index, which holds masked previews only), and when a run starts,
//! to fetch the one key that run needs. The full secret is never cached.

use std::collections::HashMap;
use std::sync::RwLock;

use once_cell::sync::Lazy;

/// Provider API keys. The account is the provider id.
pub const PROVIDERS: &str = "app.palm.Palm.providers";
/// MCP server credentials. The account is the server id.
pub const MCP: &str = "app.palm.Palm.mcp";

/// `service/account` → masked preview, for accounts known to hold a secret.
static INDEX: Lazy<RwLock<HashMap<String, String>>> = Lazy::new(|| RwLock::new(HashMap::new()));

fn slot(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

fn entry(service: &str, account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, account).map_err(|e| format!("Keychain unavailable: {e}"))
}

fn remember(service: &str, account: &str, secret: Option<&str>) {
    if let Ok(mut index) = INDEX.write() {
        match secret {
            Some(secret) => index.insert(slot(service, account), mask(secret)),
            None => index.remove(&slot(service, account)),
        };
    }
}

/// Read the Keychain once for these accounts and remember which hold a
/// secret. Call from a background thread: the first read after an app update
/// can wait on a macOS permission prompt.
pub fn prime(service: &str, accounts: &[String]) {
    for account in accounts {
        let secret = read(service, account);
        remember(service, account, secret.as_deref());
    }
}

fn read(service: &str, account: &str) -> Option<String> {
    match entry(service, account).ok()?.get_password() {
        Ok(secret) if !secret.is_empty() => Some(secret),
        _ => None,
    }
}

/// Save a secret, then read it back to prove the Keychain kept exactly what
/// was given. Returns a user-facing error string.
pub fn store_in(service: &str, account: &str, secret: &str) -> Result<(), String> {
    let secret = secret.trim();
    if secret.is_empty() {
        return delete_in(service, account);
    }
    let item = entry(service, account)?;
    item.set_password(secret).map_err(|e| format!("Could not save to Keychain: {e}"))?;
    match item.get_password() {
        Ok(saved) if saved == secret => {
            remember(service, account, Some(secret));
            Ok(())
        }
        Ok(_) => Err("The Keychain returned a different value than was saved. Try again.".to_string()),
        Err(e) => Err(format!("Saved, but could not read it back from the Keychain: {e}")),
    }
}

/// Fetch a secret for use right now. Reads the Keychain; do not call per frame.
pub fn load_from(service: &str, account: &str) -> Option<String> {
    let secret = read(service, account);
    remember(service, account, secret.as_deref());
    secret
}

pub fn delete_in(service: &str, account: &str) -> Result<(), String> {
    let item = entry(service, account)?;
    match item.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {
            remember(service, account, None);
            Ok(())
        }
        Err(e) => Err(format!("Could not remove from Keychain: {e}")),
    }
}

pub fn has_in(service: &str, account: &str) -> bool {
    INDEX.read().map(|index| index.contains_key(&slot(service, account))).unwrap_or(false)
}

pub fn masked_in(service: &str, account: &str) -> Option<String> {
    INDEX.read().ok()?.get(&slot(service, account)).cloned()
}

pub fn store(provider_id: &str, key: &str) -> Result<(), String> {
    store_in(PROVIDERS, provider_id, key)
}

pub fn load(provider_id: &str) -> Option<String> {
    load_from(PROVIDERS, provider_id)
}

pub fn delete(provider_id: &str) -> Result<(), String> {
    delete_in(PROVIDERS, provider_id)
}

/// Whether a key is known for this provider. Answers from memory.
pub fn has_key(provider_id: &str) -> bool {
    has_in(PROVIDERS, provider_id)
}

/// A masked preview for UI confirmation only. Answers from memory.
pub fn masked(provider_id: &str) -> Option<String> {
    masked_in(PROVIDERS, provider_id)
}

/// Move a key saved under an older provider id to its current one.
pub fn rename(service: &str, from: &str, to: &str) {
    if from == to {
        return;
    }
    if let Some(secret) = read(service, from) {
        if read(service, to).is_none() && store_in(service, to, &secret).is_err() {
            return;
        }
        let _ = delete_in(service, from);
    }
}

pub fn mask(key: &str) -> String {
    let key = key.trim();
    if key.chars().count() <= 12 {
        return "••••••••".to_string();
    }
    let prefix: String = key.chars().take(4).collect();
    let suffix: String = key.chars().rev().take(4).collect::<String>().chars().rev().collect();
    format!("{prefix}••••••••{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: &str = "app.palm.Palm.selftest";

    #[test]
    fn masks_short_and_long_keys() {
        assert_eq!(mask("short"), "••••••••");
        assert_eq!(mask("twelve-chars"), "••••••••");
        let m = mask("sk-abcdefghijklmnop");
        assert!(m.starts_with("sk-a"));
        assert!(m.ends_with("mnop"));
        assert!(!m.contains("efghij"));
    }

    #[test]
    fn keychain_round_trip_is_exact_and_leaves_nothing_behind() {
        let account = format!("selftest-{}", uuid::Uuid::new_v4());
        // Not a real credential: random bytes, with the characters that tend
        // to get mangled (unicode, quotes, spaces inside).
        let secret = format!("selftest {} \"quoted\" ünï-cödé =/+", uuid::Uuid::new_v4());

        assert!(!has_in(TEST, &account));
        assert_eq!(load_from(TEST, &account), None);

        store_in(TEST, &account, &format!("  {secret}\n")).expect("store");
        assert!(has_in(TEST, &account));
        assert_eq!(load_from(TEST, &account).as_deref(), Some(secret.as_str()));
        let preview = masked_in(TEST, &account).unwrap();
        assert!(!preview.contains(&secret[8..20]));

        // Overwrite replaces rather than duplicating.
        store_in(TEST, &account, "second-value-0123456789").expect("overwrite");
        assert_eq!(load_from(TEST, &account).as_deref(), Some("second-value-0123456789"));

        // A fresh index learns about it from the Keychain alone.
        remember(TEST, &account, None);
        assert!(!has_in(TEST, &account));
        prime(TEST, &[account.clone()]);
        assert!(has_in(TEST, &account));

        let renamed = format!("{account}-renamed");
        rename(TEST, &account, &renamed);
        assert_eq!(load_from(TEST, &account), None);
        assert_eq!(load_from(TEST, &renamed).as_deref(), Some("second-value-0123456789"));

        delete_in(TEST, &renamed).expect("delete");
        assert!(!has_in(TEST, &renamed));
        assert_eq!(load_from(TEST, &renamed), None);
        // Deleting what is not there is not an error.
        delete_in(TEST, &renamed).expect("delete again");
        // Storing an empty value removes.
        store_in(TEST, &renamed, "   ").expect("empty");
        assert_eq!(load_from(TEST, &renamed), None);
    }
}
