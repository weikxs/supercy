//! Switching sync on and off, and the devices page.
//!
//! The node runs exactly while sync is set up, switched on, not paused and this device is still
//! a member ([`SyncCore::reconcile`]); stopping it closes every session, withdraws the
//! announcement and closes the listening sockets (T21, L3).

use std::sync::{Arc, Mutex, MutexGuard};

use cy_engine::Engine;
use cy_link::group::GroupError;
use cy_link::session::SyncError;
use cy_link::{DeviceId, Group, Identity, SessionHost, SyncConfig, SyncNode};
use cy_platform::{Clock, SystemClock};

use crate::devices::{all_devices, hidden_items, wants_node};
use crate::engine::parse_id;
use crate::host::Host;
use crate::keystore::ShellKeystore;
use crate::runtime::{SyncHub, lock};
use crate::sync_types::parse_device;
use crate::{
    HiddenItem, Keystore, SupercyEngine, SupercyError, SyncDevice, SyncKeyProblem, SyncObserver,
    SyncStatus,
};

/// What sync needs of the engine object, cloneable into the runtime's threads.
#[derive(Clone)]
pub(crate) struct SyncCore {
    pub(crate) engine: Arc<Mutex<Engine>>,
    pub(crate) keystore: Arc<dyn Keystore>,
    pub(crate) hub: Arc<SyncHub>,
}

pub(crate) fn sync_error(error: SyncError) -> SupercyError {
    SupercyError::Sync {
        message: error.to_string(),
    }
}

pub(crate) fn group_error(error: GroupError) -> SupercyError {
    let message = error.to_string();
    match error {
        GroupError::BadName | GroupError::NotAMember | GroupError::Removed => {
            SupercyError::InvalidDevice { message }
        }
        _ => SupercyError::Internal { message },
    }
}

/// A second copy of `identity`'s keys (the node keeps its own).
pub(crate) fn copy_identity(identity: &Identity, group: &Group) -> Result<Identity, SupercyError> {
    Identity::from_secret_bytes(&identity.secret_bytes()[..], group.group_id()).map_err(|error| {
        SupercyError::Internal {
            message: error.to_string(),
        }
    })
}

impl SyncCore {
    pub(crate) fn engine(&self) -> Result<MutexGuard<'_, Engine>, SupercyError> {
        self.engine.lock().map_err(|_| SupercyError::Internal {
            message: "the engine stopped after an earlier failure; restart Supercy".into(),
        })
    }

    pub(crate) fn keystore(&self) -> ShellKeystore {
        ShellKeystore(Arc::clone(&self.keystore))
    }

    /// Starts or stops the node to match the settings, tells the shell when it did, and shuts the
    /// runtime down when nothing runs.
    pub(crate) fn reconcile(&self) -> Result<SyncStatus, SupercyError> {
        self.reconcile_telling(false)
    }

    /// [`Self::reconcile`], telling the shell the state also when nothing started or stopped.
    fn reconcile_telling(&self, always: bool) -> Result<SyncStatus, SupercyError> {
        let changed = {
            let _control = lock(&self.hub.control);
            let changed = self.reconcile_locked();
            self.hub.release_if_idle();
            changed
        };
        if always || !matches!(changed, Ok(false)) {
            self.hub.state_changed(&self.engine);
        }
        changed?;
        self.status()
    }

    /// Whether the node started or stopped.
    fn reconcile_locked(&self) -> Result<bool, SupercyError> {
        let wanted = wants_node(&*self.engine()?);
        match (wanted, self.hub.node().is_some()) {
            (true, false) => self.start_node().map(|()| true),
            (false, true) => self.stop_node().map(|()| true),
            _ => Ok(false),
        }
    }

    fn start_node(&self) -> Result<(), SupercyError> {
        let config = self.config()?;
        let host: Arc<dyn SessionHost> = Arc::new(Host {
            engine: Arc::downgrade(&self.engine),
            hub: Arc::downgrade(&self.hub),
        });
        let node = self
            .hub
            .block_on(SyncNode::start(config, host))?
            .map_err(sync_error)?;
        *lock(&self.hub.node) = Some(Arc::new(node));
        Ok(())
    }

    fn config(&self) -> Result<SyncConfig, SupercyError> {
        let engine = self.engine()?;
        let (Some(identity), Some(group), Some(ring), Some(key), Some(approved)) = (
            engine.sync_identity(),
            engine.sync_group(),
            engine.tag_keys(),
            engine.network_key(),
            engine.approved_networks(),
        ) else {
            return Err(cy_engine::EngineError::SyncNotSetUp.into());
        };
        let transport = self.hub.transport();
        let mut config = SyncConfig::new(
            Arc::new(copy_identity(identity, group)?),
            group.clone(),
            ring.clone(),
            key.clone(),
            transport.sync,
        );
        config.approved = approved.clone();
        config.networks.clone_from(&lock(&self.hub.networks));
        if let Some(timers) = transport.session_timers {
            config.timers = timers;
        }
        config.jitter = transport.jitter;
        Ok(config)
    }

    /// Stops the node: sessions close, the announcement goes, the sockets close.
    fn stop_node(&self) -> Result<(), SupercyError> {
        let node = lock(&self.hub.node).take();
        let stopped = match node {
            Some(node) => self.hub.block_on(async move { node.shutdown().await }),
            None => Ok(()),
        };
        // Cleared once the node is down: a rotation failure it reported while stopping would
        // otherwise outlive it.
        *lock(&self.hub.key_problem) = None;
        let peers: Vec<DeviceId> = std::mem::take(&mut *lock(&self.hub.writers))
            .into_keys()
            .collect();
        let mut engine = self.engine()?;
        for peer in peers {
            engine.sync_session_closed(peer);
        }
        stopped
    }

    pub(crate) fn status(&self) -> Result<SyncStatus, SupercyError> {
        let engine = self.engine()?;
        Ok(self.hub.status(&engine))
    }

    /// Changes one sync setting and starts or stops the node to match.
    fn set(
        &self,
        change: impl FnOnce(&mut cy_engine::Settings),
    ) -> Result<SyncStatus, SupercyError> {
        {
            let mut engine = self.engine()?;
            let mut settings = engine.settings().clone();
            change(&mut settings);
            engine.update_settings(settings)?;
        }
        self.reconcile_telling(true)
    }

    /// Signs a change to the group with this device's identity, stores it and hands it to the
    /// running node, which passes it on to the other members (and rotates the tag key after a
    /// removal).
    fn change_group(
        &self,
        change: impl FnOnce(&Group, &Identity, u64) -> Result<Group, GroupError>,
    ) -> Result<(), SupercyError> {
        let _control = lock(&self.hub.control);
        let group = {
            let mut engine = self.engine()?;
            let (Some(group), Some(me)) = (engine.sync_group(), engine.sync_identity()) else {
                return Err(cy_engine::EngineError::SyncNotSetUp.into());
            };
            let changed = change(group, me, SystemClock.now_ms()).map_err(group_error)?;
            engine.set_sync_group(changed.clone())?;
            changed
        };
        if let Some(node) = self.hub.node() {
            self.hub
                .block_on(async move { node.update_group(&group).await })?;
        }
        if let Some(observer) = self.hub.observer() {
            observer.devices_changed();
        }
        Ok(())
    }
}

impl SupercyEngine {
    /// The parts sync needs, to hand to the runtime.
    pub(crate) fn core(&self) -> SyncCore {
        SyncCore {
            engine: Arc::clone(&self.inner),
            keystore: Arc::clone(&self.keystore),
            hub: Arc::clone(&self.hub),
        }
    }

    /// Hands this device's new operations to the connected devices (after a local change).
    pub(crate) fn push_changes(&self, engine: &mut Engine) {
        self.hub.push_outboxes(engine);
    }
}

impl Drop for SupercyEngine {
    fn drop(&mut self) {
        // Sync and pairing end with the engine: no socket outlives it.
        self.hub.abandon();
    }
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// Sets the observer that hears what sync does (one at a time).
    pub fn set_sync_observer(&self, observer: Arc<dyn SyncObserver>) {
        self.core().hub.set_observer(Some(observer));
    }

    /// Removes the sync observer.
    pub fn clear_sync_observer(&self) {
        self.core().hub.set_observer(None);
    }

    /// Sync's state now.
    ///
    /// # Errors
    ///
    /// `Internal` after an earlier failure.
    pub fn sync_status(&self) -> Result<SyncStatus, SupercyError> {
        self.core().status()
    }

    /// Why the group's tag key could not be rotated, while that lasts; `nil` when all is well.
    /// The shell reads it when told `sync_state_changed` and shows it beside the sync state:
    /// `Exhausted` asks the person to pair the devices again.
    #[must_use]
    pub fn sync_key_problem(&self) -> Option<SyncKeyProblem> {
        *lock(&self.core().hub.key_problem)
    }

    /// Switches sync on (it listens and announces on approved networks) or off (no session, no
    /// announcement, no socket).
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp` when switching on before pairing; `Sync` when it cannot start; `Internal`.
    pub fn set_sync_enabled(&self, enabled: bool) -> Result<SyncStatus, SupercyError> {
        let core = self.core();
        if enabled && !core.engine()?.is_sync_set_up() {
            return Err(cy_engine::EngineError::SyncNotSetUp.into());
        }
        core.set(|settings| settings.sync_enabled = enabled)
    }

    /// Pauses sync (closes the sessions, the announcement and the sockets; items copied meanwhile
    /// are never synced) or resumes it.
    ///
    /// # Errors
    ///
    /// `Sync` when it cannot start again; `Internal`.
    pub fn set_sync_paused(&self, paused: bool) -> Result<SyncStatus, SupercyError> {
        self.core().set(|settings| settings.sync_paused = paused)
    }

    /// The devices of the group: this device first, quarantined devices last.
    ///
    /// # Errors
    ///
    /// `Internal` after an earlier failure.
    pub fn sync_devices(&self) -> Result<Vec<SyncDevice>, SupercyError> {
        let core = self.core();
        let engine = core.engine()?;
        Ok(all_devices(&engine, &core.hub))
    }

    /// Renames this device in the group (1–32 characters); the other devices hear about it.
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `InvalidDevice` for a name that is empty, too long or has control
    /// characters; `Sync` from a callback; `Internal`.
    pub fn rename_this_device(&self, name: String) -> Result<(), SupercyError> {
        self.core()
            .change_group(|group, me, now| group.rename(me, &name, now))
    }

    /// Removes another device from the group for good (T8): every device closes its sessions
    /// with it and refuses it from now on, and the group's tag key rotates. To leave the group
    /// with this device, use `leave_sync`.
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `InvalidDevice` for a malformed id, this device, or a device not in the
    /// group; `Sync` from a callback; `Internal`.
    pub fn remove_device(&self, device_id: String) -> Result<(), SupercyError> {
        let device = parse_device(&device_id)?;
        let core = self.core();
        if core.engine()?.sync_device() == Some(device) {
            return Err(SupercyError::InvalidDevice {
                message: "to remove this device, leave sync instead".into(),
            });
        }
        core.change_group(|group, me, now| group.remove(me, device, now))
    }

    /// Confirms a quarantined device: it was added by a device that was removed later, and
    /// becomes a member once a member vouches for it.
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `InvalidDevice` when it is not quarantined; `Sync`; `Internal`.
    pub fn confirm_device(&self, device_id: String) -> Result<(), SupercyError> {
        let device = parse_device(&device_id)?;
        self.core()
            .change_group(|group, me, now| group.confirm(me, device, now))
    }

    /// Resumes sync with a device this device paused; it connects again within a minute.
    ///
    /// # Errors
    ///
    /// `InvalidDevice` for a malformed id; `Internal`.
    pub fn resume_device(&self, device_id: String) -> Result<(), SupercyError> {
        let device = parse_device(&device_id)?;
        let core = self.core();
        core.engine()?.resume_peer(device)?;
        if let Some(observer) = core.hub.observer() {
            observer.devices_changed();
        }
        Ok(())
    }

    /// Items deleted or cleared here or by other devices, restorable for 7 days (H4): the 100
    /// most recently hidden, the soonest purged first ([`Self::hidden_count`] says how many
    /// there are in all).
    ///
    /// # Errors
    ///
    /// `Internal` when storage fails.
    pub fn recently_hidden(&self) -> Result<Vec<HiddenItem>, SupercyError> {
        let mut engine = self.engine()?;
        hidden_items(&mut engine)
    }

    /// How many items are soft-deleted in all, listed by [`Self::recently_hidden`] or not.
    ///
    /// # Errors
    ///
    /// `Internal` when the engine cannot be reached.
    pub fn hidden_count(&self) -> Result<u64, SupercyError> {
        Ok(u64::try_from(self.engine()?.hidden_count()).unwrap_or(u64::MAX))
    }

    /// Restores a hidden item: it is shown again as just used, and the other devices hear of it.
    ///
    /// # Errors
    ///
    /// `InvalidId`; `NotFound` when it is not hidden (any more); `Internal`.
    pub fn restore_hidden(&self, id: String, now_ms: u64) -> Result<(), SupercyError> {
        let mut engine = self.engine()?;
        engine.restore_hidden(parse_id(&id)?, now_ms)?;
        self.push_changes(&mut engine);
        Ok(())
    }

    /// Leaves sync: stops it and forgets this device's identity, the group and its keys (items
    /// stay). The other devices keep listing this device until one of them removes it.
    ///
    /// # Errors
    ///
    /// `Keystore`, `Sync` from a callback, or `Internal`; sync is stopped first either way.
    pub fn leave_sync(&self) -> Result<(), SupercyError> {
        let core = self.core();
        {
            let _control = lock(&core.hub.control);
            let stopped = core.stop_node();
            let forgot = core.engine()?.forget_sync(&core.keystore());
            lock(&core.hub.last_seen).clear();
            core.hub.release_if_idle();
            stopped?;
            forgot?;
        }
        core.hub.state_changed(&core.engine);
        Ok(())
    }
}
