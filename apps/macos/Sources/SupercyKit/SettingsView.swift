import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// The settings window's tabs.
public enum SettingsTab: String {
    case general, storage, ignore, appearance, permissions, devices, about

    /// The tab named by `--settings-tab <name>` in `arguments`, or General.
    public static func from(arguments: [String]) -> SettingsTab {
        guard let index = arguments.firstIndex(of: "--settings-tab"), index + 1 < arguments.count else { return .general }
        return SettingsTab(rawValue: arguments[index + 1]) ?? .general
    }
}

/// The settings window: General, Storage, Ignore, Appearance, Permissions, Devices (when sync is
/// available), About.
public struct SettingsView: View {
    @ObservedObject var model: SettingsModel
    let devices: DevicesViewModel?
    @State private var tab: SettingsTab

    public init(model: SettingsModel, devices: DevicesViewModel? = nil, tab: SettingsTab = .general) {
        self.model = model
        self.devices = devices
        _tab = State(initialValue: devices == nil && tab == .devices ? .general : tab)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TabView(selection: $tab) {
                GeneralTab(model: model).tabItem { Text(L10n.text(.tabGeneral)) }.tag(SettingsTab.general)
                StorageTab(model: model).tabItem { Text(L10n.text(.tabStorage)) }.tag(SettingsTab.storage)
                IgnoreTab(model: model).tabItem { Text(L10n.text(.tabIgnore)) }.tag(SettingsTab.ignore)
                AppearanceTab(model: model).tabItem { Text(L10n.text(.tabAppearance)) }.tag(SettingsTab.appearance)
                PermissionsTab(model: model).tabItem { Text(L10n.text(.tabPermissions)) }.tag(SettingsTab.permissions)
                if let devices {
                    DevicesTab(model: model, devices: devices).tabItem { Text(L10n.text(.tabDevices)) }
                        .tag(SettingsTab.devices)
                }
                AboutTab().tabItem { Text(L10n.text(.tabAbout)) }.tag(SettingsTab.about)
            }
            if let error = model.error {
                Text(error).foregroundStyle(.red).font(.caption).padding(8)
            }
        }
        .padding(12)
        .frame(width: 560, height: 560)
    }
}

/// A binding that saves through the model on every change.
func binding<Value>(_ model: SettingsModel, _ keyPath: WritableKeyPath<Settings, Value>) -> Binding<Value> {
    Binding(get: { model.settings[keyPath: keyPath] }, set: { value in model.update { $0[keyPath: keyPath] = value } })
}
