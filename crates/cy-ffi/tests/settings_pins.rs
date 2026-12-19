//! The settings added for 0.3 and the saved pins, through the FFI.

#![allow(clippy::unwrap_used, reason = "tests fail loudly")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cy_ffi::{
    CaptureDefault, Keystore, KeystoreError, SupercyEngine, SupercyError, max_saved_pins_bytes,
};

#[derive(Default)]
struct DemoKeychain {
    entries: Mutex<HashMap<String, Vec<u8>>>,
}

impl Keystore for DemoKeychain {
    fn read(&self, account: String) -> Result<Option<Vec<u8>>, KeystoreError> {
        Ok(self.entries.lock().unwrap().get(&account).cloned())
    }

    fn write(&self, account: String, secret: Vec<u8>) -> Result<(), KeystoreError> {
        self.entries.lock().unwrap().insert(account, secret);
        Ok(())
    }

    fn delete(&self, account: String) -> Result<(), KeystoreError> {
        self.entries.lock().unwrap().remove(&account);
        Ok(())
    }
}

#[test]
fn new_settings_have_safe_defaults_and_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let engine = SupercyEngine::open(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(DemoKeychain::default()),
        1_700_000_000_000,
    )
    .unwrap();
    let settings = engine.settings().unwrap();
    assert_eq!(settings.capture_default, CaptureDefault::Copy);
    assert!(!settings.restore_pins);
    assert_eq!(settings.title_length, 300);

    let mut changed = settings.clone();
    changed.title_length = 5;
    assert!(matches!(
        engine.update_settings(changed),
        Err(SupercyError::InvalidSetting { .. })
    ));
}

#[test]
fn saved_pins_need_the_setting() {
    let dir = tempfile::tempdir().unwrap();
    let engine = SupercyEngine::open(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(DemoKeychain::default()),
        1_700_000_000_000,
    )
    .unwrap();
    engine.save_pins(Some(b"pins".to_vec())).unwrap();
    assert_eq!(engine.saved_pins().unwrap(), None);
    let mut settings = engine.settings().unwrap();
    settings.restore_pins = true;
    engine.update_settings(settings).unwrap();
    engine.save_pins(Some(b"pins".to_vec())).unwrap();
    assert_eq!(engine.saved_pins().unwrap(), Some(b"pins".to_vec()));
    assert!(max_saved_pins_bytes() >= 1024 * 1024);
}
