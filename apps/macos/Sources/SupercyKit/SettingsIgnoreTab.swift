import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Ignore: apps, types and patterns that are never recorded.
struct IgnoreTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                ListEditor(model: model, title: L10n.text(.ignoredApps), keyPath: \.ignoredApps, placeholder: "com.example.app")
                Toggle(L10n.text(.allowListMode), isOn: binding(model, \.allowListMode))
                if model.settings.allowListMode {
                    ListEditor(model: model, title: L10n.text(.allowedApps), keyPath: \.allowedApps, placeholder: "com.example.app")
                }
                ListEditor(model: model, title: L10n.text(.ignoredTypes), keyPath: \.ignoredTypes, placeholder: "com.example.type")
                ListEditor(
                    model: model,
                    title: L10n.text(.ignorePatterns),
                    keyPath: \.ignorePatterns,
                    placeholder: "^otp:",
                    validate: model.patternProblem
                )
            }
            .padding(4)
        }
    }
}

/// An editable list of strings with add and remove.
private struct ListEditor: View {
    @ObservedObject var model: SettingsModel
    let title: String
    let keyPath: WritableKeyPath<Settings, [String]>
    let placeholder: String
    var validate: ((String) -> String?)?
    @State private var draft = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.headline)
            ForEach(model.settings[keyPath: keyPath], id: \.self) { entry in
                HStack {
                    Text(entry).font(.body.monospaced())
                    Spacer()
                    Button(L10n.text(.remove)) { model.remove(entry, from: keyPath) }
                }
            }
            HStack {
                TextField(placeholder, text: $draft).textFieldStyle(.roundedBorder)
                Button(L10n.text(.add)) {
                    model.add(draft, to: keyPath)
                    draft = ""
                }
                .disabled(draft.isEmpty || problem != nil)
            }
            if problem != nil {
                Text(L10n.text(.invalidPattern)).font(.caption).foregroundStyle(.red)
            }
        }
    }

    private var problem: String? {
        draft.isEmpty ? nil : validate?(draft)
    }
}
