use super::*;
use std::sync::mpsc::{Receiver, sync_channel};

#[derive(Default)]
struct Fake {
    pictures: usize,
    typed: usize,
    pressed: bool,
    moving: bool,
    unavailable: bool,
    title_timeout: bool,
    empty: bool,
    failed_open: bool,
    position: Point,
    entered: String,
    list: Option<Value>,
    shown: Vec<(u64, bool)>,
}

impl Screen for Fake {
    fn size(&self) -> Point {
        (2, 2)
    }
    fn capture(&mut self) -> io::Result<Picture> {
        if self.unavailable {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.pictures += 1;
        Ok(Picture {
            size: self.size(),
            pixels: vec![0; 16],
        })
    }
    fn damage(&mut self, on: bool) -> io::Result<Option<Picture>> {
        if on && self.moving {
            self.capture().map(Some)
        } else {
            Ok(None)
        }
    }
    fn windows(&mut self) -> io::Result<Value> {
        if self.title_timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if self.empty {
            return Ok(json!([]));
        }
        Ok(self
            .list
            .clone()
            .unwrap_or_else(|| json!([{"title":"Browser","focused":true}])))
    }
    fn opened(&mut self) -> io::Result<bool> {
        if self.failed_open {
            return Err(io::Error::other("Launch failed."));
        }
        Ok(!self.empty)
    }
    fn act(&mut self, input: &Input) -> io::Result<()> {
        if let Input::Move(p) = input {
            self.position = *p;
        }
        if let Input::Button(_, down) | Input::Key(_, down) = input {
            self.pressed = *down;
        }
        if let Input::Window(id, close) = input {
            self.shown.push((*id, *close));
        }
        Ok(())
    }
    fn type_some(&mut self, text: &str) -> io::Result<usize> {
        self.entered.push(text.chars().next().unwrap());
        self.typed += 1;
        Ok(text.chars().next().unwrap().len_utf8())
    }
    fn release(&mut self) -> io::Result<()> {
        self.pressed = false;
        Ok(())
    }
}

fn peer(s: &mut Server<Fake>, id: u64) -> Receiver<Packet> {
    let (tx, rx) = sync_channel(64);
    s.add(id, tx);
    rx
}

fn stream(s: &mut Server<Fake>, t: Instant) -> Receiver<Packet> {
    let rx = peer(s, 2);
    s.receive(2, Packet::json(HELLO, json!({"version":VERSION})), t)
        .unwrap();
    rx
}

fn tool(name: &str, arguments: Value) -> Packet {
    Packet::json(TOOL, json!({"name":name,"arguments":arguments}))
}
fn hold(person: bool) -> Packet {
    Packet::json(HOLD, json!({"person":person}))
}
fn result(rx: &Receiver<Packet>) -> Value {
    let p = rx.try_recv().unwrap();
    assert_eq!(p.0, TOOL);
    serde_json::from_slice(&p.1).unwrap()
}

fn expect_holder(viewer: &Receiver<Packet>, holder: Holder) {
    let mut state = None;
    for Packet(kind, data) in viewer.try_iter() {
        assert_ne!(kind, PROBLEM, "{}", String::from_utf8_lossy(&data));
        if kind == STATE {
            state = Some(serde_json::from_slice::<Value>(&data).unwrap());
        }
    }
    assert_eq!(state.unwrap()["holder"], holder.name());
}

#[test]
fn connecting_as_a_viewer_never_disturbs_the_current_holder() {
    let t = Instant::now();
    for holder in [Holder::Nobody, Holder::Agent(1), Holder::Person(3)] {
        let mut s = Server::new(Fake::default(), t);
        let agent = peer(&mut s, 1);
        let _owner = peer(&mut s, 3);
        match holder {
            Holder::Nobody => {}
            Holder::Agent(id) => {
                s.receive(id, tool("drag", json!({"from":[0,0],"to":[1,1]})), t)
                    .unwrap();
                s.tick(t).unwrap();
                s.tick(t).unwrap();
            }
            Holder::Person(id) => {
                s.receive(id, Packet::json(HELLO, json!({"version":VERSION})), t)
                    .unwrap();
                s.receive(id, hold(true), t).unwrap();
                s.receive(id, Packet::json(KEY, json!({"keysym":97,"down":true})), t)
                    .unwrap();
            }
        }
        assert!(s.hold.who == holder);
        let viewer = stream(&mut s, t);
        s.receive(2, hold(false), t).unwrap();
        s.tick(t).unwrap();
        assert!(s.hold.who == holder);
        assert_eq!(s.screen.pressed, holder != Holder::Nobody);
        assert!(agent.try_recv().is_err());
        expect_holder(&viewer, holder);
    }
}

#[test]
fn giving_back_control_releases_the_key_and_updates_the_viewer() {
    let now = Instant::now();
    let mut s = Server::new(Fake::default(), now);
    let viewer = stream(&mut s, now);
    s.receive(2, hold(true), now).unwrap();
    s.receive(2, Packet::json(KEY, json!({"keysym":97,"down":true})), now)
        .unwrap();
    assert!(s.screen.pressed);
    s.tick(now).unwrap();
    expect_holder(&viewer, Holder::Person(2));
    s.receive(2, hold(false), now).unwrap();
    s.tick(now).unwrap();
    assert!(!s.screen.pressed);
    assert!(s.hold.who == Holder::Nobody);
    expect_holder(&viewer, Holder::Nobody);
}

#[test]
fn a_viewer_cannot_send_keys_or_move_the_pointer_without_control() {
    let now = Instant::now();
    for holder in [Holder::Nobody, Holder::Agent(1), Holder::Person(3)] {
        let mut s = Server::new(Fake::default(), now);
        s.hold.who = holder;
        let viewer = stream(&mut s, now);
        assert_eq!(viewer.try_recv().unwrap().0, HELLO);
        for packet in [
            Packet::json(KEY, json!({"keysym":97,"down":true})),
            Packet::json(MOVE, json!({"x":1,"y":1})),
        ] {
            s.receive(2, packet, now).unwrap();
            let reply = viewer.try_recv().unwrap();
            assert_eq!(reply.0, PROBLEM);
            assert_eq!(reply.1, br#"{"key":"screen.busy"}"#);
        }
        assert!(s.hold.who == holder);
        assert!(!s.screen.pressed);
        assert_eq!(s.screen.position, (0, 0));
    }
}

#[test]
fn taking_over_stops_the_text_and_releases_a_drag() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let agent = peer(&mut s, 1);
    let _person = stream(&mut s, t);
    s.receive(1, tool("type", json!({"text":"한글🙂"})), t)
        .unwrap();
    s.tick(t).unwrap();
    s.receive(2, hold(true), t).unwrap();
    s.tick(t + Duration::from_secs(1)).unwrap();
    assert_eq!(s.screen.typed, 1);
    let r = result(&agent);
    assert_eq!(r["isError"], true);
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("1 character")
    );
    assert_eq!(s.screen.pictures, 0);
    let t = t + Duration::from_secs(2);
    s.receive(2, hold(false), t).unwrap();
    s.receive(1, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert!(
        result(&agent)["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with(crate::hold::AGAIN)
    );
    s.receive(1, tool("drag", json!({"from":[0,0],"to":[1,1]})), t)
        .unwrap();
    s.tick(t).unwrap();
    s.tick(t).unwrap();
    assert!(s.screen.pressed);
    s.receive(2, hold(true), t).unwrap();
    assert!(!s.screen.pressed);
    assert_eq!(result(&agent)["isError"], true);
}

#[test]
fn even_a_movie_cannot_keep_the_next_agent_waiting() {
    let mut t = Instant::now();
    let mut s = Server::new(
        Fake {
            moving: true,
            ..Fake::default()
        },
        t,
    );
    let first = peer(&mut s, 1);
    let second = peer(&mut s, 3);
    s.receive(1, tool("click", json!({"x":1,"y":1})), t)
        .unwrap();
    s.receive(3, tool("look", json!({})), t).unwrap();
    for _ in 0..21 {
        s.tick(t).unwrap();
        t += Duration::from_millis(100);
    }
    assert_eq!(result(&first)["content"][1]["type"], "image");
    let got = result(&second);
    assert!(
        got["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Another agent")
    );
    assert_eq!(got["content"][1]["type"], "image");
}

#[test]
fn ten_thousand_changes_never_send_a_persons_picture_to_an_agent() {
    let mut t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let agent = peer(&mut s, 1);
    let person = stream(&mut s, t);
    let mut seed = 551u32;
    for _ in 0..10000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let (id, p) = match seed >> 29 {
            0 | 1 => (2, hold(true)),
            2 | 3 => (2, hold(false)),
            4 => (1, tool("wait", json!({"seconds":1}))),
            5 => (1, tool("key", json!({"keys":"ctrl+l"}))),
            6 => (1, tool("windows", json!({}))),
            _ => (1, tool("look", json!({}))),
        };
        s.receive(id, p, t).unwrap();
        let count = s.screen.pictures;
        s.tick(t).unwrap();
        for packet in agent.try_iter() {
            if s.hold.who == Holder::Person(2) {
                let got: Value = serde_json::from_slice(&packet.1).unwrap();
                assert_eq!(got["isError"], true);
                assert_eq!(got["content"].as_array().unwrap().len(), 1);
                assert_eq!(got["content"][0]["type"], "text");
            }
        }
        if s.hold.who == Holder::Person(2) {
            assert_eq!(count, s.screen.pictures);
        }
        person.try_iter().for_each(drop);
        t += Duration::from_millis(100);
    }
}

#[test]
fn type_is_private_when_the_field_type_is_unknown() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let agent = peer(&mut s, 1);
    s.receive(1, tool("type", json!({"text":"a"})), t).unwrap();
    s.tick(t).unwrap();
    s.tick(t).unwrap();
    s.tick(t + Duration::from_millis(155)).unwrap();
    let result = result(&agent);
    assert_eq!(result["structuredContent"]["sensitive"], true);
    assert_eq!(result["structuredContent"]["title"], "Browser");
}

#[test]
fn a_replacement_stream_keeps_control_after_the_old_one_disconnects() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _first = stream(&mut s, t);
    s.receive(2, hold(true), t).unwrap();
    let _next = peer(&mut s, 3);
    s.receive(3, Packet::json(HELLO, json!({"version":VERSION})), t)
        .unwrap();
    s.receive(3, hold(true), t).unwrap();
    s.remove(2, t).unwrap();
    s.tick(t + Duration::from_secs(31)).unwrap();
    assert!(s.hold.who == Holder::Person(3));
}

#[test]
fn an_old_position_after_a_resize_stays_on_the_screen() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let rx = stream(&mut s, t);
    s.receive(2, hold(true), t).unwrap();
    s.receive(2, Packet::json(SIZE, json!({"w":0,"h":0})), t)
        .unwrap();
    s.receive(2, Packet::json(MOVE, json!({"x":1980,"y":-10})), t)
        .unwrap();
    assert_eq!(s.screen.position, (1, 0));
    assert!(
        rx.try_iter()
            .any(|p| p.0 == PROBLEM && p.1 == br#"{"key":"screen.input_invalid"}"#)
    );
    s.receive(2, Packet(KEY, b"{".to_vec()), t).unwrap();
    assert!(!s.peers.contains_key(&2));
}

#[test]
fn a_title_timeout_preserves_the_last_window_and_a_lost_picture_only_fails_one_call() {
    let mut t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _rx = stream(&mut s, t);
    let agent = peer(&mut s, 1);
    s.screen.title_timeout = true;
    t += Duration::from_secs(5);
    s.tick(t).unwrap();
    s.receive(1, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert_eq!(result(&agent)["structuredContent"]["title"], "Browser");
    s.screen.unavailable = true;
    s.receive(2, Packet::json(LOOK, json!({"on":true})), t)
        .unwrap();
    s.receive(1, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert_eq!(result(&agent)["isError"], true);
    s.screen.unavailable = false;
    s.receive(1, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert_eq!(result(&agent)["content"][1]["type"], "image");
}

#[test]
fn a_slow_reader_gets_one_latest_value_of_each_kind() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let rx = stream(&mut s, t);
    rx.try_iter().for_each(drop);
    for n in 0..200 {
        for kind in [STATE, POINTER, DONE] {
            s.broadcast(kind, json!({"number":n}));
        }
    }
    s.tick(t).unwrap();
    let got: Vec<_> = rx.try_iter().collect();
    assert_eq!(got.len(), 3);
    for p in got {
        assert_eq!(p.1, br#"{"number":199}"#);
    }
    assert!(s.peers.contains_key(&2));
}

#[test]
fn a_return_at_a_batch_boundary_counts_both_original_characters() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let agent = peer(&mut s, 1);
    let _rx = stream(&mut s, t);
    s.receive(1, tool("type", json!({"text":"a\r\nb"})), t)
        .unwrap();
    s.tick(t).unwrap();
    s.tick(t + Duration::from_millis(3)).unwrap();
    s.receive(2, hold(true), t).unwrap();
    assert_eq!(s.screen.entered, "a\n");
    assert!(
        result(&agent)["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("3 characters")
    );
    s.receive(2, Packet::json(TEXT, json!({"text":"c\r\nd"})), t)
        .unwrap();
    assert_eq!(s.screen.entered, "a\nc\nd");
}

#[test]
fn open_accepts_program_paths_but_rejects_local_or_active_addresses() {
    assert!(tools::program("/opt/bin/editor"));
    for value in [
        "about:logins",
        "file:///test",
        "javascript:void(0)",
        "data:,a",
        "view-source:https://example.org",
    ] {
        assert!(!tools::program(value));
    }
}

fn expect_state(rx: &Receiver<Packet>, count: usize, opening: bool) {
    let packet = rx.try_iter().find(|p| p.0 == STATE).expect("new state");
    let v: Value = serde_json::from_slice(&packet.1).unwrap();
    assert_eq!(v["windows"], count);
    assert_eq!(v["opening"], opening);
    // Version one readers require only the holder and title.
    assert!(matches!(
        v["holder"].as_str(),
        Some("nobody" | "agent" | "person")
    ));
    assert!(v["title"].is_string());
}

#[test]
fn the_empty_screen_tracks_a_launch_a_window_its_close_and_a_failed_launch() {
    let mut now = Instant::now();
    let mut s = Server::new(
        Fake {
            empty: true,
            ..Default::default()
        },
        now,
    );
    let events = stream(&mut s, now);
    s.tick(now).unwrap();
    expect_state(&events, 0, false);
    for failed in [false, true] {
        s.receive(
            2,
            Packet::json(OPEN, json!({"what":"http://localhost/"})),
            now,
        )
        .unwrap();
        s.tick(now).unwrap();
        expect_state(&events, 0, true);
        s.screen.failed_open = failed;
        s.screen.empty = failed;
        now += Duration::from_millis(60);
        s.tick(now).unwrap();
        if failed {
            assert_eq!(events.try_recv().unwrap().0, PROBLEM);
            expect_state(&events, 0, false);
        } else {
            expect_state(&events, 1, false);
            s.screen.empty = true;
            now += Duration::from_millis(300);
            s.tick(now).unwrap();
            expect_state(&events, 0, false);
        }
    }
}

#[test]
fn a_viewer_sees_an_agent_open_a_window_before_the_picture_settles() {
    let now = Instant::now();
    let mut s = Server::new(
        Fake {
            empty: true,
            ..Default::default()
        },
        now,
    );
    let events = stream(&mut s, now);
    let _agent = peer(&mut s, 1);
    s.receive(1, tool("open", json!({"what":"http://localhost/"})), now)
        .unwrap();
    s.tick(now).unwrap();
    expect_state(&events, 0, true);
    s.screen.empty = false;
    s.tick(now + Duration::from_millis(100)).unwrap();
    expect_state(&events, 1, false);
}

#[test]
fn each_viewer_learns_who_has_control_even_when_it_moves_between_people() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _agent = peer(&mut s, 1);
    let left = stream(&mut s, t);
    let right = peer(&mut s, 3);
    s.receive(3, Packet::json(HELLO, json!({"version":VERSION})), t)
        .unwrap();
    let check = |owner: Holder| {
        for (id, peer) in [(2, &left), (3, &right)] {
            let message = peer.try_iter().filter(|p| p.0 == STATE).last().unwrap();
            let state: Value = serde_json::from_slice(&message.1).unwrap();
            assert_eq!(state["holder"], owner.name());
            assert_eq!(state["mine"], owner == Holder::Person(id));
        }
    };
    s.tick(t).unwrap();
    check(Holder::Nobody);
    s.receive(2, hold(true), t).unwrap();
    s.tick(t).unwrap();
    check(Holder::Person(2));
    s.receive(3, hold(true), t).unwrap();
    s.tick(t).unwrap();
    check(Holder::Person(3));
    s.receive(3, hold(false), t).unwrap();
    s.tick(t).unwrap();
    check(Holder::Nobody);
    s.receive(1, tool("drag", json!({"from":[0,0],"to":[1,1]})), t)
        .unwrap();
    s.tick(t).unwrap();
    check(Holder::Agent(1));
}

fn states(rx: &Receiver<Packet>) -> Vec<Value> {
    rx.try_iter()
        .filter(|p| p.0 == STATE)
        .map(|p| serde_json::from_slice(&p.1).unwrap())
        .collect()
}

fn two_windows(visible: bool) -> Value {
    json!([
        {"id":4,"app":"org.gnome.Nautilus","title":"Home","focused":true,"visible":visible},
        {"id":7,"app":"firefox","title":"Page","focused":false,"visible":false}
    ])
}

#[test]
fn a_change_in_the_window_list_sends_a_new_state() {
    let t = Instant::now();
    let mut s = Server::new(
        Fake {
            list: Some(two_windows(true)),
            ..Fake::default()
        },
        t,
    );
    let rx = stream(&mut s, t);
    s.tick(t).unwrap();
    let first = states(&rx).pop().unwrap();
    assert_eq!(
        first["list"],
        json!([
            {"id":4,"app":"org.gnome.Nautilus","title":"Home","focused":true},
            {"id":7,"app":"firefox","title":"Page","focused":false}
        ])
    );
    s.tick(t + Duration::from_millis(300)).unwrap();
    assert!(states(&rx).is_empty());
    s.screen.list = Some(json!([
        {"id":4,"app":"org.gnome.Nautilus","title":"Home","focused":false,"visible":false},
        {"id":7,"app":"firefox","title":"Page","focused":true,"visible":true}
    ]));
    s.tick(t + Duration::from_millis(600)).unwrap();
    let next = states(&rx).pop().expect("a state for the new focus");
    assert_eq!(next["list"][1]["focused"], true);
    assert_eq!(next["title"], "Page");
}

#[test]
fn only_a_viewer_with_the_right_can_show_or_close_a_listed_window() {
    let t = Instant::now();
    for holder in [
        Holder::Nobody,
        Holder::Person(2),
        Holder::Person(3),
        Holder::Agent(1),
    ] {
        let mut s = Server::new(
            Fake {
                list: Some(two_windows(true)),
                ..Fake::default()
            },
            t,
        );
        let rx = stream(&mut s, t);
        s.hold.who = holder;
        rx.try_iter().for_each(drop);
        for (id, close) in [(7, false), (4, true), (99, false)] {
            s.receive(2, Packet::json(WINDOW, json!({"id":id,"close":close})), t)
                .unwrap();
        }
        s.receive(2, Packet::json(WINDOW, json!({"id":"7"})), t)
            .unwrap();
        let problems: Vec<_> = rx
            .try_iter()
            .filter(|p| p.0 == PROBLEM)
            .map(|p| String::from_utf8(p.1).unwrap())
            .collect();
        if matches!(holder, Holder::Nobody | Holder::Person(2)) {
            assert_eq!(s.screen.shown, [(7, false), (4, true)]);
            assert_eq!(problems, [r#"{"key":"screen.input_invalid"}"#; 2]);
        } else {
            assert!(s.screen.shown.is_empty());
            assert_eq!(problems, [r#"{"key":"screen.busy"}"#; 4]);
        }
    }
}

#[test]
fn an_empty_workspace_shows_the_last_window_again_after_a_second() {
    let t = Instant::now();
    let mut s = Server::new(
        Fake {
            list: Some(two_windows(true)),
            ..Fake::default()
        },
        t,
    );
    let _viewer = stream(&mut s, t);
    s.tick(t + Duration::from_millis(250)).unwrap();
    s.screen.list = Some(two_windows(false));
    for ms in [500, 750, 1000, 1250] {
        s.tick(t + Duration::from_millis(ms)).unwrap();
    }
    assert!(s.screen.shown.is_empty());
    s.tick(t + Duration::from_millis(1500)).unwrap();
    assert_eq!(s.screen.shown, [(4, false)]);
}

#[test]
fn an_agent_alone_on_an_empty_workspace_also_gets_a_window_back() {
    let t = Instant::now();
    let mut s = Server::new(
        Fake {
            list: Some(two_windows(false)),
            ..Fake::default()
        },
        t,
    );
    let _agent = peer(&mut s, 1);
    s.receive(1, tool("wait", json!({"seconds":3})), t).unwrap();
    for ms in (0..=1500).step_by(250) {
        s.tick(t + Duration::from_millis(ms)).unwrap();
    }
    assert_eq!(s.screen.shown, [(7, false)]);
}
