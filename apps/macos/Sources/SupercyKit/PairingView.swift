import SwiftUI

/// The pairing window: shows this device's code and QR code (Add a Device), or takes the other
/// device's code (Join a Device); then the check code both screens show, and the result.
struct PairingView: View {
    @ObservedObject var model: DevicesViewModel
    @State private var code = ""

    private var state: PairingState { model.pairing }
    private var isFinished: Bool { state.phase == .paired || state.phase == .closed }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L10n.text(state.role == .opening ? .pairingAddTitle : .pairingJoinTitle)).font(.title3.weight(.semibold))
            content
            if let error = model.error {
                Text(error).foregroundStyle(.red).font(.caption).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button(L10n.text(isFinished ? .done : .cancel)) { model.closePairing() }
                    .keyboardShortcut(isFinished ? KeyboardShortcut.defaultAction : KeyboardShortcut.cancelAction)
            }
        }
        .padding(20)
        .frame(width: 440)
    }

    @ViewBuilder private var content: some View {
        switch state.phase {
        case .idle:
            joinForm
        case .waiting:
            if state.role == .opening {
                inviteView
            } else {
                progress(.pairingConnecting)
            }
        case .confirm:
            checkView
        case .answered:
            progress(.pairingWaitingOther)
            if state.role == .opening { refusedWarning }
        case .choose:
            chooseView
        case .paired:
            pairedView
        case .closed:
            Text(L10n.text(.pairingEnded)).font(.headline)
            Text(SyncFormat.closeReason(state.closeReason ?? .failed)).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func progress(_ key: L10nKey) -> some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(L10n.text(key))
        }
    }

    // MARK: Opening side

    @ViewBuilder private var inviteView: some View {
        if let invite = state.invite {
            HStack(alignment: .top, spacing: 16) {
                if let image = QRCode.image(for: invite.qrText) {
                    Image(image, scale: 2, label: Text(L10n.text(.qrCode)))
                        .interpolation(.none)
                        .resizable()
                        .frame(width: 160, height: 160)
                        // The quiet zone scanners need, also in dark mode.
                        .padding(10)
                        .background(Color.white)
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text(L10n.text(.pairingShowCode)).fixedSize(horizontal: false, vertical: true)
                    Text(L10n.text(.pairingCode)).font(.caption).foregroundStyle(.secondary)
                    Text(SyncFormat.code(invite.code))
                        .font(.system(size: 28, weight: .semibold, design: .monospaced))
                        .textSelection(.enabled)
                        .accessibilityLabel("\(L10n.text(.pairingCode)) \(invite.code)")
                    Text(L10n.text(.pairingWindowCode)).font(.caption).foregroundStyle(.secondary)
                    Text(invite.windowLabel)
                        .font(.system(size: 20, weight: .semibold, design: .monospaced))
                        .textSelection(.enabled)
                        .accessibilityLabel("\(L10n.text(.pairingWindowCode)) \(invite.windowLabel)")
                    TimelineView(.periodic(from: .now, by: 1)) { _ in
                        Text(String(format: L10n.text(.pairingClosesIn),
                                    SyncFormat.countdown(untilMs: invite.expiresAtMs, nowMs: model.nowMs())))
                            .foregroundStyle(.secondary)
                    }
                    if state.peerConnected {
                        Text(L10n.text(.pairingPeerConnected))
                    }
                    if state.wrongCodes > 0 {
                        Text(String(format: L10n.text(.pairingWrongCodes), state.wrongCodes)).foregroundStyle(.orange)
                    }
                }
            }
            refusedWarning
        } else {
            progress(.pairingConnecting)
        }
    }

    // MARK: Joining side

    private var joinForm: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField(L10n.text(.deviceName), text: $model.deviceName)
                .accessibilityLabel(L10n.text(.deviceName))
            TextField(L10n.text(.pairingCodeField), text: $code)
                .accessibilityLabel(L10n.text(.pairingCodeField))
                .onSubmit { model.join(code: code) }
            Button(L10n.text(.join)) { model.join(code: code) }
                .disabled(code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private var chooseView: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L10n.text(.pairingChoose)).fixedSize(horizontal: false, vertical: true)
            ForEach(state.windows) { window in
                Button(window.label) { model.choose(window) }
                    .font(.body.monospaced())
            }
        }
    }

    // MARK: Both sides

    @ViewBuilder private var checkView: some View {
        if let peer = state.peer {
            Text(L10n.text(.pairingCheckTitle)).font(.headline)
            Text("\(peer.name) · \(SyncFormat.platform(peer.platform))").font(.body.weight(.semibold))
            Text(L10n.text(.pairingCheckCode)).font(.caption).foregroundStyle(.secondary)
            Text(peer.checkCode)
                .font(.system(size: 32, weight: .bold, design: .monospaced))
                .accessibilityLabel("\(L10n.text(.pairingCheckCode)) \(peer.checkCode)")
            Text(L10n.text(.fingerprint)).font(.caption).foregroundStyle(.secondary)
            Text("\(L10n.text(.thisDevice)): \(peer.ownFingerprint)")
                .font(.caption.monospaced()).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text("\(peer.name): \(peer.fingerprint)")
                .font(.caption.monospaced()).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text(L10n.text(.pairingCheckNote)).font(.caption).fixedSize(horizontal: false, vertical: true)
            if state.role == .opening { refusedWarning }
            HStack {
                Button(L10n.text(.theyDontMatch)) { model.answer(matches: false) }
                Button(L10n.text(.theyMatch)) { model.answer(matches: true) }
            }
        }
    }

    /// Stays while the pairing runs once another device was refused (opening side).
    @ViewBuilder private var refusedWarning: some View {
        if state.otherDeviceRefused {
            Text(L10n.text(.pairingOtherRefused))
                .foregroundStyle(.orange)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var pairedView: some View {
        if let device = state.paired {
            Text(String(format: L10n.text(.pairingPaired), SyncFormat.title(of: device))).font(.headline)
            Text(L10n.text(.pairingPairedNote)).fixedSize(horizontal: false, vertical: true)
        }
    }
}
