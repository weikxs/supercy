//! The tray icon's content as plain data: the menu entries and what each does, numbered as
//! `com.canonical.dbusmenu` items with the properties a tray host reads, and the
//! `org.kde.StatusNotifierItem` title and tooltip. `x11::tray` only puts these on the bus; what
//! the tray shows is decided here and tested without GTK.

use cy_ffi::{Settings, SyncState};

use crate::preferences::{self, LANGUAGES, Preference, SEARCH_MODES, SHORTCUTS};
use crate::strings::Strings;
use crate::sync::menu::{self as sync_menu, SyncItem, SyncMenuState};

/// The item's `Id` property.
pub const ITEM_ID: &str = "supercy";

/// What the tray asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// Show the history.
    OpenHistory,
    /// Take a screenshot.
    Capture,
    /// Pause or resume recording.
    TogglePause,
    /// Change a core setting.
    Preference(Preference),
    /// Start at login, or not.
    ToggleStartAtLogin,
    /// Clear the history (after asking).
    ClearHistory,
    /// Record the copies of the ignored app at this index of the settings' list again.
    RecordAgain(usize),
    /// An entry of the Sync submenu.
    Sync(SyncItem),
    /// Quit.
    Quit,
}

/// What the menu shows.
#[derive(Clone, Debug)]
pub struct MenuState {
    /// The interface texts.
    pub strings: &'static Strings,
    /// Whether recording is paused.
    pub paused: bool,
    /// Whether Supercy starts at login.
    pub start_at_login: bool,
    /// The core settings; `None` when they could not be read.
    pub settings: Option<Settings>,
    /// What the Sync submenu shows; `None` when sync's state could not be read.
    pub sync: Option<SyncMenuState>,
}

/// How an entry looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A plain entry (or a submenu, when it has children).
    Standard,
    /// A line between entries.
    Separator,
    /// An entry with a tick; `true` when ticked.
    Check(bool),
    /// One choice of a group; `true` when it is the chosen one.
    Radio(bool),
}

/// One menu entry with its submenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// The text shown.
    pub label: String,
    /// How it looks.
    pub kind: Kind,
    /// Whether it can be chosen (shown grey otherwise).
    pub enabled: bool,
    /// What choosing it does.
    pub action: Option<TrayAction>,
    /// The submenu's entries.
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    fn new(label: &str, kind: Kind, action: Option<TrayAction>) -> Self {
        Self {
            label: label.to_owned(),
            kind,
            enabled: true,
            action,
            children: Vec::new(),
        }
    }

    fn standard(label: &str, action: TrayAction) -> Self {
        Self::new(label, Kind::Standard, Some(action))
    }

    fn separator() -> Self {
        Self::new("", Kind::Separator, None)
    }

    fn check(label: &str, checked: bool, action: TrayAction) -> Self {
        Self::new(label, Kind::Check(checked), Some(action))
    }

    fn submenu(label: &str, children: Vec<Self>) -> Self {
        Self {
            children,
            ..Self::new(label, Kind::Standard, None)
        }
    }

    fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }
}

/// The menu for `state`.
#[must_use]
pub fn items(state: &MenuState) -> Vec<MenuItem> {
    let strings = state.strings;
    let pause = if state.paused {
        strings.resume
    } else {
        strings.pause
    };
    vec![
        MenuItem::standard(strings.open_history, TrayAction::OpenHistory),
        MenuItem::standard(strings.shots.take_screenshot, TrayAction::Capture),
        MenuItem::standard(pause, TrayAction::TogglePause),
        MenuItem::separator(),
        MenuItem::submenu(strings.preferences, preferences_items(state)),
        MenuItem::standard(strings.clear_history, TrayAction::ClearHistory),
        MenuItem::separator(),
        MenuItem::submenu(strings.sync.menu, sync_items(state)),
        MenuItem::separator(),
        MenuItem::standard(strings.quit, TrayAction::Quit),
    ]
}

/// The Sync submenu: sync's state, then each entry, offered only when it can be done.
fn sync_items(state: &MenuState) -> Vec<MenuItem> {
    let strings = &state.strings.sync;
    let Some(sync) = &state.sync else {
        return Vec::new();
    };
    let status = sync_menu::status_line(sync.status, strings);
    let mut items = vec![MenuItem::new(&status, Kind::Standard, None).enabled(false)];
    for entry in sync_menu::entries(sync) {
        if entry.separated {
            items.push(MenuItem::separator());
        }
        let label = sync_menu::label(entry.item, strings);
        let action = TrayAction::Sync(entry.item);
        let checkable = matches!(
            entry.item,
            SyncItem::Enabled | SyncItem::Paused | SyncItem::ThisNetwork
        );
        let item = if checkable {
            MenuItem::check(label, entry.checked, action)
        } else {
            MenuItem::standard(label, action)
        };
        items.push(item.enabled(entry.enabled));
    }
    items
}

fn preferences_items(state: &MenuState) -> Vec<MenuItem> {
    let strings = state.strings;
    let mut items = Vec::new();
    if let Some(settings) = &state.settings {
        let group = |label: &str, choices: &[Preference]| {
            MenuItem::submenu(label, radio(choices, settings, strings))
        };
        items.push(group(
            strings.language,
            &LANGUAGES.map(Preference::Language)[..],
        ));
        items.push(group(
            strings.search,
            &SEARCH_MODES.map(Preference::Search)[..],
        ));
        items.push(group(
            strings.shortcut,
            &SHORTCUTS.map(Preference::Shortcut)[..],
        ));
        for switch in [
            Preference::PasteAutomatically,
            Preference::PastePlainByDefault,
        ] {
            items.push(MenuItem::check(
                &switch.label(strings),
                switch.is_on(settings),
                TrayAction::Preference(switch),
            ));
        }
        if !settings.ignored_apps.is_empty() {
            items.push(MenuItem::separator());
            items.push(MenuItem::submenu(
                strings.ignored_apps,
                ignored_items(&settings.ignored_apps),
            ));
        }
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::check(
        strings.start_at_login,
        state.start_at_login,
        TrayAction::ToggleStartAtLogin,
    ));
    items
}

/// The ignored apps, each ticked; choosing one records its copies again.
fn ignored_items(apps: &[String]) -> Vec<MenuItem> {
    apps.iter()
        .enumerate()
        .map(|(index, app)| MenuItem::check(app, true, TrayAction::RecordAgain(index)))
        .collect()
}

/// A group of choices, exactly one of them chosen (the first when the settings match none).
fn radio(choices: &[Preference], settings: &Settings, strings: &Strings) -> Vec<MenuItem> {
    let selected = preferences::selected(choices, settings);
    choices
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            MenuItem::new(
                &choice.label(strings),
                Kind::Radio(index == selected),
                Some(TrayAction::Preference(*choice)),
            )
        })
        .collect()
}

/// The tooltip's title and text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    /// The first line: the app's name.
    pub title: String,
    /// Below it: sync's state once sync is set up, otherwise nothing.
    pub description: String,
}

/// The tooltip for `state`.
#[must_use]
pub fn tooltip(state: &MenuState) -> Tooltip {
    let strings = state.strings;
    let description = state
        .sync
        .as_ref()
        .filter(|sync| sync.status.state != SyncState::NotSetUp)
        .map(|sync| sync_menu::status_line(sync.status, &strings.sync))
        .unwrap_or_default();
    Tooltip {
        title: strings.app_name.to_owned(),
        description,
    }
}

/// A property value of a menu item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A string.
    Str(&'static str),
    /// A string made at run time (labels).
    Text(String),
    /// A boolean.
    Bool(bool),
    /// A 32-bit integer.
    Int(i32),
}

/// A menu item's properties, in a fixed order, each only when it differs from the default.
pub type Properties = Vec<(&'static str, Value)>;

/// One item of the numbered menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The entry (its `children` are left empty; see [`Node::children`]).
    pub item: MenuItem,
    /// The ids of the submenu's entries.
    pub children: Vec<i32>,
}

/// The menu numbered for `DBusMenu`: the root is id 0, the entries follow in order, depth first.
/// The menu's shape hardly ever changes (only when the settings or sync's state cannot be read),
/// so an entry keeps its id across updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    nodes: Vec<Node>,
}

/// A subtree as `GetLayout` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The item's id.
    pub id: i32,
    /// Its properties.
    pub properties: Properties,
    /// Its submenu's entries, as deep as asked.
    pub children: Vec<Layout>,
}

impl Menu {
    /// Numbers `items` under a root.
    #[must_use]
    pub fn new(items: Vec<MenuItem>) -> Self {
        let mut menu = Self { nodes: Vec::new() };
        menu.add(MenuItem::submenu("", items));
        menu
    }

    /// Adds `item` and its submenu; returns its id.
    fn add(&mut self, mut item: MenuItem) -> i32 {
        let index = self.nodes.len();
        let children = std::mem::take(&mut item.children);
        self.nodes.push(Node {
            item,
            children: Vec::new(),
        });
        let ids = children.into_iter().map(|child| self.add(child)).collect();
        if let Some(node) = self.nodes.get_mut(index) {
            node.children = ids;
        }
        id_of(index)
    }

    /// The item with `id`.
    #[must_use]
    pub fn node(&self, id: i32) -> Option<&Node> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.nodes.get(index))
    }

    /// Every id, in order.
    pub fn ids(&self) -> impl Iterator<Item = i32> {
        (0..self.nodes.len()).map(id_of)
    }

    /// What clicking the item with `id` does; `None` for a separator, a submenu, a grey entry
    /// or an unknown id.
    #[must_use]
    pub fn action(&self, id: i32) -> Option<TrayAction> {
        let node = self.node(id)?;
        node.item.enabled.then_some(node.item.action).flatten()
    }

    /// The properties of the item with `id`, only those named in `filter` (all when it is
    /// empty).
    #[must_use]
    pub fn properties(&self, id: i32, filter: &[String]) -> Option<Properties> {
        let node = self.node(id)?;
        let mut properties = properties(&node.item, !node.children.is_empty());
        if !filter.is_empty() {
            properties.retain(|(name, _)| filter.iter().any(|wanted| wanted == name));
        }
        Some(properties)
    }

    /// The subtree under `parent`, `depth` levels deep (all of it when `depth` is negative).
    #[must_use]
    pub fn layout(&self, parent: i32, depth: i32, filter: &[String]) -> Option<Layout> {
        let node = self.node(parent)?;
        let children = if depth == 0 {
            Vec::new()
        } else {
            let below = depth.saturating_sub(1).max(-1);
            node.children
                .iter()
                .filter_map(|&child| self.layout(child, below, filter))
                .collect()
        };
        Some(Layout {
            id: parent,
            properties: self.properties(parent, filter)?,
            children,
        })
    }
}

fn id_of(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// An item's `DBusMenu` properties: the label first, then `type`, `enabled`, `toggle-type`,
/// `toggle-state` and `children-display`, each only when it is not the default.
fn properties(item: &MenuItem, has_children: bool) -> Properties {
    let mut properties = Vec::new();
    if !item.label.is_empty() {
        properties.push(("label", Value::Text(item.label.clone())));
    }
    if item.kind == Kind::Separator {
        properties.push(("type", Value::Str("separator")));
    }
    if !item.enabled {
        properties.push(("enabled", Value::Bool(false)));
    }
    let toggle = match item.kind {
        Kind::Check(on) => Some(("checkmark", on)),
        Kind::Radio(on) => Some(("radio", on)),
        Kind::Standard | Kind::Separator => None,
    };
    if let Some((toggle_type, on)) = toggle {
        properties.push(("toggle-type", Value::Str(toggle_type)));
        properties.push(("toggle-state", Value::Int(i32::from(on))));
    }
    if has_children {
        properties.push(("children-display", Value::Str("submenu")));
    }
    properties
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cy_ffi::{Language, SearchMode, SyncStatus};

    use super::*;
    use crate::keystore::MemoryKeystore;

    fn settings() -> Settings {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let engine =
            cy_ffi::SupercyEngine::open(path, Arc::new(MemoryKeystore::default()), 1).unwrap();
        engine.settings().unwrap()
    }

    fn sync_state(state: SyncState) -> SyncMenuState {
        SyncMenuState {
            status: SyncStatus {
                state,
                connected: 2,
            },
            enabled: true,
            paused: false,
            networks: Vec::new(),
        }
    }

    fn state() -> MenuState {
        MenuState {
            strings: Strings::for_language(Language::English, false),
            paused: false,
            start_at_login: true,
            settings: Some(settings()),
            sync: Some(sync_state(SyncState::NotSetUp)),
        }
    }

    fn labels(items: &[MenuItem]) -> Vec<&str> {
        items.iter().map(|item| item.label.as_str()).collect()
    }

    fn find<'a>(menu: &'a Menu, label: &str) -> (i32, &'a Node) {
        menu.ids()
            .filter_map(|id| Some((id, menu.node(id)?)))
            .find(|(_, node)| node.item.label == label)
            .unwrap_or_else(|| panic!("no entry {label}"))
    }

    fn text(label: &str) -> Value {
        Value::Text(label.to_owned())
    }

    #[test]
    fn the_menu_has_every_entry_in_order() {
        let items = items(&state());
        assert_eq!(
            labels(&items),
            [
                "Open History",
                "Take Screenshot",
                "Pause Recording",
                "",
                "Preferences",
                "Clear History…",
                "",
                "Sync",
                "",
                "Quit Supercy"
            ]
        );
        let preferences = &items[4].children;
        assert_eq!(
            labels(preferences),
            [
                "Language",
                "Search",
                "Shortcut",
                "Paste Automatically",
                "Paste as Plain Text by Default",
                "",
                "Ignored Apps (choose to record again)",
                "",
                "Start at Login"
            ]
        );
        assert_eq!(items[1].action, Some(TrayAction::Capture));
        assert_eq!(items[2].action, Some(TrayAction::TogglePause));
        assert_eq!(items[9].action, Some(TrayAction::Quit));
    }

    #[test]
    fn ignored_apps_are_listed_ticked_and_chosen_to_record_again() {
        let mut settings = settings();
        settings.ignored_apps = vec!["XTerm".to_owned(), "Calculator".to_owned()];
        let state = MenuState {
            settings: Some(settings),
            ..state()
        };
        let items = items(&state);
        let preferences = &items[4].children;
        let ignored = preferences
            .iter()
            .find(|item| item.label == "Ignored Apps (choose to record again)")
            .unwrap();
        assert_eq!(labels(&ignored.children), ["XTerm", "Calculator"]);
        assert_eq!(ignored.children[1].kind, Kind::Check(true));
        assert_eq!(ignored.children[1].action, Some(TrayAction::RecordAgain(1)));
        assert_eq!(
            preferences.last().map(|item| item.label.as_str()),
            Some("Start at Login")
        );
    }

    #[test]
    fn pause_turns_into_resume() {
        let paused = MenuState {
            paused: true,
            ..state()
        };
        let items = items(&paused);
        assert_eq!(items[2].label, "Resume Recording");
        assert_eq!(items[2].action, Some(TrayAction::TogglePause));
    }

    #[test]
    fn choices_are_radio_groups_with_the_setting_chosen() {
        let mut settings = settings();
        settings.search_mode = SearchMode::Regex;
        let state = MenuState {
            settings: Some(settings),
            ..state()
        };
        let items = items(&state);
        let search = &items[4].children[1];
        let chosen: Vec<_> = search.children.iter().map(|item| item.kind).collect();
        assert_eq!(
            chosen,
            [
                Kind::Radio(false),
                Kind::Radio(false),
                Kind::Radio(true),
                Kind::Radio(false)
            ]
        );
        assert_eq!(
            search.children[2].action,
            Some(TrayAction::Preference(Preference::Search(
                SearchMode::Regex
            )))
        );
    }

    #[test]
    fn without_settings_only_start_at_login_is_offered() {
        let state = MenuState {
            settings: None,
            start_at_login: false,
            ..state()
        };
        let items = items(&state);
        assert_eq!(labels(&items[4].children), ["Start at Login"]);
        assert_eq!(items[4].children[0].kind, Kind::Check(false));
    }

    #[test]
    fn the_sync_submenu_starts_with_its_state_and_greys_what_cannot_be_done() {
        let items = items(&state());
        let sync = &items[7].children;
        assert_eq!(sync[0].label, "Sync: not set up");
        assert!(!sync[0].enabled);
        assert_eq!(sync[0].action, None);
        let switch = &sync[1];
        assert_eq!(switch.kind, Kind::Check(false));
        assert!(!switch.enabled, "sync cannot be switched on before pairing");
        let join = sync
            .iter()
            .find(|item| item.action == Some(TrayAction::Sync(SyncItem::Join)))
            .unwrap();
        assert!(join.enabled);
        assert_eq!(join.kind, Kind::Standard);
        assert_eq!(
            sync.iter()
                .filter(|item| item.kind == Kind::Separator)
                .count(),
            2
        );
    }

    #[test]
    fn without_sync_state_the_sync_submenu_is_empty() {
        let state = MenuState {
            sync: None,
            ..state()
        };
        assert!(items(&state)[7].children.is_empty());
    }

    #[test]
    fn the_tooltip_names_sync_once_it_is_set_up() {
        assert_eq!(
            tooltip(&state()),
            Tooltip {
                title: "Supercy".to_owned(),
                description: String::new(),
            }
        );
        let running = MenuState {
            sync: Some(sync_state(SyncState::Running)),
            ..state()
        };
        let tip = tooltip(&running);
        assert_eq!(tip.title, "Supercy");
        assert!(tip.description.contains('2'), "{}", tip.description);
        let unknown = MenuState {
            sync: None,
            ..state()
        };
        assert_eq!(tooltip(&unknown).description, "");
    }

    #[test]
    fn ids_number_the_tree_depth_first_from_the_root() {
        let menu = Menu::new(items(&state()));
        let root = menu.node(0).unwrap();
        assert_eq!(root.children.len(), 10);
        assert_eq!(root.children[0], 1);
        assert_eq!(menu.node(1).unwrap().item.label, "Open History");
        assert_eq!(menu.node(2).unwrap().item.label, "Take Screenshot");
        assert_eq!(menu.node(3).unwrap().item.label, "Pause Recording");
        // Preferences (5) comes right after the separator (4), and its submenu follows it.
        assert_eq!(menu.node(5).unwrap().item.label, "Preferences");
        assert_eq!(menu.node(6).unwrap().item.label, "Language");
        assert_eq!(menu.node(7).unwrap().item.label, "System Language");
        let ids: Vec<i32> = menu.ids().collect();
        assert_eq!(
            ids,
            (0..i32::try_from(ids.len()).unwrap()).collect::<Vec<_>>()
        );
        assert!(menu.node(-1).is_none());
        assert!(menu.node(10_000).is_none());
    }

    #[test]
    fn ids_stay_the_same_when_the_state_changes() {
        let before = Menu::new(items(&state()));
        let after = Menu::new(items(&MenuState {
            paused: true,
            start_at_login: false,
            ..state()
        }));
        let (pause, _) = find(&before, "Pause Recording");
        let (resume, _) = find(&after, "Resume Recording");
        assert_eq!(pause, resume);
        assert_eq!(
            find(&before, "Start at Login").0,
            find(&after, "Start at Login").0
        );
    }

    #[test]
    fn clicks_map_to_actions_only_on_enabled_entries() {
        let menu = Menu::new(items(&state()));
        assert_eq!(menu.action(0), None, "the root");
        assert_eq!(menu.action(1), Some(TrayAction::OpenHistory));
        assert_eq!(menu.action(2), Some(TrayAction::Capture));
        assert_eq!(menu.action(3), Some(TrayAction::TogglePause));
        assert_eq!(menu.action(4), None, "a separator");
        assert_eq!(menu.action(5), None, "a submenu");
        let (switch, _) = find(&menu, "Sync On");
        assert_eq!(menu.action(switch), None, "grey before pairing");
        let (join, _) = find(&menu, "Join a Device…");
        assert_eq!(menu.action(join), Some(TrayAction::Sync(SyncItem::Join)));
        assert_eq!(menu.action(-3), None);
        assert_eq!(menu.action(9_999), None);
    }

    #[test]
    fn properties_are_set_only_where_they_differ_from_the_default() {
        let menu = Menu::new(items(&state()));
        assert_eq!(
            menu.properties(0, &[]).unwrap(),
            [("children-display", Value::Str("submenu"))]
        );
        assert_eq!(
            menu.properties(1, &[]).unwrap(),
            [("label", text("Open History"))]
        );
        assert_eq!(
            menu.properties(4, &[]).unwrap(),
            [("type", Value::Str("separator"))]
        );
        assert_eq!(
            menu.properties(5, &[]).unwrap(),
            [
                ("label", text("Preferences")),
                ("children-display", Value::Str("submenu"))
            ]
        );
        let (language, _) = find(&menu, "System Language");
        assert_eq!(
            menu.properties(language, &[]).unwrap(),
            [
                ("label", text("System Language")),
                ("toggle-type", Value::Str("radio")),
                ("toggle-state", Value::Int(1))
            ]
        );
        let (english, _) = find(&menu, "English");
        assert_eq!(
            menu.properties(english, &[]).unwrap()[2],
            ("toggle-state", Value::Int(0))
        );
        let (login, _) = find(&menu, "Start at Login");
        assert_eq!(
            menu.properties(login, &[]).unwrap(),
            [
                ("label", text("Start at Login")),
                ("toggle-type", Value::Str("checkmark")),
                ("toggle-state", Value::Int(1))
            ]
        );
        let (switch, _) = find(&menu, "Sync On");
        assert_eq!(
            menu.properties(switch, &[]).unwrap(),
            [
                ("label", text("Sync On")),
                ("enabled", Value::Bool(false)),
                ("toggle-type", Value::Str("checkmark")),
                ("toggle-state", Value::Int(0))
            ]
        );
        assert!(menu.properties(-1, &[]).is_none());
    }

    #[test]
    fn properties_can_be_filtered_by_name() {
        let menu = Menu::new(items(&state()));
        let (login, _) = find(&menu, "Start at Login");
        let wanted = ["toggle-state".to_owned(), "visible".to_owned()];
        assert_eq!(
            menu.properties(login, &wanted).unwrap(),
            [("toggle-state", Value::Int(1))]
        );
    }

    #[test]
    fn the_layout_follows_the_tree_as_deep_as_asked() {
        let menu = Menu::new(items(&state()));
        let full = menu.layout(0, -1, &[]).unwrap();
        assert_eq!(full.id, 0);
        assert_eq!(full.children.len(), 10);
        let preferences = &full.children[4];
        assert_eq!(preferences.id, 5);
        assert_eq!(
            preferences.children.len(),
            9,
            "with the default ignored apps"
        );
        assert_eq!(preferences.children[0].children.len(), 3, "the languages");

        let top = menu.layout(0, 1, &[]).unwrap();
        assert_eq!(top.children.len(), 10);
        assert!(top.children[4].children.is_empty());
        assert_eq!(
            top.children[4].properties, preferences.properties,
            "a submenu still says it has one"
        );

        assert!(menu.layout(0, 0, &[]).unwrap().children.is_empty());
        let sub = menu.layout(5, -1, &[]).unwrap();
        assert_eq!(sub, *preferences);
        assert!(menu.layout(500, -1, &[]).is_none());
    }

    #[test]
    fn the_layout_uses_the_filter_for_every_item() {
        let menu = Menu::new(items(&state()));
        let layout = menu.layout(0, -1, &["label".to_owned()]).unwrap();
        assert!(layout.properties.is_empty());
        assert_eq!(
            layout.children[0].properties,
            [("label", text("Open History"))]
        );
        assert!(layout.children[3].properties.is_empty(), "a separator");
    }
}
