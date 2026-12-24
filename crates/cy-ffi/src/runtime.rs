//! The sync runtime that cy-ffi owns (design 04, section 3; T21).
//!
//! One tokio runtime with two worker threads, made when sync or a pairing starts and shut down
//! (on a thread of its own) once neither runs: while sync is off and no pairing window is open,
//! there is no runtime, no socket and no announcement. The engine stays single-threaded behind its
//! mutex; the runtime's tasks lock it briefly for each frame.
//!
//! Lock order: the engine first, then the hub's own locks. No lock is held across an `await`,
//! and nothing calls the shell's callbacks while holding a lock.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cy_engine::Frames;
use cy_link::discovery::{BROWSE, Discovery, WindowDirectory};
use cy_link::session::{
    Jitter, NetworkObservation as LinkObservation, SessionTimers, SyncDirectory, SyncDiscovery,
    no_jitter, random_jitter,
};
use cy_link::{DeviceId, SyncNode, Timers};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::{SupercyError, SyncKeyProblem, SyncObserver};

/// Worker threads of the sync runtime.
const WORKERS: usize = 2;
/// How long shutting the runtime down waits for its tasks.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);
/// How long joining searches the in-memory directory.
const MEMORY_BROWSE: Duration = Duration::from_secs(3);

/// Locks `mutex`, also after a panic elsewhere (the data are plain values).
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where pairing and sync announce and find devices, and their timers.
#[derive(Clone)]
pub(crate) struct Transport {
    pub(crate) pair: Discovery,
    pub(crate) sync: SyncDiscovery,
    pub(crate) pair_timers: Timers,
    /// How long joining with a typed code searches for windows.
    pub(crate) browse: Duration,
    pub(crate) session_timers: Option<SessionTimers>,
    pub(crate) jitter: Jitter,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            pair: Discovery::System,
            sync: SyncDiscovery::System,
            pair_timers: Timers::default(),
            browse: BROWSE,
            session_timers: None,
            jitter: random_jitter(),
        }
    }
}

/// Loopback and in-process directories in place of the network, shared by the engines of one
/// test. Not for apps: it exists so tests can pair and sync whole engines without a network.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct MemoryNetwork {
    windows: WindowDirectory,
    sync: SyncDirectory,
}

impl MemoryNetwork {
    /// An empty network.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many sync announcements are listed now.
    #[must_use]
    pub fn announcements(&self) -> usize {
        self.sync.listed().len()
    }

    pub(crate) fn transport(&self) -> Transport {
        Transport {
            pair: Discovery::Memory(self.windows.clone()),
            sync: SyncDiscovery::Memory(self.sync.clone()),
            pair_timers: Timers::default(),
            browse: MEMORY_BROWSE,
            session_timers: Some(quick_timers()),
            jitter: no_jitter(),
        }
    }
}

/// Short session timers, so tests find each other in milliseconds.
fn quick_timers() -> SessionTimers {
    SessionTimers {
        heartbeat: Duration::from_millis(500),
        idle: Duration::from_secs(5),
        role_fallback: Duration::from_millis(300),
        tick: Duration::from_millis(20),
        browse_poll: Duration::from_millis(20),
        retry_min: Duration::from_millis(50),
        retry_max: Duration::from_millis(200),
        ..SessionTimers::default()
    }
}

/// A pairing in progress.
pub(crate) struct PairingTask {
    pub(crate) id: u64,
    pub(crate) task: JoinHandle<()>,
}

/// Everything about sync that lives beside the engine: the runtime, the running node, the
/// pairing, the shell's observer, and the peers with a session.
#[derive(Default)]
pub(crate) struct SyncHub {
    runtime: Mutex<Option<Runtime>>,
    /// Serializes starting and stopping (never held by runtime threads).
    pub(crate) control: Mutex<()>,
    pub(crate) node: Mutex<Option<Arc<SyncNode>>>,
    pub(crate) pairing: Mutex<Option<PairingTask>>,
    /// The person's answer to the check code, while one is asked.
    pub(crate) answer: Mutex<Option<oneshot::Sender<bool>>>,
    observer: Mutex<Option<Arc<dyn SyncObserver>>>,
    /// Frames for each peer with a session, in order.
    pub(crate) writers: Mutex<BTreeMap<DeviceId, mpsc::Sender<Frames>>>,
    /// Peers whose new operations wait for room in their writer's queue: their outbox is read
    /// again once a message left it.
    pub(crate) outbox_waiting: Mutex<BTreeSet<DeviceId>>,
    /// When each peer is to be asked again for what the engine left for later.
    pub(crate) retries: Mutex<BTreeMap<DeviceId, u64>>,
    pub(crate) last_seen: Mutex<BTreeMap<DeviceId, u64>>,
    pub(crate) networks: Mutex<Vec<LinkObservation>>,
    pub(crate) transport: Mutex<Transport>,
    /// Why the last rotation of the tag key failed, until a new key is taken or sync stops.
    pub(crate) key_problem: Mutex<Option<SyncKeyProblem>>,
    next_id: AtomicU64,
}

impl SyncHub {
    /// A handle to the runtime, made now if there is none.
    pub(crate) fn handle(&self) -> Result<Handle, SupercyError> {
        let mut runtime = lock(&self.runtime);
        if let Some(runtime) = runtime.as_ref() {
            return Ok(runtime.handle().clone());
        }
        let made = Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .thread_name("supercy-sync")
            .enable_all()
            .build()
            .map_err(|error| SupercyError::Sync {
                message: format!("sync could not start its threads ({error})"),
            })?;
        let handle = made.handle().clone();
        *runtime = Some(made);
        Ok(handle)
    }

    /// Runs `future` on the runtime and waits for it.
    ///
    /// # Errors
    ///
    /// `Sync` when called on a runtime thread (from a callback), or when the runtime cannot start.
    pub(crate) fn block_on<F: Future>(&self, future: F) -> Result<F::Output, SupercyError> {
        if Handle::try_current().is_ok() {
            return Err(SupercyError::Sync {
                message: "sync cannot be started or stopped from a sync callback; \
                          call it from another thread"
                    .into(),
            });
        }
        Ok(self.handle()?.block_on(future))
    }

    /// Whether the runtime exists now.
    pub(crate) fn has_runtime(&self) -> bool {
        lock(&self.runtime).is_some()
    }

    /// Shuts the runtime down when neither sync nor a pairing runs. Call with `control` held.
    pub(crate) fn release_if_idle(&self) {
        let idle = lock(&self.node).is_none() && lock(&self.pairing).is_none();
        if !idle {
            return;
        }
        if let Some(runtime) = lock(&self.runtime).take() {
            // Shutting down waits for the worker threads, which must not be this thread.
            std::thread::spawn(move || runtime.shutdown_timeout(SHUTDOWN_WAIT));
        }
    }

    /// Stops everything at once, without waiting (the engine is going away).
    pub(crate) fn abandon(&self) {
        drop(lock(&self.node).take());
        if let Some(pairing) = lock(&self.pairing).take() {
            pairing.task.abort();
        }
        lock(&self.writers).clear();
        if let Some(runtime) = lock(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }

    pub(crate) fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn observer(&self) -> Option<Arc<dyn SyncObserver>> {
        lock(&self.observer).clone()
    }

    pub(crate) fn set_observer(&self, observer: Option<Arc<dyn SyncObserver>>) {
        *lock(&self.observer) = observer;
    }

    pub(crate) fn transport(&self) -> Transport {
        lock(&self.transport).clone()
    }

    /// The running node, if any.
    pub(crate) fn node(&self) -> Option<Arc<SyncNode>> {
        lock(&self.node).clone()
    }

    /// Records that `peer` was heard from at `now_ms`.
    pub(crate) fn seen(&self, peer: DeviceId, now_ms: u64) {
        lock(&self.last_seen).insert(peer, now_ms);
    }
}
