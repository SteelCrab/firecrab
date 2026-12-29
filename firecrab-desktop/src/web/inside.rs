//! Visible guest sections from all browser tabs share the session and its reads.

mod action;
mod logs;
mod news;
mod rows;
mod usage;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::nav::{Shelf, Tab};
use crate::session::Session;
use crate::session::inside::{Key, Look, What};

use super::{State, lock};
pub(super) use action::Task;

pub(super) const EXPIRY: Duration = Duration::from_secs(25);
const TICK: Duration = Duration::from_millis(250);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Visit {
    page: Option<String>,
    vm: Option<String>,
    tab: Option<String>,
    log_vm: Option<String>,
    container: Option<String>,
    #[serde(default)]
    chat_container: bool,
    #[serde(default)]
    editing: bool,
}

struct Watch {
    seen: Instant,
    what: What,
    vm: Option<String>,
    log: Option<(String, String)>,
    resume: bool,
    chat_container: bool,
}

impl Visit {
    fn watch(self, now: Instant) -> Result<Option<Watch>, u16> {
        let page = self.page.as_deref().unwrap_or_default();
        let tab = self.tab.as_deref().unwrap_or_default();
        let chat_container = self.chat_container && page == "sandbox" && self.vm.is_some();
        let what = match (page, tab) {
            ("sandbox", "overview") if chat_container => What::Podbag(Tab::Containers),
            ("" | "usage", "") | ("sandbox", "overview") | ("manage" | "command" | "search", _) => {
                return Ok(None);
            }
            ("sandbox", _) if self.vm.is_none() => return Err(400),
            ("containers" | "sandbox", "containers") => What::Podbag(Tab::Containers),
            ("containers" | "sandbox", "images") => What::Podbag(Tab::Images),
            ("containers", "volumes") => What::Podbag(Tab::Volumes),
            ("containers", "networks") => What::Podbag(Tab::Networks),
            ("containers", "projects") => What::Podbag(Tab::Projects),
            ("containers", "engine") => What::Podbag(Tab::Engine),
            ("apps", "installed") | ("sandbox", "apps") => What::Apps(Shelf::Installed),
            ("apps", "running") => What::Apps(Shelf::Running),
            ("apps", "updates") => What::Apps(Shelf::Updates),
            ("apps", "add") => What::Apps(Shelf::Add),
            _ => return Err(400),
        };
        let log = if let Some(name) = self.container {
            let vm = self.log_vm.or_else(|| self.vm.clone()).ok_or(400_u16)?;
            if what != What::Podbag(Tab::Containers) || self.vm.as_ref().is_some_and(|id| *id != vm)
            {
                return Err(400);
            }
            Some((vm, name))
        } else {
            None
        };
        Ok(Some(Watch {
            seen: now,
            what,
            vm: self.vm,
            log,
            resume: true,
            chat_container,
        }))
    }
}

struct Event {
    owner: Option<String>,
    window: bool,
    id: u64,
    key: Key,
    answer: Value,
}

#[derive(Default)]
pub(super) struct Inside {
    overview: BTreeMap<String, usage::Overview>,
    tabs: BTreeMap<String, Watch>,
    next: Option<Instant>,
    icons: rows::Icons,
    logs: logs::Logs,
    events: VecDeque<Event>,
    serial: u64,
    shells: Vec<(u64, Receiver<Result<(), String>>)>,
    /// The app opens its own terminals: a container's shell waits here for one.
    wanted: Vec<(u64, String, String)>,
    sample: bool,
}

impl Inside {
    pub fn touch(&mut self, tab: &str, now: Instant) {
        if let Some(view) = self.overview.get_mut(tab) {
            view.seen = now;
        }
        if let Some(watch) = self.tabs.get_mut(tab) {
            watch.seen = now;
        }
    }

    fn visit(&mut self, tab: &str, look: Visit, now: Instant) -> Result<(), u16> {
        self.overview.remove(tab);
        let all = look.page.as_deref() == Some("usage");
        if all
            || (look.page.as_deref() == Some("sandbox")
                && look.tab.as_deref() == Some("overview")
                && look.vm.is_some())
        {
            if self.overview.len() >= 96 || look.vm.as_ref().is_some_and(|id| id.len() > 128) {
                return Err(400);
            }
            self.overview.insert(
                tab.into(),
                usage::Overview {
                    vm: if all { None } else { look.vm.clone() },
                    seen: now,
                    editing: look.editing,
                },
            );
        }
        if let Some(watch) = look.watch(now)? {
            if self.tabs.len() >= 96 && !self.tabs.contains_key(tab) {
                return Err(429);
            }
            self.tabs.insert(tab.to_owned(), watch);
        } else {
            self.tabs.remove(tab);
        }
        Ok(())
    }

    pub fn tick(&mut self, session: &mut Session, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.next = Some(now + TICK);
        let opened = self.opened(session.words);
        self.overview
            .retain(|_, view| now.saturating_duration_since(view.seen) < EXPIRY);
        let visible = self.overview.values().any(|view| !view.editing);
        session.poll_usage(now, visible);
        for id in self.overview.values().filter_map(|v| v.vm.as_ref()) {
            let _ = session.watch_networks(id, now);
            let _ = session.watch_ports(id, now);
        }
        let count = self.tabs.len();
        if count == 0 {
            // An app action may still be waiting for the package manager.
            session.inside.frame(now, &[]);
            return opened;
        }
        self.tabs
            .retain(|_, watch| now.saturating_duration_since(watch.seen) < EXPIRY);
        self.frame(session, now);
        count != self.tabs.len() || opened
    }

    fn frame(&mut self, session: &mut Session, now: Instant) {
        let ids = session
            .snapshot()
            .into_iter()
            .flat_map(|s| s.vms.iter())
            .map(|vm| vm.id.clone())
            .collect::<Vec<_>>();
        let mut looks = Vec::new();
        for watch in self.tabs.values() {
            for vm in &ids {
                if watch.vm.as_ref().is_none_or(|id| id == vm) {
                    let look = Look {
                        vm,
                        what: watch.what,
                    };
                    if !looks.contains(&look) {
                        looks.push(look);
                    }
                    if watch.chat_container {
                        let containers = Look {
                            vm,
                            what: What::Podbag(Tab::Containers),
                        };
                        if !looks.contains(&containers) {
                            looks.push(containers);
                        }
                    }
                }
            }
        }
        session.inside.frame(now, &looks);
        for watch in self.tabs.values_mut() {
            if std::mem::take(&mut watch.resume)
                && let Some((vm, name)) = &watch.log
                && session
                    .inside
                    .containers(vm)
                    .known()
                    .is_some_and(|items| items.iter().any(|c| &c.name == name))
            {
                session.inside.resume_log(vm, name);
            }
        }
        self.logs.follow(&mut session.inside, &self.tabs, now);
    }

    pub fn view(&mut self, session: &mut Session) -> Value {
        self.frame(session, Instant::now());
        self.hear(&mut session.inside, session.words);
        for (id, vm, container) in std::mem::take(&mut self.wanted) {
            let place = session.vm(&vm).map(crate::guest::shell::Place::from);
            let kind = crate::terminals::Kind::Container(container);
            let size = crate::terminals::Size { rows: 24, cols: 80 };
            let answer = match place.map(|p| session.terminals.open(&p, kind, size)) {
                Some(Ok(key)) => json!({"type":"terminal","terminal":key}),
                Some(Err(text)) => json!({"type":"failed","text":session.words.t(text)}),
                None => json!({"type":"failed","text":session.words.t("guest.failed")}),
            };
            if let Some(event) = self.events.iter_mut().find(|e| e.id == id) {
                event.answer = answer;
            }
        }
        // A plan can finish loading after its tab has already gone away.
        self.events.retain_mut(|e| {
            if e.owner
                .as_ref()
                .is_some_and(|tab| !self.tabs.contains_key(tab))
            {
                e.owner = None;
            }
            if e.owner.is_none() && e.answer["type"] == "plan" {
                session.inside.stop(&e.key);
                return false;
            }
            true
        });
        let mut vms = json!({});
        if let Some(snapshot) = session.snapshot() {
            self.events.retain(|e| session.vm(&e.key.vm).is_some());
            for vm in &snapshot.vms {
                vms[&vm.id] = self.sandbox(&session.inside, &vm.id, session.words);
            }
        }
        self.icons.prune();
        let events = self
            .events
            .iter()
            .map(|event| event.view(&session.inside, session.words))
            .collect::<Vec<_>>();
        json!({"serial":self.serial,"system":std::env::consts::OS,"vms":vms,"events":events,"logs":self.logs.view(&session.inside,session.words)})
    }
}

pub(super) fn request(
    state: &Mutex<State>,
    path: &str,
    body: &[u8],
    tab: &str,
    until: Instant,
) -> Result<Value, u16> {
    let mut state = lock(state);
    let now = Instant::now();
    if now >= until {
        return Err(503);
    }
    match path {
        "/api/look" => {
            let look: Visit = serde_json::from_slice(body).map_err(|_| 400_u16)?;
            let manage = matches!(look.page.as_deref(), Some("containers" | "apps"));
            state.inside.visit(tab, look, now)?;
            if manage && let Some(watch) = state.inside.tabs.get(tab) {
                let (what, vm) = (watch.what, watch.vm.clone());
                let nav = state.tabs.open(tab.to_owned());
                match what {
                    What::Podbag(section) => nav.containers(section),
                    What::Apps(shelf) => nav.apps(shelf),
                }
                nav.narrow_to(vm.as_deref());
            }
            state.publish();
            Ok(Value::Null)
        }
        "/api/draft" => {
            let edit: action::Edit = serde_json::from_slice(body).map_err(|_| 400_u16)?;
            let session = &state.session;
            session.vm(&edit.vm).ok_or(409_u16)?;
            Ok(edit.answer(&session.inside, session.words))
        }
        "/api/log" => {
            let read = serde_json::from_slice(body).map_err(|_| 400_u16)?;
            state.inside.logs.read(&state.session.inside, read)
        }
        _ => Err(404),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;
    use crate::session::Jobs;
    use crate::words::Words;
    use std::sync::Arc;

    #[test]
    fn usage_is_shared_until_the_last_visible_page_hides_or_edits() {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        let mut inside = Inside::default();
        let now = Instant::now();
        let visit = |v| serde_json::from_value(v).unwrap();
        inside
            .visit(
                "one",
                visit(json!({"page":"sandbox","tab":"overview","vm":"1"})),
                now,
            )
            .unwrap();
        inside
            .visit("all", visit(json!({"page":"usage"})), now)
            .unwrap();
        inside.tick(&mut session, now);
        let data = inside.usage(&session);
        assert_eq!(data["vms"]["1"][0]["line"].as_array().unwrap().len(), 60);
        assert_eq!(data["vms"]["2"][0]["now"], "Off");
        inside.visit("all", visit(json!({})), now).unwrap();
        assert!(inside.usage(&session)["vms"]["2"].is_null());
        inside
            .visit(
                "one",
                visit(json!({"page":"sandbox","vm":"1","tab":"overview","editing":true})),
                now,
            )
            .unwrap();
        assert!(inside.usage(&session).is_null());
        inside
            .visit("all", visit(json!({"page":"usage"})), now)
            .unwrap();
        inside.tick(&mut session, now + EXPIRY);
        assert!(inside.usage(&session).is_null());
    }

    #[test]
    fn the_last_poll_keeps_only_its_own_tab_visible_for_another_twenty_five_seconds() {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        let mut inside = Inside::default();
        let now = Instant::now();
        for tab in ["a", "b"] {
            let visit =
                serde_json::from_value(json!({"page":"apps","tab":"installed","vm":"1"})).unwrap();
            inside.visit(tab, visit, now).unwrap();
        }
        inside.touch("b", now + Duration::from_secs(5));
        inside.tick(&mut session, now + EXPIRY);
        assert!(!inside.tabs.contains_key("a"));
        assert!(inside.tabs.contains_key("b"));
        inside.tick(&mut session, now + EXPIRY + Duration::from_secs(5));
        assert!(inside.tabs.is_empty());
    }
    #[test]
    fn a_question_expires_with_its_tab_even_while_another_tab_is_reading() {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        let mut inside = Inside::default();
        let now = Instant::now();
        for tab in ["first", "second"] {
            let visit =
                serde_json::from_value(json!({"page":"containers","tab":"containers"})).unwrap();
            inside.visit(tab, visit, now).unwrap();
        }
        inside.view(&mut session);
        let remove = || crate::guest::podbag::Act::Remove {
            name: "db".into(),
            data: false,
        };
        let key = session.inside.plan("1", remove()).unwrap();
        inside.events.push_back(Event {
            owner: Some("first".into()),
            window: false,
            id: 1,
            key,
            answer: Value::Null,
        });
        assert_eq!(inside.view(&mut session)["events"][0]["type"], "plan");
        inside.touch("second", now + Duration::from_secs(3));
        assert!(inside.tick(&mut session, now + EXPIRY));
        assert_eq!(inside.view(&mut session)["events"], json!([]));
        assert!(session.inside.plan("1", remove()).is_some());
    }

    #[test]
    fn choosing_a_container_again_resumes_the_log_only_once() {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        let mut inside = Inside::default();
        let now = Instant::now();
        let visit = || {
            serde_json::from_value(
                json!({"page":"containers","tab":"containers","vm":"1","container":"web"}),
            )
            .unwrap()
        };
        let revision = |inside: &mut Inside, session: &mut Session| {
            inside.frame(session, now);
            assert!(session.inside.log_for("1", "web").unwrap().ended);
            inside.logs.view(&session.inside, Words::EN)[0]["revision"]
                .as_u64()
                .unwrap()
        };
        inside.visit("a", visit(), now).unwrap();
        let first = revision(&mut inside, &mut session);
        assert_eq!(revision(&mut inside, &mut session), first);
        inside.visit("a", visit(), now).unwrap();
        let again = revision(&mut inside, &mut session);
        assert!(again > first);
        assert_eq!(revision(&mut inside, &mut session), again);
    }
}
