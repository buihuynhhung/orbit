//! X11 selections (CLIPBOARD and PRIMARY): reading what another app offers, and offering data as the owner.
//! X11 has no clipboard storage: the app that copied serves the data on request. So "restoring" the clipboard means Orbit
//! becomes the owner and serves the saved formats, byte for byte, until something else is copied.
//! One connection, one hidden window and one thread that answers requests and passes replies to the waiting reader.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
    SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::CURRENT_TIME;

/// The data one selection holds: (target atom, bytes) per format.
pub type Items = Vec<(Atom, Vec<u8>)>;

/// Never saved or served: they describe the selection, they are not its content.
const META: [&str; 7] = [
    "TARGETS",
    "MULTIPLE",
    "TIMESTAMP",
    "SAVE_TARGETS",
    "DELETE",
    "INSERT_SELECTION",
    "INSERT_PROPERTY",
];
/// Biggest snapshot kept (a huge image copy is not worth holding in memory twice).
const MAX_SNAPSHOT: usize = 64 << 20;

#[derive(Clone, Copy)]
pub(crate) struct Version {
    pub owner: Window,
    pub(crate) generation: u64,
    time: u32,
}

impl Version {
    fn matches(self, owner: Option<Window>, generation: u64) -> bool {
        owner == Some(self.owner) && generation == self.generation
    }
}

pub struct Sel {
    generation: Mutex<u64>,
    conn: RustConnection,
    win: Window,
    pub clipboard: Atom,
    pub utf8: Atom,
    targets: Atom,
    incr: Atom,
    prop: Atom,
    names: Mutex<HashMap<String, Atom>>,
    owned: Mutex<HashMap<Atom, Items>>,
    /// Replies for the one read in progress.
    forward: Mutex<Option<Sender<Event>>>,
    read_lock: Mutex<()>,
    /// Requests answered from owned data, so a paste can tell when the app fetched it.
    served: AtomicU64,
}

pub fn sel() -> Option<&'static Sel> {
    static S: OnceLock<Option<Sel>> = OnceLock::new();
    static THREAD: OnceLock<()> = OnceLock::new();
    let s: &'static Sel = S.get_or_init(Sel::open).as_ref()?;
    THREAD.get_or_init(|| {
        std::thread::spawn(move || s.run());
    });
    Some(s)
}

impl Sel {
    fn open() -> Option<Sel> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let win = conn.generate_id().ok()?;
        conn.create_window(
            0,
            win,
            root,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .ok()?;
        conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .ok()?;
        let atom = |n: &str| -> Option<Atom> {
            Some(
                conn.intern_atom(false, n.as_bytes())
                    .ok()?
                    .reply()
                    .ok()?
                    .atom,
            )
        };
        let s = Sel {
            generation: Mutex::new(0),
            clipboard: atom("CLIPBOARD")?,
            utf8: atom("UTF8_STRING")?,
            targets: atom("TARGETS")?,
            incr: atom("INCR")?,
            prop: atom("ORBIT_SELECTION")?,
            conn,
            win,
            names: Mutex::new(HashMap::new()),
            owned: Mutex::new(HashMap::new()),
            forward: Mutex::new(None),
            read_lock: Mutex::new(()),
            served: AtomicU64::new(0),
        };
        s.conn.flush().ok()?;
        Some(s)
    }

    pub fn atom(&self, name: &str) -> Option<Atom> {
        if let Some(a) = lock(&self.names).get(name) {
            return Some(*a);
        }
        let a = self
            .conn
            .intern_atom(false, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        lock(&self.names).insert(name.to_string(), a);
        Some(a)
    }

    fn atom_name(&self, a: Atom) -> Option<String> {
        let r = self.conn.get_atom_name(a).ok()?.reply().ok()?;
        Some(String::from_utf8_lossy(&r.name).into_owned())
    }

    pub fn owner(&self, selection: Atom) -> Option<Window> {
        self.owner_id(selection).filter(|w| *w != x11rb::NONE)
    }

    // NONE means empty. A failed query must never authorize a destructive operation.
    fn owner_id(&self, selection: Atom) -> Option<Window> {
        Some(
            self.conn
                .get_selection_owner(selection)
                .ok()?
                .reply()
                .ok()?
                .owner,
        )
    }

    // The server rejects SetSelectionOwner with a time older than its last ownership
    // change, including another copy from the same client. Use a separate property
    // so a delayed selection response cannot supply the timestamp.
    pub(crate) fn version(&self, selection: Atom) -> Option<Version> {
        let _one = lock(&self.read_lock);
        let clock = self.atom("ORBIT_SELECTION_CLOCK")?;
        let (tx, rx) = channel();
        *lock(&self.forward) = Some(tx);
        let time = (|| {
            self.conn
                .change_property8(PropMode::REPLACE, self.win, clock, AtomEnum::STRING, &[0])
                .ok()?;
            self.conn.flush().ok()?;
            let deadline = Instant::now() + Duration::from_millis(300);
            loop {
                if let Event::PropertyNotify(e) = next(&rx, deadline)? {
                    if e.atom == clock && e.time != CURRENT_TIME {
                        return Some(e.time);
                    }
                }
            }
        })();
        *lock(&self.forward) = None;
        let generation = *lock(&self.generation);
        Some(Version {
            owner: self.owner_id(selection)?,
            generation,
            time: time?,
        })
    }

    pub(crate) fn unchanged(&self, selection: Atom, version: Version) -> bool {
        let generation = lock(&self.generation);
        version.matches(self.owner_id(selection), *generation)
    }

    pub fn resource_mask(&self) -> u32 {
        self.conn.setup().resource_id_mask
    }

    // ---- reading ----------------------------------------------------------------------------------------------------

    /// The bytes `selection` offers as `target`, or None (no owner, refused, or no answer within `timeout`).
    pub fn read(&self, selection: Atom, target: Atom, timeout: Duration) -> Option<Vec<u8>> {
        let _one = lock(&self.read_lock);
        let (tx, rx) = channel();
        *lock(&self.forward) = Some(tx);
        let out = self.read_locked(selection, target, timeout, &rx);
        *lock(&self.forward) = None;
        out
    }

    fn read_locked(
        &self,
        selection: Atom,
        target: Atom,
        timeout: Duration,
        rx: &Receiver<Event>,
    ) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let _ = self.conn.delete_property(self.win, self.prop);
        self.conn
            .convert_selection(self.win, selection, target, self.prop, CURRENT_TIME)
            .ok()?;
        self.conn.flush().ok()?;
        loop {
            match next(rx, deadline)? {
                Event::SelectionNotify(e) if e.selection == selection && e.target == target => {
                    if e.property == x11rb::NONE {
                        return None;
                    }
                    break;
                }
                _ => {}
            }
        }
        let r = self
            .conn
            .get_property(
                true,
                self.win,
                self.prop,
                AtomEnum::ANY,
                0,
                (MAX_SNAPSHOT / 4) as u32,
            )
            .ok()?
            .reply()
            .ok()?;
        if r.bytes_after != 0 || r.type_ == x11rb::NONE {
            return None;
        }
        if r.type_ != self.incr {
            if target == self.targets {
                if r.format != 32 || r.type_ != u32::from(AtomEnum::ATOM) {
                    return None;
                }
            } else if r.format != 8 {
                return None;
            }
            return Some(r.value);
        }
        // INCR: the owner sends the data in parts, each after we delete the previous one; an empty part ends it.
        let mut data = Vec::new();
        loop {
            match next(rx, deadline)? {
                Event::PropertyNotify(e)
                    if e.atom == self.prop && e.state == Property::NEW_VALUE =>
                {
                    let part = self
                        .conn
                        .get_property(
                            true,
                            self.win,
                            self.prop,
                            AtomEnum::ANY,
                            0,
                            (MAX_SNAPSHOT / 4) as u32,
                        )
                        .ok()?
                        .reply()
                        .ok()?;
                    let _ = self.conn.flush();
                    if part.bytes_after != 0 || part.format != 8 || part.type_ == x11rb::NONE {
                        return None;
                    }
                    if part.value.is_empty() {
                        return Some(data);
                    }
                    if part.value.len() > MAX_SNAPSHOT - data.len() {
                        return None;
                    }
                    data.extend_from_slice(&part.value);
                }
                _ => {}
            }
        }
    }

    /// The formats `selection` offers, content formats only.
    fn content_targets(&self, selection: Atom, timeout: Duration) -> Option<Vec<Atom>> {
        let raw = self.read(selection, self.targets, timeout)?;
        let (chunks, tail) = raw.as_chunks::<4>();
        if !tail.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for chunk in chunks {
            let atom = u32::from_ne_bytes(*chunk);
            let name = self.atom_name(atom)?;
            if !META.contains(&name.as_str()) && !out.contains(&atom) {
                out.push(atom);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    // ---- owning -----------------------------------------------------------------------------------------------------

    pub fn own(&self, selection: Atom, items: Items) -> bool {
        self.publish(selection, items, None).is_some()
    }

    pub(crate) fn publish(
        &self,
        selection: Atom,
        items: Items,
        expected: Option<Version>,
    ) -> Option<Version> {
        let mut generation = lock(&self.generation);
        let time = if let Some(v) = expected {
            if !v.matches(self.owner_id(selection), *generation) {
                return None;
            }
            v.time
        } else {
            CURRENT_TIME
        };
        // We can receive INCR, but can only serve a single ChangeProperty request.
        if items
            .iter()
            .any(|(_, data)| data.len() > self.conn.maximum_request_bytes().saturating_sub(28))
        {
            return None;
        }
        let owner = if items.is_empty() {
            x11rb::NONE
        } else {
            self.win
        };
        let mut owned = lock(&self.owned);
        self.conn
            .set_selection_owner(owner, selection, time)
            .ok()?
            .check()
            .ok()?;
        if self.owner_id(selection)? != owner {
            return None;
        }
        if items.is_empty() {
            owned.remove(&selection);
        } else {
            owned.insert(selection, items);
        }
        *generation += 1;
        Some(Version {
            owner,
            generation: *generation,
            time,
        })
    }

    pub fn served(&self) -> u64 {
        self.served.load(Ordering::SeqCst)
    }

    fn answer(&self, r: &SelectionRequestEvent) {
        // Old clients send no property: the target names it (ICCCM).
        let prop = if r.property == x11rb::NONE {
            r.target
        } else {
            r.property
        };
        let ok = {
            let owned = lock(&self.owned);
            match owned.get(&r.selection) {
                Some(items) if r.target == self.targets => {
                    let mut list: Vec<u32> = vec![self.targets];
                    list.extend(items.iter().map(|(t, _)| *t));
                    self.conn
                        .change_property32(
                            PropMode::REPLACE,
                            r.requestor,
                            prop,
                            AtomEnum::ATOM,
                            &list,
                        )
                        .is_ok()
                }
                Some(items) => match items.iter().find(|(t, _)| *t == r.target) {
                    Some((t, bytes)) => {
                        let ok = self
                            .conn
                            .change_property8(PropMode::REPLACE, r.requestor, prop, *t, bytes)
                            .is_ok();
                        if ok {
                            self.served.fetch_add(1, Ordering::SeqCst);
                        }
                        ok
                    }
                    None => false,
                },
                None => false,
            }
        };
        let ev = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: r.time,
            requestor: r.requestor,
            selection: r.selection,
            target: r.target,
            property: if ok { prop } else { x11rb::NONE },
        };
        let _ = self
            .conn
            .send_event(false, r.requestor, EventMask::NO_EVENT, ev);
        let _ = self.conn.flush();
    }

    fn run(&self) {
        while let Ok(ev) = self.conn.wait_for_event() {
            match ev {
                Event::SelectionRequest(r) => self.answer(&r),
                Event::SelectionClear(c) => {
                    let mut owned = lock(&self.owned);
                    if self.owner_id(c.selection) != Some(self.win) {
                        owned.remove(&c.selection);
                    }
                }
                e @ (Event::SelectionNotify(_) | Event::PropertyNotify(_)) => {
                    if let Some(tx) = lock(&self.forward).as_ref() {
                        let _ = tx.send(e);
                    }
                }
                _ => {}
            }
        }
    }
}

fn next(rx: &Receiver<Event>, deadline: Instant) -> Option<Event> {
    let left = deadline.checked_duration_since(Instant::now())?;
    rx.recv_timeout(left).ok()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Either every content target is restorable or the clipboard must be left alone.
pub(crate) fn snapshot(s: &Sel, selection: Atom) -> Option<(Version, Items)> {
    let version = s.version(selection)?;
    let items = if version.owner == x11rb::NONE {
        vec![]
    } else {
        let timeout = Duration::from_millis(300);
        let targets = s.content_targets(selection, timeout)?;
        let max_item = s.conn.maximum_request_bytes().saturating_sub(28);
        orbit_core::clipboard::collect_formats(targets, MAX_SNAPSHOT, |t| {
            s.read(selection, t, timeout)
                .filter(|data| data.len() <= max_item)
        })?
    };
    s.unchanged(selection, version).then_some((version, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_requires_same_owner_and_no_new_local_copy() {
        let v = Version {
            owner: 17,
            generation: 3,
            time: 42,
        };
        assert!(v.matches(Some(17), 3));
        assert!(!v.matches(None, 3));
        assert!(!v.matches(Some(0), 3));
        assert!(!v.matches(Some(18), 3));
        assert!(!v.matches(Some(17), 4));
    }

    /// Against the real X server when there is one; a private selection, so the user's clipboard is never touched.
    #[test]
    fn owning_reading_and_snapshotting_a_selection() {
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let Some(s) = sel() else { return };
        let private = s.atom("ORBIT_TEST_SELECTION").unwrap();
        let html = s.atom("text/html").unwrap();
        let both = vec![
            (s.utf8, b"hello".to_vec()),
            (html, b"<b>hello</b>".to_vec()),
        ];
        assert!(s.own(private, both.clone()));
        let (version, saved) = snapshot(s, private).unwrap();
        let temp = s
            .publish(private, vec![(s.utf8, b"temp".to_vec())], Some(version))
            .unwrap();
        s.publish(private, saved, Some(temp)).unwrap();
        assert_eq!(snapshot(s, private).unwrap().1, both);

        let png = s.atom("image/png").unwrap();
        let big = vec![7u8; 3 << 20];
        assert!(s.own(
            private,
            vec![(s.utf8, "héllo".as_bytes().to_vec()), (png, big.clone())]
        ));
        let t = Duration::from_secs(2);
        assert_eq!(
            s.read(private, s.utf8, t).as_deref(),
            Some("héllo".as_bytes())
        );
        assert_eq!(s.read(private, png, t), Some(big.clone()));
        let (version, saved) = snapshot(s, private).unwrap();
        assert_eq!(
            saved,
            vec![(s.utf8, "héllo".as_bytes().to_vec()), (png, big)]
        );
        assert!(s.own(private, vec![(s.utf8, b"new".to_vec())]));
        assert!(s.publish(private, saved, Some(version)).is_none());
        assert_eq!(s.read(private, s.utf8, t).unwrap(), b"new");
        assert!(s.own(private, vec![]));
        assert_eq!(s.owner(private), None);
        assert_eq!(s.read(private, s.utf8, Duration::from_millis(200)), None);
    }
}
