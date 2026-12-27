//! One SSH stream. Reads and writes remain independent under backpressure.
use super::picture::Frame;
use super::{Picture, Point, Pointer, Shared, View, bad};
use crate::ai::{Holder, Host};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const MAX: usize = 8 * 1024 * 1024;
const HELLO: u8 = 1;
const FRAME: u8 = 2;
const POINTER: u8 = 3;
const STATE: u8 = 4;
const DONE: u8 = 5;
const PROBLEM: u8 = 6;
const ACK: u8 = 7;
pub const LOOK: u8 = 8;
pub const HOLD: u8 = 9;
pub const MOVE: u8 = 10;
pub const BUTTON: u8 = 11;
pub const SCROLL: u8 = 12;
pub const KEY: u8 = 13;
pub const TEXT: u8 = 14;
pub const OPEN: u8 = 15;
pub const SIZE: u8 = 16;
pub const WINDOW: u8 = 17;

pub struct Control(pub u8, pub Value);

impl Control {
    fn write(self, out: &mut impl Write) -> io::Result<()> {
        let body = serde_json::to_vec(&self.1)?;
        if body.len() >= 128 * 1024 {
            return Err(bad());
        }
        out.write_all(&((body.len() + 1) as u32).to_le_bytes())?;
        out.write_all(&[self.0])?;
        out.write_all(&body)?;
        out.flush()
    }
}

fn read(input: &mut impl Read, size: Option<Point>) -> io::Result<(u8, Vec<u8>)> {
    let mut bytes = vec![];
    loop {
        let mut head = [0; 5];
        input.read_exact(&mut head)?;
        let kind = head[4];
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if !(1..=MAX).contains(&len) || (!bytes.is_empty() && kind != FRAME) {
            return Err(bad());
        }
        let start = bytes.len();
        let end = start + len - 1;
        if kind == FRAME || kind == (FRAME | 0x80) {
            let (w, h) = size.ok_or_else(bad)?;
            let cap = usize::from(w) * usize::from(h) * 4;
            if end > lz4_flex::block::get_maximum_output_size(cap) + 600 * 32
                || (kind != FRAME && len != MAX)
            {
                return Err(bad());
            }
        } else if end > 16 * 1024 || !(1..=PROBLEM).contains(&kind) {
            return Err(bad());
        }
        bytes.resize(end, 0);
        input.read_exact(&mut bytes[start..])?;
        if kind == FRAME | 0x80 {
            continue;
        }
        return Ok((kind, bytes));
    }
}

fn word(v: &Value) -> io::Result<u16> {
    u16::try_from(v.as_u64().ok_or_else(bad)?).map_err(|_| bad())
}

fn who(v: &Value) -> io::Result<Holder> {
    match v.as_str() {
        Some("person") => Ok(Holder::Person),
        Some("agent") => Ok(Holder::Agent),
        Some("nobody") => Ok(Holder::Nobody),
        _ => Err(bad()),
    }
}

#[derive(Default)]
struct Reader {
    size: Option<Point>,
    last: u64,
}

impl Reader {
    fn receive(&mut self, input: &mut impl Read, shared: &Shared) -> io::Result<Option<Control>> {
        let (kind, data) = read(input, self.size)?;
        if kind == FRAME {
            let frame = Frame::read(&data, self.size.ok_or_else(bad)?, self.last)?;
            self.last = frame.id;
            let mut lock = shared.lock();
            let View::On { picture, .. } = &mut lock.view else {
                return Err(bad());
            };
            picture.apply(frame);
            lock.changed = true;
            return Ok(Some(Control(ACK, json!({"id":self.last}))));
        }
        let v: Value = serde_json::from_slice(&data)?;
        let mut lock = shared.lock();
        if lock.closed || matches!(lock.view, View::Lost) {
            return Err(bad());
        }
        lock.changed = true;
        if kind == HELLO {
            let (w, h) = (word(&v["w"])?, word(&v["h"])?);
            if v["version"] != 1 || !(1..=1920).contains(&w) || !(1..=1200).contains(&h) {
                return Err(bad());
            }
            // The guest may still be starting when we queue HOLD. Only now
            // can it acknowledge the request sent with the first HELLO.
            if self.size.is_none()
                && let Some((_, sent)) = &mut lock.asked
            {
                *sent = Instant::now();
            }
            // Resizes also send HELLO, without a new window count.
            if self.size.is_none() {
                lock.awaiting_state = true;
            }
            if lock.deferred.take().is_some() {
                lock.need = Some(super::Need::Ready);
            }
            self.size = Some((w, h));
            self.last = 0;
            let image = Picture::blank((w, h));
            if let View::On {
                picture, pointer, ..
            } = &mut lock.view
            {
                *picture = image;
                *pointer = None;
            } else {
                lock.view = View::On {
                    picture: image,
                    pointer: None,
                    holder: Holder::Nobody,
                    title: String::new(),
                };
            }
            return Ok(None);
        }
        let (w, h) = self.size.ok_or_else(bad)?;
        if kind == STATE {
            lock.windows_changed(&v, Instant::now());
        }
        let asked = lock.asked;
        let wanted = lock.wanted;
        let View::On {
            holder,
            pointer,
            title,
            ..
        } = &mut lock.view
        else {
            return Err(bad());
        };
        match kind {
            STATE => {
                let owner = who(&v["holder"])?;
                let person = owner == Holder::Person;
                *title = crate::guest::shell::clean(
                    v["title"]
                        .as_str()
                        .filter(|s| s.len() <= 2048)
                        .ok_or_else(bad)?,
                );
                // Older helpers only report whether a person has control.
                let local = v["mine"].as_bool().filter(|_| person);
                if asked.is_some_and(|(expected, sent)| {
                    expected != local.unwrap_or(person) && sent.elapsed() < Duration::from_secs(3)
                }) {
                    return Ok(None);
                }
                *holder = owner;
                lock.asked = None;
                lock.mine = person && wanted && local.unwrap_or(true);
                lock.wanted = lock.mine;
                lock.reported = Some(person);
            }
            POINTER => {
                let (x, y) = (word(&v["x"])?, word(&v["y"])?);
                if x >= w || y >= h {
                    return Err(bad());
                }
                *pointer = Some(Pointer {
                    x,
                    y,
                    who: who(&v["who"])?,
                    pressed: false,
                });
            }
            DONE => {
                let what = v["what"].as_str().ok_or_else(bad)?;
                if let Some(p) = pointer {
                    p.pressed = matches!(what, "click" | "drag");
                }
            }
            PROBLEM => {
                lock.problem = Some(match v["key"].as_str() {
                    Some("screen.busy") => "screen.busy",
                    Some("screen.input_failed") => lock.failed_open(),
                    Some("screen.input_invalid") => "screen.input_invalid",
                    _ => return Err(bad()),
                });
                lock.clear_open();
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}

fn hello(shared: &Shared, send: &mpsc::SyncSender<Control>) -> io::Result<()> {
    let mut state = shared.lock();
    send.try_send(Control(HELLO, json!({"version":1})))
        .map_err(|_| bad())?;
    // The guest may still have a reservation from the previous connection.
    send.try_send(Control(HOLD, json!({"person":state.wanted})))
        .map_err(|_| bad())?;
    state.asked = Some((state.wanted, Instant::now()));
    state.connected = true;
    Ok(())
}

pub fn run(
    host: &dyn Host,
    vm: &str,
    shared: &Shared,
    requests: Receiver<Control>,
) -> io::Result<()> {
    shared.check()?;
    let mut child =
        super::install::Process(host.open(vm, "exec /usr/local/lib/firecrab/fc-screen stream")?);
    let mut out = child.0.stdin.take().ok_or_else(bad)?;
    let mut input = child.0.stdout.take().ok_or_else(bad)?;
    if let Some(mut err) = child.0.stderr.take() {
        thread::spawn(move || io::copy(&mut err, &mut io::sink()));
    }
    let (send, rx) = mpsc::sync_channel::<Control>(128);
    let (ping, pings) = mpsc::sync_channel(1);
    hello(shared, &send)?;
    let reader = shared.clone();
    let ack = send.clone();
    thread::spawn(move || {
        let mut r = Reader::default();
        while let Ok(answer) = r.receive(&mut input, &reader) {
            let _ = ping.try_send(());
            if let Some(msg) = answer
                && ack.try_send(msg).is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        for msg in rx {
            if msg.write(&mut out).is_err() {
                break;
            }
        }
    });
    let mut last = Instant::now();
    let mut awake = SystemTime::now();
    loop {
        let request = requests.recv_timeout(Duration::from_millis(20));
        // A monotonic clock may pause during sleep. Discard queued input after wake.
        if awake.elapsed().is_ok_and(|d| d >= Duration::from_secs(10)) {
            return Err(bad());
        }
        awake = SystemTime::now();
        match request {
            Ok(msg) => send.try_send(msg).map_err(|_| bad())?,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        match pings.try_recv() {
            Ok(()) => last = Instant::now(),
            Err(mpsc::TryRecvError::Disconnected) => return Err(bad()),
            _ => {}
        }
        if last.elapsed() >= Duration::from_secs(10) || child.0.try_wait()?.is_some() {
            return Err(bad());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untrusted_sizes_and_partial_messages_do_not_create_pictures() {
        let shared = Shared::default();
        for (w, h) in [(0, 1), (1921, 1), (1, 1201), (-1, 1), (65536, 2)] {
            let mut bytes = vec![];
            Control(HELLO, json!({"version":1,"w":w,"h":h}))
                .write(&mut bytes)
                .unwrap();
            assert!(
                Reader::default()
                    .receive(&mut bytes.as_slice(), &shared)
                    .is_err()
            );
        }
        for n in [0, MAX as u32 + 1, u32::MAX, 10] {
            let mut bytes = n.to_le_bytes().to_vec();
            bytes.push(HELLO);
            assert!(read(&mut bytes.as_slice(), None).is_err());
        }
        assert!(matches!(shared.lock().view, View::Off));
    }
}

#[cfg(test)]
mod updates {
    use super::*;
    use crate::ai::{Desk, NewChat, Provider, screen::Screens};
    use std::sync::mpsc;

    fn update(reader: &mut Reader, shared: &Shared, kind: u8, data: Value) {
        let mut bytes = vec![];
        Control(kind, data).write(&mut bytes).unwrap();
        reader.receive(&mut bytes.as_slice(), shared).unwrap();
    }

    #[test]
    fn another_viewer_taking_control_ends_local_input_even_while_a_person_is_still_present() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let (tx, rx) = mpsc::sync_channel(16);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        let shared = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &shared, HELLO, json!({"version":1,"w":32,"h":32}));
        let state = |mine| json!({"holder":"person","mine":mine,"title":""});
        update(&mut r, &shared, STATE, state(false));
        assert!(screens.person("d"));
        assert!(!screens.paste("d", "hello"));
        screens.hold("d", true);
        assert_eq!(rx.try_recv().unwrap().0, HOLD);
        assert!(!screens.paste("d", "hello"));
        update(&mut r, &shared, STATE, state(true));
        assert!(screens.paste("d", "hello"));
        screens.key("d", 97, true);
        assert_eq!(rx.try_recv().unwrap().0, KEY);
        update(&mut r, &shared, STATE, state(false));
        screens.release("d");
        screens.frame(Instant::now());
        screens.key("d", 98, true);
        screens.point("d", 2, 3);
        assert!(!screens.paste("d", "hello"));
        assert!(rx.try_recv().is_err());
        assert!(!shared.lock().wanted);
        assert!(screens.person("d"));
    }

    #[test]
    fn the_first_window_resends_pixels_that_arrived_while_the_sheet_was_visible() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":32,"h":32}));
        let state = |count| json!({"holder":"nobody","title":"","windows":count});
        update(&mut r, &s, STATE, state(0));
        screens.view("d");
        update(&mut r, &s, STATE, state(1));
        let View::On { picture, .. } = screens.view("d") else {
            panic!()
        };
        assert_eq!(picture.changed.len(), 1);
        assert_eq!((picture.changed[0].w, picture.changed[0].h), (32, 32));
        update(&mut r, &s, STATE, state(2));
        let View::On { picture, .. } = screens.view("d") else {
            panic!()
        };
        assert!(picture.changed.is_empty());
    }

    #[test]
    fn a_hello_without_a_state_does_not_show_a_blank_picture() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":32,"h":32}));
        assert!(matches!(screens.view("d"), View::Preparing(_)));
        update(
            &mut r,
            &s,
            STATE,
            json!({"holder":"nobody","title":"","windows":0}),
        );
        assert!(matches!(screens.view("d"), View::On { .. }));
        assert_eq!(screens.windows("d").count, 0);
    }

    #[test]
    fn a_refused_open_discards_the_host_and_allows_an_immediate_retry() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":32,"h":32}));
        update(
            &mut r,
            &s,
            STATE,
            json!({"holder":"nobody","title":"","windows":0}),
        );
        let (tx, rx) = mpsc::sync_channel(16);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        screens.open("d", "한글.example:8080/a");
        screens.open("d", "second.example");
        let opens = || rx.try_iter().filter(|p| p.0 == OPEN).count();
        assert_eq!(opens(), 1);
        assert_eq!(screens.windows("d").host.as_deref(), Some("한글.example"));
        update(&mut r, &s, PROBLEM, json!({"key":"screen.input_failed"}));
        assert!(screens.windows("d").host.is_none());
        assert!(s.lock().opening_since.is_none());
        screens.open("d", "second.example");
        assert_eq!(opens(), 1);
        update(&mut r, &s, PROBLEM, json!({"key":"screen.busy"}));
        update(
            &mut r,
            &s,
            STATE,
            json!({"holder":"agent","title":"","windows":0,"opening":true}),
        );
        assert!(screens.windows("d").host.is_none());
    }

    #[test]
    fn state_tracks_opening_and_closed_windows_and_accepts_older_helpers() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":32,"h":32}));
        screens.open("d", "example.com/page?mode=short");
        update(
            &mut r,
            &s,
            STATE,
            json!({"holder":"nobody","title":"","windows":0,"opening":true}),
        );
        let windows = screens.windows("d");
        assert!(windows.opening && windows.count == 0);
        assert_eq!(windows.host.as_deref(), Some("example.com"));
        for count in [1, 0] {
            update(
                &mut r,
                &s,
                STATE,
                json!({"holder":"nobody","title":"","windows":count,"opening":false}),
            );
            let windows = screens.windows("d");
            assert_eq!(windows.count, count);
            assert!(!windows.opening && windows.host.is_none());
        }
        update(&mut r, &s, STATE, json!({"holder":"nobody","title":""}));
        assert_eq!(screens.windows("d").count, 1);
    }

    fn listed(screens: &mut Screens, list: Option<Value>, holder: &str) -> (Shared, Reader) {
        screens.prepare("d");
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":32,"h":32}));
        let mut state = json!({"holder":holder,"title":"","windows":2});
        if let Some(list) = list {
            state["list"] = list;
        }
        update(&mut r, &s, STATE, state);
        (s, r)
    }

    #[test]
    fn an_old_helper_has_no_window_list_and_gets_no_window_or_app_requests() {
        let mut screens = Screens::sample();
        listed(&mut screens, None, "nobody");
        assert!(screens.windows("d").list.is_none());
        let (tx, rx) = mpsc::sync_channel(16);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        screens.show_window("d", 4);
        screens.close_window("d", 4);
        screens.open_app("d", "org.gnome.Nautilus", "Files");
        assert!(!rx.try_iter().any(|c| matches!(c.0, OPEN | WINDOW)));
    }

    #[test]
    fn the_window_list_is_short_and_clean_and_requests_name_only_listed_windows() {
        let mut screens = Screens::sample();
        let mut rows: Vec<_> = (1..=30)
            .map(|i| json!({"id":i,"app":"org.gnome.Nautilus","title":format!("\u{202e}{}", "가".repeat(70)),"focused":i == 2}))
            .collect();
        rows[0] = json!({"id":0,"app":"x","title":"zero","focused":false});
        rows[2]["app"] = json!("../evil");
        listed(&mut screens, Some(json!(rows)), "nobody");
        let list = screens.windows("d").list.unwrap();
        assert_eq!(list.len(), 24);
        assert_eq!(list[0].id, 2);
        assert!(list[0].focused);
        assert_eq!(list[0].title.chars().count(), 60);
        assert!(!list[0].title.contains('\u{202e}'));
        assert_eq!(list[1].app, "");
        let (tx, rx) = mpsc::sync_channel(16);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        screens.show_window("d", 3);
        screens.close_window("d", 2);
        screens.show_window("d", 99);
        screens.show_window("d", 0);
        let sent: Vec<_> = rx.try_iter().map(|c| (c.0, c.1)).collect();
        assert_eq!(
            sent,
            [
                (WINDOW, json!({"id":3,"close":false})),
                (WINDOW, json!({"id":2,"close":true}))
            ]
        );
    }

    #[test]
    fn an_agent_or_another_place_keeps_the_windows_out_of_reach() {
        for holder in ["agent", "person"] {
            let mut screens = Screens::sample();
            listed(
                &mut screens,
                Some(json!([{"id":3,"app":"a","title":"t","focused":true}])),
                holder,
            );
            let (tx, rx) = mpsc::sync_channel(16);
            screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
            screens.show_window("d", 3);
            screens.open_app("d", "org.gnome.Nautilus", "Files");
            // The helper refuses an agent's screen with screen.busy; only a person is checked here.
            let refused = |c: &Control| c.0 == WINDOW || (c.0 == OPEN && holder == "person");
            assert!(!rx.try_iter().any(|c| refused(&c)), "{holder}");
        }
    }

    #[test]
    fn an_app_opens_by_its_id_and_a_failure_names_the_app() {
        let mut screens = Screens::sample();
        let (s, mut r) = listed(&mut screens, Some(json!([])), "nobody");
        let (tx, rx) = mpsc::sync_channel(16);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        screens.open_app("d", "../x", "Bad");
        screens.open_app("d", "org.gnome.Nautilus", "Files");
        screens.open_app("d", "org.gnome.Calculator", "Calculator");
        let opens: Vec<_> = rx.try_iter().filter(|c| c.0 == OPEN).map(|c| c.1).collect();
        assert_eq!(opens, [json!({"what":"org.gnome.Nautilus"})]);
        assert_eq!(screens.windows("d").host.as_deref(), Some("Files"));
        update(&mut r, &s, PROBLEM, json!({"key":"screen.input_failed"}));
        assert_eq!(screens.problem("d"), Some("screen.app_failed"));
        screens.open("d", "example.com");
        update(&mut r, &s, PROBLEM, json!({"key":"screen.input_failed"}));
        assert_eq!(screens.problem("d"), Some("screen.input_failed"));
    }

    #[test]
    fn the_screen_hold_must_belong_to_this_connection_before_removal() {
        for (mine, accepted) in [(Some(false), false), (Some(true), true), (None, true)] {
            let mut screens = Screens::sample();
            screens.prepare("d");
            let shared = screens.sandboxes["d"].shared.clone();
            let mut reader = Reader::default();
            update(
                &mut reader,
                &shared,
                HELLO,
                json!({"version":1,"w":32,"h":32}),
            );
            shared.lock().wanted = true;
            update(
                &mut reader,
                &shared,
                STATE,
                json!({"holder":"person","mine":mine,"title":""}),
            );
            assert_eq!(screens.remove("d"), accepted);
        }
    }

    #[test]
    fn starting_or_reconnecting_a_screen_does_not_give_back_a_chat_takeover() {
        let mut d = Desk::sample(false);
        d.start("d", NewChat::new(Provider::Codex, "check"));
        let id = d.chats("d")[0].chat.clone();
        d.take(&id);
        let now = Instant::now();
        for i in 1..=2 {
            d.screens.look("d", true);
            let s = d.screens.sandboxes["d"].shared.clone();
            let (tx, rx) = mpsc::sync_channel(2);
            hello(&s, &tx).unwrap();
            assert_eq!(rx.try_recv().unwrap().0, HELLO);
            let hold = rx.try_recv().unwrap();
            assert_eq!((hold.0, hold.1), (HOLD, json!({"person":true})));
            if i == 2 {
                // Starting a compositor can take longer than the acknowledgement timeout.
                s.lock().asked = Some((true, Instant::now() - Duration::from_secs(5)));
            }
            let mut r = Reader::default();
            update(&mut r, &s, HELLO, json!({"version":1,"w":100,"h":100}));
            update(&mut r, &s, STATE, json!({"holder":"nobody","title":"page"}));
            d.frame(now + Duration::from_secs(i));
            assert_eq!(d.shown(&id).unwrap().holder, Holder::Person);
            assert!(d.screens.person("d"));
            update(&mut r, &s, STATE, json!({"holder":"person","title":"page"}));
            s.set(View::Lost);
            if i == 1 {
                d.screens.close("d");
            }
        }
        d.power("d", false);
        d.power("d", true);
        d.screens.look("d", true);
        assert!(!d.screens.person("d"));
    }

    #[test]
    fn giving_back_a_lost_screen_resumes_the_chat_before_reconnecting() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        screens.take("d");
        let shared = screens.sandboxes["d"].shared.clone();
        shared.set(View::Lost);
        screens.give("d");
        assert_eq!(screens.holds(), [("d".to_string(), false)]);
        assert!(!shared.lock().wanted);
    }

    #[test]
    fn a_viewer_reasserts_a_give_even_if_the_guest_still_reserves_the_screen() {
        for stale in ["person", "nobody", "agent"] {
            let mut screens = Screens::sample();
            screens.prepare("d");
            screens.take("d");
            screens.sandboxes["d"].shared.set(View::Lost);
            screens.give("d");
            screens.holds();
            for _ in 0..2 {
                screens.look("d", true);
                let shared = screens.sandboxes["d"].shared.clone();
                let (tx, rx) = mpsc::sync_channel(2);
                hello(&shared, &tx).unwrap();
                assert_eq!(rx.try_recv().unwrap().0, HELLO);
                let hold = rx.try_recv().unwrap();
                assert_eq!((hold.0, hold.1), (HOLD, json!({"person":false})));
                let mut reader = Reader::default();
                update(
                    &mut reader,
                    &shared,
                    HELLO,
                    json!({"version":1,"w":32,"h":32}),
                );
                update(
                    &mut reader,
                    &shared,
                    STATE,
                    json!({"holder":stale,"title":""}),
                );
                assert!(!screens.person("d"));
                assert!(!screens.holds().iter().any(|(_, person)| *person));
                update(
                    &mut reader,
                    &shared,
                    STATE,
                    json!({"holder":"nobody","title":""}),
                );
                assert_eq!(screens.holds(), [("d".to_string(), false)]);
                shared.set(View::Lost);
            }
        }
    }

    #[test]
    fn old_states_in_flight_cannot_undo_a_take_or_a_give() {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let (tx, rx) = mpsc::sync_channel(8);
        screens.sandboxes.get_mut("d").unwrap().send = Some(tx);
        let s = screens.sandboxes["d"].shared.clone();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":100,"h":100}));
        for (asked, old, new) in [(true, "agent", "person"), (false, "person", "agent")] {
            update(&mut r, &s, STATE, json!({"holder":old,"title":""}));
            screens.hold("d", asked);
            assert_eq!(rx.try_recv().unwrap().0, HOLD);
            assert!(screens.holds().is_empty());
            update(&mut r, &s, STATE, json!({"holder":old,"title":""}));
            assert!(screens.holds().is_empty());
            update(&mut r, &s, STATE, json!({"holder":new,"title":""}));
            assert_eq!(screens.holds(), [("d".to_string(), asked)]);
        }
    }

    #[test]
    fn a_disagreeing_state_is_authoritative_after_three_seconds() {
        let s = Shared::default();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":10,"h":10}));
        s.lock().asked = Some((true, Instant::now() - Duration::from_secs(3)));
        update(&mut r, &s, STATE, json!({"holder":"nobody","title":"page"}));
        assert_eq!(s.lock().reported, Some(false));
    }

    #[test]
    fn a_smaller_picture_clears_the_old_pointer() {
        let s = Shared::default();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":1280,"h":800}));
        update(&mut r, &s, POINTER, json!({"who":"person","x":999,"y":10}));
        update(&mut r, &s, HELLO, json!({"version":1,"w":390,"h":844}));
        assert!(matches!(s.lock().view, View::On { pointer: None, .. }));
    }

    #[test]
    fn a_window_cannot_change_the_direction_of_the_page() {
        let s = Shared::default();
        let mut r = Reader::default();
        update(&mut r, &s, HELLO, json!({"version":1,"w":10,"h":10}));
        update(
            &mut r,
            &s,
            STATE,
            json!({"holder":"agent","title":"a\u{202e}b\r\n<c>"}),
        );
        assert!(matches!(&s.lock().view,View::On {title,..} if title=="ab‹c›"));
    }
}
