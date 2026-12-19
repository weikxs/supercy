//! Where the history's key is kept: Windows Credential Manager in the app (see `win::keystore`),
//! memory in tests and trial runs.

use std::collections::HashMap;
use std::sync::Mutex;

use cy_ffi::{Keystore, KeystoreError};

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

/// The Credential Manager target name of an account.
#[must_use]
pub fn target_name(account: &str) -> String {
    format!("Supercy/{account}")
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
        assert_eq!(target_name("data-key"), "Supercy/data-key");
    }
}
