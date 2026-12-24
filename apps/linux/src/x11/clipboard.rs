//! The clipboard on X11. A thread of its own waits for `XFixes` selection events on `CLIPBOARD`
//! (a new owner means a new copy), asks the owner for its targets, lets the core's capture plan
//! choose the targets to read, reads those (large ones in increments) and hands the snapshot to
//! the core. Writing goes through GTK, which serves the content to other apps while Supercy runs.
//!
//! `XFixes` rather than GTK's own clipboard signal: it needs nothing but the X server (also under
//! Xvfb in CI), keeps reading off the main thread, and lets the shell see every target name,
//! including markers GTK leaves out of its MIME list (`x-kde-passwordManagerHint`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender;
use cy_ffi::{IngestOutcome, SourceApp, SupercyEngine};
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::keys::{active_window, intern};
use super::{Event, log, now_ms};
use crate::capture::{self, Content};
use crate::paste::Output;

/// How long an owner has to answer one request.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the reply is looked for meanwhile.
const POLL: Duration = Duration::from_millis(2);
/// The longest `TARGETS` list read.
const MAX_TARGETS_BYTES: usize = 64 * 1024;
/// Copies made while one was read are read again, at most this often in a row.
const MAX_ROUNDS: usize = 3;
/// Properties the data is received in, used in turn (see [`Properties`]).
const PROPERTY_COUNT: usize = 8;

type Fallible<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Puts `outputs` on the clipboard (GTK owns it from now on); false when that failed.
pub(crate) fn write(outputs: &[Output]) -> bool {
    let Some(display) = gdk::Display::default() else {
        return false;
    };
    let providers: Vec<gdk::ContentProvider> = outputs
        .iter()
        .map(|output| {
            gdk::ContentProvider::for_bytes(
                output.mime,
                &glib::Bytes::from_owned(output.data.clone()),
            )
        })
        .collect();
    display
        .clipboard()
        .set_content(Some(&gdk::ContentProvider::new_union(&providers)))
        .is_ok()
}

/// Starts watching the clipboard; fails when the X server cannot be reached or lacks `XFixes`.
pub(crate) fn spawn(engine: Arc<SupercyEngine>, events: Sender<Event>) -> Result<(), String> {
    let watcher = Watcher::new(engine, events).map_err(|error| error.to_string())?;
    thread::Builder::new()
        .name("supercy-clipboard".into())
        .spawn(move || watcher.run())
        .map(drop)
        .map_err(|error| error.to_string())
}

struct Atoms {
    clipboard: Atom,
    targets: Atom,
    incr: Atom,
    net_active_window: Atom,
}

/// The properties on the watcher's window that receive the data. A transfer given up on (too
/// large, or the owner too slow) leaves its owner writing to its property; the next transfers
/// use another one, so late parts of the abandoned one are never read as theirs.
struct Properties {
    atoms: Vec<Atom>,
    current: Cell<usize>,
}

impl Properties {
    fn new(atoms: Vec<Atom>) -> Self {
        Self {
            atoms,
            current: Cell::new(0),
        }
    }

    /// The property for the next transfer.
    fn current(&self) -> Atom {
        self.atoms
            .get(self.current.get())
            .copied()
            .unwrap_or(x11rb::NONE)
    }

    /// Leaves the current property to an abandoned transfer and moves on to the next one.
    fn abandon(&self) {
        let count = self.atoms.len().max(1);
        self.current.set((self.current.get() + 1) % count);
    }
}

struct Watcher {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
    properties: Properties,
    names: RefCell<HashMap<Atom, String>>,
    /// Another copy arrived while one was read.
    again: Cell<bool>,
    engine: Arc<SupercyEngine>,
    events: Sender<Event>,
}

impl Watcher {
    fn new(engine: Arc<SupercyEngine>, events: Sender<Event>) -> Fallible<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or("the X server has no such screen")?
            .root;
        let atoms = Atoms {
            clipboard: intern(&conn, "CLIPBOARD")?,
            targets: intern(&conn, "TARGETS")?,
            incr: intern(&conn, "INCR")?,
            net_active_window: intern(&conn, "_NET_ACTIVE_WINDOW")?,
        };
        let properties = Properties::new(
            (0..PROPERTY_COUNT)
                .map(|index| intern(&conn, &format!("SUPERCY_CLIPBOARD_{index}")))
                .collect::<Fallible<_>>()?,
        );
        // An unmapped window that receives the converted data and the property changes.
        let window = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        conn.xfixes_query_version(5, 0)?.reply()?;
        conn.xfixes_select_selection_input(
            window,
            atoms.clipboard,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?
        .check()?;
        Ok(Self {
            conn,
            root,
            window,
            atoms,
            properties,
            names: RefCell::new(HashMap::new()),
            again: Cell::new(false),
            engine,
            events,
        })
    }

    fn run(self) {
        loop {
            match self.conn.wait_for_event() {
                Ok(XEvent::XfixesSelectionNotify(notify)) if notify.owner != x11rb::NONE => {
                    self.capture_until_settled();
                }
                Ok(_) => {}
                Err(error) => {
                    log(&format!("the clipboard watcher stopped: {error}"));
                    return;
                }
            }
        }
    }

    fn capture_until_settled(&self) {
        for _ in 0..MAX_ROUNDS {
            self.again.set(false);
            let outcome = self.capture().unwrap_or_else(|error| {
                log(&format!("reading the clipboard failed: {error}"));
                "failed"
            });
            let _ = self.events.try_send(Event::Recorded(outcome));
            if !self.again.get() {
                break;
            }
        }
    }

    /// Reads and records the current clipboard; the outcome's name.
    fn capture(&self) -> Fallible<&'static str> {
        let Some(Content::Data(list)) = self.convert(self.atoms.targets, MAX_TARGETS_BYTES)? else {
            return Ok("no-targets");
        };
        let mut atom_of = HashMap::new();
        let mut offered = Vec::new();
        for chunk in list.chunks_exact(4) {
            let atom = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let name = self.name_of(atom)?;
            atom_of.insert(name.clone(), atom);
            offered.push(name);
        }
        let targets = capture::listed(offered);
        if capture::is_own(&targets) {
            return Ok("own");
        }
        if targets.is_empty() {
            return Ok("empty");
        }
        let front_app = self.front_app();
        let now = now_ms();
        let plan = self
            .engine
            .capture_plan(vec![targets.clone()], front_app.clone(), now)?;
        let wanted = plan.wanted.into_iter().next().unwrap_or_default();
        let mut read = Vec::with_capacity(targets.len());
        for (index, target) in targets.into_iter().enumerate() {
            let content = match atom_of.get(&target) {
                Some(atom) if wanted.get(index).copied().unwrap_or(false) => self
                    .convert(*atom, capture::read_limit(&target))?
                    .unwrap_or(Content::Unread),
                _ => Content::Unread,
            };
            read.push((target, content));
        }
        let result = self
            .engine
            .ingest(capture::snapshot(read, front_app, now))?;
        Ok(outcome_name(&result.outcome))
    }

    /// The owner's data for `target`: `None` when it refused or did not answer in time.
    fn convert(&self, target: Atom, limit: usize) -> Fallible<Option<Content>> {
        let property = self.properties.current();
        self.conn.delete_property(self.window, property)?;
        self.conn.convert_selection(
            self.window,
            self.atoms.clipboard,
            target,
            property,
            x11rb::CURRENT_TIME,
        )?;
        self.conn.flush()?;
        let answered = self.wait_for(|event| {
            matches!(event, XEvent::SelectionNotify(notify)
                if notify.requestor == self.window
                    && notify.selection == self.atoms.clipboard
                    && notify.target == target)
        })?;
        let Some(XEvent::SelectionNotify(notify)) = answered else {
            // The owner may still answer into this property later.
            self.properties.abandon();
            return Ok(None);
        };
        if notify.property == x11rb::NONE {
            return Ok(None);
        }
        let units = u32::try_from(limit / 4 + 1).unwrap_or(u32::MAX);
        let reply = self
            .conn
            .get_property(true, self.window, property, AtomEnum::ANY, 0, units)?
            .reply()?;
        if reply.type_ == self.atoms.incr {
            return self.read_incrementally(property, limit).map(Some);
        }
        if reply.bytes_after > 0 {
            self.conn.delete_property(self.window, property)?;
            let size =
                u64::try_from(reply.value.len()).unwrap_or(u64::MAX) + u64::from(reply.bytes_after);
            return Ok(Some(Content::TooLarge(size)));
        }
        Ok(Some(Content::Data(reply.value)))
    }

    /// Large data in increments (ICCCM `INCR`): each deleted property brings the next part, an
    /// empty part ends it. A transfer given up on keeps its property, which is not used again
    /// until the others have been, so its owner's next parts are never read as another's.
    fn read_incrementally(&self, property: Atom, limit: usize) -> Fallible<Content> {
        let mut data = Vec::new();
        loop {
            let changed = self.wait_for(|event| {
                matches!(event, XEvent::PropertyNotify(change)
                    if change.window == self.window
                        && change.atom == property
                        && change.state == Property::NEW_VALUE)
            })?;
            if changed.is_none() {
                self.properties.abandon();
                return Ok(Content::Unread);
            }
            let part = self
                .conn
                .get_property(true, self.window, property, AtomEnum::ANY, 0, u32::MAX / 4)?
                .reply()?;
            if part.value.is_empty() {
                return Ok(Content::Data(data));
            }
            data.extend_from_slice(&part.value);
            if data.len() > limit {
                // Not deleted: that would ask the owner for the next part.
                self.properties.abandon();
                return Ok(Content::TooLarge(
                    u64::try_from(data.len()).unwrap_or(u64::MAX),
                ));
            }
        }
    }

    /// The first event that `wanted` accepts within [`REPLY_TIMEOUT`]; other events are dropped,
    /// except that a new copy meanwhile is remembered.
    fn wait_for(&self, wanted: impl Fn(&XEvent) -> bool) -> Fallible<Option<XEvent>> {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            while let Some(event) = self.conn.poll_for_event()? {
                if wanted(&event) {
                    return Ok(Some(event));
                }
                if matches!(event, XEvent::XfixesSelectionNotify(_)) {
                    self.again.set(true);
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(POLL);
        }
    }

    fn name_of(&self, atom: Atom) -> Fallible<String> {
        if let Some(name) = self.names.borrow().get(&atom) {
            return Ok(name.clone());
        }
        let reply = self.conn.get_atom_name(atom)?.reply()?;
        let name = String::from_utf8_lossy(&reply.name).into_owned();
        self.names.borrow_mut().insert(atom, name.clone());
        Ok(name)
    }

    /// The app of the window in front, by its `WM_CLASS`.
    fn front_app(&self) -> Option<SourceApp> {
        let window = active_window(&self.conn, self.root, self.atoms.net_active_window)?;
        let reply = self
            .conn
            .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
            .ok()?
            .reply()
            .ok()?;
        capture::source_app(&reply.value)
    }
}

fn outcome_name(outcome: &IngestOutcome) -> &'static str {
    match outcome {
        IngestOutcome::Stored { .. } => "stored",
        IngestOutcome::Updated { .. } => "updated",
        IngestOutcome::Dropped { .. } => "dropped",
        IngestOutcome::Paused => "paused",
        IngestOutcome::Skipped => "skipped",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_abandoned_transfer_moves_reads_to_another_property() {
        let properties = Properties::new(vec![10, 11, 12]);
        assert_eq!(properties.current(), 10);
        assert_eq!(properties.current(), 10, "kept while transfers finish");
        properties.abandon();
        assert_eq!(properties.current(), 11);
        properties.abandon();
        properties.abandon();
        assert_eq!(properties.current(), 10, "used in turn");
    }

    #[test]
    fn no_properties_means_none() {
        let properties = Properties::new(Vec::new());
        properties.abandon();
        assert_eq!(properties.current(), x11rb::NONE);
    }
}
