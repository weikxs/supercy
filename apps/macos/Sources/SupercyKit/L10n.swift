import Foundation

/// Every interface text in English and Simplified Chinese. A test checks both are complete.
public enum L10nKey: String, CaseIterable {
    case appName, searchPlaceholder, emptyHistory, noMatches, openHistory, pauseRecording
    case pauseFifteenMinutes, pauseOneHour, pauseUntilResumed, resumeRecording, ignoreNextCopy
    case settings, quit, clearHistory, clearAll, pin, unpin, delete, paste, pastePlain, copyOnly
    case copiedFrom, copies, firstCopied, lastUsed, size, sensitiveUntil, truncated, pinKey
    case tabGeneral, tabStorage, tabIgnore, tabAppearance, tabPermissions, tabAbout
    case launchAtLogin, historyShortcut, recordShortcut, pressShortcut, pasteAutomatically
    case pastePlainByDefault, popupPosition, popupCursor, popupMenuIcon, popupCenter, popupLast
    case language, languageSystem, languageChinese, languageEnglish, searchMode, searchFuzzy
    case searchExact, searchRegex, searchMixed, sortOrder, sortLastUsed, sortFirstCopied
    case sortCopyCount, pinPosition, pinTop, pinBottom, maxItems, recordText, recordImages
    case recordFiles, detectSensitive, sensitiveMinutes, clearOnQuit, ignoredApps, allowListMode
    case allowedApps, ignoredTypes, ignorePatterns, add, remove, invalidPattern, showMenuIcon
    case showRecentInMenuBar, showSpecialChars, visibleItems, imagePreviewHeight, pollInterval
    case accessibility, accessibilityGranted, accessibilityMissing, openSystemSettings
    case accessibilityExplanation, needsAccessibilityTitle, version, coreVersion, privacyNote
    case keyHints, paused, kindText, kindRichText, kindLink, kindImage, kindFiles, invalidRegex
    case menuIcon, iconSupercy, iconPaperclip, iconScissors, iconStack, trialMode
    case pinnedItems, exportPins, importPins, exportPinsNote, pinsExported, pinsAdded, pinsPinnedExisting
    case pinsAlreadyPinned, pinsSkipped
    case captureShortcut, captureScreen, captureDelayed, captureInSeconds, repeatLastRegion, copy, save
    case pinToScreen, cancel, closePin, closeAllPins, pinsClickThrough, actualSize, opacity
    case screenRecording, screenRecordingExplanation, needsScreenRecordingTitle, captureFailed, saveFailed
    case captureHint, colorHint, copyText, noTextFound
    case annotate, editorTitle, undo, redo, done, discardChangesTitle, discard, keepEditing, exportFailed
    case editorOpenFailed
    case toolSelect, toolRectangle, toolEllipse, toolLine, toolArrow, toolPen, toolHighlighter, toolText
    case toolStep, toolMosaic, toolBlur, toolEraser, toolCrop, color, lineWidth, textSize
    case sourceScreenshot, sourceAnnotation, keepAsNewItem, editHints
    case checkForUpdates, upToDate, updateAvailable, updateAvailableDetail, openReleasePage, noReleaseYet
    case updateCheckFailed, rotateRight, rotateLeft
    case historySource, newGroup, renameGroup, deleteGroup, groupName, deleteGroupConfirm, snippetTitle
    case addedToGroup, snippetEditHints, noSnippets, snippetKeyHints, addToGroup
    case captureDefault, restorePins, restorePinsNote, titleLength
}

/// The interface language actually used.
public enum UILanguage: Equatable {
    case english, chinese

    /// The app's localizations, in the order the bundle declares them.
    static let localizations = ["en", "zh-Hans"]

    /// The bundle localization for this language.
    public var localization: String { self == .chinese ? "zh-Hans" : "en" }

    /// Resolves the setting against the system's preferred languages the way macOS picks a
    /// bundle localization: the first preferred language Supercy has, English when none.
    /// Traditional Chinese is not Simplified Chinese, so it falls back to English.
    public static func resolve(_ setting: Language, preferred: [String] = Locale.preferredLanguages) -> UILanguage {
        switch setting {
        case .english: return .english
        case .simplifiedChinese: return .chinese
        case .system:
            let match = Bundle.preferredLocalizations(from: localizations, forPreferences: preferred).first
            return match == UILanguage.chinese.localization ? .chinese : .english
        }
    }
}

/// Looks up interface texts.
public enum L10n {
    public static var language: UILanguage = .english

    public static func text(_ key: L10nKey, _ language: UILanguage = L10n.language) -> String {
        let table = language == .chinese ? chinese : english
        return table[key] ?? english[key] ?? key.rawValue
    }

    static let english: [L10nKey: String] = [
        .appName: "Supercy", .searchPlaceholder: "Type to search", .emptyHistory: "Nothing copied yet",
        .noMatches: "No matches", .openHistory: "Open History", .pauseRecording: "Pause Recording",
        .pauseFifteenMinutes: "For 15 Minutes", .pauseOneHour: "For 1 Hour",
        .pauseUntilResumed: "Until Resumed", .resumeRecording: "Resume Recording",
        .ignoreNextCopy: "Ignore Next Copy", .settings: "Settings…", .quit: "Quit Supercy",
        .clearHistory: "Clear History (Keep Pins)", .clearAll: "Clear Everything", .pin: "Pin",
        .unpin: "Unpin", .delete: "Delete", .paste: "Paste", .pastePlain: "Paste Without Formatting",
        .copyOnly: "Copy Only", .copiedFrom: "Copied from", .copies: "Copies",
        .firstCopied: "First copied", .lastUsed: "Last used", .size: "Size",
        .sensitiveUntil: "Sensitive, deleted at", .truncated: "Cut to the size limit",
        .pinKey: "Pin key", .tabGeneral: "General", .tabStorage: "Storage", .tabIgnore: "Ignore",
        .tabAppearance: "Appearance", .tabPermissions: "Permissions", .tabAbout: "About",
        .launchAtLogin: "Open at login", .historyShortcut: "Open history",
        .recordShortcut: "Change", .pressShortcut: "Press the new shortcut…",
        .pasteAutomatically: "Paste into the front app after choosing",
        .pastePlainByDefault: "Paste without formatting by default", .popupPosition: "Open at",
        .popupCursor: "Mouse pointer", .popupMenuIcon: "Menu bar icon", .popupCenter: "Screen center",
        .popupLast: "Last position", .language: "Language", .languageSystem: "System",
        .languageChinese: "简体中文", .languageEnglish: "English", .searchMode: "Search",
        .searchFuzzy: "Fuzzy (with pinyin)", .searchExact: "Exact", .searchRegex: "Regular expression",
        .searchMixed: "Mixed", .sortOrder: "Sort by", .sortLastUsed: "Last used",
        .sortFirstCopied: "First copied", .sortCopyCount: "Number of copies", .pinPosition: "Pins",
        .pinTop: "On top", .pinBottom: "At the bottom", .maxItems: "Items kept (pins not counted)",
        .recordText: "Text", .recordImages: "Images", .recordFiles: "Files",
        .detectSensitive: "Detect sensitive content and delete it after", .sensitiveMinutes: "minutes",
        .clearOnQuit: "Clear history when quitting (keep pins)", .ignoredApps: "Ignored apps",
        .allowListMode: "Record only the apps below", .allowedApps: "Recorded apps",
        .ignoredTypes: "Ignored pasteboard types", .ignorePatterns: "Ignored text (regular expressions)",
        .add: "Add", .remove: "Remove", .invalidPattern: "Not a valid regular expression",
        .showMenuIcon: "Show menu bar icon", .showRecentInMenuBar: "Show the latest copy in the menu bar",
        .showSpecialChars: "Show spaces, tabs and line breaks", .visibleItems: "Visible rows",
        .imagePreviewHeight: "Image preview height", .pollInterval: "Check the clipboard every (ms)",
        .accessibility: "Accessibility", .accessibilityGranted: "Allowed",
        .accessibilityMissing: "Not allowed", .openSystemSettings: "Open System Settings",
        .accessibilityExplanation: "To paste into the app you were using, Supercy sends ⌘V for you. macOS asks you to allow this under Privacy & Security → Accessibility. Without it, Supercy copies the item and you paste it yourself.",
        .needsAccessibilityTitle: "Allow Supercy to paste for you?", .version: "Version",
        .coreVersion: "Core", .privacyNote: "Your history stays on this Mac, encrypted. No account, no cloud, no telemetry.",
        .keyHints: "⏎ paste · ⌥⏎ copy · ⌥⇧⏎ plain text · ⌥P pin · ⌥⌘↑↓ move pin · ⌥⌫ delete · ⌘1–9 choose · ⌃letter pinned · ⌥T pin to screen · ⌘E edit · ⌘O open link · ⇧↑↓ ⌘M merge · ⌘D add to snippets · ⌘[ ⌘] groups · ⌘⇧C copy text",
        .paused: "Recording paused", .kindText: "Text", .kindRichText: "Rich text", .kindLink: "Link",
        .kindImage: "Image", .kindFiles: "Files", .invalidRegex: "Invalid regular expression",
        .menuIcon: "Menu bar icon", .iconSupercy: "Supercy", .iconPaperclip: "Paper clip",
        .iconScissors: "Scissors", .iconStack: "Stack",
        .trialMode: "Trial: history kept in /tmp/supercy only",
        .pinnedItems: "Pinned items", .exportPins: "Export…", .importPins: "Import…",
        .exportPinsNote: "Saves the pinned items, in order and with their letters, to a file you can import on another Mac. The file is not encrypted: keep it somewhere safe.",
        .pinsExported: "Exported", .pinsAdded: "Added", .pinsPinnedExisting: "Pinned from history",
        .pinsAlreadyPinned: "Already pinned", .pinsSkipped: "Empty, skipped",
        .captureShortcut: "Take a screenshot", .captureScreen: "Capture Screen",
        .captureDelayed: "Capture After a Delay", .captureInSeconds: "In %d Seconds",
        .repeatLastRegion: "Capture the Last Region Again", .copy: "Copy", .save: "Save…",
        .pinToScreen: "Pin to Screen", .cancel: "Cancel", .closePin: "Close", .closeAllPins: "Close All Screen Pins",
        .pinsClickThrough: "Let Clicks Pass Through Screen Pins", .actualSize: "Actual Size", .opacity: "Opacity",
        .screenRecording: "Screen Recording",
        .screenRecordingExplanation: "To take screenshots, macOS asks you to allow Supercy under Privacy & Security → Screen & System Audio Recording. Supercy only looks at the screen while you take a screenshot, and screenshots stay on this Mac. The clipboard history works without it.",
        .needsScreenRecordingTitle: "Allow Supercy to take screenshots?",
        .captureFailed: "The screenshot could not be taken.", .saveFailed: "The screenshot could not be saved.",
        .captureHint: "Drag to select · click a window · Space whole screen · arrows move · Esc cancel",
        .colorHint: "C copy colour · ⇧C copy RGB",
        .copyText: "Copy Text", .noTextFound: "No text was found in the image.",
        .annotate: "Annotate…", .editorTitle: "Supercy Annotation", .undo: "Undo", .redo: "Redo", .done: "Done",
        .discardChangesTitle: "Close without copying or saving the changes?", .discard: "Discard Changes",
        .keepEditing: "Keep Editing", .exportFailed: "The image could not be exported.",
        .editorOpenFailed: "The image could not be opened for annotation.",
        .toolSelect: "Select", .toolRectangle: "Rectangle", .toolEllipse: "Ellipse", .toolLine: "Line",
        .toolArrow: "Arrow", .toolPen: "Pen", .toolHighlighter: "Highlighter", .toolText: "Text",
        .toolStep: "Numbered Step", .toolMosaic: "Mosaic", .toolBlur: "Blur", .toolEraser: "Eraser",
        .toolCrop: "Crop", .color: "Colour", .lineWidth: "Line width", .textSize: "Text size",
        .sourceScreenshot: "Supercy screenshot", .sourceAnnotation: "Supercy annotation",
        .keepAsNewItem: "Also keep the edited text as a new item",
        .editHints: "⌘⏎ paste · ⌥⌘⏎ copy · Esc back to the list",
        .checkForUpdates: "Check for Updates…", .upToDate: "Supercy %@ is the latest version.",
        .updateAvailable: "Supercy %@ is available.",
        .updateAvailableDetail: "You have %@. The release page has the download and the Homebrew command.",
        .openReleasePage: "Open the Release Page", .noReleaseYet: "No Supercy release has been published yet.",
        .updateCheckFailed: "Supercy could not reach GitHub. Check the network and try again.",
        .rotateRight: "Rotate Right", .rotateLeft: "Rotate Left",
        .historySource: "History", .newGroup: "New Group…", .renameGroup: "Rename Group…",
        .deleteGroup: "Delete Group…", .groupName: "Group name", .deleteGroupConfirm: "Delete “%@” and its snippets?",
        .snippetTitle: "Title (optional)", .addedToGroup: "Added to “%@”", .addToGroup: "Add to Snippets",
        .snippetEditHints: "⌘⏎ save · Esc back to the list",
        .captureDefault: "Return after choosing a screenshot area", .restorePins: "Keep pins after Supercy restarts",
        .restorePinsNote: "Pins are then stored on this Mac, encrypted, until you close them. Turning this off forgets them.",
        .titleLength: "Longest row title (characters)",
        .noSnippets: "No snippets yet: ⌘N writes one, ⌘D in the history adds a copy of an item.",
        .snippetKeyHints: "⏎ paste · ⌥⏎ copy · ⌘N new · ⌘E edit · ⌥⌫ delete · ⌘1–9 choose · ⌘[ ⌘] history and groups",
    ]

    static let chinese: [L10nKey: String] = [
        .appName: "Supercy", .searchPlaceholder: "输入以搜索", .emptyHistory: "还没有复制过内容",
        .noMatches: "没有匹配项", .openHistory: "打开历史", .pauseRecording: "暂停记录",
        .pauseFifteenMinutes: "15 分钟", .pauseOneHour: "1 小时", .pauseUntilResumed: "直到恢复",
        .resumeRecording: "恢复记录", .ignoreNextCopy: "忽略下一次复制", .settings: "设置…",
        .quit: "退出 Supercy", .clearHistory: "清空历史（保留置顶）", .clearAll: "全部清空",
        .pin: "置顶", .unpin: "取消置顶", .delete: "删除", .paste: "粘贴",
        .pastePlain: "粘贴为纯文本", .copyOnly: "仅复制", .copiedFrom: "来源",
        .copies: "复制次数", .firstCopied: "首次复制", .lastUsed: "最近使用", .size: "大小",
        .sensitiveUntil: "敏感内容，删除于", .truncated: "已按上限截断", .pinKey: "置顶按键",
        .tabGeneral: "通用", .tabStorage: "存储", .tabIgnore: "忽略", .tabAppearance: "外观",
        .tabPermissions: "权限", .tabAbout: "关于", .launchAtLogin: "登录时打开",
        .historyShortcut: "打开历史", .recordShortcut: "修改", .pressShortcut: "请按下新的快捷键…",
        .pasteAutomatically: "选中后直接粘贴到前台应用", .pastePlainByDefault: "默认粘贴为纯文本",
        .popupPosition: "打开位置", .popupCursor: "鼠标处", .popupMenuIcon: "菜单栏图标下",
        .popupCenter: "屏幕中央", .popupLast: "上次位置", .language: "语言",
        .languageSystem: "跟随系统", .languageChinese: "简体中文", .languageEnglish: "English",
        .searchMode: "搜索", .searchFuzzy: "模糊（含拼音）", .searchExact: "精确",
        .searchRegex: "正则表达式", .searchMixed: "混合", .sortOrder: "排序",
        .sortLastUsed: "最近使用", .sortFirstCopied: "首次复制", .sortCopyCount: "复制次数",
        .pinPosition: "置顶条目", .pinTop: "放在顶部", .pinBottom: "放在底部",
        .maxItems: "保留条数（不含置顶）", .recordText: "文本", .recordImages: "图片",
        .recordFiles: "文件", .detectSensitive: "识别敏感内容，并在以下时间后删除",
        .sensitiveMinutes: "分钟", .clearOnQuit: "退出时清空历史（保留置顶）",
        .ignoredApps: "忽略的应用", .allowListMode: "只记录下列应用", .allowedApps: "记录的应用",
        .ignoredTypes: "忽略的剪贴板类型", .ignorePatterns: "忽略的文本（正则表达式）", .add: "添加",
        .remove: "移除", .invalidPattern: "不是有效的正则表达式", .showMenuIcon: "显示菜单栏图标",
        .showRecentInMenuBar: "在菜单栏显示最近一次复制", .showSpecialChars: "显示空格、制表符和换行",
        .visibleItems: "可见行数", .imagePreviewHeight: "图片预览高度",
        .pollInterval: "检查剪贴板的间隔（毫秒）", .accessibility: "辅助功能",
        .accessibilityGranted: "已允许", .accessibilityMissing: "未允许",
        .openSystemSettings: "打开系统设置",
        .accessibilityExplanation: "为了粘贴到你刚才使用的应用，Supercy 会替你按下 ⌘V。macOS 需要你在“隐私与安全性 → 辅助功能”中允许。不允许时，Supercy 只复制条目，由你自己粘贴。",
        .needsAccessibilityTitle: "允许 Supercy 替你粘贴吗？", .version: "版本", .coreVersion: "核心",
        .privacyNote: "历史只保存在这台 Mac 上，并且加密。不用注册，不上云，没有遥测。",
        .keyHints: "⏎ 粘贴 · ⌥⏎ 复制 · ⌥⇧⏎ 纯文本 · ⌥P 置顶 · ⌥⌘↑↓ 移动置顶 · ⌥⌫ 删除 · ⌘1–9 选择 · ⌃字母 置顶项 · ⌥T 贴图 · ⌘E 编辑 · ⌘O 打开链接 · ⇧↑↓ ⌘M 合并 · ⌘D 加入片段 · ⌘[ ⌘] 分组 · ⌘⇧C 复制文字",
        .paused: "已暂停记录", .kindText: "文本", .kindRichText: "富文本", .kindLink: "链接",
        .kindImage: "图片", .kindFiles: "文件", .invalidRegex: "正则表达式无效",
        .menuIcon: "菜单栏图标", .iconSupercy: "Supercy", .iconPaperclip: "回形针",
        .iconScissors: "剪刀", .iconStack: "叠层",
        .trialMode: "试用模式：历史只保存在 /tmp/supercy",
        .pinnedItems: "置顶条目", .exportPins: "导出…", .importPins: "导入…",
        .exportPinsNote: "把置顶条目按顺序连同字母键保存成一个文件，可以在另一台 Mac 上导入。这个文件没有加密，请妥善保管。",
        .pinsExported: "已导出", .pinsAdded: "新增", .pinsPinnedExisting: "从历史中置顶",
        .pinsAlreadyPinned: "原本已置顶", .pinsSkipped: "内容为空，已跳过",
        .captureShortcut: "截图", .captureScreen: "截图", .captureDelayed: "延时截图",
        .captureInSeconds: "%d 秒后", .repeatLastRegion: "重复上次区域", .copy: "复制", .save: "保存…",
        .pinToScreen: "贴到屏幕", .cancel: "取消", .closePin: "关闭", .closeAllPins: "关闭全部贴图",
        .pinsClickThrough: "贴图点击穿透", .actualSize: "原始大小", .opacity: "透明度",
        .screenRecording: "屏幕录制",
        .screenRecordingExplanation: "截图需要你在“隐私与安全性 → 录屏与系统录音”中允许 Supercy。Supercy 只在你截图时读取屏幕，截图只留在这台 Mac 上。不允许时，剪贴板历史照常使用。",
        .needsScreenRecordingTitle: "允许 Supercy 截图吗？",
        .captureFailed: "截图失败。", .saveFailed: "无法保存截图。",
        .captureHint: "拖动选择 · 单击选窗口 · 空格全屏 · 方向键移动 · Esc 取消",
        .colorHint: "C 复制颜色 · ⇧C 复制 RGB",
        .copyText: "复制文字", .noTextFound: "图片中没有识别到文字。",
        .annotate: "标注…", .editorTitle: "Supercy 标注", .undo: "撤销", .redo: "重做", .done: "完成",
        .discardChangesTitle: "不复制也不保存，直接关闭吗？", .discard: "放弃修改",
        .keepEditing: "继续编辑", .exportFailed: "无法导出图片。",
        .editorOpenFailed: "无法打开这张图片进行标注。",
        .toolSelect: "选择", .toolRectangle: "矩形", .toolEllipse: "椭圆", .toolLine: "直线",
        .toolArrow: "箭头", .toolPen: "画笔", .toolHighlighter: "荧光笔", .toolText: "文字",
        .toolStep: "序号", .toolMosaic: "马赛克", .toolBlur: "模糊", .toolEraser: "橡皮擦",
        .toolCrop: "裁剪", .color: "颜色", .lineWidth: "线宽", .textSize: "字号",
        .sourceScreenshot: "Supercy 截图", .sourceAnnotation: "Supercy 标注",
        .keepAsNewItem: "同时把改后的文字另存为新条目",
        .editHints: "⌘⏎ 粘贴 · ⌥⌘⏎ 复制 · Esc 返回列表",
        .checkForUpdates: "检查更新…", .upToDate: "Supercy %@ 已是最新版本。",
        .updateAvailable: "Supercy %@ 已发布。",
        .updateAvailableDetail: "当前是 %@。发布页面有下载链接和 Homebrew 更新命令。",
        .openReleasePage: "打开发布页面", .noReleaseYet: "Supercy 还没有发布过正式版本。",
        .updateCheckFailed: "无法连接 GitHub，请检查网络后再试。",
        .rotateRight: "向右旋转", .rotateLeft: "向左旋转",
        .historySource: "历史", .newGroup: "新建分组…", .renameGroup: "重命名分组…",
        .deleteGroup: "删除分组…", .groupName: "分组名称", .deleteGroupConfirm: "删除“%@”及其中的片段吗？",
        .snippetTitle: "标题（可选）", .addedToGroup: "已加入“%@”", .addToGroup: "加入片段",
        .snippetEditHints: "⌘⏎ 保存 · Esc 返回列表",
        .captureDefault: "选好截图区域后按回车", .restorePins: "Supercy 重启后保留贴图",
        .restorePinsNote: "开启后，贴图会加密保存在这台 Mac 上，直到你关闭它们。关闭这个选项会清除已保存的贴图。",
        .titleLength: "列表标题最长字符数",
        .noSnippets: "还没有片段：按 ⌘N 新建，或在历史里按 ⌘D 把条目加进来。",
        .snippetKeyHints: "⏎ 粘贴 · ⌥⏎ 复制 · ⌘N 新建 · ⌘E 编辑 · ⌥⌫ 删除 · ⌘1–9 选择 · ⌘[ ⌘] 历史与分组",
    ]
}
