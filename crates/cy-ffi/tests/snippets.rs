//! Snippets through the FFI, the way Swift uses them: groups and snippets by hex id, errors
//! mapped to their Swift cases.

#![allow(clippy::unwrap_used, reason = "tests fail loudly")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cy_ffi::{Keystore, KeystoreError, SearchMode, SupercyEngine, SupercyError};

/// The shell's keychain, in memory.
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
fn groups_and_snippets_round_trip_through_the_ffi() {
    let dir = tempfile::tempdir().unwrap();
    let engine = SupercyEngine::open(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(DemoKeychain::default()),
        1_700_000_000_000,
    )
    .unwrap();

    let work = engine.create_snippet_group("Work".into()).unwrap();
    let home = engine.create_snippet_group("Home".into()).unwrap();
    let signature = engine
        .add_snippet(work.clone(), "Signature".into(), "Best regards".into())
        .unwrap();
    engine
        .add_snippet(home.clone(), String::new(), "示例路 1 号".into())
        .unwrap();
    engine.move_snippet_group(home.clone(), 0).unwrap();
    engine
        .rename_snippet_group(work.clone(), "Office".into())
        .unwrap();

    let groups = engine.snippet_groups().unwrap();
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.name.as_str(), g.count))
            .collect::<Vec<_>>(),
        [("Home", 1), ("Office", 1)]
    );
    let found = engine
        .search_snippets("sig".into(), SearchMode::Fuzzy, None, 10)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].group_id, work);

    engine
        .update_snippet(signature.clone(), "Sign-off".into(), "Thanks".into())
        .unwrap();
    engine
        .move_snippet(signature.clone(), home.clone(), 0)
        .unwrap();
    assert_eq!(engine.snippets(home.clone()).unwrap()[0].text, "Thanks");
    engine.delete_snippet(signature).unwrap();
    engine.delete_snippet_group(home).unwrap();
    assert_eq!(engine.snippet_groups().unwrap().len(), 1);
}

#[test]
fn invalid_snippets_and_ids_map_to_their_swift_errors() {
    let dir = tempfile::tempdir().unwrap();
    let engine = SupercyEngine::open(
        dir.path().to_string_lossy().into_owned(),
        Arc::new(DemoKeychain::default()),
        1_700_000_000_000,
    )
    .unwrap();
    assert!(matches!(
        engine.create_snippet_group("   ".into()),
        Err(SupercyError::InvalidSnippet { .. })
    ));
    assert!(matches!(
        engine.snippets("not hex".into()),
        Err(SupercyError::InvalidId { .. })
    ));
    assert!(matches!(
        engine.snippets("00".repeat(16)),
        Err(SupercyError::NotFound { .. })
    ));
    assert!(matches!(
        engine.search_snippets(String::new(), SearchMode::Exact, Some("zz".into()), 5),
        Err(SupercyError::InvalidId { .. })
    ));
}
