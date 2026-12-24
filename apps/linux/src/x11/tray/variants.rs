//! The tray's D-Bus interfaces as introspection XML, and its content (from [`crate::tray`]) as
//! `GVariant`s in the types they declare.

use gtk4::glib::Variant;
use gtk4::glib::variant::{DictEntry, ObjectPath, ToVariant};

use super::super::APP_ID;
use crate::tray::{ITEM_ID, Layout, Properties, Tooltip, Value};

/// Where the item is served.
pub(super) const ITEM_PATH: &str = "/StatusNotifierItem";
/// Where its menu is served.
pub(super) const MENU_PATH: &str = "/MenuBar";
/// The item's interface.
pub(super) const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
/// The menu's interface.
pub(super) const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
/// The `com.canonical.dbusmenu` version spoken.
const MENU_VERSION: u32 = 3;

/// `org.kde.StatusNotifierItem`, as KDE, Xfce, Cinnamon, MATE and the GNOME extension read it.
pub(super) const ITEM_XML: &str = r#"<node>
 <interface name="org.kde.StatusNotifierItem">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="WindowId" type="i" access="read"/>
  <property name="IconThemePath" type="s" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconPixmap" type="a(iiay)" access="read"/>
  <property name="OverlayIconName" type="s" access="read"/>
  <property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionIconName" type="s" access="read"/>
  <property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionMovieName" type="s" access="read"/>
  <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  <method name="ContextMenu">
   <arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/>
  </method>
  <method name="Activate">
   <arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/>
  </method>
  <method name="SecondaryActivate">
   <arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/>
  </method>
  <method name="Scroll">
   <arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/>
  </method>
  <signal name="NewTitle"/>
  <signal name="NewIcon"/>
  <signal name="NewAttentionIcon"/>
  <signal name="NewOverlayIcon"/>
  <signal name="NewToolTip"/>
  <signal name="NewStatus"><arg name="status" type="s"/></signal>
 </interface>
</node>"#;

/// `com.canonical.dbusmenu`, version 3.
pub(super) const MENU_XML: &str = r#"<node>
 <interface name="com.canonical.dbusmenu">
  <property name="Version" type="u" access="read"/>
  <property name="TextDirection" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconThemePath" type="as" access="read"/>
  <method name="GetLayout">
   <arg name="parentId" type="i" direction="in"/>
   <arg name="recursionDepth" type="i" direction="in"/>
   <arg name="propertyNames" type="as" direction="in"/>
   <arg name="revision" type="u" direction="out"/>
   <arg name="layout" type="(ia{sv}av)" direction="out"/>
  </method>
  <method name="GetGroupProperties">
   <arg name="ids" type="ai" direction="in"/>
   <arg name="propertyNames" type="as" direction="in"/>
   <arg name="properties" type="a(ia{sv})" direction="out"/>
  </method>
  <method name="GetProperty">
   <arg name="id" type="i" direction="in"/>
   <arg name="name" type="s" direction="in"/>
   <arg name="value" type="v" direction="out"/>
  </method>
  <method name="Event">
   <arg name="id" type="i" direction="in"/>
   <arg name="eventId" type="s" direction="in"/>
   <arg name="data" type="v" direction="in"/>
   <arg name="timestamp" type="u" direction="in"/>
  </method>
  <method name="EventGroup">
   <arg name="events" type="a(isvu)" direction="in"/>
   <arg name="idErrors" type="ai" direction="out"/>
  </method>
  <method name="AboutToShow">
   <arg name="id" type="i" direction="in"/>
   <arg name="needUpdate" type="b" direction="out"/>
  </method>
  <method name="AboutToShowGroup">
   <arg name="ids" type="ai" direction="in"/>
   <arg name="updatesNeeded" type="ai" direction="out"/>
   <arg name="idErrors" type="ai" direction="out"/>
  </method>
  <signal name="ItemsPropertiesUpdated">
   <arg name="updatedProps" type="a(ia{sv})"/>
   <arg name="removedProps" type="a(ias)"/>
  </signal>
  <signal name="LayoutUpdated">
   <arg name="revision" type="u"/><arg name="parent" type="i"/>
  </signal>
  <signal name="ItemActivationRequested">
   <arg name="id" type="i"/><arg name="timestamp" type="u"/>
  </signal>
 </interface>
</node>"#;

/// An icon in the size it was drawn at: width, height and ARGB32 pixels in network byte order.
pub(super) type Pixmap = (i32, i32, Vec<u8>);

/// What the item's properties are read from.
pub(super) struct ItemContent<'a> {
    /// The item's title (the app's name).
    pub(super) title: &'a str,
    /// The tooltip.
    pub(super) tooltip: &'a Tooltip,
    /// The icon, for hosts that do not look it up by name.
    pub(super) icon: &'a [Pixmap],
}

/// A `org.kde.StatusNotifierItem` property; `None` for one the interface does not have.
pub(super) fn item_property(name: &str, item: &ItemContent<'_>) -> Option<Variant> {
    let no_icon: Vec<Pixmap> = Vec::new();
    Some(match name {
        "Category" => "ApplicationStatus".to_variant(),
        "Id" => ITEM_ID.to_variant(),
        "Title" => item.title.to_variant(),
        "Status" => "Active".to_variant(),
        "WindowId" => 0_i32.to_variant(),
        "Menu" => ObjectPath::try_from(MENU_PATH).ok()?.to_variant(),
        "ItemIsMenu" => false.to_variant(),
        "IconName" => APP_ID.to_variant(),
        "IconPixmap" => item.icon.to_vec().to_variant(),
        "IconThemePath" | "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" => {
            "".to_variant()
        }
        "OverlayIconPixmap" | "AttentionIconPixmap" => no_icon.to_variant(),
        "ToolTip" => (
            "",
            no_icon,
            item.tooltip.title.as_str(),
            item.tooltip.description.as_str(),
        )
            .to_variant(),
        _ => return None,
    })
}

/// A `com.canonical.dbusmenu` property; `None` for one the interface does not have.
pub(super) fn menu_property(name: &str) -> Option<Variant> {
    Some(match name {
        "Version" => MENU_VERSION.to_variant(),
        "TextDirection" => "ltr".to_variant(),
        "Status" => "normal".to_variant(),
        "IconThemePath" => Vec::<String>::new().to_variant(),
        _ => return None,
    })
}

/// A menu property's value.
pub(super) fn value(value: &Value) -> Variant {
    match value {
        Value::Str(text) => text.to_variant(),
        Value::Text(text) => text.to_variant(),
        Value::Bool(on) => on.to_variant(),
        Value::Int(number) => number.to_variant(),
    }
}

/// An item's properties, in their order, for an `a{sv}`.
pub(super) fn entries(properties: &Properties) -> Vec<DictEntry<String, Variant>> {
    properties
        .iter()
        .map(|(name, entry)| DictEntry::new((*name).to_owned(), value(entry)))
        .collect()
}

/// An item's properties as `a{sv}`, in their order (the tests look at them this way).
#[cfg(test)]
fn properties(properties: &Properties) -> Variant {
    entries(properties).to_variant()
}

/// A subtree as `(ia{sv}av)`.
pub(super) fn layout(layout: &Layout) -> Variant {
    let children: Vec<Variant> = layout.children.iter().map(self::layout).collect();
    (layout.id, entries(&layout.properties), children).to_variant()
}

#[cfg(test)]
mod tests {
    use cy_ffi::{Language, SyncState, SyncStatus};

    use super::*;
    use crate::strings::Strings;
    use crate::sync::menu::SyncMenuState;
    use crate::tray::{Menu, MenuState, items, tooltip};

    fn state() -> MenuState {
        MenuState {
            strings: Strings::for_language(Language::English, false),
            paused: false,
            start_at_login: false,
            settings: None,
            sync: Some(SyncMenuState {
                status: SyncStatus {
                    state: SyncState::Running,
                    connected: 1,
                },
                enabled: true,
                paused: false,
                networks: Vec::new(),
                key_problem: None,
            }),
        }
    }

    #[test]
    fn the_layout_has_the_declared_type_and_nests_submenus() {
        let menu = Menu::new(items(&state()));
        let variant = layout(&menu.layout(0, -1, &[]).unwrap());
        assert_eq!(variant.type_().as_str(), "(ia{sv}av)");
        assert_eq!(variant.child_value(0).get::<i32>(), Some(0));
        assert_eq!(
            variant.child_value(1).print(false).as_str(),
            "{'children-display': <'submenu'>}"
        );
        let children = variant.child_value(2);
        assert_eq!(children.n_children(), 10);
        let first = children.child_value(0).as_variant().unwrap();
        assert_eq!(first.type_().as_str(), "(ia{sv}av)");
        assert_eq!(first.child_value(0).get::<i32>(), Some(1));
        assert_eq!(
            first.child_value(1).print(false).as_str(),
            "{'label': <'Open History'>}"
        );
        assert_eq!(first.child_value(2).n_children(), 0);
        let separator = children.child_value(3).as_variant().unwrap();
        assert_eq!(
            separator.child_value(1).print(false).as_str(),
            "{'type': <'separator'>}"
        );
        let preferences = children.child_value(4).as_variant().unwrap();
        assert_eq!(preferences.child_value(2).n_children(), 1);
        let login = preferences
            .child_value(2)
            .child_value(0)
            .as_variant()
            .unwrap();
        assert_eq!(
            login.child_value(1).print(false).as_str(),
            "{'label': <'Start at Login'>, 'toggle-type': <'checkmark'>, 'toggle-state': <0>}"
        );
    }

    #[test]
    fn grey_entries_and_radio_choices_serialise_their_state() {
        let menu = Menu::new(items(&state()));
        let status = menu
            .ids()
            .find(|&id| menu.node(id).unwrap().item.label.starts_with("Sync: on"))
            .unwrap();
        let printed = properties(&menu.properties(status, &[]).unwrap())
            .print(false)
            .to_string();
        assert_eq!(
            printed,
            "{'label': <'Sync: on · 1 connected'>, 'enabled': <false>}"
        );
        let radio = vec![
            ("label", Value::Text("Fuzzy".to_owned())),
            ("toggle-type", Value::Str("radio")),
            ("toggle-state", Value::Int(1)),
        ];
        assert_eq!(
            properties(&radio).print(false).as_str(),
            "{'label': <'Fuzzy'>, 'toggle-type': <'radio'>, 'toggle-state': <1>}"
        );
        assert_eq!(properties(&Vec::new()).type_().as_str(), "a{sv}");
    }

    #[test]
    fn the_item_properties_have_their_declared_types() {
        let tip = tooltip(&state());
        let icon = vec![(2, 1, vec![255, 1, 2, 3, 255, 4, 5, 6])];
        let item = ItemContent {
            title: "Supercy",
            tooltip: &tip,
            icon: &icon,
        };
        let expected = [
            ("Category", "s", "'ApplicationStatus'"),
            ("Id", "s", "'supercy'"),
            ("Title", "s", "'Supercy'"),
            ("Status", "s", "'Active'"),
            ("WindowId", "i", "0"),
            ("IconThemePath", "s", "''"),
            ("Menu", "o", "'/MenuBar'"),
            ("ItemIsMenu", "b", "false"),
            ("IconName", "s", "'io.github.weikxs.Supercy'"),
            ("OverlayIconName", "s", "''"),
            ("OverlayIconPixmap", "a(iiay)", "[]"),
            ("AttentionIconName", "s", "''"),
            ("AttentionIconPixmap", "a(iiay)", "[]"),
            ("AttentionMovieName", "s", "''"),
        ];
        for (name, kind, printed) in expected {
            let value = item_property(name, &item).unwrap();
            assert_eq!(value.type_().as_str(), kind, "{name}");
            assert_eq!(value.print(false).as_str(), printed, "{name}");
        }
        let pixmap = item_property("IconPixmap", &item).unwrap();
        assert_eq!(pixmap.type_().as_str(), "a(iiay)");
        assert_eq!(pixmap.get::<Vec<Pixmap>>(), Some(icon.clone()));
        let tooltip = item_property("ToolTip", &item).unwrap();
        assert_eq!(tooltip.type_().as_str(), "(sa(iiay)ss)");
        assert_eq!(
            tooltip.print(false).as_str(),
            "('', [], 'Supercy', 'Sync: on · 1 connected')"
        );
        assert!(item_property("Nothing", &item).is_none());
    }

    #[test]
    fn the_menu_properties_say_version_3() {
        assert_eq!(menu_property("Version").unwrap().get::<u32>(), Some(3));
        assert_eq!(menu_property("TextDirection").unwrap().str(), Some("ltr"));
        assert_eq!(menu_property("Status").unwrap().str(), Some("normal"));
        assert_eq!(
            menu_property("IconThemePath").unwrap().type_().as_str(),
            "as"
        );
        assert!(menu_property("Nothing").is_none());
    }

    #[test]
    fn the_xml_declares_what_is_served() {
        use gtk4::gio;
        let item = gio::DBusNodeInfo::for_xml(ITEM_XML).unwrap();
        let item = item.lookup_interface(ITEM_INTERFACE).unwrap();
        for name in [
            "Category",
            "Id",
            "Title",
            "Status",
            "WindowId",
            "IconThemePath",
            "Menu",
            "ItemIsMenu",
            "IconName",
            "IconPixmap",
            "ToolTip",
        ] {
            assert!(item.lookup_property(name).is_some(), "{name}");
        }
        assert!(item.lookup_method("Activate").is_some());
        let menu = gio::DBusNodeInfo::for_xml(MENU_XML).unwrap();
        let menu = menu.lookup_interface(MENU_INTERFACE).unwrap();
        for name in [
            "GetLayout",
            "GetGroupProperties",
            "GetProperty",
            "Event",
            "EventGroup",
        ] {
            assert!(menu.lookup_method(name).is_some(), "{name}");
        }
        assert!(menu.lookup_signal("LayoutUpdated").is_some());
    }
}
