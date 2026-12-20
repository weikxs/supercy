//! Settings and the device tag, stored as sealed meta records.

use cy_filter::FilterPolicy;
use cy_model::{DeviceTag, ItemId};
use cy_store::Store;

use crate::{EngineError, Settings};

/// Meta record holding the settings.
pub(crate) const SETTINGS_KEY: &str = "settings";
/// Meta record holding this device's tag.
pub(crate) const DEVICE_KEY: &str = "device-tag";

/// A new random id.
pub(crate) fn new_id() -> Result<ItemId, EngineError> {
    ItemId::random().map_err(|_| EngineError::Random)
}

pub(crate) fn load_or_create_device(store: &mut Store) -> Result<DeviceTag, EngineError> {
    if let Some(stored) = store.read_meta(DEVICE_KEY)? {
        let bytes =
            <[u8; 8]>::try_from(stored.expose()).map_err(|_| cy_store::StoreError::Corrupt)?;
        return Ok(DeviceTag(bytes));
    }
    let random = new_id()?;
    let mut tag = [0u8; 8];
    tag.copy_from_slice(&random.as_bytes()[..8]);
    store.write_meta(DEVICE_KEY, &tag)?;
    Ok(DeviceTag(tag))
}

/// The settings as loaded.
pub(crate) struct LoadedSettings {
    /// The settings in effect.
    pub(crate) settings: Settings,
    /// Their capture filter policy.
    pub(crate) policy: FilterPolicy,
    /// The record could not be decoded: the defaults are in effect, and the record is left as
    /// it is (changes are refused) rather than overwritten.
    pub(crate) damaged: bool,
}

/// Stored settings, or the defaults when there are none. Settings that no longer validate (for
/// example after ranges changed) fall back to the defaults rather than blocking the history; a
/// record that cannot be decoded at all falls back too, but is marked damaged.
pub(crate) fn load_settings(store: &Store) -> Result<LoadedSettings, EngineError> {
    let Some(stored) = store.read_meta(SETTINGS_KEY)? else {
        return Ok(LoadedSettings::defaults(false));
    };
    let Ok(settings) = ciborium::from_reader::<Settings, _>(stored.expose()) else {
        return Ok(LoadedSettings::defaults(true));
    };
    Ok(match settings.validated_policy() {
        Ok(policy) => LoadedSettings {
            settings,
            policy,
            damaged: false,
        },
        Err(_) => LoadedSettings::defaults(false),
    })
}

impl LoadedSettings {
    fn defaults(damaged: bool) -> Self {
        let settings = Settings::default();
        Self {
            policy: settings.filter_policy(),
            settings,
            damaged,
        }
    }
}

/// Stores `settings`, unless the stored record is damaged: it is then kept as it is.
pub(crate) fn save_settings(
    store: &mut Store,
    settings: &Settings,
    damaged: bool,
) -> Result<(), EngineError> {
    if damaged {
        return Err(EngineError::Store(cy_store::StoreError::Corrupt));
    }
    let mut encoded = Vec::new();
    ciborium::into_writer(settings, &mut encoded).map_err(|_| cy_store::StoreError::Corrupt)?;
    store.write_meta(SETTINGS_KEY, &encoded)?;
    Ok(())
}
