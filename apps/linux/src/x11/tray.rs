//! The tray icon, a `StatusNotifierItem` with its menu over `com.canonical.dbusmenu` (KDE, Xfce,
//! Cinnamon, MATE, and GNOME with the `AppIndicator` extension), served with GIO's D-Bus on the
//! main thread: the host's calls run in the GTK main loop next to the app, and a chosen entry is
//! queued for the app like the other threads' events. What the menu shows comes from
//! [`crate::tray`].
//!
//! The item owns `org.kde.StatusNotifierItem-<pid>-1` and registers it with the
//! `org.kde.StatusNotifierWatcher` whenever one appears, so it shows again when the panel
//! restarts. Without a watcher (GNOME without the extension, or CI) the icon waits for one, and
//! the app works from its shortcut.

mod calls;
mod variants;

use std::cell::RefCell;
use std::rc::Rc;

use async_channel::Sender;
use gtk4::gio;
use gtk4::glib::variant::ToVariant;
use gtk4::glib::{self, Variant};

use super::{Event, log};
use crate::image;
use crate::tray::{Menu, Tooltip, items, tooltip};
pub(crate) use crate::tray::{MenuState, TrayAction};
use variants::{ITEM_INTERFACE, ITEM_PATH, ItemContent, MENU_INTERFACE, MENU_PATH, Pixmap};

const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const BUS_NAME: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
/// The longest wait for the bus or the watcher, in milliseconds.
const CALL_TIMEOUT_MS: i32 = 5_000;
/// `RequestName` flag: fail rather than wait in a queue for the name.
const DO_NOT_QUEUE: u32 = 4;
/// `RequestName` reply: the name is ours.
const PRIMARY_OWNER: u32 = 1;

/// What the host reads; replaced as a whole on each update.
struct Content {
    title: String,
    tooltip: Tooltip,
    menu: Menu,
    /// Raised each time the menu changes, as `LayoutUpdated` tells the host.
    revision: u32,
}

impl Content {
    fn new(state: &MenuState, revision: u32) -> Self {
        Self {
            title: state.strings.app_name.to_owned(),
            tooltip: tooltip(state),
            menu: Menu::new(items(state)),
            revision,
        }
    }
}

/// The state the D-Bus handlers share with [`Tray`].
struct Shared {
    content: RefCell<Content>,
    icon: Vec<Pixmap>,
    events: Sender<Event>,
}

impl Shared {
    fn send(&self, action: TrayAction) {
        let _ = self.events.try_send(Event::Tray(action));
    }

    fn item_call(&self, method: &str, invocation: gio::DBusMethodInvocation) {
        match method {
            "Activate" => {
                self.send(TrayAction::OpenHistory);
                invocation.return_value(None);
            }
            // The host shows the menu from `Menu` itself; an error tells it so (as hosts that
            // call this first expect).
            "ContextMenu" => invocation.return_dbus_error(
                "org.freedesktop.DBus.Error.NotSupported",
                "the menu is served over com.canonical.dbusmenu",
            ),
            // SecondaryActivate and Scroll do nothing.
            _ => invocation.return_value(None),
        }
    }

    fn item_property(&self, name: &str) -> Variant {
        let content = self.content.borrow();
        let item = ItemContent {
            title: &content.title,
            tooltip: &content.tooltip,
            icon: &self.icon,
        };
        variants::item_property(name, &item).unwrap_or_else(|| "".to_variant())
    }

    fn menu_call(&self, method: &str, parameters: &Variant, invocation: gio::DBusMethodInvocation) {
        let answer = {
            let content = self.content.borrow();
            calls::menu_call(&content.menu, content.revision, method, parameters)
        };
        match answer {
            Ok(answer) => {
                invocation.return_value(answer.reply.as_ref());
                for action in answer.clicked {
                    self.send(action);
                }
            }
            Err(refusal) => invocation.return_dbus_error(refusal.name, &refusal.message),
        }
    }
}

/// The running tray icon.
pub(crate) struct Tray {
    connection: gio::DBusConnection,
    shared: Rc<Shared>,
    _watcher: gio::WatcherId,
}

impl Tray {
    /// Shows the icon; `None` when the session bus is not there.
    pub(crate) fn start(state: &MenuState, events: Sender<Event>) -> Option<Self> {
        Self::serve(state, events)
            .inspect_err(|error| log(&format!("no tray icon: {error}")))
            .ok()
    }

    fn serve(state: &MenuState, events: Sender<Event>) -> Result<Self, glib::Error> {
        let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let shared = Rc::new(Shared {
            content: RefCell::new(Content::new(state, 0)),
            icon: icon(),
            events,
        });
        serve_item(&connection, &shared)?;
        serve_menu(&connection, &shared)?;
        let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        own_name(&connection, &name)?;
        let watcher = gio::bus_watch_name_on_connection(
            &connection,
            WATCHER_NAME,
            gio::BusNameWatcherFlags::NONE,
            move |connection, _, _| register(&connection, &name),
            |_, _| {},
        );
        Ok(Self {
            connection,
            shared,
            _watcher: watcher,
        })
    }

    /// Shows `state`, telling the host what changed.
    pub(crate) fn update(&self, state: &MenuState) {
        let (title, tip, layout) = {
            let mut content = self.shared.content.borrow_mut();
            let mut next = Content::new(state, content.revision);
            let layout = next.menu != content.menu;
            if layout {
                next.revision = content.revision.wrapping_add(1);
            }
            let title = next.title != content.title;
            let tip = next.tooltip != content.tooltip;
            *content = next;
            (title, tip, layout.then_some(content.revision))
        };
        if title {
            self.emit(ITEM_PATH, ITEM_INTERFACE, "NewTitle", None);
        }
        if tip {
            self.emit(ITEM_PATH, ITEM_INTERFACE, "NewToolTip", None);
        }
        if let Some(revision) = layout {
            let parameters = (revision, 0_i32).to_variant();
            self.emit(
                MENU_PATH,
                MENU_INTERFACE,
                "LayoutUpdated",
                Some(&parameters),
            );
        }
    }

    fn emit(&self, path: &str, interface: &str, signal: &str, parameters: Option<&Variant>) {
        if let Err(error) = self
            .connection
            .emit_signal(None, path, interface, signal, parameters)
        {
            log(&format!("the tray could not say {signal}: {error}"));
        }
    }
}

/// The icon in the size it was drawn at, for hosts without the icon theme entry.
fn icon() -> Vec<Pixmap> {
    image::decode_png(include_bytes!("../../assets/supercy.png"))
        .map(|rgba| {
            (
                i32::try_from(rgba.width).unwrap_or(0),
                i32::try_from(rgba.height).unwrap_or(0),
                image::argb32(&rgba),
            )
        })
        .into_iter()
        .collect()
}

fn interface(xml: &str, name: &str) -> Result<gio::DBusInterfaceInfo, glib::Error> {
    gio::DBusNodeInfo::for_xml(xml)?
        .lookup_interface(name)
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::NotFound, name))
}

fn serve_item(connection: &gio::DBusConnection, shared: &Rc<Shared>) -> Result<(), glib::Error> {
    let info = interface(variants::ITEM_XML, ITEM_INTERFACE)?;
    let calls = Rc::clone(shared);
    let properties = Rc::clone(shared);
    connection
        .register_object(ITEM_PATH, &info)
        .method_call(move |_, _, _, _, method, _, invocation| calls.item_call(method, invocation))
        .property(move |_, _, _, _, name| properties.item_property(name))
        .build()?;
    Ok(())
}

fn serve_menu(connection: &gio::DBusConnection, shared: &Rc<Shared>) -> Result<(), glib::Error> {
    let info = interface(variants::MENU_XML, MENU_INTERFACE)?;
    let calls = Rc::clone(shared);
    connection
        .register_object(MENU_PATH, &info)
        .method_call(move |_, _, _, _, method, parameters, invocation| {
            calls.menu_call(method, &parameters, invocation);
        })
        .property(|_, _, _, _, name| {
            variants::menu_property(name).unwrap_or_else(|| "".to_variant())
        })
        .build()?;
    Ok(())
}

/// Takes the item's well-known name, which the watcher and the host address it by.
fn own_name(connection: &gio::DBusConnection, name: &str) -> Result<(), glib::Error> {
    let reply = connection.call_sync(
        Some(BUS_NAME),
        BUS_PATH,
        BUS_NAME,
        "RequestName",
        Some(&(name, DO_NOT_QUEUE).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
    )?;
    if reply.get::<(u32,)>() == Some((PRIMARY_OWNER,)) {
        Ok(())
    } else {
        Err(glib::Error::new(
            gio::IOErrorEnum::Exists,
            &format!("{name} is taken"),
        ))
    }
}

/// Tells the watcher (just started, or started again) about the item.
fn register(connection: &gio::DBusConnection, name: &str) {
    connection.call(
        Some(WATCHER_NAME),
        WATCHER_PATH,
        WATCHER_NAME,
        "RegisterStatusNotifierItem",
        Some(&(name,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        CALL_TIMEOUT_MS,
        gio::Cancellable::NONE,
        |result| {
            if let Err(error) = result {
                log(&format!("the tray host did not take the icon: {error}"));
            }
        },
    );
}
