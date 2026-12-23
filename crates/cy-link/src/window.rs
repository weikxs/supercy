//! The pairing window: who may connect, for how long, and when it closes.
//!
//! The window is a plain state machine. The network layer reports what happens with the current time in
//! milliseconds from a monotonic clock, and calls [`PairingWindow::tick`] regularly; the window decides. One
//! connection is handled at a time; a verified code turns the window into that connection's session and
//! stops announcing and listening; wrong codes and connections are counted per window; a closed window never
//! reopens. A guess at the code counts as wrong from the moment it arrives ([`PairingWindow::code_started`])
//! until it proves right, so a guess whose connection ends or times out before its result is reported still
//! counts: at most [`CODE_ATTEMPTS`] guesses per window.

/// Default time a window waits for a connection to get the code right.
pub const WINDOW_WAIT_DEFAULT_MS: u64 = 2 * 60 * 1000;
/// Shortest wait a person may choose.
pub const WINDOW_WAIT_MIN_MS: u64 = 60 * 1000;
/// Longest wait a person may choose.
pub const WINDOW_WAIT_MAX_MS: u64 = 5 * 60 * 1000;
/// From accepting a connection to a verified code.
pub const HANDSHAKE_MS: u64 = 10 * 1000;
/// From a verified code until both people confirm the check code.
pub const PAIR_CONFIRM_MS: u64 = 60 * 1000;
/// The longest silence while the group is exchanged.
pub const DATA_IDLE_MS: u64 = 30 * 1000;
/// From accepting the connection to the end of the session.
pub const SESSION_MAX_MS: u64 = 5 * 60 * 1000;
/// Wrong codes per window; the window closes at this many.
pub const CODE_ATTEMPTS: u8 = 3;
/// Connections per window.
pub const WINDOW_MAX_CONNECTIONS: u8 = 10;
/// How often each side sends a keepalive while waiting for a person.
pub const KEEPALIVE_MS: u64 = 10 * 1000;

/// The session timers. [`Timers::default`] holds the values the design fixes; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timers {
    /// From accepting a connection to a verified code.
    pub handshake_ms: u64,
    /// From a verified code until both people confirm.
    pub pair_confirm_ms: u64,
    /// The longest silence while the group is exchanged.
    pub data_idle_ms: u64,
    /// The longest session.
    pub session_max_ms: u64,
    /// Keepalive interval.
    pub keepalive_ms: u64,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            handshake_ms: HANDSHAKE_MS,
            pair_confirm_ms: PAIR_CONFIRM_MS,
            data_idle_ms: DATA_IDLE_MS,
            session_max_ms: SESSION_MAX_MS,
            keepalive_ms: KEEPALIVE_MS,
        }
    }
}

/// Why a window could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WindowError {
    /// The wait time is outside one to five minutes.
    #[error("the pairing window must stay open between one and five minutes")]
    BadWait,
}

/// Why a window closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Nobody completed a code in time (`WINDOW_EXPIRED`).
    Expired,
    /// Too many wrong codes (`CODE_LOCKED`).
    CodeLocked,
    /// Too many connections.
    TooManyConnections,
    /// The check code was not confirmed in time (`PAIR_CONFIRM_TIMEOUT`).
    ConfirmTimeout,
    /// The group exchange went silent (`SESSION_TIMEOUT`).
    DataIdle,
    /// The session ran too long (`SESSION_TIMEOUT`).
    SessionTimeout,
    /// The session finished.
    Done,
    /// Someone closed it, or the session failed.
    Cancelled,
}

/// Where the window stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowStatus {
    /// Announcing and listening.
    Waiting,
    /// Handling one connection's handshake and code.
    Handshaking,
    /// The code was right; waiting for the people to compare the check code.
    AwaitingPerson,
    /// Exchanging the group.
    Exchanging,
    /// Closed for good.
    Closed(CloseReason),
}

/// Identifies one accepted connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionId(u8);

/// What to do with a new connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accept {
    /// Handle it.
    Handle(ConnectionId),
    /// Another connection is being handled: reply `BUSY` and disconnect.
    Busy,
    /// The window is closed: disconnect.
    Closed,
}

/// One pairing window.
#[derive(Debug, Clone)]
pub struct PairingWindow {
    opened_ms: u64,
    wait_ms: u64,
    status: WindowStatus,
    current: Option<ConnectionId>,
    accepted_ms: u64,
    phase_ms: u64,
    last_activity_ms: u64,
    last_keepalive_ms: u64,
    connections: u8,
    wrong_codes: u8,
    guessed: bool,
    timers: Timers,
}

impl PairingWindow {
    /// Opens a window at `now_ms` that waits `wait_ms` for a connection to get the code right.
    ///
    /// # Errors
    ///
    /// Returns [`WindowError::BadWait`] for a wait outside one to five minutes.
    pub fn open(wait_ms: u64, now_ms: u64) -> Result<Self, WindowError> {
        if !(WINDOW_WAIT_MIN_MS..=WINDOW_WAIT_MAX_MS).contains(&wait_ms) {
            return Err(WindowError::BadWait);
        }
        Ok(Self::with_timers(wait_ms, now_ms, Timers::default()))
    }

    /// A window with other timers and any wait, for tests of the network layer.
    #[must_use]
    pub fn with_timers(wait_ms: u64, now_ms: u64, timers: Timers) -> Self {
        Self {
            opened_ms: now_ms,
            wait_ms,
            status: WindowStatus::Waiting,
            current: None,
            accepted_ms: now_ms,
            phase_ms: now_ms,
            last_activity_ms: now_ms,
            last_keepalive_ms: now_ms,
            connections: 0,
            wrong_codes: 0,
            guessed: false,
            timers,
        }
    }

    /// The window's timers.
    #[must_use]
    pub fn timers(&self) -> Timers {
        self.timers
    }

    /// Where the window stands.
    #[must_use]
    pub fn status(&self) -> WindowStatus {
        self.status
    }

    /// Whether the window should be announced and its sockets open.
    #[must_use]
    pub fn is_listening(&self) -> bool {
        matches!(
            self.status,
            WindowStatus::Waiting | WindowStatus::Handshaking
        )
    }

    /// Time left until the window expires, for the countdown and the announcement.
    #[must_use]
    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        (self.opened_ms + self.wait_ms).saturating_sub(now_ms)
    }

    /// Wrong codes still allowed in this window.
    #[must_use]
    pub fn code_attempts_left(&self) -> u8 {
        CODE_ATTEMPTS - self.wrong_codes
    }

    /// A connection arrived.
    pub fn accept(&mut self, now_ms: u64) -> Accept {
        match self.status {
            WindowStatus::Waiting => {}
            WindowStatus::Closed(_) => return Accept::Closed,
            _ => return Accept::Busy,
        }
        if self.connections >= WINDOW_MAX_CONNECTIONS {
            self.close(CloseReason::TooManyConnections);
            return Accept::Closed;
        }
        self.connections += 1;
        let id = ConnectionId(self.connections);
        self.current = Some(id);
        self.guessed = false;
        self.accepted_ms = now_ms;
        self.status = WindowStatus::Handshaking;
        Accept::Handle(id)
    }

    /// The connection ended before its code was verified, for a reason other than a wrong code (protocol
    /// error, disconnect). Without a guess it does not count as a wrong code; a guess it sent was counted when
    /// it arrived. Returns the reason when the window closes because the guesses are spent.
    pub fn dropped(&mut self, id: ConnectionId) -> Option<CloseReason> {
        if !self.is_current(id) || self.status != WindowStatus::Handshaking {
            return None;
        }
        self.end_handshake()
    }

    /// A guess at the code arrived on the connection: it counts as wrong until it proves right.
    pub fn code_started(&mut self, id: ConnectionId) {
        if self.is_current(id) && self.status == WindowStatus::Handshaking && !self.guessed {
            self.guessed = true;
            self.wrong_codes = self.wrong_codes.saturating_add(1);
        }
    }

    /// The connection's code was wrong. Returns the reason when the window closes because of it.
    pub fn code_failed(&mut self, id: ConnectionId) -> Option<CloseReason> {
        if !self.is_current(id) || self.status != WindowStatus::Handshaking {
            return None;
        }
        self.code_started(id);
        self.end_handshake()
    }

    /// The current handshake ended without a right code: the window waits again, or closes when the guesses
    /// are spent.
    fn end_handshake(&mut self) -> Option<CloseReason> {
        let spent = self.guessed && self.wrong_codes >= CODE_ATTEMPTS;
        self.current = None;
        self.guessed = false;
        if spent {
            return self.close(CloseReason::CodeLocked);
        }
        self.status = WindowStatus::Waiting;
        None
    }

    /// The connection's code was right: the window becomes its session and stops listening.
    pub fn code_passed(&mut self, id: ConnectionId, now_ms: u64) {
        if self.is_current(id) && self.status == WindowStatus::Handshaking {
            if self.guessed {
                self.wrong_codes = self.wrong_codes.saturating_sub(1);
                self.guessed = false;
            }
            self.status = WindowStatus::AwaitingPerson;
            self.phase_ms = now_ms;
            self.last_keepalive_ms = now_ms;
        }
    }

    /// Both people confirmed the check code: the group may be exchanged.
    pub fn person_agreed(&mut self, now_ms: u64) {
        if self.status == WindowStatus::AwaitingPerson {
            self.status = WindowStatus::Exchanging;
            self.last_activity_ms = now_ms;
        }
    }

    /// Data moved while exchanging the group.
    pub fn activity(&mut self, now_ms: u64) {
        if self.status == WindowStatus::Exchanging {
            self.last_activity_ms = now_ms;
        }
    }

    /// Whether a keepalive should be sent now.
    #[must_use]
    pub fn keepalive_due(&self, now_ms: u64) -> bool {
        self.status == WindowStatus::AwaitingPerson
            && now_ms.saturating_sub(self.last_keepalive_ms) >= self.timers.keepalive_ms
    }

    /// A keepalive was sent.
    pub fn keepalive_sent(&mut self, now_ms: u64) {
        self.last_keepalive_ms = now_ms;
    }

    /// The session finished.
    pub fn finish(&mut self) {
        self.close(CloseReason::Done);
    }

    /// Closed by a person or because the session failed.
    pub fn cancel(&mut self) {
        self.close(CloseReason::Cancelled);
    }

    /// Applies the timers. Returns the reason when the window closes now. A handshake that runs too long is
    /// dropped, closing the window only when its guess was the last one allowed.
    pub fn tick(&mut self, now_ms: u64) -> Option<CloseReason> {
        let since = |start: u64| now_ms.saturating_sub(start);
        let session_over = since(self.accepted_ms) >= self.timers.session_max_ms;
        match self.status {
            WindowStatus::Waiting | WindowStatus::Handshaking
                if since(self.opened_ms) >= self.wait_ms =>
            {
                self.close(CloseReason::Expired)
            }
            WindowStatus::Closed(_) | WindowStatus::Waiting => None,
            WindowStatus::Handshaking => {
                if since(self.accepted_ms) >= self.timers.handshake_ms {
                    return self.end_handshake();
                }
                None
            }
            WindowStatus::AwaitingPerson | WindowStatus::Exchanging if session_over => {
                self.close(CloseReason::SessionTimeout)
            }
            WindowStatus::AwaitingPerson => (since(self.phase_ms) >= self.timers.pair_confirm_ms)
                .then(|| self.close(CloseReason::ConfirmTimeout))
                .flatten(),
            WindowStatus::Exchanging => (since(self.last_activity_ms) > self.timers.data_idle_ms)
                .then(|| self.close(CloseReason::DataIdle))
                .flatten(),
        }
    }

    fn is_current(&self, id: ConnectionId) -> bool {
        self.current == Some(id)
    }

    fn close(&mut self, reason: CloseReason) -> Option<CloseReason> {
        if matches!(self.status, WindowStatus::Closed(_)) {
            return None;
        }
        self.status = WindowStatus::Closed(reason);
        self.current = None;
        tracing::info!(?reason, "pairing window closed");
        Some(reason)
    }
}

#[cfg(test)]
mod tests;
