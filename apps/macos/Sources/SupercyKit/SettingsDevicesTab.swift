import SwiftUI

/// Devices: sync with your own devices on the local network, the network it may use, the
/// devices of the group, pairing, items deleted elsewhere, and leaving sync.
struct DevicesTab: View {
    @ObservedObject var model: SettingsModel
    @ObservedObject var devices: DevicesViewModel
    @State private var removing: DeviceInfo?
    @State private var isLeaving = false

    var body: some View {
        Form {
            syncSection
            networkSection
            devicesSection
            if !devices.overview.hidden.isEmpty { hiddenSection }
            if devices.overview.isSetUp { leaveSection }
            if let error = devices.error {
                Text(error).foregroundStyle(.red).font(.caption)
            }
        }
        .formStyle(.grouped)
        .onAppear { devices.appeared() }
        .onDisappear { devices.disappeared() }
        .sheet(isPresented: Binding(get: { devices.isPairingShown }, set: { if !$0 { devices.closePairing() } })) {
            PairingView(model: devices)
        }
    }

    // MARK: Sync and its settings

    private var syncSection: some View {
        Section {
            Text(L10n.text(.syncIntro)).font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Toggle(L10n.text(.syncEnabled), isOn: syncSetting(\.syncEnabled))
                .disabled(!devices.overview.isSetUp && !model.settings.syncEnabled)
            Toggle(L10n.text(.syncPause), isOn: syncSetting(\.syncPaused))
                .disabled(!model.settings.syncEnabled)
            Text(stateLine).foregroundStyle(.secondary)
            if let problem = devices.overview.keyProblem {
                Label(SyncFormat.keyProblem(problem), systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Toggle(L10n.text(.syncWriteToClipboard), isOn: binding(model, \.syncWriteToClipboard))
            Text(L10n.text(.syncWriteRisk)).font(.caption).foregroundStyle(.secondary)
            Toggle(L10n.text(.syncClear), isOn: binding(model, \.syncClear))
        }
    }

    private var stateLine: String {
        let overview = devices.overview
        if overview.state == .off && !overview.otherDevices.isEmpty { return L10n.text(.syncTurnOnHint) }
        return SyncFormat.state(overview.state, connected: overview.connected)
    }

    /// A sync setting that loads the page again once saved (the core starts or stops sync).
    private func syncSetting(_ keyPath: WritableKeyPath<Settings, Bool>) -> Binding<Bool> {
        Binding(get: { model.settings[keyPath: keyPath] }, set: { value in
            model.update { $0[keyPath: keyPath] = value }
            devices.refresh()
        })
    }

    // MARK: Network

    private var networkSection: some View {
        Section(L10n.text(.currentNetwork)) {
            if let network = devices.currentNetwork {
                Text(SyncFormat.network(network))
                if network.canApprove && devices.overview.isSetUp {
                    if network.approved {
                        Button(L10n.text(.forgetNetwork)) { devices.forgetNetworks() }
                    } else {
                        Button(L10n.text(.approveNetwork)) { devices.approveNetworks() }
                    }
                }
            } else {
                Text(L10n.text(.noNetwork)).foregroundStyle(.secondary)
            }
            if devices.canForgetAllNetworks {
                Button(L10n.text(.forgetAllNetworks)) { devices.forgetAllNetworks() }
            }
        }
    }

    // MARK: Devices

    private var devicesSection: some View {
        Section(L10n.text(.devices)) {
            ForEach(devices.overview.devices) { device in
                row(device)
            }
            HStack {
                TextField(L10n.text(.deviceName), text: $devices.deviceName)
                    .accessibilityLabel(L10n.text(.deviceName))
                if devices.overview.thisDevice != nil {
                    Button(L10n.text(.rename)) { devices.renameThisDevice() }
                }
            }
            HStack {
                Button(L10n.text(.addDevice)) { devices.addDevice() }
                if !devices.overview.isSetUp {
                    Button(L10n.text(.joinDevice)) { devices.startJoining() }
                }
            }
        }
        .alert(Text(removing.map { String(format: L10n.text(.removeDeviceConfirm), SyncFormat.title(of: $0)) } ?? ""),
               isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
               presenting: removing) { device in
            Button(L10n.text(.remove), role: .destructive) { devices.remove(device) }
            Button(L10n.text(.cancel), role: .cancel) {}
        } message: { _ in
            Text(L10n.text(.removeDeviceDetail))
        }
    }

    private func row(_ device: DeviceInfo) -> some View {
        let title = SyncFormat.title(of: device)
        return HStack(alignment: .top) {
            Image(systemName: Self.symbol(device.platform)).foregroundStyle(.secondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).fontWeight(device.isThisDevice ? .semibold : .regular)
                Text("\(SyncFormat.platform(device.platform)) · \(SyncFormat.presence(of: device, nowMs: devices.nowMs()))")
                    .font(.caption).foregroundStyle(.secondary)
                Text(SyncFormat.origin(of: device, in: devices.overview.devices)).font(.caption).foregroundStyle(.secondary)
                if device.quarantined {
                    Text(L10n.text(.quarantinedNote)).font(.caption).foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let reason = device.paused {
                    Text(SyncFormat.pauseReason(reason)).font(.caption).foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer()
            if device.quarantined {
                Button(L10n.text(.confirmDevice)) { devices.confirm(device) }
                    .accessibilityLabel("\(L10n.text(.confirmDevice)) \(title)")
            }
            if device.paused != nil {
                Button(L10n.text(.resumeDevice)) { devices.resume(device) }
                    .accessibilityLabel("\(L10n.text(.resumeDevice)) \(title)")
            }
            if !device.isThisDevice {
                Button(L10n.text(.remove)) { removing = device }
                    .accessibilityLabel("\(L10n.text(.remove)) \(title)")
            }
        }
        .accessibilityElement(children: .contain)
    }

    static func symbol(_ platform: PlatformName) -> String {
        switch platform {
        case .macOS: return "laptopcomputer"
        case .windows: return "pc"
        case .iOS, .android: return "iphone"
        case .linux, .other: return "desktopcomputer"
        }
    }

    // MARK: Recently deleted and leaving

    private var hiddenSection: some View {
        Section(L10n.text(.recentlyDeleted)) {
            ForEach(devices.overview.hidden) { item in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.preview).lineLimit(1).truncationMode(.tail)
                        Text(SyncFormat.hidden(item)).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(L10n.text(.restore)) { devices.restore(item) }
                        .accessibilityLabel("\(L10n.text(.restore)) \(String(item.preview.prefix(40)))")
                }
            }
        }
    }

    private var leaveSection: some View {
        Section {
            Button(L10n.text(.leaveSync), role: .destructive) { isLeaving = true }
        }
        .alert(L10n.text(.leaveSyncConfirm), isPresented: $isLeaving) {
            Button(L10n.text(.leaveSync).replacingOccurrences(of: "…", with: ""), role: .destructive) { devices.leave() }
            Button(L10n.text(.cancel), role: .cancel) {}
        } message: {
            Text(L10n.text(.leaveSyncDetail))
        }
    }
}
