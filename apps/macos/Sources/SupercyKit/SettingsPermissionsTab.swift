import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Permissions: Accessibility and Screen Recording, and where to grant them.
struct PermissionsTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(L10n.text(.accessibility)).font(.headline)
                Spacer()
                Text(L10n.text(model.isAccessibilityTrusted ? .accessibilityGranted : .accessibilityMissing))
                    .foregroundStyle(model.isAccessibilityTrusted ? .green : .orange)
            }
            Text(L10n.text(.accessibilityExplanation)).font(.callout).fixedSize(horizontal: false, vertical: true)
            Button(L10n.text(.openSystemSettings)) { model.openAccessibilitySettings() }
            Divider().padding(.vertical, 4)
            HStack {
                Text(L10n.text(.screenRecording)).font(.headline)
                Spacer()
                Text(L10n.text(model.isScreenCaptureAllowed ? .accessibilityGranted : .accessibilityMissing))
                    .foregroundStyle(model.isScreenCaptureAllowed ? .green : .orange)
            }
            Text(L10n.text(.screenRecordingExplanation)).font(.callout).fixedSize(horizontal: false, vertical: true)
            Button(L10n.text(.openSystemSettings)) { model.openScreenCaptureSettings() }
            Spacer()
        }
        .padding(8)
    }
}
