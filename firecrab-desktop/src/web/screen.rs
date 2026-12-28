//! One screen per sandbox. Each tab releases only its own keys and buttons.
mod input;
mod stream;

use super::{State, lock};
use crate::ai::screen::{Need, Screens, View};
use crate::host::VmState;
use crate::words::{Text, Words};
pub(super) use input::request;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use stream::Pending;
pub(super) use stream::Stream;

struct Viewer {
    tab: String,
    changes: Weak<Mutex<Pending>>,
    first: bool,
}

#[derive(Default)]
struct Channel {
    viewers: Vec<Viewer>,
    last: Vec<u8>,
    pressed: HashMap<String, input::Pressed>,
    agent: Option<Text>,
    launch: u64,
    problem: Option<(Text, Instant)>,
    live: bool,
    watching: bool,
    failed: bool,
    still: bool,
}

#[derive(Default)]
pub(super) struct Portal {
    channels: HashMap<String, Channel>,
}

impl Drop for Portal {
    fn drop(&mut self) {
        for channel in self.channels.values() {
            for viewer in &channel.viewers {
                if let Some(sink) = viewer.changes.upgrade() {
                    lock(&sink).end = true;
                }
            }
        }
    }
}

impl State {
    pub(super) fn screen(
        &mut self,
        query: &str,
        tab: &str,
        headers: &[&str],
    ) -> Result<Stream, u16> {
        let mut params = url::form_urlencoded::parse(query.as_bytes());
        let Some((key, id)) = params.next() else {
            return Err(400);
        };
        if key != "vm" || id.is_empty() || params.next().is_some() || tab.is_empty() {
            return Err(400);
        }
        if self
            .session
            .vm(&id)
            .is_none_or(|vm| vm.state != VmState::Running)
        {
            return Err(409);
        }
        let Some(desk) = &mut self.session.ai else {
            return Err(409);
        };
        if self
            .screen
            .channels
            .values()
            .map(|c| c.viewers.len())
            .sum::<usize>()
            >= 16
        {
            return Err(503);
        }
        let sink = Arc::new(Mutex::new(Pending::default()));
        let channel = self.screen.channels.entry(id.to_string()).or_default();
        channel.viewers.push(Viewer {
            tab: tab.into(),
            changes: Arc::downgrade(&sink),
            first: true,
        });
        desk.screens.need(&id);
        Ok(Stream::new(sink, headers))
    }

    pub(super) fn screen_frame(&mut self, now: Instant) {
        let session = &mut self.session;
        self.screen.channels.retain(|vm, ch| {
            let sandbox = session
                .vm(vm)
                .filter(|vm| vm.state == VmState::Running)
                .map(|vm| vm.name.clone());
            let present = sandbox.is_some();
            let Some(desk) = &mut session.ai else {
                return false;
            };
            if let Some(provider) = desk.screen_agent(vm) {
                ch.agent = Some(crate::ai::view::provider(provider));
            }
            let screens = &mut desk.screens;
            ch.viewers.retain(|v| {
                let Some(sink) = v.changes.upgrade() else {
                    return false;
                };
                if !present {
                    lock(&sink).end = true;
                }
                present
            });
            while let Some(tab) = ch
                .pressed
                .keys()
                .find(|tab| !ch.viewers.iter().any(|v| &v.tab == *tab))
                .cloned()
            {
                ch.release(screens, vm, &tab);
            }
            if ch.viewers.is_empty() {
                if ch.watching {
                    screens.look(vm, false);
                    ch.watching = false;
                }
                ch.last.clear();
                return false;
            }
            ch.update(
                screens,
                vm,
                sandbox.as_deref().unwrap_or(vm),
                session.words,
                now,
            );
            true
        });
    }
}

impl Channel {
    fn update(&mut self, screens: &mut Screens, vm: &str, name: &str, w: Words, now: Instant) {
        let view = screens.view(vm);
        if let Some(key) = screens.problem(vm) {
            self.problem = Some((key, now + Duration::from_secs(5)));
        } else if self.problem.is_some_and(|(_, until)| now >= until) {
            self.problem = None;
        }
        let mut status = json!({"message":screens.message(vm,&view,w),"problem":self.problem.map(|(key,_)|w.t(key))});
        let mut still = None;
        let mut pixels = None;
        let previous = self.live;
        let refresh = !self.still || self.viewers.iter().any(|v| v.first);
        self.still = matches!(
            view,
            View::Lost | View::Missing(Need::Packages(_) | Need::Tight(_) | Need::Program)
        );
        self.failed = matches!(view, View::Failed(_) | View::Missing(_));
        self.live = matches!(view, View::On { .. });
        match &view {
            View::On {
                picture,
                pointer,
                holder,
                title,
            } => {
                status["kind"] = "on".into();
                let windows = screens.windows(vm);
                status["windows"] = windows.count.into();
                status["list"] = json!(windows.list.map(|list| {
                    list.into_iter()
                        .map(|w| json!({"id":w.id,"app":w.app,"title":w.title,"focused":w.focused}))
                        .collect::<Vec<_>>()
                }));
                // A complete launch can fit between two frames sent to a slow tab.
                status["launch"] = self.launch.into();
                status["opening"] = windows.opening.into();
                if windows.opening {
                    status["host"] = windows.host.into();
                }
                status["title"] = title.clone().into();
                status["holder"] = json!(holder);
                if *holder == crate::ai::Holder::Nobody {
                    self.agent = None;
                }
                status["agent"] = self.agent.unwrap_or_else(|| w.t("ai.agent")).into();
                status["pointer"] =
                    json!(pointer.map(|p| json!({"x":p.x,"y":p.y,"who":p.who,"down":p.pressed})));
                if !self.watching {
                    screens.look(vm, true);
                    self.watching = true;
                }
                pixels = Some(picture);
            }
            View::Missing(need) => {
                status["kind"] = "missing".into();
                status["review"] = json!(screens.review(vm, name));
                status["recheck"] =
                    (!matches!(need, Need::NotInThisBuild | Need::Architecture)).into();
                status["start"] = (matches!(need, Need::Tight(_))
                    && screens.ready(vm)
                    && status["review"].is_null())
                .into();
                status["prepare"] =
                    matches!(need, Need::Packages(_) | Need::Tight(_) | Need::Program).into();
                if status["prepare"] == true && refresh {
                    let mut sample = Screens::sample();
                    sample.language(w);
                    if let View::On { picture, .. } = sample.view(vm) {
                        still = Some(picture);
                    }
                }
                status["preview"] =
                    (matches!(need, Need::Packages(_)) && !screens.has_preview(vm)).into();
                status["repair"] = matches!(need, Need::Repair).into();
                status["space"] = matches!(need, Need::Space { .. }).into();
            }
            View::Off => status["kind"] = "off".into(),
            View::Preparing(_) => status["kind"] = "preparing".into(),
            View::Lost => {
                status["kind"] = "lost".into();
                if refresh {
                    still = screens.last_picture(vm);
                }
            }
            View::Failed(_) => {
                status["kind"] = "failed".into();
                status["detail"] = json!(screens.diagnostic(vm));
            }
        }
        if !self.live {
            self.agent = None;
            self.watching = false;
            self.pressed.clear();
            if let Some((title, at)) = screens.last_title(vm) {
                status["title"] = title.into();
                status["at"] = json!(
                    at.duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
            }
        }
        let encoded = status.to_string().into_bytes();
        let changed = encoded != self.last;
        for viewer in &mut self.viewers {
            let Some(sink) = viewer.changes.upgrade() else {
                continue;
            };
            let data = (viewer.first || changed).then_some(encoded.as_slice());
            let frame = pixels.or(still.as_ref());
            lock(&sink).update(data, frame, viewer.first || !previous && self.live);
            viewer.first = false;
        }
        self.last = encoded;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock::Mock, session::Jobs, settings::Store};

    #[test]
    fn a_ready_screen_with_little_memory_needs_no_install_preview() {
        for installed in [true, false] {
            let mut c = Channel::default();
            let mut screens = Screens::low_memory_screen(installed);
            c.update(&mut screens, "1", "dev", Words::EN, Instant::now());
            let status: Value = serde_json::from_slice(&c.last).unwrap();
            assert_eq!(status["start"], installed);
            assert_eq!(status["prepare"], true);
        }
    }

    #[test]
    fn a_screen_can_start_after_the_service_connects() {
        let server =
            super::super::Server::start(Arc::new(Mock::sample()), Store::sample(), Words::EN, 0)
                .unwrap();
        // The first sandbox list also arrives on a worker thread.
        let end = Instant::now() + Duration::from_secs(3);
        while lock(&server.state).session.vm("1").is_none() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        let _stream = {
            let mut state = lock(&server.state);
            assert!(state.session.ai.is_none());
            state.session.attach_ai(Mock::chats(Words::EN));
            state.screen("vm=1", "one", &[]).unwrap()
        };
        let end = Instant::now() + Duration::from_secs(3);
        while !lock(&server.state).screen.channels["1"].live {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn an_agent_keeps_its_name_between_screen_steps() {
        let (state, _, _streams) = controlled();
        let mut state = lock(&state);
        state.screen.channels.get_mut("1").unwrap().agent = Some("Claude");
        state.screen_frame(Instant::now());
        let frame: Value = serde_json::from_slice(&state.screen.channels["1"].last).unwrap();
        assert_eq!(frame["holder"], "Agent");
        assert_eq!(frame["agent"], "Claude");
    }

    #[test]
    fn losing_a_tab_releases_its_buttons_but_keeps_a_shared_key_down() {
        let (state, sent, [one, _two]) = controlled();
        for tab in ["one", "two"] {
            send(&state, tab, json!({"type":"key","key":42,"down":true})).unwrap();
        }
        send(
            &state,
            "one",
            json!({"type":"button","button":"left","down":true}),
        )
        .unwrap();
        assert_eq!(sent().len(), 2);
        drop(one);
        lock(&state).screen_frame(Instant::now());
        assert_eq!(sent(), [json!({"button":"left","down":false})]);
        send(&state, "two", json!({"type":"release"})).unwrap();
        assert_eq!(sent(), [json!({"keysym":42,"down":false})]);
        for old in ["give", "take"] {
            assert_eq!(send(&state, "two", json!({"type":old})), Err(400));
        }
    }

    #[test]
    fn a_problem_survives_the_next_frame() {
        let mut c = Channel::default();
        let mut screens = Screens::sample();
        let now = Instant::now();
        screens.view("1");
        screens.remove("1");
        c.update(&mut screens, "1", "dev", Words::EN, now);
        c.update(
            &mut screens,
            "1",
            "dev",
            Words::EN,
            now + Duration::from_secs(3),
        );
        let status = || serde_json::from_slice::<Value>(&c.last).unwrap();
        assert_eq!(status()["problem"], Words::EN.t("screen.agent_busy"));
        c.update(
            &mut screens,
            "1",
            "dev",
            Words::EN,
            now + Duration::from_secs(6),
        );
        assert!(serde_json::from_slice::<Value>(&c.last).unwrap()["problem"].is_null());
    }

    #[test]
    fn a_person_can_watch_without_giving_a_chat_screen_access() {
        use crate::ai::{Desk, NewChat, Preset, Provider, Reach, Rule};
        let mut state = State::new(
            Arc::new(Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        let mut desk = Desk::sample(false);
        let mut rights = Preset::All.rights();
        rights[Reach::Screen] = Rule::Block;
        desk.set_rights("1", rights);
        desk.start("1", NewChat::new(Provider::Claude, "check"));
        state.session.attach_ai(desk);
        let stream = state.screen("vm=1", "first", &[]).unwrap();
        state.screen_frame(Instant::now());
        assert!(state.screen.channels["1"].live);
        assert!(state.session.ai.as_ref().unwrap().rights("1")[Reach::Screen] == Rule::Block);
        drop(stream);
    }

    fn controlled() -> (Mutex<State>, impl Fn() -> Vec<Value>, [Stream; 2]) {
        let mut state = State::new(
            Arc::new(Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        let now = Instant::now();
        let look = crate::session::inside::Look {
            vm: "1",
            what: crate::session::inside::What::Apps(crate::nav::Shelf::Installed),
        };
        state.session.inside.frame(now, &[look]);
        let streams = [
            state.screen("vm=1", "one", &[]).unwrap(),
            state.screen("vm=1", "two", &[]).unwrap(),
        ];
        let screens = &mut state.session.ai.as_mut().unwrap().screens;
        screens.view("1");
        let row = |id| crate::ai::screen::WindowRow {
            id,
            app: "org.gnome.TextEditor".into(),
            title: "notes".into(),
            focused: id == 4,
        };
        screens.sample_windows(
            "1",
            crate::ai::screen::Windows {
                count: 2,
                opening: false,
                host: None,
                list: Some(vec![row(4), row(5)]),
            },
        );
        let record = screens.record_input("1");
        state.screen_frame(now);
        // Watching is not input.
        let sent = move || {
            let all = record();
            all.into_iter().filter(|v| v.get("on").is_none()).collect()
        };
        (Mutex::new(state), sent, streams)
    }

    fn send(state: &Mutex<State>, tab: &str, event: Value) -> Result<Value, u16> {
        let body = serde_json::to_vec(&json!({"vm":"1","events":[event]})).unwrap();
        request(state, tab, &body, Instant::now() + Duration::from_secs(3))
    }

    #[test]
    fn typing_in_the_new_tab_finds_installed_apps_or_an_address_without_opening_anything() {
        let (state, sent, _streams) = controlled();
        for (value, address) in [
            ("CaL", None),
            ("bad name", None),
            ("127.0.0.2:80", Some("http://127.0.0.2/")),
            ("example.com", Some("https://example.com/")),
        ] {
            let result = send(&state, "one", json!({"type":"find","text":value})).unwrap();
            assert_eq!(result["address"].as_str(), address);
            if value == "CaL" {
                assert_eq!(result["apps"][0], "org.gnome.Calculator");
            } else {
                assert_eq!(result["apps"], json!([]));
            }
        }
        assert!(sent().is_empty());
        assert_eq!(
            send(&state, "gone", json!({"type":"find","text":"cal"})),
            Err(409)
        );
    }
    #[test]
    fn a_browser_shows_and_closes_only_listed_windows_and_opens_only_installed_apps() {
        let (state, sent, _streams) = controlled();
        let status: Value =
            serde_json::from_slice(&lock(&state).screen.channels["1"].last).unwrap();
        assert_eq!(
            status["list"][0],
            json!({"id":4,"app":"org.gnome.TextEditor","title":"notes","focused":true})
        );
        for event in [
            json!({"type":"window","id":5,"close":false}),
            json!({"type":"window","id":4,"close":true}),
            json!({"type":"app","id":"org.gnome.Calculator"}),
        ] {
            send(&state, "one", event).unwrap();
        }
        let sent = sent();
        assert_eq!(sent[0], json!({"id":5,"close":false}));
        assert_eq!(sent[1], json!({"id":4,"close":true}));
        assert_eq!(sent[2], json!({"what":"org.gnome.Calculator"}));
        let state = lock(&state);
        assert_eq!(
            state
                .session
                .ai
                .as_ref()
                .unwrap()
                .screens
                .windows("1")
                .host
                .as_deref(),
            Some(Words::EN.t("apps_calculator_name"))
        );
    }

    #[test]
    fn a_bad_window_or_app_id_or_a_tab_without_the_right_is_refused() {
        let (state, sent, _streams) = controlled();
        for (tab, event, code) in [
            ("one", json!({"type":"window","id":99,"close":false}), 409),
            ("one", json!({"type":"window","id":0,"close":false}), 400),
            ("one", json!({"type":"window","id":"4","close":false}), 400),
            ("one", json!({"type":"app","id":"../x"}), 400),
            ("one", json!({"type":"app","id":"gedit"}), 409),
            ("gone", json!({"type":"window","id":4,"close":false}), 409),
            (
                "gone",
                json!({"type":"app","id":"org.gnome.Calculator"}),
                409,
            ),
        ] {
            assert_eq!(send(&state, tab, event.clone()), Err(code), "{event}");
        }
        assert!(sent().is_empty());
        lock(&state)
            .session
            .ai
            .as_mut()
            .unwrap()
            .screens
            .sample_windows("1", Default::default());
        assert_eq!(
            send(
                &state,
                "one",
                json!({"type":"app","id":"org.gnome.Calculator"})
            ),
            Err(409)
        );
    }

    #[test]
    fn a_helper_without_window_counts_still_shows_the_picture() {
        let mut c = Channel::default();
        let mut screens = Screens::sample();
        c.update(&mut screens, "1", "dev", Words::EN, Instant::now());
        let status: Value = serde_json::from_slice(&c.last).unwrap();
        assert_eq!(status["windows"], 1);
        assert_eq!(status["opening"], false);
    }
}
