use super::{
    Accept, CODE_ATTEMPTS, CloseReason, ConnectionId, DATA_IDLE_MS, HANDSHAKE_MS, PAIR_CONFIRM_MS,
    PairingWindow, SESSION_MAX_MS, Timers, WINDOW_MAX_CONNECTIONS, WINDOW_WAIT_DEFAULT_MS,
    WindowError, WindowStatus,
};

const T0: u64 = 1_000_000;
const S: u64 = 1_000;

fn open() -> PairingWindow {
    PairingWindow::open(WINDOW_WAIT_DEFAULT_MS, T0).unwrap()
}

fn handle(window: &mut PairingWindow, now: u64) -> ConnectionId {
    match window.accept(now) {
        Accept::Handle(id) => id,
        other => panic!("expected to handle the connection, got {other:?}"),
    }
}

#[test]
fn the_wait_time_must_be_between_one_and_five_minutes() {
    assert!(PairingWindow::open(60 * S, T0).is_ok());
    assert!(PairingWindow::open(300 * S, T0).is_ok());
    assert_eq!(
        PairingWindow::open(59 * S, T0).err(),
        Some(WindowError::BadWait)
    );
    assert_eq!(
        PairingWindow::open(301 * S, T0).err(),
        Some(WindowError::BadWait)
    );
    assert_eq!(open().timers(), Timers::default());
}

#[test]
fn an_unused_window_closes_when_its_time_is_up() {
    let mut window = open();

    assert_eq!(
        window.remaining_ms(T0 + 30 * S),
        WINDOW_WAIT_DEFAULT_MS - 30 * S
    );
    assert_eq!(window.tick(T0 + WINDOW_WAIT_DEFAULT_MS - 1), None);
    assert!(window.is_listening());
    assert_eq!(
        window.tick(T0 + WINDOW_WAIT_DEFAULT_MS),
        Some(CloseReason::Expired)
    );
    assert!(!window.is_listening());
    assert_eq!(window.accept(T0 + WINDOW_WAIT_DEFAULT_MS), Accept::Closed);
}

#[test]
fn only_one_connection_at_a_time_and_others_are_told_busy() {
    let mut window = open();
    let first = handle(&mut window, T0);

    assert_eq!(window.accept(T0 + S), Accept::Busy);
    window.dropped(first);
    handle(&mut window, T0 + 3 * S);
}

#[test]
fn a_handshake_that_takes_too_long_is_dropped_without_counting_as_a_wrong_code() {
    let mut window = open();
    handle(&mut window, T0);

    assert_eq!(window.tick(T0 + HANDSHAKE_MS), None);
    assert_eq!(window.status(), WindowStatus::Waiting);
    assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS);
    handle(&mut window, T0 + HANDSHAKE_MS + 1);
}

#[test]
fn three_wrong_codes_close_the_window() {
    let mut window = open();
    for attempt in 1..CODE_ATTEMPTS {
        let id = handle(&mut window, T0 + u64::from(attempt));
        assert_eq!(window.code_failed(id), None);
        assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS - attempt);
    }
    let last = handle(&mut window, T0 + 10);

    assert_eq!(window.code_failed(last), Some(CloseReason::CodeLocked));
    assert_eq!(window.accept(T0 + 11), Accept::Closed);
}

#[test]
fn the_eleventh_connection_closes_the_window() {
    let mut window = open();
    for n in 0..u64::from(WINDOW_MAX_CONNECTIONS) {
        let id = handle(&mut window, T0 + n);
        window.dropped(id);
    }

    assert_eq!(window.accept(T0 + 100), Accept::Closed);
    assert_eq!(
        window.status(),
        WindowStatus::Closed(CloseReason::TooManyConnections)
    );
}

#[test]
fn a_verified_code_turns_the_window_into_one_session_and_stops_listening() {
    let mut window = open();
    let late = T0 + WINDOW_WAIT_DEFAULT_MS - 5 * S;
    let id = handle(&mut window, late);

    window.code_passed(id, late + S);

    assert!(!window.is_listening());
    assert_eq!(window.status(), WindowStatus::AwaitingPerson);
    assert_eq!(
        window.tick(T0 + WINDOW_WAIT_DEFAULT_MS + S),
        None,
        "the wait time no longer applies"
    );
}

#[test]
fn a_check_code_not_confirmed_in_time_cancels_the_pairing() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_passed(id, T0 + S);

    assert_eq!(window.tick(T0 + S + PAIR_CONFIRM_MS - 1), None);
    assert_eq!(
        window.tick(T0 + S + PAIR_CONFIRM_MS),
        Some(CloseReason::ConfirmTimeout)
    );
}

#[test]
fn the_exchange_times_out_only_when_idle() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_passed(id, T0 + S);
    window.person_agreed(T0 + 20 * S);

    window.activity(T0 + 20 * S + DATA_IDLE_MS - 1);
    assert_eq!(window.tick(T0 + 20 * S + DATA_IDLE_MS + 5), None);
    assert_eq!(window.status(), WindowStatus::Exchanging);
    assert_eq!(
        window.tick(T0 + 20 * S + 2 * DATA_IDLE_MS),
        Some(CloseReason::DataIdle)
    );
}

#[test]
fn a_session_never_lasts_longer_than_five_minutes() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_passed(id, T0 + S);
    window.person_agreed(T0 + 2 * S);
    let mut now = T0 + 2 * S;
    while now < T0 + SESSION_MAX_MS - DATA_IDLE_MS {
        now += DATA_IDLE_MS / 2;
        window.activity(now);
        assert_eq!(window.tick(now), None);
    }

    assert_eq!(
        window.tick(T0 + SESSION_MAX_MS),
        Some(CloseReason::SessionTimeout)
    );
}

#[test]
fn a_finished_or_cancelled_window_never_reopens() {
    let mut done = open();
    let id = handle(&mut done, T0);
    done.code_passed(id, T0);
    done.person_agreed(T0);
    done.finish();
    let mut cancelled = open();
    cancelled.cancel();

    assert_eq!(done.status(), WindowStatus::Closed(CloseReason::Done));
    assert_eq!(
        cancelled.status(),
        WindowStatus::Closed(CloseReason::Cancelled)
    );
    assert_eq!(done.accept(T0 + 2 * S), Accept::Closed);
    assert_eq!(
        cancelled.tick(T0 + 2 * S),
        None,
        "a closed window reports its end once"
    );
}

#[test]
fn events_for_another_connection_are_ignored() {
    let mut window = open();
    let first = handle(&mut window, T0);
    window.dropped(first);
    let second = handle(&mut window, T0 + 1);

    assert_eq!(window.code_failed(first), None);
    window.code_passed(first, T0 + 2);
    assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS);
    assert_eq!(window.status(), WindowStatus::Handshaking);
    window.code_passed(second, T0 + 3);
    assert_eq!(window.status(), WindowStatus::AwaitingPerson);
}

#[test]
fn keepalives_are_due_every_ten_seconds_while_waiting_for_a_person() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_passed(id, T0);

    assert!(!window.keepalive_due(T0 + 9 * S));
    assert!(window.keepalive_due(T0 + 10 * S));
    window.keepalive_sent(T0 + 10 * S);
    assert!(!window.keepalive_due(T0 + 15 * S));
    window.person_agreed(T0 + 16 * S);
    assert!(
        !window.keepalive_due(T0 + 40 * S),
        "the exchange sends data instead"
    );
}

#[test]
fn a_guess_counts_when_it_arrives_even_if_its_result_never_comes() {
    let mut window = open();
    for attempt in 1..CODE_ATTEMPTS {
        let id = handle(&mut window, T0 + u64::from(attempt));
        window.code_started(id);
        window.code_started(id);
        assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS - attempt, "once");
        assert_eq!(window.dropped(id), None);
    }
    let last = handle(&mut window, T0 + 10 * S);
    window.code_started(last);

    assert_eq!(
        window.tick(T0 + 10 * S + HANDSHAKE_MS),
        Some(CloseReason::CodeLocked),
        "the last guess timed out before its result"
    );
    assert_eq!(window.accept(T0 + 11 * S + HANDSHAKE_MS), Accept::Closed);
}

#[test]
fn a_right_guess_is_not_counted_as_wrong() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_started(id);

    window.code_passed(id, T0 + S);

    assert_eq!(window.status(), WindowStatus::AwaitingPerson);
    assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS);
}

#[test]
fn a_reported_wrong_code_after_its_start_counts_once() {
    let mut window = open();
    let id = handle(&mut window, T0);
    window.code_started(id);

    assert_eq!(window.code_failed(id), None);

    assert_eq!(window.code_attempts_left(), CODE_ATTEMPTS - 1);
    assert_eq!(window.status(), WindowStatus::Waiting);
}
