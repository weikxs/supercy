import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// The settings window: General, Storage, Ignore, Appearance, Permissions, About.
public struct SettingsView: View {
    @ObservedObject var model: SettingsModel

    public init(model: SettingsModel) {
        self.model = model
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TabView {
                GeneralTab(model: model).tabItem { Text(L10n.text(.tabGeneral)) }
                StorageTab(model: model).tabItem { Text(L10n.text(.tabStorage)) }
                IgnoreTab(model: model).tabItem { Text(L10n.text(.tabIgnore)) }
                AppearanceTab(model: model).tabItem { Text(L10n.text(.tabAppearance)) }
                PermissionsTab(model: model).tabItem { Text(L10n.text(.tabPermissions)) }
                AboutTab().tabItem { Text(L10n.text(.tabAbout)) }
            }
            if let error = model.error {
                Text(error).foregroundStyle(.red).font(.caption).padding(8)
            }
        }
        .padding(12)
        .frame(width: 560, height: 520)
    }
}

/// A binding that saves through the model on every change.
func binding<Value>(_ model: SettingsModel, _ keyPath: WritableKeyPath<Settings, Value>) -> Binding<Value> {
    Binding(get: { model.settings[keyPath: keyPath] }, set: { value in model.update { $0[keyPath: keyPath] = value } })
}
