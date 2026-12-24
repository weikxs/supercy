//! One pairing as the pairing window shows it: adding a device (this computer opens a window and shows
//! its code) or joining one (this computer types the other's code), through the core's events to the
//! check code and the result.

use cy_ffi::{DevicePlatform, PairingCloseReason, PairingEvent, PairingInvite, PairingWindowInfo};

use super::devices::platform_name;
use super::fill;
use super::when::{countdown, countdown_seconds};
use crate::strings::SyncStrings;

/// Which side of the pairing this computer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// This computer opens a window and shows its code.
    Add,
    /// This computer joins another device's window.
    Join,
}

/// Where the pairing stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Before it starts: the name can be changed (and the code typed, when joining).
    Ready,
    /// The window is open (adding): the code and the QR code are shown until it closes.
    Open {
        /// The one-time code.
        code: String,
        /// The window's code, to choose on the other device when several windows answer.
        window_label: String,
        /// This computer's short fingerprint.
        short_fingerprint: String,
        /// When the window closes.
        expires_at_ms: u64,
    },
    /// Looking for the other device's window and checking the code (joining).
    Looking,
    /// Several windows answered the typed code: one is to be chosen.
    Choosing(Vec<PairingWindowInfo>),
    /// The check code is shown: do both screens show the same?
    Confirming {
        /// The other device's name.
        peer: String,
        /// Its platform.
        platform: DevicePlatform,
        /// Its full fingerprint.
        fingerprint: String,
        /// This computer's full fingerprint.
        own_fingerprint: String,
        /// The six-digit check code.
        check_code: String,
    },
    /// Answered; waiting for the other device.
    Answered,
    /// Paired with the named device.
    Paired(String),
    /// Ended without a new device.
    Closed(PairingCloseReason),
}

/// The last thing that happened while the window waits (adding).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    /// A device connected.
    PeerConnected,
    /// A device tried a wrong code.
    WrongCode,
}

/// What the window offers now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "one flag per control")]
pub struct Controls {
    /// The name (and code) fields can be changed, and the pairing started.
    pub can_start: bool,
    /// The list of windows found is shown.
    pub choosing: bool,
    /// "They match" and "They don't match" are offered.
    pub can_answer: bool,
    /// Cancelling stops a pairing in progress (otherwise the button closes the window).
    pub can_cancel: bool,
}

/// One pairing, from the window opening until it closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    role: Role,
    stage: Stage,
    happened: Option<Happened>,
    /// Another device was refused while this window was busy (adding); warned about until a new
    /// window opens.
    other_refused: bool,
}

impl Pairing {
    /// A pairing on `role`'s side, not started yet.
    #[must_use]
    pub fn new(role: Role) -> Self {
        Self {
            role,
            stage: Stage::Ready,
            happened: None,
            other_refused: false,
        }
    }

    /// Which side this computer is.
    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }

    /// Where it stands.
    #[must_use]
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// The window opened with `invite` (adding).
    pub fn opened(&mut self, invite: &PairingInvite) {
        self.happened = None;
        self.other_refused = false;
        self.stage = Stage::Open {
            code: invite.code.clone(),
            window_label: invite.window_label.clone(),
            short_fingerprint: invite.short_fingerprint.clone(),
            expires_at_ms: invite.expires_at_ms,
        };
    }

    /// Joining started.
    pub fn joining(&mut self) {
        self.happened = None;
        self.stage = Stage::Looking;
    }

    /// The check code was answered.
    pub fn answered(&mut self) {
        if matches!(self.stage, Stage::Confirming { .. }) {
            self.stage = Stage::Answered;
        }
    }

    /// Starting failed or was refused: back to the start.
    pub fn failed(&mut self) {
        self.stage = Stage::Ready;
    }

    /// The next step the core reported.
    pub fn event(&mut self, event: PairingEvent) {
        match event {
            PairingEvent::PeerConnected => self.happened = Some(Happened::PeerConnected),
            PairingEvent::WrongCode => self.happened = Some(Happened::WrongCode),
            PairingEvent::OtherDeviceRefused => self.other_refused = true,
            PairingEvent::ConfirmFingerprint {
                peer_name,
                peer_platform,
                fingerprint,
                own_fingerprint,
                check_code,
            } => {
                self.stage = Stage::Confirming {
                    peer: peer_name,
                    platform: peer_platform,
                    fingerprint,
                    own_fingerprint,
                    check_code,
                };
            }
            PairingEvent::ChooseWindow { windows } => self.stage = Stage::Choosing(windows),
            PairingEvent::Paired { device } => {
                self.stage = Stage::Paired(device.name.unwrap_or(device.short_fingerprint));
            }
            // The list of windows stays to choose from; the join that found them has ended.
            PairingEvent::Closed {
                reason: PairingCloseReason::SeveralWindows,
            } if matches!(self.stage, Stage::Choosing(_)) => {}
            PairingEvent::Closed { reason } => self.stage = Stage::Closed(reason),
        }
    }

    /// Whether a pairing is running in the core (so closing the window cancels it).
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(
            self.stage,
            Stage::Open { .. } | Stage::Looking | Stage::Confirming { .. } | Stage::Answered
        )
    }

    /// What the window offers now.
    #[must_use]
    pub fn controls(&self) -> Controls {
        Controls {
            can_start: matches!(
                self.stage,
                Stage::Ready | Stage::Closed(_) | Stage::Choosing(_)
            ),
            choosing: matches!(self.stage, Stage::Choosing(_)),
            can_answer: matches!(self.stage, Stage::Confirming { .. }),
            can_cancel: self.is_running(),
        }
    }

    /// The window's status text at `now_ms`, with the warning about a refused device once one
    /// was.
    #[must_use]
    pub fn status(&self, now_ms: u64, strings: &SyncStrings) -> String {
        let text = self.stage_text(now_ms, strings);
        if !self.other_refused {
            return text;
        }
        if text.is_empty() {
            return strings.other_refused.to_owned();
        }
        format!("{text}\n{}", strings.other_refused)
    }

    fn stage_text(&self, now_ms: u64, strings: &SyncStrings) -> String {
        match &self.stage {
            Stage::Ready => match self.role {
                Role::Add => strings.add_hint.to_owned(),
                Role::Join => String::new(),
            },
            Stage::Open {
                code,
                window_label,
                short_fingerprint,
                expires_at_ms,
            } => {
                let mut lines = vec![
                    fill(strings.code, &[&group_digits(code, 4)]),
                    fill(strings.window_code, &[window_label]),
                    fill(strings.this_fingerprint, &[short_fingerprint]),
                    fill(strings.closes_in, &[&countdown(*expires_at_ms, now_ms)]),
                    strings.add_hint.to_owned(),
                ];
                match self.happened {
                    Some(Happened::PeerConnected) => lines.push(strings.peer_connected.to_owned()),
                    Some(Happened::WrongCode) => lines.push(strings.wrong_code_tried.to_owned()),
                    None => {}
                }
                lines.join("\n")
            }
            Stage::Looking => strings.looking.to_owned(),
            Stage::Choosing(_) => strings.choose_window.to_owned(),
            Stage::Confirming {
                peer,
                platform,
                fingerprint,
                own_fingerprint,
                check_code,
            } => fill(
                strings.check,
                &[
                    peer,
                    platform_name(*platform, strings),
                    own_fingerprint,
                    peer,
                    fingerprint,
                    &group_digits(check_code, 3),
                ],
            ),
            Stage::Answered => strings.waiting_other.to_owned(),
            Stage::Paired(name) => fill(strings.paired, &[name]),
            Stage::Closed(reason) => close_text(*reason, strings).to_owned(),
        }
    }

    /// The windows to choose from, as list lines.
    #[must_use]
    pub fn window_rows(&self, strings: &SyncStrings) -> Vec<String> {
        match &self.stage {
            Stage::Choosing(windows) => windows
                .iter()
                .map(|window| {
                    fill(
                        strings.window_entry,
                        &[&window.label, &countdown_seconds(window.remaining_seconds)],
                    )
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The label of the window at `row` of the list, as `join_pairing` takes it.
    #[must_use]
    pub fn chosen_window(&self, row: usize) -> Option<String> {
        match &self.stage {
            Stage::Choosing(windows) => windows.get(row).map(|window| window.label.clone()),
            _ => None,
        }
    }
}

/// Why a pairing ended, in words.
#[must_use]
pub fn close_text(reason: PairingCloseReason, strings: &SyncStrings) -> &'static str {
    match reason {
        PairingCloseReason::Expired => strings.closed_expired,
        PairingCloseReason::TooManyWrongCodes => strings.closed_too_many_wrong,
        PairingCloseReason::WrongCode => strings.closed_wrong_code,
        PairingCloseReason::FingerprintMismatch => strings.closed_mismatch,
        PairingCloseReason::ConfirmTimeout => strings.closed_confirm_timeout,
        PairingCloseReason::Timeout => strings.closed_timeout,
        PairingCloseReason::Busy => strings.closed_busy,
        PairingCloseReason::Unreachable => strings.closed_unreachable,
        PairingCloseReason::SeveralWindows => strings.closed_several,
        PairingCloseReason::DeviceRemoved => strings.closed_removed,
        PairingCloseReason::AlreadyMember => strings.closed_already_member,
        PairingCloseReason::GroupFull => strings.closed_group_full,
        PairingCloseReason::VersionMismatch => strings.closed_version,
        PairingCloseReason::WrongDevice => strings.closed_wrong_device,
        PairingCloseReason::Cancelled => strings.closed_cancelled,
        PairingCloseReason::Failed => strings.closed_failed,
    }
}

/// `digits` in groups of `size` separated by spaces, easier to read aloud ("1234 5678").
#[must_use]
pub fn group_digits(digits: &str, size: usize) -> String {
    let chars: Vec<char> = digits.chars().collect();
    chars
        .chunks(size.max(1))
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Strings;
    use crate::sync::devices::tests::device;
    use cy_ffi::Language;

    const NOW: u64 = 1_900_000_000_000;

    fn english() -> &'static SyncStrings {
        &Strings::for_language(Language::English, false).sync
    }

    fn invite() -> PairingInvite {
        PairingInvite {
            qr_text: "supercy-pair:demo".into(),
            code: "12345678".into(),
            window_label: "K7QD".into(),
            short_fingerprint: "1A2B".into(),
            expires_at_ms: NOW + 120_000,
        }
    }

    #[test]
    fn adding_shows_the_code_events_the_check_and_the_result() {
        let strings = english();
        let mut pairing = Pairing::new(Role::Add);
        assert_eq!(pairing.role(), Role::Add);
        assert_eq!(pairing.status(NOW, strings), strings.add_hint);
        assert!(pairing.controls().can_start && !pairing.is_running());
        pairing.opened(&invite());
        assert!(pairing.is_running() && !pairing.controls().can_start);
        let status = pairing.status(NOW + 1_000, strings);
        assert!(status.starts_with(
            "Code: 1234 5678\nWindow code: K7QD\nThis computer: 1A2B\nCloses in 1:59\n"
        ));
        pairing.event(PairingEvent::PeerConnected);
        assert!(
            pairing
                .status(NOW, strings)
                .ends_with(strings.peer_connected)
        );
        pairing.event(PairingEvent::WrongCode);
        assert!(
            pairing
                .status(NOW, strings)
                .ends_with(strings.wrong_code_tried)
        );
        pairing.event(PairingEvent::ConfirmFingerprint {
            peer_name: "Demo Laptop".into(),
            peer_platform: DevicePlatform::MacOs,
            fingerprint: "1A2B-0000".into(),
            own_fingerprint: "C3D4-1111".into(),
            check_code: "123456".into(),
        });
        assert!(pairing.controls().can_answer);
        assert_eq!(
            pairing.status(NOW, strings),
            "Pairing with Demo Laptop (macOS).\nThis device: C3D4-1111\nDemo Laptop: 1A2B-0000\nCheck code: 123 456\nCheck that the other screen shows the same check code and the same two fingerprints."
        );
        pairing.answered();
        assert_eq!(pairing.stage(), &Stage::Answered);
        assert_eq!(pairing.status(NOW, strings), strings.waiting_other);
        pairing.event(PairingEvent::Paired {
            device: device(Some("Demo Laptop"), "C3D4"),
        });
        assert_eq!(pairing.status(NOW, strings), "Paired with Demo Laptop.");
        assert!(!pairing.is_running() && !pairing.controls().can_cancel);
    }

    #[test]
    fn an_unnamed_peer_is_named_by_its_fingerprint() {
        let mut pairing = Pairing::new(Role::Join);
        pairing.event(PairingEvent::Paired {
            device: device(None, "C3D4"),
        });
        assert_eq!(pairing.stage(), &Stage::Paired("C3D4".into()));
    }

    #[test]
    fn joining_can_choose_among_several_windows_and_try_again() {
        let strings = english();
        let mut pairing = Pairing::new(Role::Join);
        assert_eq!(pairing.status(NOW, strings), "");
        pairing.joining();
        assert_eq!(pairing.status(NOW, strings), strings.looking);
        pairing.event(PairingEvent::ChooseWindow {
            windows: vec![
                PairingWindowInfo {
                    label: "K7QD".into(),
                    remaining_seconds: 95,
                },
                PairingWindowInfo {
                    label: "M2XP".into(),
                    remaining_seconds: 30,
                },
            ],
        });
        pairing.event(PairingEvent::Closed {
            reason: PairingCloseReason::SeveralWindows,
        });
        let controls = pairing.controls();
        assert!(controls.choosing && controls.can_start && !controls.can_cancel);
        assert_eq!(pairing.status(NOW, strings), strings.choose_window);
        assert_eq!(
            pairing.window_rows(strings),
            [
                "Window K7QD · closes in 1:35",
                "Window M2XP · closes in 0:30"
            ]
        );
        assert_eq!(pairing.chosen_window(1), Some("M2XP".into()));
        assert_eq!(pairing.chosen_window(2), None);
        pairing.joining();
        assert!(pairing.window_rows(strings).is_empty());
        assert_eq!(pairing.chosen_window(0), None);
        pairing.event(PairingEvent::Closed {
            reason: PairingCloseReason::WrongCode,
        });
        assert_eq!(pairing.status(NOW, strings), strings.closed_wrong_code);
        assert!(pairing.controls().can_start);
        pairing.failed();
        assert_eq!(pairing.stage(), &Stage::Ready);
    }

    #[test]
    fn a_refused_device_is_warned_about_until_a_new_window_opens() {
        let strings = english();
        let mut pairing = Pairing::new(Role::Add);
        pairing.opened(&invite());
        pairing.event(PairingEvent::OtherDeviceRefused);
        assert!(
            pairing
                .status(NOW, strings)
                .ends_with(strings.other_refused)
        );
        pairing.event(PairingEvent::PeerConnected);
        assert!(
            pairing
                .status(NOW, strings)
                .ends_with(strings.other_refused)
        );
        pairing.event(PairingEvent::ConfirmFingerprint {
            peer_name: "Demo Laptop".into(),
            peer_platform: DevicePlatform::Windows,
            fingerprint: "1A2B-0000".into(),
            own_fingerprint: "C3D4-1111".into(),
            check_code: "123456".into(),
        });
        let status = pairing.status(NOW, strings);
        assert!(status.contains("Check code: 123 456"));
        assert!(status.ends_with(strings.other_refused));
        pairing.answered();
        assert_eq!(
            pairing.status(NOW, strings),
            format!("{}\n{}", strings.waiting_other, strings.other_refused)
        );
        pairing.opened(&invite());
        assert!(!pairing.status(NOW, strings).contains(strings.other_refused));
        let mut joining = Pairing::new(Role::Join);
        joining.event(PairingEvent::OtherDeviceRefused);
        assert_eq!(joining.status(NOW, strings), strings.other_refused);
    }

    #[test]
    fn answering_only_counts_while_the_check_is_shown() {
        let mut pairing = Pairing::new(Role::Add);
        pairing.answered();
        assert_eq!(pairing.stage(), &Stage::Ready);
    }

    #[test]
    fn every_close_reason_has_its_text() {
        let strings = english();
        let reasons = [
            PairingCloseReason::Expired,
            PairingCloseReason::TooManyWrongCodes,
            PairingCloseReason::WrongCode,
            PairingCloseReason::FingerprintMismatch,
            PairingCloseReason::ConfirmTimeout,
            PairingCloseReason::Timeout,
            PairingCloseReason::Busy,
            PairingCloseReason::Unreachable,
            PairingCloseReason::SeveralWindows,
            PairingCloseReason::DeviceRemoved,
            PairingCloseReason::AlreadyMember,
            PairingCloseReason::GroupFull,
            PairingCloseReason::VersionMismatch,
            PairingCloseReason::WrongDevice,
            PairingCloseReason::Cancelled,
            PairingCloseReason::Failed,
        ];
        let texts: std::collections::HashSet<_> = reasons
            .iter()
            .map(|reason| close_text(*reason, strings))
            .collect();
        assert_eq!(texts.len(), reasons.len());
    }

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits("12345678", 4), "1234 5678");
        assert_eq!(group_digits("123456", 3), "123 456");
        assert_eq!(group_digits("12345", 0), "1 2 3 4 5");
        assert_eq!(group_digits("", 4), "");
    }
}
