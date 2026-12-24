//! The interface texts, in English and Simplified Chinese.

use cy_ffi::Language;

/// Every text the Windows shell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    /// Tray tooltip and window titles.
    pub app_name: &'static str,
    /// Tray menu: open the history.
    pub open_history: &'static str,
    /// Tray menu: take a screenshot.
    pub take_screenshot: &'static str,
    /// A pin's menu: copy the image.
    pub copy: &'static str,
    /// A pin's menu: close it.
    pub close: &'static str,
    /// A pin's menu: copy the text in the image.
    pub copy_text: &'static str,
    /// Text recognition found nothing.
    pub no_text_found: &'static str,
    /// A pin's menu and the save dialog: save the image to a file.
    pub save_as: &'static str,
    /// The save dialog's type for PNG.
    pub png_image: &'static str,
    /// Saving a file failed; the reason follows.
    pub save_failed: &'static str,
    /// Tray menu: export the pinned items to a file.
    pub export_pins: &'static str,
    /// Tray menu: import pinned items from a file.
    pub import_pins: &'static str,
    /// The pinned items file type, in the dialogs.
    pub pins_file: &'static str,
    /// The export finished; `{}` is how many.
    pub pins_exported: &'static str,
    /// Import results.
    pub pins_added: &'static str,
    /// Import results.
    pub pins_pinned_existing: &'static str,
    /// Import results.
    pub pins_already_pinned: &'static str,
    /// Import results.
    pub pins_skipped: &'static str,
    /// The annotation editor's title.
    pub editor_title: &'static str,
    /// The editor's tools, in `annotate::Tool::ALL` order.
    pub tools: [&'static str; 13],
    /// Editor buttons.
    pub color: &'static str,
    /// Editor buttons.
    pub width: &'static str,
    /// Editor buttons.
    pub undo: &'static str,
    /// Editor buttons.
    pub redo: &'static str,
    /// Editor buttons: pin the result to the screen.
    pub pin_to_screen: &'static str,
    /// Closing the editor with edits not copied, saved or pinned.
    pub discard_changes: &'static str,
    /// The image could not be opened in the editor.
    pub editor_open_failed: &'static str,
    /// Settings: the apps whose copies are not recorded (choosing one records it again).
    pub ignored_apps: &'static str,
    /// An app was added to the ignore list; `{}` is its name.
    pub app_ignored: &'static str,
    /// Tray menu: pause for 15 minutes.
    pub pause_15: &'static str,
    /// Tray menu: pause for an hour.
    pub pause_60: &'static str,
    /// Tray menu: pause until resumed.
    pub pause_open: &'static str,
    /// Tray menu: resume recording.
    pub resume: &'static str,
    /// Tray menu: ignore the next copy.
    pub skip_next: &'static str,
    /// Tray menu: clear the history, pins kept.
    pub clear_history: &'static str,
    /// Tray menu: start Supercy when signing in to Windows.
    pub start_with_windows: &'static str,
    /// Tray menu: quit.
    pub quit: &'static str,
    /// Tray menu: the Settings submenu.
    pub settings: &'static str,
    /// Settings: follow the Windows display language.
    pub language_system: &'static str,
    /// Settings: paste after choosing.
    pub paste_automatically: &'static str,
    /// Settings: paste without formatting by default.
    pub paste_plain_by_default: &'static str,
    /// Settings: fuzzy search (with pinyin).
    pub search_fuzzy: &'static str,
    /// Settings: exact search.
    pub search_exact: &'static str,
    /// Settings: regular-expression search.
    pub search_regex: &'static str,
    /// Settings: mixed search.
    pub search_mixed: &'static str,
    /// Settings: the history shortcut (followed by the keys).
    pub shortcut: &'static str,
    /// The search field's placeholder.
    pub search: &'static str,
    /// An image row.
    pub image: &'static str,
    /// The history is empty or nothing matches.
    pub empty: &'static str,
    /// The window's key hints.
    pub hints: &'static str,
    /// The key hints while a snippet group is listed (after its name).
    pub snippet_hints: &'static str,
    /// The group made when text is first added to the snippets.
    pub default_group: &'static str,
    /// Text was added to a snippet group; `{}` is its name.
    pub added_to_group: &'static str,
    /// The shortcut in the settings is taken; `{}` is the shortcut used instead.
    pub shortcut_taken: &'static str,
    /// The screenshot shortcut in the settings is taken; `{}` is the shortcut used instead.
    pub capture_shortcut_taken: &'static str,
    /// A shortcut is taken and no replacement could be registered; `{}` is the shortcut.
    pub shortcut_unavailable: &'static str,
    /// Turning "Start with Windows" on or off failed.
    pub start_with_windows_failed: &'static str,
    /// Opening the history failed; the reason follows.
    pub open_failed: &'static str,
    /// Sync with the other devices: the menu, the devices and pairing windows, the notices.
    pub sync: SyncStrings,
}

const ENGLISH: Strings = Strings {
    app_name: "Supercy",
    open_history: "Open History",
    take_screenshot: "Take Screenshot",
    copy: "Copy",
    close: "Close",
    copy_text: "Copy Text",
    save_as: "Save As…",
    png_image: "PNG image",
    save_failed: "The file could not be saved.",
    export_pins: "Export Pinned Items…",
    import_pins: "Import Pinned Items…",
    pins_file: "Supercy pinned items",
    pins_exported: "Exported {} pinned items. The file is not encrypted: keep it somewhere safe.",
    pins_added: "Added",
    pins_pinned_existing: "Pinned from history",
    pins_already_pinned: "Already pinned",
    pins_skipped: "Empty, skipped",
    editor_title: "Supercy Annotation",
    tools: [
        "Select",
        "Rectangle",
        "Ellipse",
        "Line",
        "Arrow",
        "Pen",
        "Highlighter",
        "Text",
        "Step",
        "Mosaic",
        "Blur",
        "Eraser",
        "Crop",
    ],
    color: "Colour",
    width: "Width",
    undo: "Undo",
    redo: "Redo",
    pin_to_screen: "Pin",
    discard_changes: "Close without keeping the changes?",
    editor_open_failed: "The image could not be opened for annotation.",
    ignored_apps: "Ignored Apps (choose to record again)",
    app_ignored: "Copies from {} are no longer recorded. Settings → Ignored Apps lists them.",
    no_text_found: "No text was found in the image. Windows reads the languages installed under Settings → Time & language → Language.",
    pause_15: "Pause for 15 Minutes",
    pause_60: "Pause for 1 Hour",
    pause_open: "Pause Until Resumed",
    resume: "Resume Recording",
    skip_next: "Ignore Next Copy",
    clear_history: "Clear History (Keep Pins)",
    start_with_windows: "Start with Windows",
    quit: "Quit Supercy",
    settings: "Settings",
    language_system: "Language: Follow Windows",
    paste_automatically: "Paste After Choosing",
    paste_plain_by_default: "Paste Without Formatting by Default",
    search_fuzzy: "Search: Fuzzy (with Pinyin)",
    search_exact: "Search: Exact",
    search_regex: "Search: Regular Expression",
    search_mixed: "Search: Mixed",
    shortcut: "Shortcut",
    search: "Type to search",
    image: "Image",
    empty: "Nothing copied yet",
    hints: "Enter paste · Shift+Enter plain · Ctrl+Enter copy · Alt+P pin · Alt+T on screen · Alt+D to snippets · Ctrl+] snippets · Esc close",
    snippet_hints: "Enter paste · Ctrl+Enter copy · Alt+Backspace delete · Ctrl+[ Ctrl+] switch · Esc close",
    default_group: "Snippets",
    added_to_group: "Added to “{}” · Ctrl+] to see it",
    shortcut_taken: "The history shortcut is used by another app; Supercy uses {} instead.",
    capture_shortcut_taken: "The screenshot shortcut is used by another app; Supercy uses {} instead.",
    shortcut_unavailable: "The shortcut {} is used by another app and no replacement is free. Use the tray icon instead.",
    start_with_windows_failed: "Windows did not let Supercy change whether it starts at sign-in.",
    open_failed: "Supercy could not open its history.",
    sync: SYNC_ENGLISH,
};

const CHINESE: Strings = Strings {
    app_name: "Supercy",
    open_history: "打开历史",
    take_screenshot: "截图",
    copy: "复制",
    close: "关闭",
    copy_text: "复制文字",
    save_as: "另存为…",
    png_image: "PNG 图片",
    save_failed: "文件没能保存。",
    export_pins: "导出置顶条目…",
    import_pins: "导入置顶条目…",
    pins_file: "Supercy 置顶条目",
    pins_exported: "已导出 {} 个置顶条目。这个文件没有加密，请妥善保管。",
    pins_added: "新增",
    pins_pinned_existing: "从历史中置顶",
    pins_already_pinned: "原本已置顶",
    pins_skipped: "内容为空，已跳过",
    editor_title: "Supercy 标注",
    tools: [
        "选择",
        "矩形",
        "椭圆",
        "直线",
        "箭头",
        "画笔",
        "荧光笔",
        "文字",
        "序号",
        "马赛克",
        "模糊",
        "橡皮擦",
        "裁剪",
    ],
    color: "颜色",
    width: "粗细",
    undo: "撤销",
    redo: "重做",
    pin_to_screen: "贴图",
    discard_changes: "关闭并放弃这些修改吗？",
    editor_open_failed: "无法打开这张图片进行标注。",
    ignored_apps: "忽略的应用（点选即恢复记录）",
    app_ignored: "不再记录来自 {} 的复制。可在“设置 → 忽略的应用”中查看。",
    no_text_found: "图片中没有找到文字。Windows 只识别“设置 → 时间和语言 → 语言”里已安装的语言。",
    pause_15: "暂停 15 分钟",
    pause_60: "暂停 1 小时",
    pause_open: "暂停直到恢复",
    resume: "恢复记录",
    skip_next: "忽略下一次复制",
    clear_history: "清空历史（保留置顶）",
    start_with_windows: "开机时启动",
    quit: "退出 Supercy",
    settings: "设置",
    language_system: "语言：跟随 Windows",
    paste_automatically: "选中后直接粘贴",
    paste_plain_by_default: "默认粘贴为纯文本",
    search_fuzzy: "搜索：模糊（支持拼音）",
    search_exact: "搜索：精确",
    search_regex: "搜索：正则表达式",
    search_mixed: "搜索：混合",
    shortcut: "快捷键",
    search: "输入以搜索",
    image: "图片",
    empty: "还没有复制过内容",
    hints: "Enter 粘贴 · Shift+Enter 纯文本 · Ctrl+Enter 仅复制 · Alt+P 置顶 · Alt+T 贴到屏幕 · Alt+D 加入片段 · Ctrl+] 片段 · Esc 关闭",
    snippet_hints: "Enter 粘贴 · Ctrl+Enter 仅复制 · Alt+Backspace 删除 · Ctrl+[ Ctrl+] 切换 · Esc 关闭",
    default_group: "常用片段",
    added_to_group: "已加入“{}” · Ctrl+] 查看",
    shortcut_taken: "历史快捷键已被其他应用占用，Supercy 改用 {}。",
    capture_shortcut_taken: "截图快捷键已被其他应用占用，Supercy 改用 {}。",
    shortcut_unavailable: "快捷键 {} 已被其他应用占用，也没有可用的备用快捷键，请改用托盘图标。",
    start_with_windows_failed: "Windows 未允许 Supercy 更改开机启动设置。",
    open_failed: "Supercy 无法打开历史记录。",
    sync: SYNC_CHINESE,
};

/// The texts of sync: the menu, the devices and pairing windows, and the notices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncStrings {
    /// Tray menu: the Sync submenu.
    pub menu: &'static str,
    /// Sync menu: sync is switched on.
    pub sync_on: &'static str,
    /// Sync menu: sync is paused.
    pub pause: &'static str,
    /// Sync menu: sync may use the networks this PC is on now.
    pub this_network: &'static str,
    /// Sync menu: forget every approved network.
    pub forget_networks: &'static str,
    /// Sync menu: open a pairing window.
    pub add_device: &'static str,
    /// Sync menu: join another device's pairing window.
    pub join_device: &'static str,
    /// Sync menu: the devices window.
    pub devices: &'static str,
    /// Sync state: not paired yet.
    pub state_not_set_up: &'static str,
    /// Sync state: switched off.
    pub state_off: &'static str,
    /// Sync state: paused.
    pub state_paused: &'static str,
    /// Sync state: another device removed this one.
    pub state_removed: &'static str,
    /// Sync state: on, but not on an approved network.
    pub state_no_network: &'static str,
    /// Sync state: running; `{}` is how many devices are connected.
    pub state_running: &'static str,
    /// The devices window's title.
    pub devices_title: &'static str,
    /// A device row: the PC the app runs on.
    pub this_device: &'static str,
    /// A device row: `{}` names the device that added it.
    pub added_by: &'static str,
    /// A device row: `{}` says how long ago it joined.
    pub joined: &'static str,
    /// A device row: connected now.
    pub online: &'static str,
    /// A device row: `{}` says how long ago it was last connected.
    pub last_seen: &'static str,
    /// A device row: not connected since Supercy started.
    pub not_seen: &'static str,
    /// A device row: added by a removed device, waiting for a member to confirm it.
    pub quarantined: &'static str,
    /// A device row: sync with it is paused; `{}` says why.
    pub paused_row: &'static str,
    /// Why sync with a device paused: mass deletes.
    pub many_deletes: &'static str,
    /// Why sync with a device paused: it pushed local items out.
    pub evicts_history: &'static str,
    /// A device without a name.
    pub unnamed: &'static str,
    /// A platform a newer version knows.
    pub other_platform: &'static str,
    /// Less than a minute ago.
    pub just_now: &'static str,
    /// `{}` is a span of time in the past.
    pub ago: &'static str,
    /// A span of days.
    pub days: &'static str,
    /// A span of hours.
    pub hours: &'static str,
    /// A span of minutes.
    pub minutes: &'static str,
    /// Devices: confirm a device waiting for confirmation.
    pub confirm: &'static str,
    /// Devices: resume sync with a paused device.
    pub resume: &'static str,
    /// Devices: remove a device (asks first).
    pub remove: &'static str,
    /// The field with this PC's device name.
    pub name_label: &'static str,
    /// Devices: save this PC's new name.
    pub rename: &'static str,
    /// Devices: the items other devices deleted here.
    pub recently_deleted: &'static str,
    /// Devices: no item to restore.
    pub nothing_deleted: &'static str,
    /// A deleted row: `{}` names the device that deleted it.
    pub deleted_by: &'static str,
    /// A deleted row: this PC deleted it.
    pub deleted_here: &'static str,
    /// A deleted row: `{}` is the time left to restore it.
    pub restorable: &'static str,
    /// Devices: restore the selected item.
    pub restore: &'static str,
    /// Devices: leave sync (asks first).
    pub leave: &'static str,
    /// Setting: write items from other devices to the clipboard.
    pub write_back: &'static str,
    /// The risk of writing received items to the clipboard.
    pub write_back_risk: &'static str,
    /// Setting: clearing the history clears the other devices too.
    pub clear_everywhere: &'static str,
    /// Asks before removing a device; `{}` names it.
    pub ask_remove: &'static str,
    /// Asks before leaving sync.
    pub ask_leave: &'static str,
    /// Asks before forgetting the approved networks.
    pub ask_forget_networks: &'static str,
    /// A device name that cannot be used.
    pub invalid_name: &'static str,
    /// Devices: no group yet.
    pub not_set_up_hint: &'static str,
    /// A device whose name is not known.
    pub another_device: &'static str,
    /// The pairing window when adding a device.
    pub add_title: &'static str,
    /// The pairing window when joining a device.
    pub join_title: &'static str,
    /// Pairing: open the window and show the code.
    pub show_code: &'static str,
    /// Pairing: join with the code typed.
    pub join: &'static str,
    /// Pairing: the field for the other device's code.
    pub code_label: &'static str,
    /// Pairing: what to do on the other device.
    pub add_hint: &'static str,
    /// Pairing: `{}` is the one-time code.
    pub code: &'static str,
    /// Pairing: `{}` is this PC's short fingerprint.
    pub this_fingerprint: &'static str,
    /// Pairing: `{}` is the window code the other device picks when several windows answer.
    pub window_code: &'static str,
    /// Pairing: another device tried to connect while this window was pairing.
    pub other_refused: &'static str,
    /// Pairing: `{}` is the time left, as m:ss.
    pub closes_in: &'static str,
    /// Pairing: a device connected to the window.
    pub peer_connected: &'static str,
    /// Pairing: a device tried a wrong code.
    pub wrong_code_tried: &'static str,
    /// Pairing: looking for the other device's window.
    pub looking: &'static str,
    /// Pairing: several windows answered the code.
    pub choose_window: &'static str,
    /// Pairing: a window found; `{}` its window code, then the time left.
    pub window_entry: &'static str,
    /// Pairing: the check; `{}` the other device's name, its platform, the check code, this
    /// PC's fingerprint, the other device's name again and its fingerprint.
    pub check: &'static str,
    /// Pairing: the check codes match.
    pub they_match: &'static str,
    /// Pairing: the check codes differ.
    pub they_differ: &'static str,
    /// Pairing: waiting for the other device's answer.
    pub waiting_other: &'static str,
    /// Pairing: done; `{}` names the other device.
    pub paired: &'static str,
    /// Pairing: switch sync on.
    pub turn_on: &'static str,
    /// Pairing: stop.
    pub cancel: &'static str,
    /// This PC's name when Windows gives none.
    pub default_name: &'static str,
    /// Pairing closed: time ran out.
    pub closed_expired: &'static str,
    /// Pairing closed: three wrong codes.
    pub closed_too_many_wrong: &'static str,
    /// Pairing closed: the code typed was wrong.
    pub closed_wrong_code: &'static str,
    /// Pairing closed: the check codes differed.
    pub closed_mismatch: &'static str,
    /// Pairing closed: nobody answered the check.
    pub closed_confirm_timeout: &'static str,
    /// Pairing closed: the connection went silent.
    pub closed_timeout: &'static str,
    /// Pairing closed: the window is busy.
    pub closed_busy: &'static str,
    /// Pairing closed: no window found.
    pub closed_unreachable: &'static str,
    /// Pairing closed: several windows found.
    pub closed_several: &'static str,
    /// Pairing closed: this device was removed from that group.
    pub closed_removed: &'static str,
    /// Pairing closed: already a member.
    pub closed_already_member: &'static str,
    /// Pairing closed: the group is full.
    pub closed_group_full: &'static str,
    /// Pairing closed: versions differ.
    pub closed_version: &'static str,
    /// Pairing closed: not the device the code named.
    pub closed_wrong_device: &'static str,
    /// Pairing closed: cancelled or disconnected.
    pub closed_cancelled: &'static str,
    /// Pairing closed: storing it failed.
    pub closed_failed: &'static str,
    /// Notice title: a device joined.
    pub joined_title: &'static str,
    /// Notice: `{}` the device's name, then its short fingerprint.
    pub joined_notice: &'static str,
    /// Message: `{}` names the device that removed this PC.
    pub removed_notice: &'static str,
    /// Notice title: sync with a device paused.
    pub paused_title: &'static str,
    /// Notice: `{}` names the device, then why.
    pub paused_notice: &'static str,
    /// Sync state line: the group's keys are used up, the devices must be paired again.
    pub key_exhausted: &'static str,
    /// Sync state line: renewing the group's key failed; it is tried again.
    pub key_failed: &'static str,
    /// Notice title: the group's keys are used up.
    pub key_exhausted_title: &'static str,
    /// Notice: what used-up keys mean and how to pair again.
    pub key_exhausted_notice: &'static str,
}

const SYNC_ENGLISH: SyncStrings = SyncStrings {
    menu: "Sync",
    sync_on: "Sync On",
    pause: "Pause Sync",
    this_network: "Sync on This Network",
    forget_networks: "Forget All Networks…",
    add_device: "Add a Device…",
    join_device: "Join a Device…",
    devices: "Devices…",
    state_not_set_up: "Sync: not set up",
    state_off: "Sync: off",
    state_paused: "Sync: paused",
    state_removed: "Sync: this PC was removed",
    state_no_network: "Sync: this network is not approved",
    state_running: "Sync: on · {} connected",
    devices_title: "Supercy Devices",
    this_device: "this PC",
    added_by: "added by {}",
    joined: "joined {}",
    online: "online",
    last_seen: "last seen {}",
    not_seen: "not seen yet",
    quarantined: "waiting for confirmation",
    paused_row: "paused: {}",
    many_deletes: "it deleted many items at once",
    evicts_history: "its items pushed this PC's history out",
    unnamed: "Unnamed device",
    other_platform: "Other",
    just_now: "just now",
    ago: "{} ago",
    days: "{} days",
    hours: "{} h",
    minutes: "{} min",
    confirm: "Confirm",
    resume: "Resume",
    remove: "Remove…",
    name_label: "This PC's name:",
    rename: "Rename",
    recently_deleted: "Deleted by other devices (restorable for 7 days):",
    nothing_deleted: "Nothing deleted by other devices.",
    deleted_by: "deleted by {}",
    deleted_here: "deleted on this PC",
    restorable: "{} left",
    restore: "Restore",
    leave: "Leave Sync…",
    write_back: "Write items from other devices to the clipboard",
    write_back_risk: "Risk: what another device copies lands on this clipboard and may be pasted by mistake.",
    clear_everywhere: "Clearing the history also clears the other devices",
    ask_remove: "Remove {} from sync? It is disconnected at once and can never join again with this identity.",
    ask_leave: "Leave sync on this PC? Its sync identity and keys are forgotten; the history stays. The other devices list this PC until one of them removes it.",
    ask_forget_networks: "Forget every approved network? Sync stops listening until a network is approved again.",
    invalid_name: "A device name has 1 to 32 characters, without spaces at either end.",
    not_set_up_hint: "Not paired yet. Use Sync → Add a Device… or Join a Device…",
    another_device: "another device",
    add_title: "Add a Device",
    join_title: "Join a Device",
    show_code: "Show Code",
    join: "Join",
    code_label: "Code or QR text from the other device:",
    add_hint: "On the other device choose Join a Device, then scan the QR code or type the code. If it asks, choose this window code.",
    code: "Code: {}",
    this_fingerprint: "This PC: {}",
    window_code: "Window code: {}",
    other_refused: "Another device tried to connect while this one was pairing. If you did not expect that, cancel and start again.",
    closes_in: "Closes in {}",
    peer_connected: "A device connected. Waiting for its code…",
    wrong_code_tried: "A device tried a wrong code (three close the window).",
    looking: "Looking for the other device…",
    choose_window: "Several devices are pairing. Choose the window code the other screen shows, then Join.",
    window_entry: "Window {} · closes in {}",
    check: "Pairing with {} ({}).\nCheck code: {}\nThis PC: {}\n{}: {}\nCheck that the other device shows the same check code and these two fingerprints, swapped.",
    they_match: "They Match",
    they_differ: "They Don't Match",
    waiting_other: "Waiting for the other device…",
    paired: "Paired with {}.",
    turn_on: "Turn On Sync",
    cancel: "Cancel",
    default_name: "Windows PC",
    closed_expired: "Nobody paired in time.",
    closed_too_many_wrong: "Three wrong codes were tried: the window closed.",
    closed_wrong_code: "The code was wrong.",
    closed_mismatch: "The check codes did not match: nothing was paired.",
    closed_confirm_timeout: "Nobody confirmed the check code in time.",
    closed_timeout: "The connection went silent.",
    closed_busy: "The other device is pairing with another device.",
    closed_unreachable: "No pairing window was found on this network.",
    closed_several: "Several pairing windows were found: choose one.",
    closed_removed: "This device was removed from that group before and cannot join it again.",
    closed_already_member: "This device is already in that group.",
    closed_group_full: "The group already has 16 devices.",
    closed_version: "The other device runs a version that cannot pair with this one.",
    closed_wrong_device: "The other device is not the one the code named.",
    closed_cancelled: "Pairing was cancelled.",
    closed_failed: "Paired, but saving the pairing failed.",
    joined_title: "New device joined",
    joined_notice: "New device joined: {} · {}. Not yours? Click to open Devices and remove it.",
    removed_notice: "{} removed this PC from sync. Sync stopped; to pair again, open Sync → Devices… and leave sync.",
    paused_title: "Sync paused with a device",
    paused_notice: "Sync with {} is paused: {}. Click to open Devices and resume it.",
    key_exhausted: "Sync keys are used up: pair the devices again",
    key_failed: "Sync could not renew its key; it tries again",
    key_exhausted_title: "Pair your devices again",
    key_exhausted_notice: "Sync has used up its keys, so a removed device might still recognise this group. Leave sync on each device (Sync → Devices…), then pair them again.",
};

const SYNC_CHINESE: SyncStrings = SyncStrings {
    menu: "同步",
    sync_on: "开启同步",
    pause: "暂停同步",
    this_network: "在此网络同步",
    forget_networks: "忘记所有网络…",
    add_device: "添加设备…",
    join_device: "加入设备…",
    devices: "设备…",
    state_not_set_up: "同步：尚未设置",
    state_off: "同步：已关闭",
    state_paused: "同步：已暂停",
    state_removed: "同步：本机已被移出",
    state_no_network: "同步：当前网络未批准",
    state_running: "同步：已开启 · {} 台已连接",
    devices_title: "Supercy 设备",
    this_device: "本机",
    added_by: "由 {} 添加",
    joined: "{}加入",
    online: "在线",
    last_seen: "{}在线",
    not_seen: "尚未连接",
    quarantined: "待确认",
    paused_row: "已暂停：{}",
    many_deletes: "它一次删除了大量条目",
    evicts_history: "它的条目挤掉了本机的历史",
    unnamed: "未命名设备",
    other_platform: "其他",
    just_now: "刚刚",
    ago: "{}前",
    days: "{} 天",
    hours: "{} 小时",
    minutes: "{} 分钟",
    confirm: "确认",
    resume: "恢复同步",
    remove: "移除…",
    name_label: "本机名称：",
    rename: "改名",
    recently_deleted: "其他设备删除的条目（7 天内可恢复）：",
    nothing_deleted: "没有其他设备删除的条目。",
    deleted_by: "由 {} 删除",
    deleted_here: "在本机删除",
    restorable: "剩 {}",
    restore: "恢复",
    leave: "退出同步…",
    write_back: "把其他设备的条目写入剪贴板",
    write_back_risk: "风险：其他设备复制的内容会进入本机剪贴板，可能被误粘贴。",
    clear_everywhere: "清空历史时同时清空其他设备",
    ask_remove: "要把 {} 移出同步吗？它会立即断开，且无法以当前身份再次加入。",
    ask_leave: "要在本机退出同步吗？本机的同步身份和密钥会被删除，历史记录保留。其他设备会继续列出本机，直到其中一台将它移除。",
    ask_forget_networks: "要忘记所有已批准的网络吗？在重新批准网络之前，同步将停止监听。",
    invalid_name: "设备名称为 1 到 32 个字符，首尾不能有空格。",
    not_set_up_hint: "尚未配对。请使用“同步 → 添加设备…”或“加入设备…”。",
    another_device: "另一台设备",
    add_title: "添加设备",
    join_title: "加入设备",
    show_code: "显示配对码",
    join: "加入",
    code_label: "另一台设备的配对码或二维码文字：",
    add_hint: "在另一台设备上选择“加入设备”，然后扫描二维码或输入配对码。如果它要求选择，请选这个窗口码。",
    code: "配对码：{}",
    this_fingerprint: "本机：{}",
    window_code: "窗口码：{}",
    other_refused: "本机配对时，另有一台设备试图连接。如果这不在你的预料之中，请取消并重新开始。",
    closes_in: "{} 后关闭",
    peer_connected: "有设备已连接，正在等待它的配对码…",
    wrong_code_tried: "有设备输入了错误的配对码（错误 3 次将关闭窗口）。",
    looking: "正在查找另一台设备…",
    choose_window: "有多台设备正在配对。请选择另一台设备屏幕上显示的窗口码，然后点击“加入”。",
    window_entry: "窗口 {} · {} 后关闭",
    check: "正在与 {}（{}）配对。\n校验码：{}\n本机：{}\n{}：{}\n请确认另一台设备显示相同的校验码，以及这两个指纹（位置对调）。",
    they_match: "一致",
    they_differ: "不一致",
    waiting_other: "正在等待另一台设备…",
    paired: "已与 {} 配对。",
    turn_on: "开启同步",
    cancel: "取消",
    default_name: "Windows 电脑",
    closed_expired: "超时，没有设备完成配对。",
    closed_too_many_wrong: "错误的配对码已达 3 次，窗口已关闭。",
    closed_wrong_code: "配对码不正确。",
    closed_mismatch: "校验码不一致，没有配对。",
    closed_confirm_timeout: "没有及时确认校验码。",
    closed_timeout: "连接已中断。",
    closed_busy: "另一台设备正在与其他设备配对。",
    closed_unreachable: "在此网络上没有找到配对窗口。",
    closed_several: "找到多个配对窗口，请选择一个。",
    closed_removed: "本机曾被移出该组，不能再次加入。",
    closed_already_member: "本机已在该组中。",
    closed_group_full: "该组已有 16 台设备。",
    closed_version: "另一台设备的版本无法与本机配对。",
    closed_wrong_device: "另一台设备不是配对码所指的设备。",
    closed_cancelled: "配对已取消。",
    closed_failed: "已配对，但保存配对信息失败。",
    joined_title: "有新设备加入",
    joined_notice: "新设备已加入：{} · {}。不是你的设备？点击打开“设备”并将其移除。",
    removed_notice: "{} 已将本机移出同步，同步已停止。如需重新配对，请打开“同步 → 设备…”并退出同步。",
    paused_title: "已暂停与一台设备的同步",
    paused_notice: "已暂停与 {} 的同步：{}。点击打开“设备”以恢复。",
    key_exhausted: "同步密钥已用尽：请重新配对各设备",
    key_failed: "同步密钥更新失败，稍后将重试",
    key_exhausted_title: "请重新配对设备",
    key_exhausted_notice: "同步密钥已用尽，被移除的设备可能仍能识别本组。请在每台设备上退出同步（同步 → 设备…），然后重新配对。",
};

impl Strings {
    /// The texts for the language setting; `system_is_chinese` decides "follow the system".
    #[must_use]
    pub fn for_language(language: Language, system_is_chinese: bool) -> &'static Self {
        match language {
            Language::SimplifiedChinese => &CHINESE,
            Language::System if system_is_chinese => &CHINESE,
            Language::English | Language::System => &ENGLISH,
        }
    }
}

/// Whether a Windows UI language id is Chinese (primary language `LANG_CHINESE`).
#[must_use]
pub fn is_chinese(language_id: u16) -> bool {
    language_id & 0x3FF == 0x04
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_setting_and_the_system_choose_the_texts() {
        assert_eq!(
            Strings::for_language(Language::English, true).quit,
            "Quit Supercy"
        );
        assert_eq!(
            Strings::for_language(Language::SimplifiedChinese, false).image,
            "图片"
        );
        assert_eq!(
            Strings::for_language(Language::System, true).search,
            "输入以搜索"
        );
        assert_eq!(
            Strings::for_language(Language::System, false).search,
            "Type to search"
        );
        assert!(is_chinese(0x0804) && is_chinese(0x0404));
        assert!(!is_chinese(0x0409));
    }

    #[test]
    fn both_languages_mark_where_the_shortcut_goes() {
        for strings in [&ENGLISH, &CHINESE] {
            assert_eq!(strings.shortcut_taken.matches("{}").count(), 1);
            assert_eq!(strings.added_to_group.matches("{}").count(), 1);
            assert_eq!(strings.pins_exported.matches("{}").count(), 1);
            assert_eq!(strings.app_ignored.matches("{}").count(), 1);
            assert_eq!(strings.capture_shortcut_taken.matches("{}").count(), 1);
            assert_eq!(strings.shortcut_unavailable.matches("{}").count(), 1);
            assert!(!strings.start_with_windows_failed.contains("{}"));
        }
    }

    #[test]
    fn both_languages_fill_the_same_sync_places() {
        for sync in [SYNC_ENGLISH, SYNC_CHINESE] {
            for text in [
                sync.state_running,
                sync.added_by,
                sync.joined,
                sync.last_seen,
                sync.paused_row,
                sync.ago,
                sync.days,
                sync.hours,
                sync.minutes,
                sync.deleted_by,
                sync.restorable,
                sync.ask_remove,
                sync.code,
                sync.this_fingerprint,
                sync.window_code,
                sync.closes_in,
                sync.paired,
                sync.removed_notice,
            ] {
                assert_eq!(text.matches("{}").count(), 1, "{text}");
            }
            for text in [sync.window_entry, sync.joined_notice, sync.paused_notice] {
                assert_eq!(text.matches("{}").count(), 2, "{text}");
            }
            assert_eq!(sync.check.matches("{}").count(), 6);
            assert!(!sync.other_refused.contains("{}"));
            for text in [
                sync.key_exhausted,
                sync.key_failed,
                sync.key_exhausted_title,
                sync.key_exhausted_notice,
            ] {
                assert!(!text.is_empty() && !text.contains("{}"), "{text}");
            }
        }
        assert_eq!(ENGLISH.sync, SYNC_ENGLISH);
        assert_eq!(CHINESE.sync.menu, "同步");
    }
}
