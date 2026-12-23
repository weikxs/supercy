//! One running session: its start, then a receiving loop and a sending loop.
//!
//! The receiving loop hands application frames straight to the host queue (waiting while it is full, which
//! stops reading from the network) and control records to the sending loop. The sending loop sends queued
//! frames after the jitter delay, control records, a heartbeat every interval, and ends the session when it
//! is closed, its peer goes silent, or it reaches its age or data limit for a new handshake.
//!
//! A session with a quarantined device ([`SessionKind::MembersOnly`]) carries membership events only: the host
//! does not hear of it, and an application frame on it ends it.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::frame::{FrameError, RecordKind, RecordReader, RecordWriter};
use super::gate::SessionRank;
use super::handshake::Established;
use super::host::{Delivery, EndReason, SEND_QUEUE};
use super::node::shared::{Control, Registered, SessionEntry, SessionKind, Shared};
use super::start::exchange;
use crate::identity::DeviceId;
use crate::transport::BoxLink;

/// Control items waiting for one session.
const CONTROL_QUEUE: usize = 32;
/// How long the closing record may take.
const CLOSE_WAIT: Duration = Duration::from_millis(500);
/// After closing, how long to keep reading (and discarding) until the other side closes too. Closing with
/// unread data makes the system reset the connection, and the other side could lose the last records, such
/// as the events that tell it it was removed.
const LINGER: Duration = Duration::from_secs(1);

type Reader = RecordReader<ReadHalf<BoxLink>>;
type Writer = RecordWriter<WriteHalf<BoxLink>>;

/// Runs a session on `link` after its handshake, until it ends. `initiator` is the device that connected;
/// `local` is the link's local address.
pub(crate) async fn run(
    shared: &Arc<Shared>,
    link: BoxLink,
    local: Option<IpAddr>,
    established: Established,
    initiator: DeviceId,
) {
    let peer = established.peer;
    let rank = SessionRank {
        initiator,
        handshake_hash: established.handshake_hash,
    };
    let transport = Arc::new(established.transport);
    let traffic = Arc::new(AtomicU64::new(0));
    let (read_half, write_half) = tokio::io::split(link);
    let mut writer = RecordWriter::new(write_half, Arc::clone(&transport), Arc::clone(&traffic));
    let mut reader = RecordReader::new(read_half, transport, Arc::clone(&traffic));
    let started = tokio::time::timeout(
        shared.timers.start,
        exchange(shared, &mut writer, &mut reader, peer),
    )
    .await
    .unwrap_or(Err(EndReason::TimedOut));
    if let Err(reason) = started {
        close(&mut writer, reason).await;
        drain(&mut reader).await;
        return;
    }
    let (data, data_queue) = mpsc::channel(SEND_QUEUE);
    let (control, control_queue) = mpsc::channel(CONTROL_QUEUE);
    let kill = Arc::new(Notify::new());
    let id = shared.next_id();
    let entry = SessionEntry {
        id,
        rank,
        // Set when registered.
        kind: SessionKind::MembersOnly,
        local,
        data,
        control: control.clone(),
        kill: Arc::clone(&kill),
    };
    let Some(kind) = register(shared, peer, entry, &mut writer, &mut reader).await else {
        return;
    };
    let closing = Arc::new(AtomicBool::new(false));
    let receiving = {
        let task_shared = Arc::clone(shared);
        let closing = Arc::clone(&closing);
        shared.spawn(async move {
            read_loop(&task_shared, &mut reader, peer, kind, &control, &closing).await;
        })
    };
    let mut loops = Loops {
        data: data_queue,
        control: control_queue,
        kill,
        traffic,
    };
    let reason = write_loop(shared, &mut writer, &mut loops, peer).await;
    closing.store(true, Ordering::SeqCst);
    close(&mut writer, reason).await;
    if !receiving.is_finished() {
        let _ = tokio::time::timeout(LINGER, reader_ended(&mut loops.control)).await;
    }
    receiving.abort();
    if shared.unregister(peer, id) && kind == SessionKind::Full {
        shared.deliver(Delivery::Down(peer, reason)).await;
    }
}

/// Registers the session and tells the host when it carries application data; `None` when it must end
/// (it was closed already).
async fn register(
    shared: &Shared,
    peer: DeviceId,
    entry: SessionEntry,
    writer: &mut Writer,
    reader: &mut Reader,
) -> Option<SessionKind> {
    let outcome = match shared.register(peer, entry) {
        Registered::First(kind) => Ok(kind),
        Registered::Replaced(previous, kind) => {
            previous.close(EndReason::Duplicate);
            // The replaced session no longer tells the host when it ends, and what was queued on it may be
            // lost: the host hears it end, so that it sends again from what the peer confirmed.
            if previous.kind == SessionKind::Full {
                shared
                    .deliver(Delivery::Down(peer, EndReason::Duplicate))
                    .await;
            }
            Ok(kind)
        }
        Registered::Lost => Err(EndReason::Duplicate),
        Registered::Refused => Err(EndReason::Stopped),
        Registered::NotAMember => Err(EndReason::NotAMember),
    };
    match outcome {
        Ok(kind) => {
            if kind == SessionKind::Full {
                shared.deliver(Delivery::Up(peer)).await;
            }
            Some(kind)
        }
        Err(reason) => {
            close(writer, reason).await;
            drain(reader).await;
            None
        }
    }
}

/// Sends the closing record, briefly, and stops sending.
async fn close(writer: &mut Writer, reason: EndReason) {
    let _ = tokio::time::timeout(
        CLOSE_WAIT,
        writer.write(RecordKind::Close, &[reason.code()]),
    )
    .await;
    writer.shutdown().await;
}

/// Reads and discards until the other side closes, for at most [`LINGER`].
async fn drain(reader: &mut Reader) {
    let _ = tokio::time::timeout(LINGER, async { while reader.read().await.is_ok() {} }).await;
}

/// Waits until the receiving loop stops.
async fn reader_ended(control: &mut mpsc::Receiver<Control>) {
    while let Some(item) = control.recv().await {
        if matches!(item, Control::ReaderEnded(_)) {
            return;
        }
    }
}

async fn read_loop(
    shared: &Shared,
    reader: &mut Reader,
    peer: DeviceId,
    kind: SessionKind,
    control: &mpsc::Sender<Control>,
    closing: &AtomicBool,
) {
    let reason = loop {
        let record = match tokio::time::timeout(shared.timers.idle, reader.read()).await {
            Err(_) => break EndReason::TimedOut,
            Ok(Err(FrameError::Io(_))) => break EndReason::Lost,
            Ok(Err(_)) => break EndReason::Protocol,
            Ok(Ok(record)) => record,
        };
        if closing.load(Ordering::SeqCst) {
            // The session is ending: nothing more reaches the host.
            continue;
        }
        match record.kind {
            RecordKind::Data if kind == SessionKind::MembersOnly => break EndReason::Protocol,
            RecordKind::Data => {
                if !shared.deliver(Delivery::Frame(peer, record.body)).await {
                    break EndReason::Stopped;
                }
            }
            RecordKind::Heartbeat => {}
            RecordKind::Hello => break EndReason::Protocol,
            kind => {
                if control
                    .send(Control::Received(kind, record.body))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
    };
    let _ = control.send(Control::ReaderEnded(reason)).await;
}

/// The sending loop's queues and limits.
struct Loops {
    data: mpsc::Receiver<Zeroizing<Vec<u8>>>,
    control: mpsc::Receiver<Control>,
    kill: Arc<Notify>,
    traffic: Arc<AtomicU64>,
}

enum Step {
    End(EndReason),
    Control(Control),
    Data(Zeroizing<Vec<u8>>),
    Heartbeat,
}

async fn write_loop(
    shared: &Shared,
    writer: &mut Writer,
    loops: &mut Loops,
    peer: DeviceId,
) -> EndReason {
    let timers = shared.timers;
    let renew_at = Instant::now() + timers.rehandshake;
    let mut heartbeat =
        tokio::time::interval_at(Instant::now() + timers.heartbeat, timers.heartbeat);
    loop {
        if loops.traffic.load(Ordering::Relaxed) >= timers.rehandshake_bytes {
            return EndReason::Rehandshake;
        }
        let step = tokio::select! {
            biased;
            () = loops.kill.notified() => Step::End(EndReason::Stopped),
            Some(item) = loops.control.recv() => Step::Control(item),
            Some(frame) = loops.data.recv() => Step::Data(frame),
            _ = heartbeat.tick() => Step::Heartbeat,
            () = tokio::time::sleep_until(renew_at) => Step::End(EndReason::Rehandshake),
        };
        if let Some(reason) = take_step(shared, writer, step, peer).await {
            return reason;
        }
    }
}

/// Does one step; `Some` when the session ends.
async fn take_step(
    shared: &Shared,
    writer: &mut Writer,
    step: Step,
    peer: DeviceId,
) -> Option<EndReason> {
    match step {
        Step::End(reason)
        | Step::Control(Control::Close(reason) | Control::ReaderEnded(reason)) => Some(reason),
        Step::Heartbeat => send(shared, writer, RecordKind::Heartbeat, &[]).await,
        Step::Data(frame) => {
            let delay = (shared.jitter)();
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            send(shared, writer, RecordKind::Data, &frame).await
        }
        Step::Control(Control::Send(kind, body)) => send(shared, writer, kind, &body).await,
        Step::Control(Control::Received(kind, body)) => {
            shared.on_record(peer, kind, &body).await.err()
        }
    }
}

/// Sends one record; `Some` when the session ends because the peer stopped taking data.
async fn send(
    shared: &Shared,
    writer: &mut Writer,
    kind: RecordKind,
    body: &[u8],
) -> Option<EndReason> {
    match tokio::time::timeout(shared.timers.idle, writer.write(kind, body)).await {
        Ok(Ok(())) => None,
        Ok(Err(_)) => Some(EndReason::Lost),
        Err(_) => Some(EndReason::TimedOut),
    }
}
