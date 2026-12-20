import AppKit
import UserNotifications

/// User notifications about sync: a device joined the group (T9) or was paused. Permission is
/// asked only once sync is switched on; without it nothing is shown (the devices page still
/// lists every device).
final class SyncNotifications: NSObject, UNUserNotificationCenterDelegate {
    private static let category = "sync.devices"
    private static let openAction = "sync.openDevices"
    private var askedPermission = false
    /// Opens the devices page (the notification or its action was clicked).
    var onOpenDevices: (() -> Void)?

    private var center: UNUserNotificationCenter { UNUserNotificationCenter.current() }

    /// Becomes the delegate so clicks reach the app. Call once at start.
    func install() {
        center.delegate = self
        let open = UNNotificationAction(identifier: Self.openAction, title: L10n.text(.openDevices), options: [.foreground])
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Self.category, actions: [open], intentIdentifiers: [], options: []),
        ])
    }

    /// Asks for permission the first time (macOS shows the question only once).
    func requestPermission() {
        guard !askedPermission else { return }
        askedPermission = true
        center.requestAuthorization(options: [.alert, .sound]) { granted, error in
            if let error { NSLog("Supercy: notifications unavailable: %@", error.localizedDescription) }
            if !granted { NSLog("Supercy: notifications not allowed; new devices show only in Settings") }
        }
    }

    func show(_ notice: SyncNotice) {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        if notice.opensDevices { content.categoryIdentifier = Self.category }
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        center.add(request) { error in
            if let error { NSLog("Supercy: a notification could not be shown: %@", error.localizedDescription) }
        }
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .list, .sound])
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                withCompletionHandler completionHandler: @escaping () -> Void) {
        let opens = response.notification.request.content.categoryIdentifier == Self.category
            && response.actionIdentifier != UNNotificationDismissActionIdentifier
        DispatchQueue.main.async { [weak self] in
            if opens { self?.onOpenDevices?() }
            completionHandler()
        }
    }
}
