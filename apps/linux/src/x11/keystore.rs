//! The history's key in the Secret Service (GNOME Keyring, `KWallet`, `KeePassXC`), in the
//! user's default collection. Supercy finds only its own entries (`application=supercy`) and
//! never reads anything else. Without a Secret Service the history does not open: there is no
//! fallback that would keep the key in a file.

use cy_ffi::{Keystore, KeystoreError};
use secret_service::EncryptionType;
use secret_service::blocking::SecretService;
use zeroize::Zeroizing;

use super::log;
use crate::keystore::{attributes, entry_to_read, label};

/// The Secret Service of the session bus.
#[derive(Debug, Default)]
pub(crate) struct SecretServiceKeystore;

/// The error for a failed call; the library's message names the call, never the secret.
fn failed(error: &secret_service::Error) -> KeystoreError {
    match error {
        secret_service::Error::Prompt => KeystoreError::Denied,
        other => KeystoreError::Unavailable {
            message: other.to_string(),
        },
    }
}

fn connect<'a>() -> Result<SecretService<'a>, KeystoreError> {
    // Secrets cross the bus encrypted (a Diffie-Hellman session), not in plain text.
    SecretService::connect(EncryptionType::Dh).map_err(|error| failed(&error))
}

impl Keystore for SecretServiceKeystore {
    /// Reads the entry in the default collection, where [`Self::write`] puts it; one in another
    /// collection only when the default has none (several are logged, never merged).
    fn read(&self, account: String) -> Result<Option<Vec<u8>>, KeystoreError> {
        let service = connect()?;
        let found = service
            .search_items(attributes(&account))
            .map_err(|error| failed(&error))?;
        let total = found.unlocked.len() + found.locked.len();
        if total > 1 {
            log(&format!(
                "{total} keyring entries hold the {account} key; the default collection's is read"
            ));
        }
        // Without a default collection (or when it cannot be searched) the others still count.
        let in_default: Vec<_> = service
            .get_default_collection()
            .ok()
            .and_then(|collection| {
                let items = collection.search_items(attributes(&account)).ok()?;
                Some(items.iter().map(|item| item.item_path.clone()).collect())
            })
            .unwrap_or_default();
        let Some(item) = entry_to_read(found.unlocked, found.locked, |item| {
            in_default.contains(&item.item_path)
        }) else {
            return Ok(None);
        };
        // A locked keyring asks the user to unlock it, as any app using it does.
        if item.is_locked().map_err(|error| failed(&error))? {
            item.unlock().map_err(|error| failed(&error))?;
        }
        item.get_secret().map(Some).map_err(|error| failed(&error))
    }

    fn write(&self, account: String, secret: Vec<u8>) -> Result<(), KeystoreError> {
        let secret = Zeroizing::new(secret);
        let service = connect()?;
        let collection = service
            .get_default_collection()
            .map_err(|error| failed(&error))?;
        collection
            .ensure_unlocked()
            .map_err(|error| failed(&error))?;
        collection
            .create_item(
                &label(&account),
                attributes(&account),
                &secret,
                true,
                "application/octet-stream",
            )
            .map(|_item| ())
            .map_err(|error| failed(&error))
    }

    fn delete(&self, account: String) -> Result<(), KeystoreError> {
        let service = connect()?;
        let found = service
            .search_items(attributes(&account))
            .map_err(|error| failed(&error))?;
        for item in found.unlocked.iter().chain(&found.locked) {
            item.delete().map_err(|error| failed(&error))?;
        }
        Ok(())
    }
}
