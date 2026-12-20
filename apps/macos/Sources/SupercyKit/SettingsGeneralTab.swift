import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// General: start at login, shortcuts, pasting, the panel and language.
struct GeneralTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Toggle(L10n.text(.launchAtLogin), isOn: $model.launchAtLogin)
            ShortcutField(title: L10n.text(.historyShortcut), text: binding(model, \.historyShortcut))
            ShortcutField(title: L10n.text(.captureShortcut), text: binding(model, \.captureShortcut))
            Toggle(L10n.text(.pasteAutomatically), isOn: binding(model, \.pasteAutomatically))
            Toggle(L10n.text(.pastePlainByDefault), isOn: binding(model, \.pastePlainByDefault))
            Picker(L10n.text(.popupPosition), selection: binding(model, \.popupPosition)) {
                Text(L10n.text(.popupCursor)).tag(PopupPosition.cursor)
                Text(L10n.text(.popupMenuIcon)).tag(PopupPosition.menuIcon)
                Text(L10n.text(.popupCenter)).tag(PopupPosition.screenCenter)
                Text(L10n.text(.popupLast)).tag(PopupPosition.lastPosition)
            }
            Picker(L10n.text(.searchMode), selection: binding(model, \.searchMode)) {
                Text(L10n.text(.searchFuzzy)).tag(SearchMode.fuzzy)
                Text(L10n.text(.searchExact)).tag(SearchMode.exact)
                Text(L10n.text(.searchRegex)).tag(SearchMode.regex)
                Text(L10n.text(.searchMixed)).tag(SearchMode.mixed)
            }
            Picker(L10n.text(.sortOrder), selection: binding(model, \.sort)) {
                Text(L10n.text(.sortLastUsed)).tag(SortOrder.lastUsed)
                Text(L10n.text(.sortFirstCopied)).tag(SortOrder.firstCopied)
                Text(L10n.text(.sortCopyCount)).tag(SortOrder.copyCount)
            }
            Picker(L10n.text(.pinPosition), selection: binding(model, \.pinPosition)) {
                Text(L10n.text(.pinTop)).tag(PinPosition.top)
                Text(L10n.text(.pinBottom)).tag(PinPosition.bottom)
            }
            Picker(L10n.text(.captureDefault), selection: binding(model, \.captureDefault)) {
                Text(L10n.text(.copy)).tag(CaptureDefault.copy)
                Text(L10n.text(.annotate).replacingOccurrences(of: "…", with: "")).tag(CaptureDefault.annotate)
                Text(L10n.text(.pinToScreen)).tag(CaptureDefault.pin)
            }
            Toggle(L10n.text(.hideDesktopIcons), isOn: binding(model, \.hideDesktopIcons))
            Toggle(L10n.text(.restorePins), isOn: binding(model, \.restorePins))
                .help(L10n.text(.restorePinsNote))
            Picker(L10n.text(.language), selection: binding(model, \.language)) {
                Text(L10n.text(.languageSystem)).tag(Language.system)
                Text(L10n.text(.languageChinese)).tag(Language.simplifiedChinese)
                Text(L10n.text(.languageEnglish)).tag(Language.english)
            }
        }
    }
}
