import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// About: versions and the privacy note.
struct AboutTab: View {
    var body: some View {
        VStack(spacing: 8) {
            Text(L10n.text(.appName)).font(.title)
            Text("\(L10n.text(.version)) \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "–")")
            Text("\(L10n.text(.coreVersion)) \(coreVersion())").foregroundStyle(.secondary)
            Text(L10n.text(.privacyNote)).font(.callout).multilineTextAlignment(.center).padding(.top, 8)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
