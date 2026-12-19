//! Pins kept across restarts (FR-13.10), only while the setting asks for it. The shell hands
//! over its pins in its own format; the engine keeps them as one sealed meta record, and an
//! empty record means none. Turning the setting off empties it at once.

use crate::{Engine, EngineError};

/// Meta record holding the saved pins.
pub(crate) const SCREEN_PINS_KEY: &str = "screen-pins";
/// Largest saved pins record, in bytes.
pub const MAX_SAVED_PINS_BYTES: usize = 64 * 1024 * 1024;

impl Engine {
    /// The pins saved by [`Engine::save_pins`], when the setting is on and there are any.
    ///
    /// # Errors
    ///
    /// Storage failures.
    pub fn saved_pins(&self) -> Result<Option<Vec<u8>>, EngineError> {
        if !self.settings().restore_pins {
            return Ok(None);
        }
        let stored = self.store.read_meta(SCREEN_PINS_KEY)?;
        Ok(stored
            .map(|bytes| bytes.expose().to_vec())
            .filter(|bytes| !bytes.is_empty()))
    }

    /// Keeps `pins` (or none) for the next start. With the setting off, nothing is kept.
    ///
    /// # Errors
    ///
    /// [`EngineError::TooLarge`] above [`MAX_SAVED_PINS_BYTES`]; storage failures.
    pub fn save_pins(&mut self, pins: Option<&[u8]>) -> Result<(), EngineError> {
        let pins = pins
            .filter(|_| self.settings().restore_pins)
            .unwrap_or_default();
        if pins.len() > MAX_SAVED_PINS_BYTES {
            return Err(EngineError::TooLarge);
        }
        self.store.write_meta(SCREEN_PINS_KEY, pins)?;
        Ok(())
    }

    /// Empties the saved pins (when the setting is turned off).
    pub(crate) fn forget_saved_pins(&mut self) -> Result<(), EngineError> {
        self.store.write_meta(SCREEN_PINS_KEY, &[])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cy_platform::MemoryKeyStore;

    use crate::{Engine, EngineError, Settings};

    fn with_restore(engine: &mut Engine, on: bool) {
        let settings = Settings {
            restore_pins: on,
            ..engine.settings().clone()
        };
        engine.update_settings(settings).unwrap();
    }

    #[test]
    fn pins_are_kept_only_while_the_setting_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        {
            let mut engine = Engine::open(dir.path(), &keys, 1_000).unwrap();
            engine.save_pins(Some(b"ignored")).unwrap();
            assert_eq!(engine.saved_pins().unwrap(), None);
            with_restore(&mut engine, true);
            engine.save_pins(Some(b"two pins")).unwrap();
        }
        let mut engine = Engine::open(dir.path(), &keys, 2_000).unwrap();
        assert_eq!(
            engine.saved_pins().unwrap().as_deref(),
            Some(b"two pins".as_slice())
        );
        engine.save_pins(None).unwrap();
        assert_eq!(engine.saved_pins().unwrap(), None);
        engine.save_pins(Some(b"again")).unwrap();
        with_restore(&mut engine, false);
        with_restore(&mut engine, true);
        assert_eq!(
            engine.saved_pins().unwrap(),
            None,
            "turning it off forgot them"
        );
    }

    #[test]
    fn too_many_bytes_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let mut engine = Engine::open(dir.path(), &keys, 1_000).unwrap();
        with_restore(&mut engine, true);
        let huge = vec![0u8; super::MAX_SAVED_PINS_BYTES + 1];
        assert!(matches!(
            engine.save_pins(Some(&huge)),
            Err(EngineError::TooLarge)
        ));
    }
}
