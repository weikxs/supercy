//! Where the history's key is kept: the Secret Service (GNOME Keyring, `KWallet`, `KeePassXC`) in
//! the app (see `x11::keystore`), memory in tests. Supercy finds its own entries by the
//! attributes below and never reads any other secret.

use std::collections::HashMap;
use std::sync::Mutex;

use cy_ffi::{Keystore, KeystoreError};

/// The `application` attribute of every Supercy entry.
pub const APPLICATION: &str = "supercy";

/// The attributes that identify the entry of `account` (and only Supercy's).
#[must_use]
pub fn attributes(account: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", APPLICATION), ("account", account)])
}

/// The entry's label, as keyring managers show it.
#[must_use]
pub fn label(account: &str) -> String {
    format!("Supercy ({account})")
}

/// The entry to read among those found: one in the default collection (the one writes replace)
/// before any other, otherwise an unlocked one before a locked one.
#[must_use]
pub fn entry_to_read<T>(
    unlocked: Vec<T>,
    locked: Vec<T>,
    is_in_default: impl Fn(&T) -> bool,
) -> Option<T> {
    let mut all: Vec<T> = unlocked.into_iter().chain(locked).collect();
    let at = all.iter().position(is_in_default).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

/// Secrets in memory only, gone when the process ends.
#[derive(Debug, Default)]
pub struct MemoryKeystore {
    secrets: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemoryKeystore {
    fn secrets(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, Vec<u8>>>, KeystoreError> {
        self.secrets.lock().map_err(|_| KeystoreError::Unavailable {
            message: "the memory keystore failed".to_owned(),
        })
    }
}

impl Keystore for MemoryKeystore {
    fn read(&self, account: String) -> Result<Option<Vec<u8>>, KeystoreError> {
        Ok(self.secrets()?.get(&account).cloned())
    }

    fn write(&self, account: String, secret: Vec<u8>) -> Result<(), KeystoreError> {
        self.secrets()?.insert(account, secret);
        Ok(())
    }

    fn delete(&self, account: String) -> Result<(), KeystoreError> {
        self.secrets()?.remove(&account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_written_read_and_deleted() {
        let store = MemoryKeystore::default();
        assert_eq!(store.read("data".into()).unwrap(), None);
        store.write("data".into(), vec![1, 2]).unwrap();
        assert_eq!(store.read("data".into()).unwrap(), Some(vec![1, 2]));
        store.delete("data".into()).unwrap();
        store.delete("data".into()).unwrap();
        assert_eq!(store.read("data".into()).unwrap(), None);
    }

    #[test]
    fn the_entry_in_the_default_collection_is_read_first() {
        let in_default = |entry: &u32| *entry >= 10;
        assert_eq!(entry_to_read(vec![1, 2], vec![10], in_default), Some(10));
        assert_eq!(entry_to_read(vec![1, 11], vec![10], in_default), Some(11));
        assert_eq!(entry_to_read(vec![1, 2], vec![3], in_default), Some(1));
        assert_eq!(entry_to_read(vec![], vec![3, 4], in_default), Some(3));
        assert_eq!(entry_to_read(Vec::new(), Vec::new(), in_default), None);
    }

    #[test]
    fn entries_are_found_by_application_and_account() {
        let found = attributes("data-key");
        assert_eq!(found.len(), 2);
        assert_eq!(found["application"], "supercy");
        assert_eq!(found["account"], "data-key");
        assert_eq!(label("data-key"), "Supercy (data-key)");
    }
}
