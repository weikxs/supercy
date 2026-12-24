//! The texts of sync: the tray's Sync menu, the devices and pairing windows, and the notices.
//! The same texts as the Windows shell's, saying "this computer" where Windows says "this PC".

/// The texts of sync: the menu, the devices and pairing windows, and the notices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncStrings {
    /// Tray menu: the Sync submenu.
    pub menu: &'static str,
    /// Sync menu: sync is switched on.
    pub sync_on: &'static str,
    /// Sync menu: sync is paused.
    pub pause: &'static str,
    /// Sync menu: sync may use the networks this computer is on now.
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
    /// Below the sync state: the group's key epochs are used up; pair the devices again.
    pub key_exhausted: &'static str,
    /// Below the sync state: the group's key could not be renewed; it is tried again later.
    pub key_failed: &'static str,
    /// The devices window's title.
    pub devices_title: &'static str,
    /// A device row: the computer the app runs on.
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
    /// The field with this computer's device name.
    pub name_label: &'static str,
    /// Devices: save this computer's new name.
    pub rename: &'static str,
    /// Devices: the items other devices deleted here.
    pub recently_deleted: &'static str,
    /// Devices: no item to restore.
    pub nothing_deleted: &'static str,
    /// A deleted row: `{}` names the device that deleted it.
    pub deleted_by: &'static str,
    /// A deleted row: this computer deleted it.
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
    /// Asks before switching sync on from the tray.
    pub ask_sync_on: &'static str,
    /// Asks before approving the networks this computer is on, from the tray.
    pub ask_this_network: &'static str,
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
    /// Pairing: `{}` is the window's code, chosen on the other device when several answer.
    pub window_code: &'static str,
    /// Pairing: `{}` is this computer's short fingerprint.
    pub this_fingerprint: &'static str,
    /// Pairing: `{}` is the time left, as m:ss.
    pub closes_in: &'static str,
    /// Pairing: a device connected to the window.
    pub peer_connected: &'static str,
    /// Pairing: a device tried a wrong code.
    pub wrong_code_tried: &'static str,
    /// Pairing: another device was refused while this window was busy.
    pub other_refused: &'static str,
    /// Pairing: looking for the other device's window.
    pub looking: &'static str,
    /// Pairing: several windows answered the code.
    pub choose_window: &'static str,
    /// Pairing: a window found; `{}` its window code, then the time left.
    pub window_entry: &'static str,
    /// Pairing: the check; `{}` the other device's name, its platform, this computer's full
    /// fingerprint, the other device's name again, its full fingerprint, the check code.
    pub check: &'static str,
    /// Pairing: the check codes match.
    pub they_match: &'static str,
    /// Pairing: the check codes differ.
    pub they_differ: &'static str,
    /// Pairing: waiting for the other device's answer.
    pub waiting_other: &'static str,
    /// Pairing: done; `{}` names the other device.
    pub paired: &'static str,
    /// Pairing: done, but sync is switched off.
    pub paired_sync_off: &'static str,
    /// Pairing: switch sync on.
    pub turn_on: &'static str,
    /// Pairing: stop.
    pub cancel: &'static str,
    /// This computer's name when the system gives none.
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
    /// Message: `{}` names the device that removed this computer.
    pub removed_notice: &'static str,
    /// Notice title: sync with a device paused.
    pub paused_title: &'static str,
    /// Notice: `{}` names the device, then why.
    pub paused_notice: &'static str,
}

pub(super) const SYNC_ENGLISH: SyncStrings = SyncStrings {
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
    state_removed: "Sync: this computer was removed",
    state_no_network: "Sync: this network is not approved",
    state_running: "Sync: on · {} connected",
    key_exhausted: "Sync key used up: pair your devices again (leave sync on each, then pair)",
    key_failed: "Sync key could not be renewed; it is tried again at the next device change",
    devices_title: "Supercy Devices",
    this_device: "this computer",
    added_by: "added by {}",
    joined: "joined {}",
    online: "online",
    last_seen: "last seen {}",
    not_seen: "not seen yet",
    quarantined: "waiting for confirmation",
    paused_row: "paused: {}",
    many_deletes: "it deleted many items at once",
    evicts_history: "its items pushed this computer's history out",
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
    name_label: "This computer's name:",
    rename: "Rename",
    recently_deleted: "Deleted by other devices (restorable for 7 days):",
    nothing_deleted: "Nothing deleted by other devices.",
    deleted_by: "deleted by {}",
    deleted_here: "deleted on this computer",
    restorable: "{} left",
    restore: "Restore",
    leave: "Leave Sync…",
    write_back: "Write items from other devices to the clipboard",
    write_back_risk: "Risk: what another device copies lands on this clipboard and may be pasted by mistake.",
    clear_everywhere: "Clearing the history also clears the other devices",
    ask_remove: "Remove {} from sync? It is disconnected at once and can never join again with this identity.",
    ask_leave: "Leave sync on this computer? Its sync identity and keys are forgotten; the history stays. The other devices list this computer until one of them removes it.",
    ask_forget_networks: "Forget every approved network? Sync stops listening until a network is approved again.",
    ask_sync_on: "Switch sync on? This computer then sends and receives clipboard items with the paired devices on approved networks.",
    ask_this_network: "Let sync use the network this computer is on now? Paired devices on it can then connect and sync clipboard items.",
    invalid_name: "A device name has 1 to 32 characters, without spaces at either end.",
    not_set_up_hint: "Not paired yet. Use Sync → Add a Device… or Join a Device…",
    another_device: "another device",
    add_title: "Add a Device",
    join_title: "Join a Device",
    show_code: "Show Code",
    join: "Join",
    code_label: "Code or QR text from the other device:",
    add_hint: "On the other device choose Join a Device, then scan the QR code or type the code.",
    code: "Code: {}",
    window_code: "Window code: {}",
    this_fingerprint: "This computer: {}",
    closes_in: "Closes in {}",
    peer_connected: "A device connected. Waiting for its code…",
    wrong_code_tried: "A device tried a wrong code (three close the window).",
    other_refused: "Another device tried to connect while this one was pairing. If you did not expect that, cancel and start again.",
    looking: "Looking for the other device…",
    choose_window: "Several devices are pairing. Choose the window code the other screen shows, then Join.",
    window_entry: "Window {} · closes in {}",
    check: "Pairing with {} ({}).\nThis device: {}\n{}: {}\nCheck code: {}\nCheck that the other screen shows the same check code and the same two fingerprints.",
    they_match: "They Match",
    they_differ: "They Don't Match",
    waiting_other: "Waiting for the other device…",
    paired: "Paired with {}.",
    paired_sync_off: "Sync is off on this computer: choose Turn On Sync to start.",
    turn_on: "Turn On Sync",
    cancel: "Cancel",
    default_name: "Linux computer",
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
    removed_notice: "{} removed this computer from sync. Sync stopped; to pair again, open Sync → Devices… and leave sync.",
    paused_title: "Sync paused with a device",
    paused_notice: "Sync with {} is paused: {}. Click to open Devices and resume it.",
};

pub(super) const SYNC_CHINESE: SyncStrings = SyncStrings {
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
    key_exhausted: "同步密钥已用尽：请重新配对设备（先在每台设备上退出同步，再配对）",
    key_failed: "同步密钥未能更新，将在下次设备变动时重试",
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
    ask_sync_on: "要开启同步吗？开启后，本机会在已批准的网络上与已配对的设备互相收发剪贴板条目。",
    ask_this_network: "要允许同步使用本机当前所在的网络吗？此网络上已配对的设备将可以连接并同步剪贴板条目。",
    invalid_name: "设备名称为 1 到 32 个字符，首尾不能有空格。",
    not_set_up_hint: "尚未配对。请使用“同步 → 添加设备…”或“加入设备…”。",
    another_device: "另一台设备",
    add_title: "添加设备",
    join_title: "加入设备",
    show_code: "显示配对码",
    join: "加入",
    code_label: "另一台设备的配对码或二维码文字：",
    add_hint: "在另一台设备上选择“加入设备”，然后扫描二维码或输入配对码。",
    code: "配对码：{}",
    window_code: "窗口码：{}",
    this_fingerprint: "本机：{}",
    closes_in: "{} 后关闭",
    peer_connected: "有设备已连接，正在等待它的配对码…",
    wrong_code_tried: "有设备输入了错误的配对码（错误 3 次将关闭窗口）。",
    other_refused: "配对期间有另一台设备尝试连接。如果这不在你的预料之中，请取消并重新开始。",
    looking: "正在查找另一台设备…",
    choose_window: "有多台设备正在配对。请选择另一台设备屏幕上显示的窗口码，然后点击“加入”。",
    window_entry: "窗口 {} · {} 后关闭",
    check: "正在与 {}（{}）配对。\n本机：{}\n{}：{}\n校验码：{}\n请确认另一台设备屏幕上显示的校验码和这两个指纹都与此处相同。",
    they_match: "一致",
    they_differ: "不一致",
    waiting_other: "正在等待另一台设备…",
    paired: "已与 {} 配对。",
    paired_sync_off: "本机尚未开启同步：点击“开启同步”即可开始。",
    turn_on: "开启同步",
    cancel: "取消",
    default_name: "Linux 电脑",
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
};

#[cfg(test)]
mod tests {
    use super::*;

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
                sync.window_code,
                sync.this_fingerprint,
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
            for text in [sync.ask_sync_on, sync.ask_this_network, sync.other_refused] {
                assert!(!text.contains("{}"), "{text}");
            }
            assert!(!sync.this_device.contains("PC"));
        }
    }
}
