//! Accessibility reads (Windows: UI Automation), over AT-SPI on the accessibility bus. Unknown counts as a password field, as on Windows.
use gio::glib::{Variant, VariantTy};
use gio::prelude::*;
use std::sync::OnceLock;
use std::time::Duration;

const ROLE_CHECK_BOX: u32 = 7;
const ROLE_CHECK_MENU_ITEM: u32 = 8;
const ROLE_COMBO_BOX: u32 = 11;
const ROLE_LIST_ITEM: u32 = 32;
const ROLE_MENU_ITEM: u32 = 35;
const ROLE_PAGE_TAB: u32 = 37;
const ROLE_PASSWORD_TEXT: u32 = 40;
const ROLE_PUSH_BUTTON: u32 = 43;
const ROLE_RADIO_BUTTON: u32 = 44;
const ROLE_RADIO_MENU_ITEM: u32 = 45;
const ROLE_SLIDER: u32 = 51;
const ROLE_TABLE_CELL: u32 = 56;
const ROLE_TEXT: u32 = 61;
const ROLE_TOGGLE_BUTTON: u32 = 62;
const ROLE_ENTRY: u32 = 79;
const ROLE_DOCUMENT_FRAME: u32 = 82;
const ROLE_LINK: u32 = 88;
const ROLE_TREE_ITEM: u32 = 91;
const ROLE_DOCUMENT_WEB: u32 = 95;
const STATE_ACTIVE: u32 = 1;
const STATE_FOCUSED: u32 = 12;
const STATE_SHOWING: u32 = 25;
const STATE_DEFUNCT: u32 = 6;
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const COLLECTION: &str = "org.a11y.atspi.Collection";
const TEXT_IFACE: &str = "org.a11y.atspi.Text";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const A11Y_STATUS: &str = "org.a11y.Status";
const NULL_PATH: &str = "/org/a11y/atspi/null";
const CONTROL_NODES: usize = 1500;
const CONTROL_BUDGET: Duration = Duration::from_millis(700);
/// Screen coordinates, the only kind the agent has.
const SCREEN: u32 = 0;

#[derive(Default)]
pub struct Uia;

/// An accessible object: the app's bus name and the object's path.
type Obj = (String, String);

fn bus() -> Option<&'static gio::DBusConnection> {
    static BUS: OnceLock<Option<gio::DBusConnection>> = OnceLock::new();
    BUS.get_or_init(|| {
        let addr = crate::theme::session_bus()?
            .call_sync(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                "org.a11y.Bus",
                "GetAddress",
                None,
                Some(VariantTy::new("(s)").ok()?),
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE,
            )
            .ok()?
            .child_value(0)
            .str()?
            .to_owned();
        let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        gio::DBusConnection::for_address_sync(&addr, flags, None, gio::Cancellable::NONE).ok()
    })
    .as_ref()
}

fn call(o: &Obj, iface: &str, method: &str, args: Option<Variant>, reply: &str) -> Option<Variant> {
    // A hung app must not hold the agent: 500 ms per call.
    bus()?
        .call_sync(
            Some(&o.0),
            &o.1,
            iface,
            method,
            args.as_ref(),
            Some(VariantTy::new(reply).ok()?),
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()
}

fn obj_of(v: &Variant) -> Option<Obj> {
    let (name, path) = (
        v.child_value(0).str()?.to_owned(),
        v.child_value(1).str()?.to_owned(),
    );
    (path != NULL_PATH && !name.is_empty()).then_some((name, path))
}

fn children(o: &Obj) -> Vec<Obj> {
    let Some(v) = call(o, ACCESSIBLE, "GetChildren", None, "(a(so))") else {
        return vec![];
    };
    v.child_value(0).iter().filter_map(|c| obj_of(&c)).collect()
}

fn states(o: &Obj) -> u64 {
    call(o, ACCESSIBLE, "GetState", None, "(au)")
        .map(|v| {
            bits(
                &v.child_value(0)
                    .iter()
                    .filter_map(|n| n.get::<u32>())
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap_or(0)
}

/// AT-SPI sends the state set as two 32-bit words, low word first.
fn bits(words: &[u32]) -> u64 {
    words.first().copied().unwrap_or(0) as u64 | (words.get(1).copied().unwrap_or(0) as u64) << 32
}

fn has(set: u64, state: u32) -> bool {
    set & (1 << state) != 0
}

fn role(o: &Obj) -> Option<u32> {
    call(o, ACCESSIBLE, "GetRole", None, "(u)")?
        .child_value(0)
        .get()
}

/// Every app window on screen, the active one first, with whether it is active.
fn windows() -> Vec<(Obj, bool)> {
    let root = (
        "org.a11y.atspi.Registry".to_owned(),
        "/org/a11y/atspi/accessible/root".to_owned(),
    );
    let mut wins: Vec<(Obj, bool)> = children(&root)
        .iter()
        // GNOME draws the title bars of X11 apps in a process of its own, with an "active" window for each.
        .filter(|a| name(a).as_deref() != Some("mutter-x11-frames"))
        .flat_map(children)
        .map(|w| {
            let s = states(&w);
            (w, s)
        })
        .filter(|(_, s)| has(*s, STATE_SHOWING))
        .map(|(w, s)| (w, has(s, STATE_ACTIVE)))
        .collect();
    wins.sort_by_key(|(_, active)| !active);
    wins
}

fn name(o: &Obj) -> Option<String> {
    let args = (ACCESSIBLE, "Name").to_variant();
    let v = call(o, PROPERTIES, "Get", Some(args), "(v)")?;
    v.child_value(0).as_variant()?.get()
}

/// The objects under a point, from the window down to the deepest one.
fn path_at(win: &Obj, x: i32, y: i32) -> Option<Vec<Obj>> {
    let inside = call(
        win,
        COMPONENT,
        "Contains",
        Some((x, y, SCREEN).to_variant()),
        "(b)",
    )?
    .child_value(0)
    .get::<bool>()?;
    if !inside {
        return None;
    }
    let mut path = vec![win.clone()];
    for _ in 0..64 {
        match call(
            path.last()?,
            COMPONENT,
            "GetAccessibleAtPoint",
            Some((x, y, SCREEN).to_variant()),
            "((so))",
        )
        .and_then(|v| obj_of(&v.child_value(0)))
        {
            Some(next) if !path.contains(&next) => path.push(next),
            _ => break,
        }
    }
    Some(path)
}

/// The focused object inside a window. Most toolkits answer in one call. GTK 4 cannot and Firefox leaves out its web
/// pages, so there the tree is walked, and the objects around the focused one come along (a GTK 4 password box holds the text
/// field that has the focus).
fn focused_in(win: &Obj) -> Option<Vec<Obj>> {
    let set = 1u64 << STATE_FOCUSED;
    let all = 1i32.to_variant(); // match everything listed; 0 is "invalid" and matches nothing
    let rule = Variant::tuple_from_iter([
        vec![set as i32, (set >> 32) as i32].to_variant(),
        all.clone(),
        std::collections::HashMap::<String, String>::new().to_variant(),
        all.clone(),
        Vec::<i32>::new().to_variant(),
        all.clone(),
        Vec::<String>::new().to_variant(),
        all,
        false.to_variant(),
    ]);
    let args = Variant::tuple_from_iter([
        rule,
        1u32.to_variant(), // in tree order; 0 is "invalid" here too
        1i32.to_variant(),
        true.to_variant(),
    ]);
    call(win, COLLECTION, "GetMatches", Some(args), "(a(so))")
        .and_then(|v| v.child_value(0).iter().find_map(|c| obj_of(&c)))
        .map(|o| vec![o])
        .or_else(|| walk(vec![win.clone()], &mut 2000))
}

/// Depth first through what is on screen, at most `left` objects.
fn walk(path: Vec<Obj>, left: &mut usize) -> Option<Vec<Obj>> {
    for c in children(path.last()?) {
        if *left == 0 || path.len() > 60 {
            return None;
        }
        *left -= 1;
        let s = states(&c);
        let mut next = path.clone();
        next.push(c);
        if has(s, STATE_FOCUSED) {
            // A web page counts as focused together with the field in it.
            return walk(next.clone(), left).or(Some(next));
        }
        if has(s, STATE_SHOWING) {
            if let Some(found) = walk(next, left) {
                return Some(found);
            }
        }
    }
    None
}

/// Whether the path ends in a password box. None when that could not be read.
fn any_password(path: Vec<Obj>) -> Option<bool> {
    for o in &path {
        if role(o)? == ROLE_PASSWORD_TEXT {
            return Some(true);
        }
    }
    let end = path.last()?;
    // Firefox reports only the page when its field had the focus before accessibility came on: any password box in it counts.
    if role(end)? == ROLE_DOCUMENT_WEB {
        return holds_password(end, &mut 2000);
    }
    Some(false)
}

/// A password box on screen inside `o`. None when there is too much to look through.
fn holds_password(o: &Obj, left: &mut usize) -> Option<bool> {
    for c in children(o) {
        *left = left.checked_sub(1)?;
        if role(&c)? == ROLE_PASSWORD_TEXT
            || (has(states(&c), STATE_SHOWING) && holds_password(&c, left)?)
        {
            return Some(true);
        }
    }
    Some(false)
}

/// Browsers and LibreOffice describe their windows only while the desktop says an assistive program is running. The agent
/// holds this while it works, or it could not tell a text field from a password box there.
pub struct Awake(bool);

impl Awake {
    pub fn new() -> Awake {
        let was_on = status("Get", (A11Y_STATUS, "IsEnabled").to_variant())
            .and_then(|v| v.child_value(0).as_variant()?.get::<bool>())
            .unwrap_or(true);
        if !was_on {
            set_enabled(true);
        }
        Awake(!was_on)
    }
}

fn set_enabled(on: bool) {
    status(
        "Set",
        (A11Y_STATUS, "IsEnabled", on.to_variant()).to_variant(),
    );
}

fn status(method: &str, args: Variant) -> Option<Variant> {
    crate::theme::session_bus()?
        .call_sync(
            Some("org.a11y.Bus"),
            "/org/a11y/bus",
            PROPERTIES,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()
}

impl Default for Awake {
    fn default() -> Awake {
        Awake::new()
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if self.0 {
            set_enabled(false); // the desktop keeps this setting, so it goes back to what the user had
        }
    }
}

fn active_window(wins: Vec<(Obj, bool)>, require_unique: bool) -> Option<Obj> {
    let mut active = wins.into_iter().filter(|(_, active)| *active);
    let (win, _) = active.next()?;
    if require_unique && active.next().is_some() {
        return None;
    }
    Some(win)
}

impl Uia {
    pub fn new() -> Uia {
        Uia
    }

    /// The name of the app whose window is active ("gnome-terminal-server", "gedit"). None when accessibility is off.
    pub fn active_app(&self) -> Option<String> {
        let (win, _) = windows().into_iter().find(|(_, active)| *active)?;
        let app = call(&win, ACCESSIBLE, "GetApplication", None, "((so))")
            .and_then(|v| obj_of(&v.child_value(0)))?;
        name(&app)
    }

    /// The process of the app whose window is active, from its connection to the accessibility bus.
    pub fn active_pid(&self) -> Option<u32> {
        self.active_pid_for(false)
    }

    pub(crate) fn active_pid_for(&self, require_unique: bool) -> Option<u32> {
        let win = active_window(windows(), require_unique)?;
        Self::window_pid(&win.0)
    }

    pub(crate) fn profile_pids() -> Vec<u32> {
        windows()
            .into_iter()
            .map(|((bus_name, _), _)| bus_name)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|name| Self::window_pid(&name))
            .collect()
    }

    fn window_pid(name: &str) -> Option<u32> {
        bus()?
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                Some(&(name,).to_variant()),
                Some(VariantTy::new("(u)").ok()?),
                gio::DBusCallFlags::NONE,
                500,
                gio::Cancellable::NONE,
            )
            .ok()?
            .child_value(0)
            .get::<u32>()
    }

    /// Selections come from PRIMARY or the clipboard, on X11 and Wayland alike.
    pub fn read(&self, _timeout: Duration) -> String {
        String::new()
    }

    /// Whether the element at a screen point is a password box (true also when unknown).
    pub fn password_at(&self, x: i32, y: i32) -> bool {
        windows()
            .iter()
            .find_map(|(w, _)| path_at(w, x, y))
            .and_then(any_password)
            .unwrap_or(true)
    }

    /// Whether the element with keyboard focus is a password box (true also when unknown).
    pub fn password_focused(&self) -> bool {
        windows()
            .iter()
            .filter(|(_, active)| *active)
            .find_map(|(w, _)| focused_in(w))
            .and_then(any_password)
            .unwrap_or(true)
    }

    /// The front window's interactive controls over AT-SPI within a node and time budget.
    pub fn controls(&self, timeout: Duration) -> Vec<Control> {
        let Some(win) = active_window(windows(), true) else {
            return vec![];
        };
        let budget = timeout.min(CONTROL_BUDGET);
        let started = std::time::Instant::now();
        let mut out = Vec::new();
        let mut queue = std::collections::VecDeque::from([win]);
        let mut seen = 0usize;
        while let Some(node) = queue.pop_front() {
            if seen >= CONTROL_NODES || started.elapsed() >= budget {
                break;
            }
            seen += 1;
            let st = states(&node);
            if !visible_control_state(st) {
                continue;
            }
            let r = role(&node);
            if r.is_none() || r == Some(ROLE_PASSWORD_TEXT) {
                continue;
            }
            if let Some(kind) = r.and_then(atspi_kind_of) {
                if let Some(ext) = call(
                    &node,
                    COMPONENT,
                    "GetExtents",
                    Some((SCREEN,).to_variant()),
                    "((iiii))",
                ) {
                    let tuple = ext.child_value(0);
                    let (x, y, w, h) = (
                        tuple.child_value(0).get::<i32>().unwrap_or(0),
                        tuple.child_value(1).get::<i32>().unwrap_or(0),
                        tuple.child_value(2).get::<i32>().unwrap_or(0),
                        tuple.child_value(3).get::<i32>().unwrap_or(0),
                    );
                    if let Some(rect) = extents_to_rect(x, y, w, h) {
                        out.push(Control {
                            kind,
                            name: name(&node).unwrap_or_default(),
                            rect,
                        });
                    }
                }
            }
            for child in children(&node) {
                queue.push_back(child);
            }
        }
        out
    }

    /// Non-sensitive `(kind, name)` of the focused AT-SPI control. Returns None for password fields or unknown state.
    pub fn focused_info(&self, _timeout: Duration) -> Option<(String, String)> {
        let win = active_window(windows(), true)?;
        let path = focused_in(&win)?;
        let end = path.last()?.clone();
        if any_password(path) != Some(false) {
            return None;
        }
        let kind = role(&end)
            .and_then(atspi_kind_of)
            .unwrap_or("control")
            .to_string();
        let label = name(&end).unwrap_or_default();
        Some((kind, label))
    }

    /// Checks whether the focused non-password AT-SPI text control contains `expected`.
    /// Field contents stay inside this function; returns None if password status is true or unknown.
    pub fn verify_typed(&self, expected: &str, _timeout: Duration) -> Option<bool> {
        if expected.is_empty() {
            return None;
        }
        let win = active_window(windows(), true)?;
        let path = focused_in(&win)?;
        let end = path.last()?.clone();
        if any_password(path) != Some(false) {
            return None;
        }
        let val = call(
            &end,
            TEXT_IFACE,
            "GetText",
            Some((0i32, -1i32).to_variant()),
            "(s)",
        )?
        .child_value(0)
        .get::<String>()?;
        Some(text_contains_expected(&val, expected))
    }

    /// FK-10: a window's controls and text for the companion panel. Not built on Linux yet (no AT-SPI walk): empty, so the
    /// panel sends the picture alone.
    pub fn window_text(&self, _window: isize, _timeout: Duration) -> Vec<Control> {
        vec![]
    }
}

fn atspi_kind_of(role: u32) -> Option<&'static str> {
    Some(match role {
        ROLE_PUSH_BUTTON | ROLE_TOGGLE_BUTTON => "button",
        ROLE_CHECK_BOX => "checkbox",
        ROLE_RADIO_BUTTON => "radio button",
        ROLE_COMBO_BOX => "dropdown",
        ROLE_TEXT | ROLE_ENTRY => "text box",
        ROLE_DOCUMENT_WEB | ROLE_DOCUMENT_FRAME => "document",
        ROLE_LINK => "link",
        ROLE_LIST_ITEM | ROLE_TABLE_CELL => "list item",
        ROLE_MENU_ITEM | ROLE_CHECK_MENU_ITEM | ROLE_RADIO_MENU_ITEM => "menu item",
        ROLE_PAGE_TAB => "tab",
        ROLE_TREE_ITEM => "tree item",
        ROLE_SLIDER => "slider",
        _ => return None,
    })
}

fn extents_to_rect(x: i32, y: i32, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    (w > 0 && h > 0).then_some((x, y, x.saturating_add(w), y.saturating_add(h)))
}

fn visible_control_state(st: u64) -> bool {
    has(st, STATE_SHOWING) && !has(st, STATE_DEFUNCT)
}

fn text_contains_expected(haystack: &str, expected: &str) -> bool {
    haystack
        .replace("\r\n", "\n")
        .contains(&expected.replace("\r\n", "\n"))
}

/// Same shape as on Windows: what a control is, its name and its rectangle in physical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub kind: &'static str,
    pub name: String,
    pub rect: (i32, i32, i32, i32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_requires_a_unique_active_window() {
        let a: Obj = ("a".into(), "/1".into());
        let b: Obj = ("b".into(), "/2".into());
        assert_eq!(active_window(vec![(a.clone(), false)], true), None);
        let mut wins = vec![(a.clone(), true), (b, false)];
        assert_eq!(active_window(wins.clone(), true), Some(a.clone()));
        wins[1].1 = true;
        assert_eq!(active_window(wins.clone(), true), None);
        assert_eq!(active_window(wins, false), Some(a));
    }

    #[test]
    fn state_words_become_one_set() {
        let set = bits(&[1 << STATE_FOCUSED | 1 << STATE_SHOWING, 1]);
        assert!(has(set, STATE_FOCUSED) && has(set, STATE_SHOWING) && has(set, 32));
        assert!(!has(set, STATE_ACTIVE));
        assert_eq!(bits(&[]), 0);
    }

    #[test]
    fn null_objects_are_dropped() {
        let v = |n: &str, p: &str| {
            Variant::tuple_from_iter([
                n.to_variant(),
                Variant::from(gio::glib::variant::ObjectPath::try_from(p.to_owned()).unwrap()),
            ])
        };
        assert_eq!(
            obj_of(&v(":1.5", "/org/a11y/atspi/accessible/7")),
            Some((":1.5".into(), "/org/a11y/atspi/accessible/7".into()))
        );
        assert_eq!(obj_of(&v(":1.5", NULL_PATH)), None);
        assert_eq!(obj_of(&v("", "/a")), None);
    }

    #[test]
    fn atspi_wire_values_keep_visible_entries_and_reject_defunct_controls() {
        assert!(visible_control_state((1 << 25) | (1 << 30)));
        assert!(!visible_control_state((1 << 25) | (1 << 6)));
        for (role, kind) in [
            (32, "list item"),
            (35, "menu item"),
            (56, "list item"),
            (61, "text box"),
            (79, "text box"),
            (91, "tree item"),
        ] {
            assert_eq!(atspi_kind_of(role), Some(kind));
        }
        assert_eq!(atspi_kind_of(60), None); // Terminal
    }

    #[test]
    fn atspi_helpers_filter_controls_and_verify_text() {
        assert_eq!(atspi_kind_of(ROLE_PUSH_BUTTON), Some("button"));
        assert_eq!(atspi_kind_of(ROLE_ENTRY), Some("text box"));
        assert_eq!(atspi_kind_of(ROLE_PASSWORD_TEXT), None);
        assert_eq!(extents_to_rect(10, 20, 80, 30), Some((10, 20, 90, 50)));
        assert_eq!(extents_to_rect(10, 20, 0, 30), None);
        assert!(visible_control_state(1u64 << STATE_SHOWING));
        assert!(!visible_control_state(
            (1u64 << STATE_SHOWING) | (1u64 << STATE_DEFUNCT)
        ));
        assert!(text_contains_expected(
            "line1\r\nhello world",
            "line1\nhello"
        ));
        assert!(!text_contains_expected("goodbye", "hello"));
    }
}
