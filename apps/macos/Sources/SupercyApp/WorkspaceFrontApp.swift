import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// The front application from the workspace.
final class WorkspaceFrontApp: FrontAppProviding {
    func frontApp() -> SourceApp? {
        guard let app = NSWorkspace.shared.frontmostApplication, let id = app.bundleIdentifier else { return nil }
        return SourceApp(bundleId: id, name: app.localizedName ?? id)
    }
}
