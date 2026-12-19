import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

/// Login item and Accessibility status for the settings screen.
final class MacSystemIntegration: SystemIntegration {
    var launchAtLogin: Bool {
        get { SMAppService.mainApp.status == .enabled }
        set {
            do {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            } catch {
                NSLog("Supercy: login item change failed: %@", error.localizedDescription)
            }
        }
    }

    var isAccessibilityTrusted: Bool { AXIsProcessTrusted() }

    func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    var isScreenCaptureAllowed: Bool { ScreenCapturePermission.isAllowed }

    func openScreenCaptureSettings() { ScreenCapturePermission.openSettings() }
}
