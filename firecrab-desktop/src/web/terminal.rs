//! The terminals of the app in a page. The server owns them; the window may show the same.
mod input;
mod stream;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::State;
use crate::ai::Provider;
use crate::guest::shell::Place;
use crate::host::{Action, VmState};
use crate::terminals::{Key, Kind, Row, Size, State as Run};
pub(super) use input::{PASTE, request};
pub(super) use stream::Stream;

/// Until a page gives its size.
const FIRST: Size = Size { rows: 24, cols: 80 };
const STREAMS: usize = 32;

#[derive(Default)]
pub(super) struct Terms {
    painter: stream::Painter,
    /// Sandboxes turning on for a terminal.
    waiting: HashSet<String>,
    /// The size of each page that shows a terminal, and the page that typed last.
    sizes: HashMap<(Key, String), Size>,
    typist: HashMap<Key, String>,
    /// The size of the last page in each sandbox, for the next terminal there.
    last: HashMap<String, Size>,
    sign_in: Option<(String, Provider, Key)>,
    /// A terminal that this request opened, for its answer.
    pub opened: Option<(String, Key)>,
    shown: Value,
    checked: Option<Instant>,
}

fn row(row: &Row, words: crate::words::Words) -> Value {
    let (kind, name) = match &row.kind {
        Kind::Shell => ("shell", row.title.clone()),
        Kind::Container(_) => ("container", row.title.clone()),
        Kind::SignIn(_) => (
            "signIn",
            words.fill("term.sign_in", &[("provider", &row.title)]),
        ),
    };
    let (state, code) = match row.state {
        Run::Waiting => ("waiting", None),
        Run::Starting => ("starting", None),
        Run::Account => ("account", None),
        Run::Running => ("running", None),
        Run::Ended(code) => (
            "ended",
            Some(code.map_or_else(|| "?".into(), |c| c.to_string())),
        ),
        Run::Lost => ("lost", None),
    };
    let link = row
        .link
        .as_deref()
        .filter(|url| crate::terminals::sign_in_address(url));
    let problem = row.lack.as_ref().map(|lack| lack.message(words));
    json!({"id":row.id,"name":name,"kind":kind,"state":state,"code":code,"link":link,"problem":problem})
}

impl State {
    pub(super) fn terminal_rows(&self, vm: &str) -> Value {
        let words = self.session.words;
        let rows: Vec<Value> = self
            .session
            .terminals
            .rows(vm)
            .iter()
            .map(|r| row(r, words))
            .collect();
        json!({"rows":rows,"waiting":self.terms.waiting.contains(vm)})
    }

    fn size_in(&self, vm: &str) -> Size {
        self.terms.last.get(vm).copied().unwrap_or(FIRST)
    }

    pub(super) fn open_terminal(&mut self, vm: &str, kind: Kind) -> Result<Key, u16> {
        let place: Place = self.session.vm(vm).ok_or(409_u16)?.into();
        let size = self.size_in(vm);
        match self.session.terminals.open(&place, kind, size) {
            Ok(key) => Ok(key),
            Err(text) => {
                self.say(self.session.words.t(text).into(), true);
                Err(409)
            }
        }
    }

    /// "터미널 열기": the one used last stays, or a new one opens. A sandbox that is off
    /// turns on first.
    pub(super) fn show_terminal(&mut self, vm: &str) -> Result<Value, u16> {
        let state = self.session.vm(vm).ok_or(400_u16)?.state;
        let can = self.controls(self.session.vm(vm).ok_or(400_u16)?).terminal;
        let mut answer = json!({"vm":vm});
        if state == VmState::Running {
            if self.session.terminals.rows(vm).is_empty() {
                answer["id"] = self.open_terminal(vm, Kind::Shell)?.into();
            }
        } else if state.can_start() && can {
            self.terms.waiting.insert(vm.into());
            let _ = self.session.act(Action::Start(vm.into()));
            answer["waiting"] = true.into();
        } else {
            return Err(409);
        }
        self.publish();
        Ok(json!({"terminal":answer}))
    }

    /// A new list of sandboxes: what waited for its sandbox opens, the rest is forgotten.
    pub(super) fn terminals_read(&mut self) {
        let waiting: Vec<String> = self.terms.waiting.iter().cloned().collect();
        for vm in waiting {
            let state = self.session.vm(&vm).map(|v| v.state);
            match state {
                Some(VmState::Running) => {
                    self.terms.waiting.remove(&vm);
                    if self.session.terminals.rows(&vm).is_empty() {
                        let _ = self.open_terminal(&vm, Kind::Shell);
                    }
                }
                Some(state)
                    if state == VmState::Starting
                        || self.session.is_busy(&vm)
                        || self.session.opening(&vm) => {}
                _ => {
                    self.terms.waiting.remove(&vm);
                }
            }
        }
        let keys: HashSet<Key> = self
            .session
            .terminals
            .sandboxes()
            .iter()
            .flat_map(|vm| self.session.terminals.rows(vm))
            .map(|row| row.id)
            .collect();
        self.terms.sizes.retain(|(key, _), _| keys.contains(key));
        self.terms.typist.retain(|key, _| keys.contains(key));
        self.terms.painter.keep(|key| keys.contains(&key));
    }

    /// Titles and states change on the terminals' own threads: look a few times a second.
    pub(super) fn terminals_tick(&mut self, now: Instant) -> bool {
        if self
            .terms
            .checked
            .is_some_and(|at| now < at + Duration::from_millis(200))
        {
            return false;
        }
        self.terms.checked = Some(now);
        let mut shown = json!({});
        for vm in self.session.terminals.sandboxes() {
            shown[&vm] = self.terminal_rows(&vm);
        }
        if shown == self.terms.shown {
            return false;
        }
        self.terms.shown = shown;
        self.terminals_read();
        true
    }

    pub(super) fn terminal_stream(
        &mut self,
        query: &str,
        tab: &str,
        headers: &[&str],
    ) -> Result<Stream, u16> {
        let mut vm = None;
        let mut id = None;
        for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match name.as_ref() {
                "vm" if vm.is_none() => vm = Some(value.into_owned()),
                "id" if id.is_none() => id = Some(value.parse::<Key>().map_err(|_| 400_u16)?),
                _ => return Err(400),
            }
        }
        let (Some(vm), Some(id)) = (vm, id) else {
            return Err(400);
        };
        if tab.is_empty() {
            return Err(400);
        }
        if !self.session.terminals.ready() {
            return Err(409);
        }
        if !self.session.terminals.rows(&vm).iter().any(|r| r.id == id) {
            return Err(409);
        }
        if self.terms.painter.count() >= STREAMS {
            return Err(503);
        }
        let sink = self.terms.painter.watch(&self.session.terminals, id);
        Ok(Stream::new(sink, self.terms.painter.bell(), headers))
    }

    /// The sign-in of an agent in a terminal. False when only a terminal window can.
    pub(super) fn terminal_sign_in(&mut self, vm: &str, provider: Provider) -> bool {
        if !self.session.terminals.ready()
            || self
                .session
                .vm(vm)
                .is_none_or(|v| v.state != VmState::Running)
        {
            return false;
        }
        if let Some((_, _, old)) = self.terms.sign_in.take() {
            self.session.terminals.close(old);
        }
        if let Ok(key) = self.open_terminal(vm, Kind::SignIn(provider)) {
            self.terms.sign_in = Some((vm.into(), provider, key));
            self.terms.opened = Some((vm.into(), key));
        }
        true
    }

    /// The agent is signed in: its terminal closes. The page goes back if it still shows it.
    pub(super) fn terminal_signed_in(&mut self, vm: &str, provider: Provider) {
        if let Some((_, _, key)) = self
            .terms
            .sign_in
            .take_if(|(v, p, _)| v == vm && *p == provider)
        {
            self.session.terminals.close(key);
        }
    }

    fn terminal_typed(&mut self, key: Key, tab: &str) {
        if self.terms.typist.get(&key).is_some_and(|t| t == tab) {
            return;
        }
        self.terms.typist.insert(key, tab.into());
        if let Some(size) = self.terms.sizes.get(&(key, tab.into())) {
            self.session.terminals.resize(key, *size);
        }
    }

    fn terminal_size(&mut self, vm: &str, key: Key, tab: &str, size: Size) {
        self.terms.sizes.insert((key, tab.into()), size);
        self.terms.last.insert(vm.into(), size);
        if self.terms.typist.get(&key).is_none_or(|t| t == tab) {
            self.session.terminals.resize(key, size);
        }
    }
}
