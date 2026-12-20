//! Which networks sync may use (H7, T23).
//!
//! The shell reports each network card's network ([`NetworkObservation`]) whenever they change;
//! on Windows it leaves out cards whose network category is "Public". Sync listens and announces
//! only on approved networks, which are stored as keyed hashes; pairing approves the networks
//! the device is on.

use cy_engine::Engine;
use cy_link::session::{ApprovedNetworks, NetworkObservation as LinkObservation};

use crate::runtime::lock;
use crate::sync::SyncCore;
use crate::{NetworkObservation, NetworkStatus, SupercyEngine, SupercyError};

/// The networks `observed` with what the engine knows of them.
pub(crate) fn statuses(engine: &Engine, observed: &[LinkObservation]) -> Vec<NetworkStatus> {
    observed
        .iter()
        .map(|seen| {
            let id = engine.network_key().and_then(|key| key.identify(seen));
            let named = seen.ssid.as_ref().is_some_and(|ssid| !ssid.is_empty());
            NetworkStatus {
                interface: seen.interface.clone(),
                ssid: seen.ssid.clone(),
                can_approve: named || seen.gateway_mac.is_some(),
                approved: id.is_some_and(|id| {
                    engine
                        .approved_networks()
                        .is_some_and(|approved| approved.contains(id))
                }),
            }
        })
        .collect()
}

/// `approved` with every identifiable network of `observed` approved (`true`) or revoked.
fn with_observed(
    engine: &Engine,
    observed: &[LinkObservation],
    approve: bool,
) -> Result<ApprovedNetworks, SupercyError> {
    let (Some(key), Some(approved)) = (engine.network_key(), engine.approved_networks()) else {
        return Err(cy_engine::EngineError::SyncNotSetUp.into());
    };
    Ok(observed
        .iter()
        .filter_map(|seen| key.identify(seen))
        .fold(approved.clone(), |set, id| {
            if approve {
                set.approving(id)
            } else {
                set.revoking(id)
            }
        }))
}

/// Approves the networks this device is on now (after pairing on them).
pub(crate) fn approve_current(
    engine: &mut Engine,
    observed: &[LinkObservation],
) -> Result<(), SupercyError> {
    let approved = with_observed(engine, observed, true)?;
    Ok(engine.set_approved_networks(approved)?)
}

impl SyncCore {
    /// Stores `approved` (when given) and hands the networks to the running node, which registers
    /// again on the approved ones only.
    fn renew_networks(
        &self,
        approved: Option<ApprovedNetworks>,
    ) -> Result<Vec<NetworkStatus>, SupercyError> {
        let _control = lock(&self.hub.control);
        let observed = lock(&self.hub.networks).clone();
        let current = {
            let mut engine = self.engine()?;
            if let Some(approved) = approved {
                engine.set_approved_networks(approved)?;
            }
            engine.approved_networks().cloned()
        };
        if let (Some(node), Some(current)) = (self.hub.node(), current) {
            let networks = observed.clone();
            self.hub
                .block_on(async move { node.set_networks(networks, current).await })?;
        }
        let engine = self.engine()?;
        Ok(statuses(&engine, &observed))
    }

    fn change_approval(
        &self,
        approve: bool,
        all: bool,
    ) -> Result<Vec<NetworkStatus>, SupercyError> {
        let approved = {
            let engine = self.engine()?;
            if all {
                if engine.network_key().is_none() {
                    return Err(cy_engine::EngineError::SyncNotSetUp.into());
                }
                ApprovedNetworks::new()
            } else {
                with_observed(&engine, &lock(&self.hub.networks), approve)?
            }
        };
        let statuses = self.renew_networks(Some(approved))?;
        self.hub.state_changed(&self.engine);
        Ok(statuses)
    }
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// Reports the network of each network card, at start and whenever they change (leave out
    /// cards on "Public" networks on Windows). Returns what sync makes of them.
    ///
    /// # Errors
    ///
    /// `InvalidNetwork` for a card without a name, a network name over 32 bytes or a gateway
    /// address that is not 6 bytes (nothing changes); `Sync` from a callback; `Internal`.
    pub fn set_networks(
        &self,
        observations: Vec<NetworkObservation>,
    ) -> Result<Vec<NetworkStatus>, SupercyError> {
        let observed = observations
            .iter()
            .map(NetworkObservation::to_link)
            .collect::<Result<Vec<_>, _>>()?;
        let core = self.core();
        *lock(&core.hub.networks) = observed;
        let statuses = core.renew_networks(None)?;
        core.hub.state_changed(&core.engine);
        Ok(statuses)
    }

    /// The networks the shell reported last, and whether sync may use them.
    ///
    /// # Errors
    ///
    /// `Internal` after an earlier failure.
    pub fn networks(&self) -> Result<Vec<NetworkStatus>, SupercyError> {
        let core = self.core();
        let observed = lock(&core.hub.networks).clone();
        Ok(statuses(&*core.engine()?, &observed))
    }

    /// Lets sync use the networks this device is on now ("sync on this network").
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `Sync` from a callback; `Internal`.
    pub fn approve_current_networks(&self) -> Result<Vec<NetworkStatus>, SupercyError> {
        self.core().change_approval(true, false)
    }

    /// Stops sync from using the networks this device is on now.
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `Sync` from a callback; `Internal`.
    pub fn forget_current_networks(&self) -> Result<Vec<NetworkStatus>, SupercyError> {
        self.core().change_approval(false, false)
    }

    /// Forgets every approved network.
    ///
    /// # Errors
    ///
    /// `SyncNotSetUp`; `Sync` from a callback; `Internal`.
    pub fn forget_all_networks(&self) -> Result<Vec<NetworkStatus>, SupercyError> {
        self.core().change_approval(false, true)
    }
}
