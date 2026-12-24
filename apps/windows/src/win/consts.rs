//! Win32 constants the shell uses, with their documented values (kept here, so the shell does not
//! depend on where the bindings file each one).

// Window messages.
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_SETFONT: u32 = 0x0030;
/// `WM_SETREDRAW`: 0 stops a control drawing itself, 1 lets it draw again.
pub const WM_SETREDRAW: u32 = 0x000B;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_HOTKEY: u32 = 0x0312;
pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;
pub const WM_APP: u32 = 0x8000;

// The app's own messages: every `WM_APP + n` is listed here, so no two share a value.
/// `WM_APP + 1`: the tray icon's callback.
pub const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
/// `WM_APP + 2`: another start of Supercy asks this one to open the history (sent across
/// processes: the value never changes).
pub const WM_OPEN_HISTORY: u32 = WM_APP + 2;
/// `WM_APP + 3`: sync or a pairing queued notes for the window thread.
pub const WM_SYNC_NOTE: u32 = WM_APP + 3;
/// `WM_APP + 4`: a network card or route changed.
pub const WM_NETWORK_CHANGED: u32 = WM_APP + 4;
/// `WM_APP + 5`: a text recognition finished; `wparam` is the job's number.
pub const WM_TEXT_FOUND: u32 = WM_APP + 5;
/// `WM_APP + 20`: the editor's text box finished; `wparam` keeps or drops the text.
pub const WM_TEXT_DONE: u32 = WM_APP + 20;
/// Every message above, for the test that they differ.
#[cfg(test)]
pub const APP_MESSAGES: [u32; 6] = [
    WM_TRAY_CALLBACK,
    WM_OPEN_HISTORY,
    WM_SYNC_NOTE,
    WM_NETWORK_CHANGED,
    WM_TEXT_FOUND,
    WM_TEXT_DONE,
];
/// `WM_ACTIVATE`: the window lost activation.
pub const WA_INACTIVE: usize = 0;

// Window styles.
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
pub const ES_AUTOHSCROLL: u32 = 0x0080;
pub const LBS_NOTIFY: u32 = 0x0001;
pub const LBS_NOINTEGRALHEIGHT: u32 = 0x0100;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
/// `GetWindowLongPtrW` index of the window's own pointer.
pub const GWLP_USERDATA: i32 = -21;
/// `COLOR_WINDOW`: the background brush is the colour index plus one.
pub const COLOR_WINDOW: usize = 5;
pub const IDI_APPLICATION: usize = 32512;
pub const IDC_ARROW: usize = 32512;
pub const DEFAULT_GUI_FONT: i32 = 17;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
/// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.
pub const PER_MONITOR_AWARE_V2: isize = -4;

// Controls.
pub const EN_CHANGE: u32 = 0x0300;
pub const LBN_SELCHANGE: u32 = 1;
pub const LBN_DBLCLK: u32 = 2;
pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_RESETCONTENT: u32 = 0x0184;
pub const LB_SETCURSEL: u32 = 0x0186;
pub const LB_GETCURSEL: u32 = 0x0188;

// Tray and menus.
pub const NIM_ADD: u32 = 0;
pub const NIM_DELETE: u32 = 2;
pub const NIF_MESSAGE: u32 = 0x1;
pub const NIF_ICON: u32 = 0x2;
pub const NIF_TIP: u32 = 0x4;
pub const MF_STRING: u32 = 0x0;
pub const MF_SEPARATOR: u32 = 0x800;
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const TPM_NONOTIFY: u32 = 0x80;
pub const TPM_RETURNCMD: u32 = 0x100;

// Clipboard, memory, credentials, processes, input.
pub const GMEM_MOVEABLE: u32 = 0x2;
pub const CRED_TYPE_GENERIC: u32 = 1;
pub const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
pub const ERROR_NOT_FOUND: u32 = 1168;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
pub const INPUT_KEYBOARD: u32 = 1;
pub const KEYEVENTF_KEYUP: u32 = 0x2;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const MB_ICONINFORMATION: u32 = 0x40;
pub const MB_ICONERROR: u32 = 0x10;

// Registry, single instance, icons.
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const KEY_READ: u32 = 0x0002_0019;
pub const KEY_SET_VALUE: u32 = 0x0002;
pub const REG_SZ: u32 = 1;
pub const MF_CHECKED: u32 = 0x8;
/// `SM_CXSMICON`: the width of a small icon (the tray's).
pub const SM_CXSMICON: i32 = 49;
/// The icon format version `CreateIconFromResourceEx` expects.
pub const ICON_VERSION: u32 = 0x0003_0000;
pub const MF_POPUP: u32 = 0x10;
pub const ES_MULTILINE: u32 = 0x0004;
pub const ES_AUTOVSCROLL: u32 = 0x0040;
pub const ES_READONLY: u32 = 0x0800;

// Sync: the devices and pairing windows, the tray notices.
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_EX_CONTROLPARENT: u32 = 0x0001_0000;
pub const BS_AUTOCHECKBOX: u32 = 0x0003;
pub const BN_CLICKED: u32 = 0;
pub const BM_GETCHECK: u32 = 0x00F0;
pub const BM_SETCHECK: u32 = 0x00F1;
pub const BST_CHECKED: usize = 1;
pub const SS_BITMAP: u32 = 0x000E;
pub const STM_SETIMAGE: u32 = 0x0172;
pub const IMAGE_BITMAP: usize = 0;
/// `IDOK` and `IDCANCEL`: Enter and Esc in a window with dialog keys.
pub const IDOK: usize = 1;
pub const IDCANCEL: usize = 2;
/// `GA_ROOT`: the top-level window of a control.
pub const GA_ROOT: u32 = 2;
pub const MF_GRAYED: u32 = 0x1;
pub const MB_YESNO: u32 = 0x4;
pub const MB_ICONWARNING: u32 = 0x30;
pub const IDYES: i32 = 6;
pub const NIM_MODIFY: u32 = 1;
pub const NIF_INFO: u32 = 0x10;
pub const NIIF_INFO: u32 = 0x1;
pub const NIIF_WARNING: u32 = 0x2;
/// `NIN_BALLOONUSERCLICK` (`WM_USER + 5`): the notice was clicked.
pub const NIN_BALLOONUSERCLICK: u32 = 0x0405;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_own_messages_all_differ() {
        let distinct: std::collections::HashSet<_> = APP_MESSAGES.iter().collect();
        assert_eq!(distinct.len(), APP_MESSAGES.len());
        assert!(
            APP_MESSAGES
                .iter()
                .all(|message| (WM_APP..0xC000).contains(message))
        );
    }
}
