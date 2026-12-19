import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Appearance: the menu bar icon and how rows are shown.
struct AppearanceTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Toggle(L10n.text(.showMenuIcon), isOn: binding(model, \.showMenuIcon))
            Picker(L10n.text(.menuIcon), selection: binding(model, \.menuIcon)) {
                Text(L10n.text(.iconSupercy)).tag(MenuIcon.clipboard)
                Text(L10n.text(.iconPaperclip)).tag(MenuIcon.paperclip)
                Text(L10n.text(.iconScissors)).tag(MenuIcon.scissors)
                Text(L10n.text(.iconStack)).tag(MenuIcon.stack)
            }
            .disabled(!model.settings.showMenuIcon)
            Toggle(L10n.text(.showRecentInMenuBar), isOn: binding(model, \.showRecentInMenuBar))
            Toggle(L10n.text(.showSpecialChars), isOn: binding(model, \.showSpecialChars))
            Stepper(value: binding(model, \.visibleItems), in: 5...100) {
                Text("\(L10n.text(.visibleItems)): \(model.settings.visibleItems)")
            }
            Stepper(value: binding(model, \.imagePreviewHeight), in: 16...400, step: 8) {
                Text("\(L10n.text(.imagePreviewHeight)): \(model.settings.imagePreviewHeight)")
            }
            Stepper(value: binding(model, \.titleLength), in: 20...300, step: 10) {
                Text("\(L10n.text(.titleLength)): \(model.settings.titleLength)")
            }
        }
    }
}
