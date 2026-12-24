//! Setting up sync and keeping its secrets.
//!
//! The device identity (its signing seed and exchange secret) is the long-term credential that
//! lets a device act as a group member, of the same kind as the data key, so it goes where the
//! data key is: the system keystore ([`SYNC_IDENTITY_ACCOUNT`]), read once when the history
//! opens. It is not part of the database file, so a copy of the file (a backup) never carries it.
//! The group (with its tag key), the tag-key ring, the network key and the approved networks
//! change as the group changes and must change together with the history, so they are sealed
//! meta records in the database, under the content key that the keystore's data key protects.

use std::collections::BTreeMap;

use cy_link::identity::device_tag;
use cy_link::session::{ApprovedNetworks, NetworkId, NetworkKey, TagKeyRing};
use cy_link::{DeviceId, Group, Identity};
use cy_model::{Hlc, HlcClock};
use cy_platform::KeyStore;
use cy_store::Store;
use cy_sync::{CatchUpRequests, InboundBudget, OpAuthor, PauseReason, PauseWatch};

use super::codec::{paused_value, read_paused, read_u64};
use super::{
    GROUP_KEY, NETWORK_KEY_KEY, NETWORKS_KEY, OP_SEQ_KEY, PAUSED_PEERS_KEY, SYNC_IDENTITY_ACCOUNT,
    SyncState, TAG_KEYS_KEY, WATERMARK_KEY,
};
use crate::persist::DEVICE_KEY;
use crate::{Engine, EngineError};

const NETWORK_ID_LEN: usize = 32;

/// The stored sync state, or `None` when sync is not set up. Records that cannot be read leave
/// sync not set up (the device pairs again); the history itself is not affected.
pub(crate) fn load_sync(
    store: &Store,
    keystore: &dyn KeyStore,
    now_ms: u64,
) -> Result<Option<SyncState>, EngineError> {
    let Some(stored) = store.read_meta(GROUP_KEY)? else {
        return Ok(None);
    };
    let Ok(group) = Group::from_bytes(stored.expose()) else {
        return Ok(None);
    };
    let Some(secret) = keystore
        .read(SYNC_IDENTITY_ACCOUNT)
        .map_err(cy_store::StoreError::from)?
    else {
        return Ok(None);
    };
    let Ok(identity) = Identity::from_secret_bytes(secret.expose(), group.group_id()) else {
        return Ok(None);
    };
    let tag_keys = match store.read_meta(TAG_KEYS_KEY)? {
        Some(bytes) => TagKeyRing::from_bytes(bytes.expose()).ok(),
        None => None,
    }
    .unwrap_or_else(|| TagKeyRing::from_group(&group, now_ms));
    let network_key = match store.read_meta(NETWORK_KEY_KEY)? {
        Some(bytes) => <[u8; 32]>::try_from(bytes.expose())
            .map(|key| NetworkKey::from_bytes(&key))
            .ok(),
        None => None,
    };
    let Some(network_key) = network_key else {
        return Ok(None);
    };
    let networks = match store.read_meta(NETWORKS_KEY)? {
        Some(bytes) => read_networks(bytes.expose()),
        None => ApprovedNetworks::new(),
    };
    let last_seq = match store.read_meta(OP_SEQ_KEY)? {
        Some(bytes) => read_u64(&bytes)?,
        None => 0,
    };
    // A damaged record of paused peers leaves sync running with none paused, rather than not
    // set up: it is written again whole at the next pause.
    let paused_peers = match store.read_meta(PAUSED_PEERS_KEY)? {
        Some(bytes) => read_paused(&bytes).unwrap_or_default(),
        None => BTreeMap::new(),
    };
    Ok(Some(SyncState {
        paused_peers,
        ..SyncState::new(
            identity,
            group,
            tag_keys,
            network_key,
            networks,
            OpAuthor::resume(last_seq),
            now_ms,
        )
    }))
}

fn read_networks(bytes: &[u8]) -> ApprovedNetworks {
    bytes
        .chunks_exact(NETWORK_ID_LEN)
        .filter_map(|chunk| <[u8; NETWORK_ID_LEN]>::try_from(chunk).ok())
        .fold(ApprovedNetworks::new(), |set, id| {
            set.approving(NetworkId(id))
        })
}

fn networks_bytes(networks: &ApprovedNetworks) -> Vec<u8> {
    networks.networks().iter().flat_map(|id| id.0).collect()
}

impl SyncState {
    fn new(
        identity: Identity,
        group: Group,
        tag_keys: TagKeyRing,
        network_key: NetworkKey,
        networks: ApprovedNetworks,
        author: OpAuthor,
        now_ms: u64,
    ) -> Self {
        Self {
            identity,
            group,
            tag_keys,
            network_key,
            networks,
            author,
            inbound: InboundBudget::new(now_ms),
            watch: PauseWatch::default(),
            requests: CatchUpRequests::default(),
            paused_peers: BTreeMap::new(),
            sessions: BTreeMap::new(),
        }
    }
}

impl Engine {
    /// Sets up sync with this device's `identity` in `group` (just founded or paired): the
    /// identity goes to `keystore`, the group, a new tag-key ring, a new network key and an
    /// empty set of approved networks are sealed in the history. From now on this device stamps
    /// its changes with its identity's tag and signs them.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotAGroupMember`] when `identity` is not a current member of `group`;
    /// keystore, storage and random-number failures.
    pub fn set_up_sync(
        &mut self,
        keystore: &dyn KeyStore,
        identity: Identity,
        group: Group,
        now_ms: u64,
    ) -> Result<(), EngineError> {
        let device = identity.device_id();
        if !group.members().is_member(device) {
            return Err(EngineError::NotAGroupMember);
        }
        let network_key = NetworkKey::generate().map_err(|_| EngineError::Random)?;
        let tag_keys = TagKeyRing::from_group(&group, now_ms);
        let secret = identity.secret_bytes();
        keystore
            .write(
                SYNC_IDENTITY_ACCOUNT,
                &cy_model::SecretBytes::new(secret.to_vec()),
            )
            .map_err(cy_store::StoreError::from)?;
        self.store.write_meta(GROUP_KEY, &group.to_bytes())?;
        self.store.write_meta(TAG_KEYS_KEY, &tag_keys.to_bytes())?;
        self.store
            .write_meta(NETWORK_KEY_KEY, network_key.to_bytes().as_slice())?;
        self.store
            .write_meta(NETWORKS_KEY, &networks_bytes(&ApprovedNetworks::new()))?;
        self.store.write_meta(OP_SEQ_KEY, &0u64.to_be_bytes())?;
        let tag = device_tag(device);
        self.store.write_meta(DEVICE_KEY, &tag.0)?;
        let last = self.clock.last();
        self.clock = HlcClock::resume(Hlc::new(last.wall_ms(), last.counter(), tag));
        self.sync = Some(Box::new(SyncState::new(
            identity,
            group,
            tag_keys,
            network_key,
            ApprovedNetworks::new(),
            OpAuthor::new(),
            now_ms,
        )));
        Ok(())
    }

    /// Leaves sync: the identity is removed from `keystore`, and the group, keys, operation log,
    /// cursors and other sync records from the history. Items stay.
    ///
    /// # Errors
    ///
    /// Keystore and storage failures.
    pub fn forget_sync(&mut self, keystore: &dyn KeyStore) -> Result<(), EngineError> {
        keystore
            .delete(SYNC_IDENTITY_ACCOUNT)
            .map_err(cy_store::StoreError::from)?;
        for key in [
            GROUP_KEY,
            TAG_KEYS_KEY,
            NETWORK_KEY_KEY,
            NETWORKS_KEY,
            OP_SEQ_KEY,
            WATERMARK_KEY,
            PAUSED_PEERS_KEY,
        ] {
            self.store.delete_meta(key)?;
        }
        self.store.clear_records()?;
        self.sync = None;
        Ok(())
    }

    /// Whether sync is set up on this device.
    #[must_use]
    pub fn is_sync_set_up(&self) -> bool {
        self.sync.is_some()
    }

    /// This device's id in the sync group, once sync is set up.
    #[must_use]
    pub fn sync_device(&self) -> Option<DeviceId> {
        self.sync.as_ref().map(|sync| sync.identity.device_id())
    }

    /// This device's sync identity, for the session layer.
    #[must_use]
    pub fn sync_identity(&self) -> Option<&Identity> {
        self.sync.as_ref().map(|sync| &sync.identity)
    }

    /// The sync group as stored here.
    #[must_use]
    pub fn sync_group(&self) -> Option<&Group> {
        self.sync.as_ref().map(|sync| &sync.group)
    }

    /// Stores `group` after its membership changed (a member joined, was removed or renamed).
    ///
    /// # Errors
    ///
    /// [`EngineError::SyncNotSetUp`], [`EngineError::NotAGroupMember`] for another group;
    /// storage failures.
    pub fn set_sync_group(&mut self, group: Group) -> Result<(), EngineError> {
        let sync = self.sync.as_ref().ok_or(EngineError::SyncNotSetUp)?;
        if group.group_id() != sync.group.group_id() {
            return Err(EngineError::NotAGroupMember);
        }
        self.store.write_meta(GROUP_KEY, &group.to_bytes())?;
        self.sync_mut()?.group = group;
        Ok(())
    }

    /// The tag-key ring, for the session layer.
    #[must_use]
    pub fn tag_keys(&self) -> Option<&TagKeyRing> {
        self.sync.as_ref().map(|sync| &sync.tag_keys)
    }

    /// Stores the tag-key ring after a rotation.
    ///
    /// # Errors
    ///
    /// [`EngineError::SyncNotSetUp`]; storage failures.
    pub fn set_tag_keys(&mut self, tag_keys: TagKeyRing) -> Result<(), EngineError> {
        self.sync_mut()?;
        self.store.write_meta(TAG_KEYS_KEY, &tag_keys.to_bytes())?;
        self.sync_mut()?.tag_keys = tag_keys;
        Ok(())
    }

    /// The key that names networks on this device.
    #[must_use]
    pub fn network_key(&self) -> Option<&NetworkKey> {
        self.sync.as_ref().map(|sync| &sync.network_key)
    }

    /// The networks sync may use.
    #[must_use]
    pub fn approved_networks(&self) -> Option<&ApprovedNetworks> {
        self.sync.as_ref().map(|sync| &sync.networks)
    }

    /// Stores the networks sync may use.
    ///
    /// # Errors
    ///
    /// [`EngineError::SyncNotSetUp`]; storage failures.
    pub fn set_approved_networks(&mut self, networks: ApprovedNetworks) -> Result<(), EngineError> {
        self.sync_mut()?;
        self.store
            .write_meta(NETWORKS_KEY, &networks_bytes(&networks))?;
        self.sync_mut()?.networks = networks;
        Ok(())
    }

    /// Stores the peers this device paused, so they stay paused after a restart.
    pub(crate) fn save_paused_peers(&mut self) -> Result<(), EngineError> {
        let value = paused_value(&self.sync_mut()?.paused_peers)?;
        self.store.write_meta(PAUSED_PEERS_KEY, value.expose())?;
        Ok(())
    }

    /// The write that stores the paused peers with `peer` paused for `reason` added, to go in
    /// the same transaction as what made the pause.
    pub(crate) fn pausing_write(
        &self,
        peer: DeviceId,
        reason: PauseReason,
    ) -> Result<cy_store::SyncWrite, EngineError> {
        let sync = self.sync.as_deref().ok_or(EngineError::SyncNotSetUp)?;
        let mut peers = sync.paused_peers.clone();
        peers.insert(peer, reason);
        Ok(cy_store::SyncWrite::Meta {
            key: PAUSED_PEERS_KEY.to_owned(),
            value: paused_value(&peers)?,
        })
    }

    pub(crate) fn sync_mut(&mut self) -> Result<&mut SyncState, EngineError> {
        self.sync.as_deref_mut().ok_or(EngineError::SyncNotSetUp)
    }
}

#[cfg(test)]
mod tests {
    use cy_platform::MemoryKeyStore;

    use super::*;

    #[test]
    fn a_damaged_record_of_paused_peers_leaves_sync_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::new();
        let mut engine = Engine::open(dir.path(), &keys, 60_000).unwrap();
        let (group, identity) = Group::found(cy_link::Platform::MacOs, "Demo-Mac", 60_000).unwrap();
        engine.set_up_sync(&keys, identity, group, 60_000).unwrap();
        engine.store.write_meta(PAUSED_PEERS_KEY, b"\xff").unwrap();

        let loaded = load_sync(&engine.store, &keys, 60_000).unwrap();

        assert!(loaded.is_some_and(|sync| sync.paused_peers.is_empty()));
    }

    #[test]
    fn pushes_logged_without_a_link_to_their_item_are_dropped_once() {
        use cy_model::{Hlc, ItemId, Representation, SecretString};
        use cy_store::{Record, Space, SyncWrite};
        use cy_sync::{OpBody, SignedOp};

        use crate::sync::LOG_LINKED_KEY;
        use crate::sync::codec::op_record;

        /// When the test's log records are purged: long after the test.
        const LATER_MS: u64 = 4_000_000_000_000;

        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::new();
        let mut engine = Engine::open(dir.path(), &keys, 60_000).unwrap();
        let (group, identity) = Group::found(cy_link::Platform::MacOs, "Demo-Mac", 60_000).unwrap();
        let push = |seq: u64, n: u8| {
            let body = OpBody::Push {
                id: ItemId::from_bytes([n; 16]),
                last_used: Hlc::new(60_000, 0, device_tag(identity.device_id())),
                reps: vec![Representation::PlainText(SecretString::from("demo note"))],
            };
            SignedOp::sign(&identity, group.group_id(), seq, body)
        };
        let (old, new) = (push(1, 1), push(2, 2));
        let unlinked = Record {
            link: None,
            ..op_record(&engine.store, &old, LATER_MS)
        };
        let linked = op_record(&engine.store, &new, LATER_MS);
        engine.set_up_sync(&keys, identity, group, 60_000).unwrap();
        engine
            .store
            .apply_sync(vec![SyncWrite::Put(unlinked), SyncWrite::Put(linked)], None)
            .unwrap();

        engine.drop_unlinked_pushes().unwrap();
        let after = engine.store.records_after(Space::OwnOp, &[]).unwrap();
        engine.drop_unlinked_pushes().unwrap();

        assert_eq!(after.len(), 1);
        assert_eq!(after[0].0, op_record(&engine.store, &new, 0).key);
        assert!(engine.store.read_meta(LOG_LINKED_KEY).unwrap().is_some());
    }
}
