//! One screen per sandbox. A tab may watch without owning its input.
mod input;
mod stream;

use super::{State, lock};
use crate::ai::{
    Holder, Reach, Rule,
    screen::{Need, Screens, View},
};
use crate::host::VmState;
use crate::words::{Text, Words};
use input::Owner;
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
    owner: Option<Owner>,
    agent: Option<Text>,
    problem: Option<(Text, Instant)>,
    live: bool,
    mine: bool,
    watching: bool,
    failed: bool,
    still: bool,
    holder: Option<Holder>,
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

fn can_watch(desk: &crate::ai::Desk, vm: &str) -> bool {
    desk.chats(vm).is_empty() || desk.rights(vm)[Reach::Screen] != Rule::Block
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
        if !can_watch(desk, &id) {
            return Err(409);
        }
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
        if let Some(owner) = channel.owner.as_mut().filter(|owner| owner.tab == tab) {
            owner.away = None;
        }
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
            let allowed = present && can_watch(desk, vm);
            ch.agent = desk.chats(vm).iter().find_map(|head| {
                let shown = desk.shown(&head.chat)?;
                matches!(shown.touching, Some(crate::ai::What::Screen(_)))
                    .then(|| crate::ai::view::provider(head.provider))
            });
            let screens = &mut desk.screens;
            ch.viewers.retain(|v| {
                let Some(sink) = v.changes.upgrade() else {
                    return false;
                };
                if !allowed {
                    lock(&sink).end = true;
                }
                allowed
            });
            if let Some(owner) = &mut ch.owner {
                let active = ch.viewers.iter().any(|v| v.tab == owner.tab);
                if active {
                    owner.away = None;
                } else if owner.away.is_none() {
                    owner.away = Some(now);
                    screens.release(vm);
                    screens.stop_paste(vm);
                }
            }
            if ch.viewers.is_empty() {
                if ch.watching {
                    screens.look(vm, false);
                    ch.watching = false;
                }
                ch.last.clear();
                return ch.owner.is_some() && allowed;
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

impl Portal {
    pub(super) fn owns(&self, vm: &str, tab: &str, now: Instant) -> bool {
        self.channels
            .get(vm)
            .and_then(|c| c.owner.as_ref())
            .is_none_or(|o| o.tab == tab || o.recoverable(now))
    }

    pub(super) fn hold(&mut self, vm: String, tab: &str, person: bool) {
        if person {
            let channel = self.channels.entry(vm).or_default();
            channel.last.clear();
            channel.owner = Some(Owner::new(tab));
        } else if let Some(channel) = self.channels.get_mut(&vm) {
            channel.owner = None;
        }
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
                status["opening"] = windows.opening.into();
                if windows.opening {
                    status["host"] = windows.host.into();
                }
                status["title"] = title.clone().into();
                status["holder"] = json!(holder);
                status["agent"] = self.agent.unwrap_or_else(|| w.t("ai.agent")).into();
                status["pointer"] =
                    json!(pointer.map(|p| json!({"x":p.x,"y":p.y,"who":p.who,"down":p.pressed})));
                if !self.watching {
                    screens.look(vm, true);
                    self.watching = true;
                }
                let mine = screens.mine(vm);
                if !mine
                    && (self.mine
                        || self.owner.as_ref().is_some_and(|o| {
                            now.saturating_duration_since(o.last) >= Duration::from_secs(3)
                        }))
                {
                    self.owner = None;
                }
                // A transfer between people leaves the global holder unchanged.
                if self.mine != mine {
                    self.last.clear();
                }
                self.mine = mine;
                self.holder = Some(*holder);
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
            self.watching = false;
            self.mine = false;
            self.holder = None;
            if !matches!(view, View::Lost | View::Preparing(_)) {
                self.owner = None;
            }
            if let Some((title, at)) = screens.last_title(vm) {
                status["title"] = title.into();
                status["at"] = json!(
                    at.duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
            }
        }
        status["idle"] = self
            .owner
            .as_ref()
            .is_some_and(|o| now.saturating_duration_since(o.last) > Duration::from_secs(3600))
            .into();
        status["recoverable"] = self
            .owner
            .as_ref()
            .is_some_and(|o| o.recoverable(now))
            .into();
        status["owned"] = self.owner.is_some().into();
        let encoded = status.to_string().into_bytes();
        let changed = encoded != self.last;
        for viewer in &mut self.viewers {
            let Some(sink) = viewer.changes.upgrade() else {
                continue;
            };
            let data = if viewer.first || changed {
                status["mine"] =
                    (self.mine && self.owner.as_ref().is_some_and(|o| o.tab == viewer.tab)).into();
                Some(status.to_string())
            } else {
                None
            };
            let frame = pixels.or(still.as_ref());
            lock(&sink).update(
                data.as_deref().map(str::as_bytes),
                frame,
                viewer.first || !previous && self.live,
            );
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
    fn a_second_tab_can_recover_a_screen_only_after_the_first_stops_watching() {
        let mut state = State::new(
            Arc::new(Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = state.session.refresh();
        let first = state.screen("vm=1", "one", &[]).unwrap();
        let _second = state.screen("vm=1", "two", &[]).unwrap();
        state.screen.hold("1".into(), "one", true);
        let now = Instant::now();
        let screens = &mut state.session.ai.as_mut().unwrap().screens;
        screens.view("1");
        screens.take("1");
        state.screen_frame(now);
        drop(first);
        state.screen_frame(now);
        state.screen_frame(now + Duration::from_secs(2));
        assert!(!state.screen.owns("1", "two", now + Duration::from_secs(2)));
        state.screen_frame(now + Duration::from_secs(3));
        let channel = &state.screen.channels["1"];
        assert_eq!(
            serde_json::from_slice::<Value>(&channel.last).unwrap()["recoverable"],
            true
        );
        assert!(state.screen.owns("1", "two", now + Duration::from_secs(3)));
        assert_eq!(state.screen.channels["1"].holder, Some(Holder::Person));
        let _again = state.screen("vm=1", "one", &[]).unwrap();
        state.screen_frame(now + Duration::from_secs(4));
        assert!(!state.screen.owns("1", "two", now + Duration::from_secs(4)));
    }

    #[test]
    fn taking_control_when_a_person_is_elsewhere_sends_a_real_request() {
        let mut state = State::new(
            Arc::new(Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _viewer = state.screen("vm=1", "one", &[]).unwrap();
        let now = Instant::now();
        state.screen_frame(now);
        let channel = state.screen.channels.get_mut("1").unwrap();
        channel.holder = Some(Holder::Person);
        let state = Mutex::new(state);
        let until = now + Duration::from_secs(3);
        let send = |event| {
            request(
                &state,
                "one",
                &serde_json::to_vec(&json!({"vm":"1","events":[event]})).unwrap(),
                until,
            )
        };
        assert_eq!(send(json!({"type":"key","key":97,"down":true})), Err(409));
        send(json!({"type":"take"})).unwrap();
        let mut state = lock(&state);
        state.screen_frame(now);
        assert!(state.session.ai.as_ref().unwrap().screens.mine("1"));
        assert!(state.screen.channels["1"].mine);
    }

    #[test]
    fn an_unconfirmed_claim_expires_and_a_problem_survives_the_next_frame() {
        let mut c = Channel {
            owner: Some(Owner::new("a")),
            ..Channel::default()
        };
        let mut screens = Screens::sample();
        let now = Instant::now();
        screens.view("1");
        screens.give("1");
        screens.remove("1");
        c.update(&mut screens, "1", "dev", Words::EN, now);
        c.update(
            &mut screens,
            "1",
            "dev",
            Words::EN,
            now + Duration::from_secs(3),
        );
        assert!(c.owner.is_none());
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
        use crate::ai::{Desk, Preset};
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
        state.screen.hold("1".into(), "one", true);
        let screens = &mut state.session.ai.as_mut().unwrap().screens;
        screens.view("1");
        screens.take("1");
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
            ("two", json!({"type":"window","id":4,"close":false}), 409),
            (
                "two",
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
