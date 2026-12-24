//! The opener's window loop: one connection at a time in its own task, `BUSY` for the rest (at most
//! [`BUSY_REPLIES`] at once; beyond that they are closed at once), the window's timers, and no more listening
//! or announcing once a code is verified.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, timeout};

use crate::channel::noise::refuse_busy;
use crate::transport::{Acceptor, BoxLink, Incoming};
use crate::window::{Accept, CloseReason, ConnectionId, PairingWindow, Timers, WindowStatus};

const TICK: Duration = Duration::from_millis(100);
/// How long a refused connection may take to hear `BUSY`.
const BUSY_REPLY: Duration = Duration::from_secs(2);
/// `BUSY` replies sent at once.
pub(crate) const BUSY_REPLIES: usize = 8;
const REPORTS: usize = 8;

/// What a connection's task reports to the loop.
pub(crate) enum Progress<O> {
    /// A guess at the code arrived; the window counts it now, whatever follows.
    CodeStarted,
    /// The code was right.
    CodePassed,
    /// The code was wrong; the window counts it.
    CodeFailed,
    /// The connection ended before its code was verified, for another reason.
    Dropped,
    /// The people agreed; the group is exchanged.
    Agreed,
    /// A message of the group exchange arrived: the exchange is not idle.
    Activity,
    /// The session ended.
    Finished(O),
}

type Current<O> = Option<(ConnectionId, JoinHandle<()>, mpsc::Receiver<Progress<O>>)>;

/// Runs a window until a session finishes (`Ok`) or the window closes (`Err`). Dropping the acceptor, once a
/// code is verified, stops listening and announcing. `refused` hears of each connection turned away because
/// the window was busy with another.
pub(crate) async fn run_window<O: Send + 'static>(
    wait_ms: u64,
    timers: Timers,
    acceptor: Acceptor,
    serve: impl Fn(BoxLink, mpsc::Sender<Progress<O>>) -> JoinHandle<()>,
    refused: impl Fn(),
) -> Result<O, CloseReason> {
    let started = Instant::now();
    let now = || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut state = PairingWindow::with_timers(wait_ms, now(), timers);
    let mut acceptor = Some(acceptor);
    let mut current: Current<O> = None;
    let mut ticker = interval(TICK);
    let busy = Arc::new(Semaphore::new(BUSY_REPLIES));
    loop {
        tokio::select! {
            // Reports first: a connection that just ended must free the window before the next one is judged.
            biased;
            report = next_report(&mut current) => {
                let Some((id, progress)) = report else {
                    // The task ended without a report: treat it as dropped.
                    if let Some((id, _, _)) = current.take()
                        && let Some(reason) = state.dropped(id)
                    {
                        return Err(reason);
                    }
                    continue;
                };
                match progress {
                    Progress::CodeStarted => state.code_started(id),
                    Progress::CodePassed => {
                        state.code_passed(id, now());
                        acceptor = None;
                    }
                    Progress::CodeFailed => {
                        current = None;
                        if let Some(reason) = state.code_failed(id) {
                            return Err(reason);
                        }
                    }
                    Progress::Dropped => {
                        current = None;
                        if let Some(reason) = state.dropped(id) {
                            return Err(reason);
                        }
                    }
                    Progress::Agreed => state.person_agreed(now()),
                    Progress::Activity => state.activity(now()),
                    Progress::Finished(outcome) => {
                        state.finish();
                        return Ok(outcome);
                    }
                }
            }
            _ = ticker.tick() => {
                if let Some(reason) = state.tick(now()) {
                    abort(&mut current);
                    return Err(reason);
                }
                if state.status() == WindowStatus::Waiting && current.is_some() {
                    abort(&mut current);
                }
            }
            incoming = next_incoming(&mut acceptor) => {
                let Some(Incoming { link, .. }) = incoming else { continue };
                match state.accept(now()) {
                    Accept::Handle(id) => {
                        let (progress, reports) = mpsc::channel(REPORTS);
                        current = Some((id, serve(link, progress), reports));
                    }
                    Accept::Busy => {
                        refused();
                        reply_busy(&busy, link);
                    }
                    Accept::Closed => {
                        abort(&mut current);
                        return Err(match state.status() {
                            WindowStatus::Closed(reason) => reason,
                            _ => CloseReason::Cancelled,
                        });
                    }
                }
            }
        }
    }
}

/// Tells `link` the window is busy in a task of its own when fewer than [`BUSY_REPLIES`] are running, else
/// closes it at once.
pub(crate) fn reply_busy(busy: &Arc<Semaphore>, link: BoxLink) {
    let Ok(permit) = Arc::clone(busy).try_acquire_owned() else {
        drop(link);
        return;
    };
    tokio::spawn(async move {
        let _ = timeout(BUSY_REPLY, refuse_busy(link)).await;
        drop(permit);
    });
}

fn abort<O>(current: &mut Current<O>) {
    if let Some((_, handle, _)) = current.take() {
        handle.abort();
    }
}

async fn next_incoming(acceptor: &mut Option<Acceptor>) -> Option<Incoming> {
    match acceptor {
        Some(acceptor) => acceptor.next().await,
        None => std::future::pending().await,
    }
}

/// The next report; `None` when the task ended without one.
async fn next_report<O>(current: &mut Current<O>) -> Option<(ConnectionId, Progress<O>)> {
    match current {
        Some((id, _, reports)) => {
            let id = *id;
            reports.recv().await.map(|p| (id, p))
        }
        None => std::future::pending().await,
    }
}
