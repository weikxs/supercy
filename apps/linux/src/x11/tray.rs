//! The tray icon, a `StatusNotifierItem` over D-Bus (KDE, Xfce, Cinnamon, MATE, and GNOME with
//! the `AppIndicator` extension). Its menu runs on `ksni`'s thread and sends the chosen entry to
//! the main thread.

use async_channel::Sender;
use cy_ffi::{Settings, SyncState};
use ksni::blocking::{Handle, TrayMethods as _};
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem};

use super::{APP_ID, Event, log};
use crate::image;
use crate::preferences::{self, LANGUAGES, Preference, SEARCH_MODES, SHORTCUTS};
use crate::strings::Strings;
use crate::sync::menu::{self as sync_menu, SyncItem, SyncMenuState};

/// What the tray asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayAction {
    /// Show the history.
    OpenHistory,
    /// Pause or resume recording.
    TogglePause,
    /// Change a core setting.
    Preference(Preference),
    /// Start at login, or not.
    ToggleStartAtLogin,
    /// Clear the history (after asking).
    ClearHistory,
    /// An entry of the Sync submenu.
    Sync(SyncItem),
    /// Quit.
    Quit,
}

/// What the menu shows.
#[derive(Clone, Debug)]
pub(crate) struct MenuState {
    /// The interface texts.
    pub(crate) strings: &'static Strings,
    /// Whether recording is paused.
    pub(crate) paused: bool,
    /// Whether Supercy starts at login.
    pub(crate) start_at_login: bool,
    /// The core settings; `None` when they could not be read.
    pub(crate) settings: Option<Settings>,
    /// What the Sync submenu shows; `None` when sync's state could not be read.
    pub(crate) sync: Option<SyncMenuState>,
}

/// The running tray icon.
pub(crate) struct Tray(Handle<SupercyTray>);

impl Tray {
    /// Shows the icon; `None` when the session bus is not there. Without a tray host (GNOME
    /// without the extension, or CI) the icon waits for one, and the app works from its shortcut.
    pub(crate) fn start(state: MenuState, events: Sender<Event>) -> Option<Self> {
        let icon = image::decode_png(include_bytes!("../../assets/supercy.png"))
            .map(|rgba| Icon {
                width: i32::try_from(rgba.width).unwrap_or(0),
                height: i32::try_from(rgba.height).unwrap_or(0),
                data: image::argb32(&rgba),
            })
            .into_iter()
            .collect();
        let tray = SupercyTray {
            state,
            events,
            icon,
        };
        match tray.assume_sni_available(true).spawn() {
            Ok(handle) => Some(Self(handle)),
            Err(error) => {
                log(&format!("no tray icon: {error}"));
                None
            }
        }
    }

    /// Shows `state` in the menu.
    pub(crate) fn update(&self, state: MenuState) {
        let _ = self.0.update(|tray| tray.state = state);
    }
}

/// The `ksni` tray.
pub(crate) struct SupercyTray {
    state: MenuState,
    events: Sender<Event>,
    icon: Vec<Icon>,
}

impl SupercyTray {
    fn send(&self, action: TrayAction) {
        let _ = self.events.try_send(Event::Tray(action));
    }
}

impl ksni::Tray for SupercyTray {
    fn id(&self) -> String {
        "supercy".to_owned()
    }

    fn title(&self) -> String {
        self.state.strings.app_name.to_owned()
    }

    fn icon_name(&self) -> String {
        APP_ID.to_owned()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let strings = self.state.strings;
        let description = self
            .state
            .sync
            .as_ref()
            .filter(|sync| sync.status.state != SyncState::NotSetUp)
            .map(|sync| sync_menu::status_line(sync.status, &strings.sync))
            .unwrap_or_default();
        ksni::ToolTip {
            title: strings.app_name.to_owned(),
            description,
            ..ksni::ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::OpenHistory);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu(&self.state)
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        // Keep the icon ready for when a tray host appears.
        true
    }
}

fn menu(state: &MenuState) -> Vec<MenuItem<SupercyTray>> {
    let strings = state.strings;
    let pause = if state.paused {
        strings.resume
    } else {
        strings.pause
    };
    vec![
        standard(strings.open_history, TrayAction::OpenHistory),
        standard(pause, TrayAction::TogglePause),
        MenuItem::Separator,
        SubMenu {
            label: strings.preferences.to_owned(),
            submenu: preferences_menu(state),
            ..SubMenu::default()
        }
        .into(),
        standard(strings.clear_history, TrayAction::ClearHistory),
        MenuItem::Separator,
        SubMenu {
            label: strings.sync.menu.to_owned(),
            submenu: sync_items(state),
            ..SubMenu::default()
        }
        .into(),
        MenuItem::Separator,
        standard(strings.quit, TrayAction::Quit),
    ]
}

/// The Sync submenu: sync's state, then each entry, offered only when it can be done.
fn sync_items(state: &MenuState) -> Vec<MenuItem<SupercyTray>> {
    let strings = &state.strings.sync;
    let Some(sync) = &state.sync else {
        return Vec::new();
    };
    let mut items = vec![
        StandardItem {
            label: sync_menu::status_line(sync.status, strings),
            enabled: false,
            ..StandardItem::default()
        }
        .into(),
    ];
    for entry in sync_menu::entries(sync) {
        if entry.separated {
            items.push(MenuItem::Separator);
        }
        let label = sync_menu::label(entry.item, strings).to_owned();
        let action = TrayAction::Sync(entry.item);
        let activate = Box::new(move |tray: &mut SupercyTray| tray.send(action));
        let checkable = matches!(
            entry.item,
            SyncItem::Enabled | SyncItem::Paused | SyncItem::ThisNetwork
        );
        items.push(if checkable {
            CheckmarkItem {
                label,
                checked: entry.checked,
                enabled: entry.enabled,
                activate,
                ..CheckmarkItem::default()
            }
            .into()
        } else {
            StandardItem {
                label,
                enabled: entry.enabled,
                activate,
                ..StandardItem::default()
            }
            .into()
        });
    }
    items
}

fn preferences_menu(state: &MenuState) -> Vec<MenuItem<SupercyTray>> {
    let strings = state.strings;
    let mut items = Vec::new();
    if let Some(settings) = &state.settings {
        let group = |label: &str, choices: Vec<Preference>| -> MenuItem<SupercyTray> {
            SubMenu {
                label: label.to_owned(),
                submenu: vec![radio(choices, settings, strings)],
                ..SubMenu::default()
            }
            .into()
        };
        items.push(group(
            strings.language,
            LANGUAGES.map(Preference::Language).to_vec(),
        ));
        items.push(group(
            strings.search,
            SEARCH_MODES.map(Preference::Search).to_vec(),
        ));
        items.push(group(
            strings.shortcut,
            SHORTCUTS.map(Preference::Shortcut).to_vec(),
        ));
        for switch in [
            Preference::PasteAutomatically,
            Preference::PastePlainByDefault,
        ] {
            items.push(check(
                &switch.label(strings),
                switch.is_on(settings),
                TrayAction::Preference(switch),
            ));
        }
        items.push(MenuItem::Separator);
    }
    items.push(check(
        strings.start_at_login,
        state.start_at_login,
        TrayAction::ToggleStartAtLogin,
    ));
    items
}

fn standard(label: &str, action: TrayAction) -> MenuItem<SupercyTray> {
    StandardItem {
        label: label.to_owned(),
        activate: Box::new(move |tray: &mut SupercyTray| tray.send(action)),
        ..StandardItem::default()
    }
    .into()
}

fn check(label: &str, checked: bool, action: TrayAction) -> MenuItem<SupercyTray> {
    CheckmarkItem {
        label: label.to_owned(),
        checked,
        activate: Box::new(move |tray: &mut SupercyTray| tray.send(action)),
        ..CheckmarkItem::default()
    }
    .into()
}

fn radio(
    choices: Vec<Preference>,
    settings: &Settings,
    strings: &Strings,
) -> MenuItem<SupercyTray> {
    let options = choices
        .iter()
        .map(|choice| RadioItem {
            label: choice.label(strings),
            ..RadioItem::default()
        })
        .collect();
    RadioGroup {
        selected: preferences::selected(&choices, settings),
        select: Box::new(move |tray: &mut SupercyTray, index| {
            if let Some(choice) = choices.get(index) {
                tray.send(TrayAction::Preference(*choice));
            }
        }),
        options,
    }
    .into()
}
