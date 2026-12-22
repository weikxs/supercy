//! A minimal `org.kde.StatusNotifierWatcher` for the smoke test (`--test-watcher <log>`, test
//! hooks only): it takes the watcher's name on the session bus, accepts items as a panel's
//! watcher does, and writes `watching` once it has the name and `registered <service>` for each
//! item to the log. The test then reads the item and its menu with `gdbus`, like a tray host.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib::{self, variant::ToVariant};

use super::super::log;

const NAME: &str = "org.kde.StatusNotifierWatcher";
const PATH: &str = "/StatusNotifierWatcher";

const XML: &str = r#"<node>
 <interface name="org.kde.StatusNotifierWatcher">
  <method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method>
  <method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method>
  <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
  <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
  <property name="ProtocolVersion" type="i" access="read"/>
  <signal name="StatusNotifierItemRegistered"><arg name="service" type="s"/></signal>
  <signal name="StatusNotifierItemUnregistered"><arg name="service" type="s"/></signal>
  <signal name="StatusNotifierHostRegistered"/>
 </interface>
</node>"#;

/// Runs the watcher until it loses its name (or is killed).
pub(crate) fn run(log_file: Option<&str>) -> ExitCode {
    let Some(log_file) = log_file.map(PathBuf::from) else {
        log("usage: --test-watcher <log file>");
        return ExitCode::from(2);
    };
    match serve(log_file) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&format!("the test watcher failed: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn serve(log_file: PathBuf) -> Result<(), glib::Error> {
    let main_loop = glib::MainLoop::new(None, false);
    let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let info = gio::DBusNodeInfo::for_xml(XML)?
        .lookup_interface(NAME)
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::NotFound, NAME))?;
    let items: Rc<RefCell<Vec<String>>> = Rc::default();
    let registered = Rc::clone(&items);
    let calls_log = log_file.clone();
    connection
        .register_object(PATH, &info)
        .method_call(
            move |connection, sender, _, _, method, parameters, invocation| {
                if method == "RegisterStatusNotifierItem" {
                    let service = parameters.child_value(0);
                    let service = service.str().unwrap_or_default();
                    // An item may pass its object path instead of a name: it is then at the
                    // caller's unique name.
                    let item = if service.starts_with('/') {
                        format!("{}{service}", sender.unwrap_or_default())
                    } else {
                        service.to_owned()
                    };
                    write_line(&calls_log, &format!("registered {item}"));
                    registered.borrow_mut().push(item.clone());
                    let _ = connection.emit_signal(
                        None,
                        PATH,
                        NAME,
                        "StatusNotifierItemRegistered",
                        Some(&(item,).to_variant()),
                    );
                }
                invocation.return_value(None);
            },
        )
        .property(move |_, _, _, _, name| match name {
            "RegisteredStatusNotifierItems" => items.borrow().to_variant(),
            "IsStatusNotifierHostRegistered" => true.to_variant(),
            _ => 0_i32.to_variant(),
        })
        .build()?;
    let acquired_log = log_file.clone();
    let quit = main_loop.clone();
    let _owner = gio::bus_own_name_on_connection(
        &connection,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        move |_, _| write_line(&acquired_log, "watching"),
        move |_, _| {
            write_line(&log_file, "lost");
            quit.quit();
        },
    );
    main_loop.run();
    Ok(())
}

fn write_line(file: &Path, line: &str) {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{line}");
    }
}
