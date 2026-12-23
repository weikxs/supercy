//! Running one announcement or one search: a thread per socket receives and filters packets, and one thread
//! answers, announces, asks and says goodbye. Everything it sends goes to the mDNS group on one card.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use super::filter::admit;
use super::records::{Cache, RECORD_TTL, Resolved, Service, query};
use super::socket::{Buffers, McastSocket, RECV_WAIT, TTL_REPORTED};
use super::wire::{Message, encode, parse};
use crate::lan::interfaces::Eligible;

/// Packets waiting for the engine; more are dropped.
const INPUT_QUEUE: usize = 64;
/// Resolved instances waiting for the caller; more are dropped.
pub const FOUND_QUEUE: usize = 64;
/// When the second announcement follows the first (RFC 6762 section 8.3).
const SECOND_ANNOUNCEMENT: Duration = Duration::from_secs(1);
/// The first wait between two questions; it doubles up to [`MAX_QUERY_INTERVAL`].
const FIRST_QUERY_INTERVAL: Duration = Duration::from_secs(1);
const MAX_QUERY_INTERVAL: Duration = Duration::from_secs(60);
/// The shortest interval between two answers on one card and IP version (RFC 6762 section 6).
const MIN_ANSWER_INTERVAL: Duration = Duration::from_secs(1);
/// How long a failing receiver rests before trying again.
const ERROR_REST: Duration = Duration::from_millis(500);

/// What the engine does.
pub enum Role {
    /// Announces and answers for a service.
    Announce(Service),
    /// Searches for a service type and hands each resolved instance over.
    Browse(Cache, tokio::sync::mpsc::Sender<Resolved>),
}

enum Input {
    Packet { card: u32, v6: bool, bytes: Vec<u8> },
    Stop,
}

/// A running engine; dropping it says goodbye (for an announcement) and stops every thread.
pub struct Running {
    stop: Arc<AtomicBool>,
    inputs: SyncSender<Input>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.inputs.try_send(Input::Stop);
    }
}

/// Opens the sockets for `cards` and starts the engine.
///
/// # Errors
///
/// Fails when no socket of either IP version could be opened on the cards.
pub fn start(cards: &[Eligible], role: Role) -> std::io::Result<Running> {
    let mut sockets: Vec<Arc<McastSocket>> = Vec::new();
    let mut last_error = None;
    for v6 in [false, true] {
        if !cards.iter().any(|c| c.addr.is_ipv6() == v6) {
            continue;
        }
        match McastSocket::open(v6, cards) {
            Ok(socket) => sockets.push(Arc::new(socket)),
            Err(error) => {
                tracing::debug!(%error, v6, "no mDNS socket");
                last_error = Some(error);
            }
        }
    }
    if sockets.is_empty() {
        return Err(last_error.unwrap_or_else(|| std::io::ErrorKind::AddrNotAvailable.into()));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (inputs, queue) = sync_channel(INPUT_QUEUE);
    for socket in &sockets {
        let (socket, stop, inputs, cards) = (
            Arc::clone(socket),
            Arc::clone(&stop),
            inputs.clone(),
            cards.to_vec(),
        );
        std::thread::Builder::new()
            .name("mdns-recv".to_owned())
            .spawn(move || receive(&socket, &stop, &inputs, &cards))?;
    }
    let engine = Engine {
        role,
        sockets,
        cards: cards.to_vec(),
        started: Instant::now(),
        pacer: Pacer::default(),
        schedule: Schedule::new(Instant::now()),
    };
    let stopped = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("mdns".to_owned())
        .spawn(move || engine.run(&queue, &stopped))?;
    Ok(Running { stop, inputs })
}

/// Receives on `socket` until stopped, handing on only the packets [`admit`] lets through.
fn receive(
    socket: &McastSocket,
    stop: &AtomicBool,
    inputs: &SyncSender<Input>,
    cards: &[Eligible],
) {
    let mut buffers = Buffers::default();
    while !stop.load(Ordering::SeqCst) {
        match socket.recv(&mut buffers) {
            Ok(Some((bytes, arrival))) => {
                let Some(card) = admit(&arrival, cards, TTL_REPORTED) else {
                    continue;
                };
                let packet = Input::Packet {
                    card,
                    v6: socket.is_v6(),
                    bytes,
                };
                if let Err(TrySendError::Disconnected(_)) = inputs.try_send(packet) {
                    return;
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(%error, "mDNS receive failed");
                std::thread::sleep(ERROR_REST.max(RECV_WAIT));
            }
        }
    }
}

/// When to announce or ask next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Schedule {
    next: Instant,
    interval: Duration,
    announcements_left: u8,
}

impl Schedule {
    fn new(now: Instant) -> Self {
        Self {
            next: now,
            interval: FIRST_QUERY_INTERVAL,
            announcements_left: 2,
        }
    }

    /// After an announcement: the second one a second later, then none.
    fn announced(&mut self, now: Instant) -> bool {
        self.announcements_left = self.announcements_left.saturating_sub(1);
        self.next = now + SECOND_ANNOUNCEMENT;
        self.announcements_left > 0
    }

    /// After a question: the next one after twice the last wait, at most [`MAX_QUERY_INTERVAL`].
    fn asked(&mut self, now: Instant) {
        self.next = now + self.interval;
        self.interval = (self.interval * 2).min(MAX_QUERY_INTERVAL);
    }
}

/// At most one answer per card and IP version every [`MIN_ANSWER_INTERVAL`].
#[derive(Debug, Default)]
struct Pacer(HashMap<(u32, bool), Instant>);

impl Pacer {
    fn allows(&mut self, card: u32, v6: bool, now: Instant) -> bool {
        let is_due = self
            .0
            .get(&(card, v6))
            .is_none_or(|last| now.duration_since(*last) >= MIN_ANSWER_INTERVAL);
        if is_due {
            self.0.insert((card, v6), now);
        }
        is_due
    }
}

struct Engine {
    role: Role,
    sockets: Vec<Arc<McastSocket>>,
    cards: Vec<Eligible>,
    started: Instant,
    pacer: Pacer,
    schedule: Schedule,
}

impl Engine {
    fn run(mut self, queue: &Receiver<Input>, stop: &AtomicBool) {
        let mut is_scheduled = true;
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if is_scheduled && Instant::now() >= self.schedule.next {
                is_scheduled = self.on_schedule();
            }
            let wait = if is_scheduled {
                self.schedule.next.saturating_duration_since(Instant::now())
            } else {
                MAX_QUERY_INTERVAL
            };
            match queue.recv_timeout(wait) {
                Ok(Input::Packet { card, v6, bytes }) => self.on_packet(card, v6, &bytes),
                Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        stop.store(true, Ordering::SeqCst);
        if let Role::Announce(service) = &self.role {
            let service = service.clone();
            self.send_everywhere(|addrs| service.announcement(addrs, 0));
        }
    }

    /// Announces or asks; `false` when nothing more is scheduled.
    fn on_schedule(&mut self) -> bool {
        let now = Instant::now();
        match &self.role {
            Role::Announce(service) => {
                let service = service.clone();
                self.send_everywhere(|addrs| service.announcement(addrs, RECORD_TTL));
                self.schedule.announced(now)
            }
            Role::Browse(cache, found) => {
                if found.is_closed() {
                    return false;
                }
                let asked = query(cache.service_type());
                self.send_everywhere(|_| asked.clone());
                self.schedule.asked(now);
                true
            }
        }
    }

    fn on_packet(&mut self, card: u32, v6: bool, bytes: &[u8]) {
        let Ok(message) = parse(bytes) else {
            return;
        };
        let now = Instant::now();
        let now_ms =
            u64::try_from(now.duration_since(self.started).as_millis()).unwrap_or(u64::MAX);
        let addrs = self.card_addrs(card);
        let answer = match &mut self.role {
            Role::Announce(service) => service.answer(&message, &addrs),
            Role::Browse(cache, found) => {
                for resolved in cache.absorb(&message, card, now_ms) {
                    // A full queue drops the report; the instance is reported again later.
                    let _ = found.try_send(resolved);
                }
                None
            }
        };
        if let Some(answer) = answer
            && self.pacer.allows(card, v6, now)
        {
            self.send_on(card, v6, &answer);
        }
    }

    fn card_addrs(&self, card: u32) -> Vec<IpAddr> {
        let mut addrs: Vec<IpAddr> = self
            .cards
            .iter()
            .filter(|c| c.index == card)
            .map(|c| c.addr)
            .collect();
        addrs.dedup();
        addrs
    }

    /// Sends what `make` builds from each card's addresses on every card and IP version in use.
    fn send_everywhere(&self, make: impl Fn(&[IpAddr]) -> Message) {
        let mut done: Vec<(u32, bool)> = Vec::new();
        for card in &self.cards {
            let key = (card.index, card.addr.is_ipv6());
            if done.contains(&key) {
                continue;
            }
            done.push(key);
            self.send_on(card.index, key.1, &make(&self.card_addrs(card.index)));
        }
    }

    /// Sends `message` to the group on card `index` over the socket of IP version `v6`.
    fn send_on(&self, index: u32, v6: bool, message: &Message) {
        let Some(card) = self
            .cards
            .iter()
            .find(|c| c.index == index && c.addr.is_ipv6() == v6)
        else {
            return;
        };
        let Some(socket) = self.sockets.iter().find(|s| s.is_v6() == v6) else {
            return;
        };
        match encode(message) {
            Ok(packet) => {
                if let Err(error) = socket.send(card, &packet) {
                    tracing::debug!(%error, card = %card.interface, "mDNS send failed");
                }
            }
            Err(error) => tracing::warn!(%error, "mDNS message too large"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{MAX_QUERY_INTERVAL, MIN_ANSWER_INTERVAL, Pacer, Schedule};
    use crate::lan::mdns::socket::group;

    #[test]
    fn answers_are_paced_per_card_and_ip_version() {
        let mut pacer = Pacer::default();
        let start = Instant::now();

        assert!(pacer.allows(4, false, start));
        assert!(!pacer.allows(4, false, start + Duration::from_millis(500)));
        assert!(pacer.allows(4, true, start), "the other IP version");
        assert!(pacer.allows(7, false, start), "another card");
        assert!(pacer.allows(4, false, start + MIN_ANSWER_INTERVAL));
    }

    #[test]
    fn an_announcement_is_sent_twice_and_questions_back_off() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);

        assert!(schedule.announced(start));
        assert_eq!(schedule.next, start + Duration::from_secs(1));
        assert!(!schedule.announced(start), "no third one");

        let mut schedule = Schedule::new(start);
        let mut waits = Vec::new();
        for _ in 0..10 {
            let before = schedule.interval;
            schedule.asked(start);
            waits.push(before);
        }
        assert_eq!(waits[..3], [1, 2, 4].map(Duration::from_secs));
        assert_eq!(schedule.interval, MAX_QUERY_INTERVAL);
    }

    #[test]
    fn everything_is_sent_to_the_mdns_group_only() {
        for v6 in [false, true] {
            let to = group(v6);
            assert!(to.ip().is_multicast(), "{to}");
            assert_eq!(to.port(), 5353);
        }
    }
}
