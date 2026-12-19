import AppKit

/// FR-8.15: one request to GitHub's public release information, only when asked, and an alert
/// saying what it found.
enum UpdateAlert {
    static func check() {
        let current = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0"
        UpdateChecker(fetcher: URLSessionReleaseFetcher()).check(currentVersion: current) { result in
            let alert = NSAlert()
            switch result {
            case let .upToDate(version):
                alert.messageText = String(format: L10n.text(.upToDate), version)
            case let .available(release):
                alert.messageText = String(format: L10n.text(.updateAvailable), release.version)
                alert.informativeText = String(format: L10n.text(.updateAvailableDetail), current)
                alert.addButton(withTitle: L10n.text(.openReleasePage))
                alert.addButton(withTitle: L10n.text(.cancel))
            case .noRelease:
                alert.messageText = L10n.text(.noReleaseYet)
            case .failed:
                alert.messageText = L10n.text(.updateCheckFailed)
            }
            NSApp.activate(ignoringOtherApps: true)
            if alert.runModal() == .alertFirstButtonReturn, case let .available(release) = result {
                NSWorkspace.shared.open(release.page)
            }
        }
    }
}
