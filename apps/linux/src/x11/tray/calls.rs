//! The `com.canonical.dbusmenu` methods: each call's reply, and the entries it clicked, from
//! the numbered menu. No bus here; `super` sends the reply and the clicks.

use gtk4::glib::Variant;
use gtk4::glib::variant::ToVariant;

use super::variants;
use crate::tray::{Menu, TrayAction};

/// The D-Bus error for a call with an unknown id or bad arguments.
const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
/// The D-Bus error for a method the interface does not have.
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";

/// A call's outcome.
#[derive(Debug, Default)]
pub(super) struct Answer {
    /// The out arguments, as a tuple; `None` when there are none.
    pub(super) reply: Option<Variant>,
    /// The entries clicked, in order.
    pub(super) clicked: Vec<TrayAction>,
}

/// A call refused, as a D-Bus error.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    /// The error's name.
    pub(super) name: &'static str,
    /// What went wrong.
    pub(super) message: String,
}

fn invalid(message: impl Into<String>) -> Refusal {
    Refusal {
        name: INVALID_ARGS,
        message: message.into(),
    }
}

fn replying(reply: Variant) -> Answer {
    Answer {
        reply: Some(reply),
        clicked: Vec::new(),
    }
}

/// Answers `method` with `parameters` (already checked against the introspection data) from
/// `menu` at `revision`.
pub(super) fn menu_call(
    menu: &Menu,
    revision: u32,
    method: &str,
    parameters: &Variant,
) -> Result<Answer, Refusal> {
    let bad = || invalid(format!("bad arguments for {method}"));
    match method {
        "GetLayout" => {
            let (parent, depth, names) = parameters
                .get::<(i32, i32, Vec<String>)>()
                .ok_or_else(bad)?;
            let layout = menu
                .layout(parent, depth, &names)
                .ok_or_else(|| invalid(format!("no menu item {parent}")))?;
            Ok(replying(Variant::tuple_from_iter([
                revision.to_variant(),
                variants::layout(&layout),
            ])))
        }
        "GetGroupProperties" => {
            let (ids, names) = parameters
                .get::<(Vec<i32>, Vec<String>)>()
                .ok_or_else(bad)?;
            let ids = if ids.is_empty() {
                menu.ids().collect()
            } else {
                ids
            };
            let found: Vec<_> = ids
                .into_iter()
                .filter_map(|id| Some((id, variants::entries(&menu.properties(id, &names)?))))
                .collect();
            Ok(replying((found,).to_variant()))
        }
        "GetProperty" => {
            let (id, name) = parameters.get::<(i32, String)>().ok_or_else(bad)?;
            let properties = menu
                .properties(id, std::slice::from_ref(&name))
                .ok_or_else(|| invalid(format!("no menu item {id}")))?;
            let (_, value) = properties
                .first()
                .ok_or_else(|| invalid(format!("menu item {id} has no {name}")))?;
            Ok(replying((variants::value(value),).to_variant()))
        }
        "Event" => {
            let id = parameters.child_value(0).get::<i32>().ok_or_else(bad)?;
            let event = parameters.child_value(1);
            menu.node(id)
                .ok_or_else(|| invalid(format!("no menu item {id}")))?;
            let clicked = event_on(menu, id, event.str().unwrap_or_default())?;
            Ok(Answer {
                reply: None,
                clicked: clicked.into_iter().collect(),
            })
        }
        "EventGroup" => event_group(menu, &parameters.child_value(0)),
        "AboutToShow" => {
            let (id,) = parameters.get::<(i32,)>().ok_or_else(bad)?;
            menu.node(id)
                .ok_or_else(|| invalid(format!("no menu item {id}")))?;
            // The menu is always up to date: nothing to refresh before it opens.
            Ok(replying((false,).to_variant()))
        }
        "AboutToShowGroup" => {
            let (ids,) = parameters.get::<(Vec<i32>,)>().ok_or_else(bad)?;
            let unknown: Vec<i32> = ids
                .iter()
                .copied()
                .filter(|&id| menu.node(id).is_none())
                .collect();
            if !ids.is_empty() && unknown.len() == ids.len() {
                return Err(invalid("none of the menu items exist"));
            }
            Ok(replying((Vec::<i32>::new(), unknown).to_variant()))
        }
        _ => Err(Refusal {
            name: UNKNOWN_METHOD,
            message: format!("no method {method}"),
        }),
    }
}

/// The action an event on the existing item `id` starts: only "clicked" starts one ("hovered",
/// "opened" and "closed" do nothing), and only on an entry that does something.
fn event_on(menu: &Menu, id: i32, event: &str) -> Result<Option<TrayAction>, Refusal> {
    if event != "clicked" {
        return Ok(None);
    }
    if id == 0 {
        return Err(invalid("the menu itself cannot be clicked"));
    }
    Ok(menu.action(id))
}

/// Several events in one call (`a(isvu)`); the reply lists the ids that do not exist.
fn event_group(menu: &Menu, events: &Variant) -> Result<Answer, Refusal> {
    if events.n_children() == 0 {
        return Err(invalid("no events"));
    }
    let mut unknown = Vec::new();
    let mut clicked = Vec::new();
    for event in events.iter() {
        let id = event.child_value(0).get::<i32>().unwrap_or(-1);
        let name = event.child_value(1);
        if menu.node(id).is_none() {
            unknown.push(id);
            continue;
        }
        clicked.extend(event_on(menu, id, name.str().unwrap_or_default())?);
    }
    if unknown.len() == events.n_children() {
        return Err(invalid("none of the menu items exist"));
    }
    Ok(Answer {
        reply: Some((unknown,).to_variant()),
        clicked,
    })
}

#[cfg(test)]
mod tests {
    use cy_ffi::Language;

    use super::*;
    use crate::strings::Strings;
    use crate::tray::{MenuState, STRUCTURE_IDS, items};

    fn menu(paused: bool) -> Menu {
        Menu::new(items(&MenuState {
            strings: Strings::for_language(Language::English, false),
            paused,
            start_at_login: false,
            settings: None,
            sync: None,
        }))
    }

    fn call(method: &str, parameters: &Variant) -> Result<Answer, Refusal> {
        menu_call(&menu(false), 7, method, parameters)
    }

    fn event(id: i32, name: &str) -> (i32, String, Variant, u32) {
        (id, name.to_owned(), 0_i32.to_variant(), 0_u32)
    }

    fn one_event(id: i32, name: &str) -> Variant {
        event(id, name).to_variant()
    }

    #[test]
    fn get_layout_replies_with_the_revision_and_the_tree() {
        let names: Vec<String> = Vec::new();
        let answer = call("GetLayout", &(0_i32, -1_i32, names).to_variant()).unwrap();
        let reply = answer.reply.unwrap();
        assert_eq!(reply.type_().as_str(), "(u(ia{sv}av))");
        assert_eq!(reply.child_value(0).get::<u32>(), Some(7));
        assert_eq!(reply.child_value(1).child_value(2).n_children(), 10);
        assert!(answer.clicked.is_empty());

        let only_labels = vec!["label".to_owned()];
        let pause = call("GetLayout", &(3_i32, 0_i32, only_labels).to_variant()).unwrap();
        assert_eq!(
            pause.reply.unwrap().print(false).as_str(),
            "(7, (3, {'label': <'Pause Recording'>}, []))"
        );
        let missing = call(
            "GetLayout",
            &(99_i32, -1_i32, Vec::<String>::new()).to_variant(),
        );
        assert_eq!(missing.unwrap_err().name, INVALID_ARGS);
    }

    #[test]
    fn get_group_properties_lists_the_items_asked_for_or_all() {
        let wanted = (vec![1_i32, 2, 99], vec!["label".to_owned()]).to_variant();
        let reply = call("GetGroupProperties", &wanted).unwrap().reply.unwrap();
        assert_eq!(reply.type_().as_str(), "(a(ia{sv}))");
        assert_eq!(
            reply.print(false).as_str(),
            "([(1, {'label': <'Open History'>}), (2, {'label': <'Take Screenshot'>})],)"
        );
        let all = (Vec::<i32>::new(), Vec::<String>::new()).to_variant();
        let reply = call("GetGroupProperties", &all).unwrap().reply.unwrap();
        assert_eq!(reply.child_value(0).n_children(), menu(false).ids().count());
    }

    #[test]
    fn get_property_returns_one_value_or_refuses() {
        let reply = call("GetProperty", &(1_i32, "label").to_variant())
            .unwrap()
            .reply
            .unwrap();
        assert_eq!(reply.type_().as_str(), "(v)");
        assert_eq!(reply.print(false).as_str(), "(<'Open History'>,)");
        let unset = call("GetProperty", &(1_i32, "toggle-type").to_variant());
        assert_eq!(unset.unwrap_err().name, INVALID_ARGS);
        let missing = call("GetProperty", &(99_i32, "label").to_variant());
        assert_eq!(missing.unwrap_err().name, INVALID_ARGS);
    }

    #[test]
    fn a_click_on_an_entry_starts_its_action() {
        let answer = call("Event", &one_event(3, "clicked")).unwrap();
        assert!(answer.reply.is_none());
        assert_eq!(answer.clicked, [TrayAction::TogglePause]);
        let resumed = menu_call(&menu(true), 1, "Event", &one_event(3, "clicked")).unwrap();
        assert_eq!(resumed.clicked, [TrayAction::TogglePause]);
        let shot = call("Event", &one_event(2, "clicked")).unwrap();
        assert_eq!(shot.clicked, [TrayAction::Capture]);
    }

    #[test]
    fn other_events_and_separators_do_nothing() {
        assert!(
            call("Event", &one_event(1, "hovered"))
                .unwrap()
                .clicked
                .is_empty()
        );
        assert!(
            call("Event", &one_event(0, "opened"))
                .unwrap()
                .clicked
                .is_empty()
        );
        assert!(
            call("Event", &one_event(STRUCTURE_IDS + 4, "clicked"))
                .unwrap()
                .clicked
                .is_empty()
        );
        assert_eq!(
            call("Event", &one_event(0, "clicked")).unwrap_err().name,
            INVALID_ARGS
        );
        assert_eq!(
            call("Event", &one_event(99, "clicked")).unwrap_err().name,
            INVALID_ARGS
        );
    }

    #[test]
    fn an_event_group_clicks_each_and_lists_unknown_ids() {
        let events = (vec![event(1, "clicked"), event(99, "clicked")],).to_variant();
        assert_eq!(events.type_().as_str(), "(a(isvu))");
        let answer = call("EventGroup", &events).unwrap();
        assert_eq!(answer.clicked, [TrayAction::OpenHistory]);
        assert_eq!(answer.reply.unwrap().print(false).as_str(), "([99],)");
    }

    #[test]
    fn about_to_show_needs_no_update() {
        let reply = call("AboutToShow", &(0_i32,).to_variant())
            .unwrap()
            .reply
            .unwrap();
        assert_eq!(reply.print(false).as_str(), "(false,)");
        assert!(call("AboutToShow", &(99_i32,).to_variant()).is_err());
        let group = call("AboutToShowGroup", &(vec![0_i32, 99],).to_variant())
            .unwrap()
            .reply
            .unwrap();
        assert_eq!(group.type_().as_str(), "(aiai)");
        assert_eq!(group.print(false).as_str(), "([], [99])");
        assert!(call("AboutToShowGroup", &(vec![99_i32],).to_variant()).is_err());
    }

    #[test]
    fn unknown_methods_are_refused() {
        let refusal = call("Nothing", &().to_variant()).unwrap_err();
        assert_eq!(refusal.name, UNKNOWN_METHOD);
    }
}
