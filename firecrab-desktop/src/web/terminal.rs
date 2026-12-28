//! The terminals of the app in a page. The server owns them; the window may show the same.
mod input;
mod stream;

use std::collections::HashMap;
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
    waiting: HashMap<String, Kind>,
    /// The size of each page that shows a terminal, and the page that typed last.
    sizes: HashMap<(Key, String), Size>,
    typist: HashMap<Key, String>,
    /// The size of the last page in each sandbox, for the next terminal there.
    last: HashMap<String, Size>,
    sign_in: Option<(String, Provider, Key)>,
    /// A terminal that this request opened, for its answer.
    pub opened: Option<(String, Option<Key>)>,
    pub login: Option<(String, Provider)>,
    shown: Value,
    checked: Option<Instant>,
}

const COMMAND: &str = "@command";

pub(super) fn row(row: &Row, words: crate::words::Words) -> Value {
    let (kind, name) = match &row.kind {
        Kind::Command(_) => ("command", row.title.clone()),
        Kind::Shell => ("shell", row.title.clone()),
        Kind::Folder(_) => ("folder", row.title.clone()),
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
        json!({"rows":rows,"waiting":self.terms.waiting.contains_key(vm)})
    }

    fn size_in(&self, vm: &str) -> Size {
        self.terms.last.get(vm).copied().unwrap_or(FIRST)
    }

    pub(super) fn open_terminal(&mut self, vm: &str, kind: Kind) -> Result<Key, u16> {
        let place: Place = self.session.vm(vm).ok_or(409_u16)?.into();
        let size = self.size_in(vm);
        match self
            .session
            .terminals
            .open_for(&place, kind, size, self.session.words)
        {
            Ok(key) => Ok(key),
            Err(text) => {
                self.say(self.session.words.t(text).into(), true);
                Err(409)
            }
        }
    }

    /// "터미널 열기": the one used last stays, or a new one opens. A sandbox that is off
    /// turns on first.
    pub(super) fn show_terminal(&mut self, vm: &str, kind: Kind) -> Result<Value, u16> {
        let state = self.session.vm(vm).ok_or(400_u16)?.state;
        let can = self.controls(self.session.vm(vm).ok_or(400_u16)?).terminal;
        let mut answer = json!({"vm":vm});
        if !self.session.terminals.ready() {
            if !can {
                return Err(400);
            }
            if let Kind::Folder(folder) = kind {
                answer["folder"] = json!(folder);
            }
            return Ok(json!({"terminal":answer}));
        }
        if state == VmState::Running {
            if kind != Kind::Shell || self.session.terminals.rows(vm).is_empty() {
                answer["id"] = self.open_terminal(vm, kind)?.into();
            }
        } else if state.can_start() && can {
            self.terms.waiting.insert(vm.into(), kind);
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
        let waiting: Vec<String> = self.terms.waiting.keys().cloned().collect();
        for vm in waiting {
            let state = self.session.vm(&vm).map(|v| v.state);
            match state {
                Some(VmState::Running) => {
                    if let Some(kind) = self.terms.waiting.remove(&vm)
                        && (kind != Kind::Shell || self.session.terminals.rows(&vm).is_empty())
                    {
                        let _ = self.open_terminal(&vm, kind);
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
        let keys = self.session.terminals.keys();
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
        shown[COMMAND] = json!(
            self.session
                .commands
                .runs
                .values()
                .filter_map(|r| r.terminal.and_then(|id| self.session.terminals.row(id)))
                .map(|r| row(&r, self.session.words))
                .collect::<Vec<_>>()
        );
        if shown == self.terms.shown {
            return false;
        }
        self.terms.shown = shown;
        self.terminals_read();
        true
    }

    fn terminal_row(&self, vm: &str, id: Key) -> Option<Row> {
        if vm == COMMAND {
            let row = self.session.terminals.row(id)?;
            let Kind::Command(path) = &row.kind else {
                return None;
            };
            return (self.session.commands.run(path)?.terminal == Some(id)).then_some(row);
        }
        self.session
            .terminals
            .rows(vm)
            .into_iter()
            .find(|r| r.id == id)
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
        if (vm != COMMAND && !self.session.terminals.ready())
            || self.terminal_row(&vm, id).is_none()
        {
            return Err(409);
        }
        if self.terms.painter.count() >= STREAMS {
            return Err(503);
        }
        let sink = self.terms.painter.watch(&self.session.terminals, id);
        Ok(Stream::new(sink, self.terms.painter.bell(), headers))
    }

    /// Open the tab for a sign-in even when it must offer an external window.
    pub(super) fn terminal_sign_in(&mut self, vm: &str, provider: Provider) -> bool {
        if self
            .session
            .vm(vm)
            .is_none_or(|v| v.state != VmState::Running)
        {
            return false;
        }
        if !self.session.terminals.ready() {
            self.terms.opened = Some((vm.into(), None));
            self.terms.login = Some((vm.into(), provider));
            return true;
        }
        if let Some((_, _, old)) = self.terms.sign_in.take() {
            self.session.terminals.close(old);
        }
        if let Ok(key) = self.open_terminal(vm, Kind::SignIn(provider)) {
            self.terms.sign_in = Some((vm.into(), provider, key));
            self.terms.opened = Some((vm.into(), Some(key)));
        }
        true
    }

    /// The agent is signed in: its terminal closes. The page goes back if it still shows it.
    pub(super) fn terminal_signed_in(&mut self, vm: &str, provider: Provider) {
        self.terms.login.take_if(|(v, p)| v == vm && *p == provider);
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
