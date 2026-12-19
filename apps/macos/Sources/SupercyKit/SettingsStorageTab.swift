import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Storage: what is recorded, how much is kept, and pinned items in and out.
struct StorageTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Stepper(value: binding(model, \.maxItems), in: 50...10_000, step: 50) {
                Text("\(L10n.text(.maxItems)): \(model.settings.maxItems)")
            }
            Toggle(L10n.text(.recordText), isOn: binding(model, \.recordText))
            Toggle(L10n.text(.recordImages), isOn: binding(model, \.recordImages))
            Toggle(L10n.text(.recordFiles), isOn: binding(model, \.recordFiles))
            Toggle(L10n.text(.detectSensitive), isOn: binding(model, \.detectSensitive))
            Stepper(value: minutes, in: 1...1_440) {
                Text("\(model.settings.sensitiveTtlMs / 60_000) \(L10n.text(.sensitiveMinutes))")
            }
            .disabled(!model.settings.detectSensitive)
            Toggle(L10n.text(.clearOnQuit), isOn: binding(model, \.clearOnQuit))
            Stepper(value: binding(model, \.pollIntervalMs), in: 100...2_000, step: 100) {
                Text("\(L10n.text(.pollInterval)): \(model.settings.pollIntervalMs)")
            }
            Section(L10n.text(.pinnedItems)) {
                HStack {
                    Button(L10n.text(.exportPins), action: exportPins)
                    Button(L10n.text(.importPins), action: importPins)
                    if let status = model.pinsStatus {
                        Text(status).foregroundStyle(.secondary)
                    }
                }
                Text(L10n.text(.exportPinsNote)).font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func exportPins() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Supercy Pins.json"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        model.exportPins(to: url)
    }

    private func importPins() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        model.importPins(from: url)
    }

    private var minutes: Binding<UInt64> {
        Binding(
            get: { max(1, model.settings.sensitiveTtlMs / 60_000) },
            set: { value in model.update { $0.sensitiveTtlMs = value * 60_000 } }
        )
    }
}
