use super::*;
use std::sync::mpsc::{Receiver, sync_channel};

#[derive(Default)]
struct Fake {
    pictures: usize,
    typed: usize,
    pasted: String,
    down: std::collections::BTreeSet<(bool, u32)>,
    changes: Vec<(bool, u32, bool)>,
    clicks: Vec<Point>,
    scrolls: usize,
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
        if let Input::Button(v, down) | Input::Key(v, down) = *input {
            let key = matches!(input, Input::Key(..));
            self.changes.push((key, v, down));
            if down {
                assert!(self.down.insert((key, v)));
                if !key {
                    self.clicks.push(self.position);
                }
            } else {
                assert!(self.down.remove(&(key, v)));
            }
        }
        if matches!(input, Input::Scroll(..)) {
            self.scrolls += 1;
        }
        if let Input::Window(id, close) = input {
            self.shown.push((*id, *close));
        }
        Ok(())
    }
    fn type_some(&mut self, text: &str, paste: bool) -> io::Result<usize> {
        if paste {
            self.pasted.push(text.chars().next().unwrap());
        }
        self.entered.push(text.chars().next().unwrap());
        self.typed += 1;
        Ok(text.chars().next().unwrap().len_utf8())
    }
    fn release(&mut self) -> io::Result<()> {
        self.down.clear();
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
fn button(down: bool) -> Packet {
    Packet::json(BUTTON, json!({"button":"left","down":down}))
}
fn key(n: u32, down: bool) -> Packet {
    Packet::json(KEY, json!({"keysym":n,"down":down}))
}
fn point(x: u16, y: u16) -> Packet {
    Packet::json(MOVE, json!({"x":x,"y":y}))
}
fn drag() -> Packet {
    tool("drag", json!({"from":[0,0],"to":[1,1]}))
}
fn viewer(s: &mut Server<Fake>, id: u64, t: Instant) -> Receiver<Packet> {
    let rx = peer(s, id);
    s.receive(id, Packet::json(HELLO, json!({"version":VERSION})), t)
        .unwrap();
    rx
}
fn result(rx: &Receiver<Packet>) -> Value {
    let p = rx.try_recv().unwrap();
    assert_eq!(p.0, TOOL);
    serde_json::from_slice(&p.1).unwrap()
}

#[test]
fn leaving_releases_only_the_keys_and_buttons_of_that_viewer() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _a = stream(&mut s, t);
    let _b = viewer(&mut s, 3, t);
    for (id, p) in [
        (2, button(true)),
        (2, key(42, true)),
        (3, key(42, true)),
        (3, key(43, true)),
    ] {
        s.receive(id, p, t).unwrap();
    }
    s.remove(2, t).unwrap();
    assert_eq!(
        s.screen.down.into_iter().collect::<Vec<_>>(),
        [(true, 42), (true, 43)]
    );
}

#[test]
fn a_selection_delays_clicks_but_never_reading_and_times_out_after_twenty_seconds() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _viewer = stream(&mut s, t);
    let agent = peer(&mut s, 1);
    let reader = peer(&mut s, 3);
    s.receive(2, button(true), t).unwrap();
    s.receive(1, tool("click", json!({"x":1,"y":1})), t)
        .unwrap();
    s.receive(3, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert!(
        result(&reader)["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("A person")
    );
    s.tick(t + Duration::from_secs(19)).unwrap();
    assert!(agent.try_recv().is_err());
    assert_eq!(s.screen.clicks, [(0, 0)]);
    s.tick(t + Duration::from_secs(20)).unwrap();
    assert!(
        result(&agent)["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("A person is holding a button or key.")
    );
    s.remove(2, t + Duration::from_secs(21)).unwrap();
    assert!(s.screen.down.is_empty());
}

#[test]
fn clicks_and_drags_finish_before_queued_input_but_do_not_wait_for_the_picture() {
    for gesture in [drag(), tool("click", json!({"x":0,"y":0}))] {
        let mut t = Instant::now();
        let mut s = Server::new(Fake::default(), t);
        let _view = stream(&mut s, t);
        let agent = peer(&mut s, 1);
        s.receive(1, gesture, t).unwrap();
        s.tick(t).unwrap();
        for p in [
            point(1, 1),
            point(0, 1),
            button(true),
            point(1, 0),
            button(false),
        ] {
            s.receive(2, p, t).unwrap();
        }
        assert!(!s.screen.clicks.contains(&(0, 1)));
        for _ in 0..70 {
            t += Duration::from_millis(2);
            s.tick(t).unwrap();
        }
        assert_eq!(s.screen.clicks, [(0, 0), (0, 1)]);
        assert_eq!(s.screen.position, (1, 0));
        assert!(s.screen.down.is_empty() && agent.try_recv().is_err());
        t += Duration::from_secs(1);
        s.tick(t).unwrap();
        assert!(
            result(&agent)["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("A person")
        );
    }
}

#[test]
fn a_full_drag_queue_never_loses_a_release_or_a_disconnected_viewers_text() {
    let mut t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _view = stream(&mut s, t);
    let agent = peer(&mut s, 1);
    s.receive(1, drag(), t).unwrap();
    s.tick(t).unwrap();
    s.receive(2, key(78, true), t).unwrap();
    for i in 0..270 {
        if i < 100 {
            s.receive(2, point(i % 2, 1), t).unwrap();
        }
        s.receive(2, Packet::json(TEXT, json!({"text":"가"})), t)
            .unwrap();
    }
    s.receive(2, key(78, false), t).unwrap();
    s.receive(2, button(true), t).unwrap();
    s.remove(2, t).unwrap();
    for _ in 0..80 {
        t += Duration::from_millis(10);
        s.tick(t).unwrap();
    }
    assert_eq!(s.screen.entered, "가".repeat(270));
    assert!(s.screen.down.is_empty());
    assert_ne!(result(&agent)["isError"], true);
}

#[test]
fn a_change_of_focus_stops_korean_typing_and_counts_characters_not_bytes() {
    for p in [
        button(true),
        key(45, true),
        Packet::json(TEXT, json!({"text":"!"})),
        Packet::json(OPEN, json!({"what":"editor"})),
        Packet::json(WINDOW, json!({"id":7,"close":false})),
        Packet::json(WINDOW, json!({"id":4,"close":true})),
    ] {
        let t = Instant::now();
        let mut s = Server::new(
            Fake {
                list: Some(two_windows(true)),
                ..Default::default()
            },
            t,
        );
        let _view = stream(&mut s, t);
        let agent = peer(&mut s, 1);
        s.receive(1, tool("type", json!({"text":"한글입니다"})), t)
            .unwrap();
        s.tick(t).unwrap();
        s.receive(2, point(1, 0), t).unwrap();
        s.receive(2, Packet::json(SCROLL, json!({"dx":1,"dy":0})), t)
            .unwrap();
        s.tick(t + Duration::from_millis(3)).unwrap();
        s.receive(2, p, t + Duration::from_millis(4)).unwrap();
        s.tick(t + Duration::from_millis(30)).unwrap();
        let reply = result(&agent);
        assert_eq!(reply["isError"], true);
        let message = reply["content"][0]["text"].as_str().unwrap();
        assert!(
            message.starts_with("A person")
                && message.contains("2 characters")
                && message.contains("Look again")
        );
        assert_eq!(s.screen.entered.trim_end_matches('!'), "한글");
    }
}

#[test]
fn moving_alone_does_not_change_an_answer_and_a_second_launch_is_refused() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let rx = stream(&mut s, t);
    let agent = peer(&mut s, 1);
    s.receive(2, point(1, 1), t).unwrap();
    s.receive(1, tool("look", json!({})), t).unwrap();
    s.tick(t).unwrap();
    assert!(
        !result(&agent)["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("A person")
    );
    for _ in 0..2 {
        s.receive(2, Packet::json(OPEN, json!({"what":"editor"})), t)
            .unwrap();
    }
    assert!(
        rx.try_iter()
            .any(|p| p.0 == PROBLEM && p.1 == br#"{"key":"screen.busy"}"#)
    );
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
fn ten_thousand_mixed_inputs_and_disconnects_release_every_key_and_answer_every_tool() {
    let mut t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let agents = [peer(&mut s, 1), peer(&mut s, 4)];
    let mut viewers = [viewer(&mut s, 2, t), viewer(&mut s, 3, t)];
    let mut seed = 551u32;
    let mut calls = [0; 2];
    let mut answers = [0; 2];
    let mut entered = 0;
    let mut scrolls = 0;
    for i in 0..12000 {
        if i < 10000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let lane = ((seed >> 12) & 1) as usize;
            let id = 2 + lane as u64;
            match seed >> 28 {
                0..=3 => {
                    let tool = match seed >> 28 {
                        0 => tool("click", json!({"x":1,"y":1})),
                        1 => drag(),
                        2 => tool("type", json!({"text":"입력"})),
                        _ => tool("look", json!({})),
                    };
                    calls[lane] += 1;
                    s.receive([1, 4][lane], tool, t).unwrap();
                }
                4 => {
                    s.remove(id, t).unwrap();
                    viewers[lane] = viewer(&mut s, id, t);
                }
                5 | 6 => s.receive(id, button(seed >> 28 == 5), t).unwrap(),
                7 | 8 => s.receive(id, key(65, seed >> 28 == 7), t).unwrap(),
                9 => {
                    scrolls += 1;
                    s.receive(id, Packet::json(SCROLL, json!({"dx":0,"dy":1})), t)
                        .unwrap();
                }
                10 => {
                    entered += 1;
                    s.receive(id, Packet::json(TEXT, json!({"text":"!"})), t)
                        .unwrap();
                }
                _ => s.receive(id, point((seed % 2) as u16, 1), t).unwrap(),
            }
        } else if i == 10000 {
            s.remove(2, t).unwrap();
            s.remove(3, t).unwrap();
        }
        s.tick(t).unwrap();
        for lane in 0..2 {
            answers[lane] += agents[lane].try_iter().filter(|p| p.0 == TOOL).count();
            viewers[lane].try_iter().for_each(drop);
        }
        if i >= 10000 && s.pending.is_empty() && s.action.is_none() {
            break;
        }
        t += Duration::from_millis(if i < 10000 { 50 } else { 2000 });
    }
    assert_eq!(calls, answers);
    assert_eq!(s.screen.entered.matches('!').count(), entered);
    assert_eq!(s.screen.scrolls, scrolls);
    assert!(s.screen.down.is_empty());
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
fn an_old_position_after_a_resize_stays_on_the_screen() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let rx = stream(&mut s, t);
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
    s.receive(2, button(true), t).unwrap();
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
fn the_second_protocol_reports_activity_and_cannot_retire_with_a_waiting_tool() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let rx = stream(&mut s, t);
    let probe = peer(&mut s, 3);
    let _agent = peer(&mut s, 1);
    assert_eq!(VERSION, 2);
    s.tick(t).unwrap();
    let state = states(&rx).pop().unwrap();
    assert_eq!(state["holder"], "nobody");
    assert!(state.get("mine").is_none());
    s.receive(2, button(true), t).unwrap();
    s.receive(1, drag(), t).unwrap();
    for (down, holder) in [(true, "nobody"), (false, "agent")] {
        s.receive(2, button(down), t).unwrap();
        s.tick(t).unwrap();
        for kind in [CHECK, RETIRE] {
            s.receive(3, Packet::json(kind, json!({})), t).unwrap();
            let reply: Value = serde_json::from_slice(&probe.try_recv().unwrap().1).unwrap();
            assert_eq!(reply["holder"], holder);
            assert_eq!(reply["retired"], false);
        }
    }
    s.remove(1, t).unwrap();
    s.receive(3, Packet::json(RETIRE, json!({})), t).unwrap();
    assert!(s.retire);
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
fn any_viewer_can_show_or_close_only_a_listed_window() {
    let t = Instant::now();
    let mut s = Server::new(
        Fake {
            list: Some(two_windows(true)),
            ..Fake::default()
        },
        t,
    );
    let rx = stream(&mut s, t);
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
    assert_eq!(s.screen.shown, [(7, false), (4, true)]);
    assert_eq!(problems, [r#"{"key":"screen.input_invalid"}"#; 2]);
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

#[test]
fn continuous_agent_typing_uses_key_events_but_a_viewer_can_still_paste() {
    let t = Instant::now();
    let mut s = Server::new(Fake::default(), t);
    let _view = stream(&mut s, t);
    let _agent = peer(&mut s, 1);
    s.receive(2, Packet::json(TEXT, json!({"text":"가"})), t)
        .unwrap();
    s.receive(1, tool("type", json!({"text":"한글"})), t)
        .unwrap();
    s.tick(t).unwrap();
    s.tick(t + Duration::from_millis(3)).unwrap();
    assert_eq!(s.screen.entered, "가한글");
    assert_eq!(s.screen.pasted, "가");
}
