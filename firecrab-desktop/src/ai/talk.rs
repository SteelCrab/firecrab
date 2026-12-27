use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, SystemTime};

use super::model::private_debug;
use super::*;

#[derive(Clone, PartialEq)]
pub enum Event {
    Ready {
        session: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    Turn,
    Text {
        id: String,
        add: String,
    },
    Thought {
        id: String,
        add: String,
    },
    Message {
        said: Said,
        thought: bool,
        replace: bool,
    },
    Plan(Vec<PlanLine>),
    Step(Step),
    StepOutput {
        id: String,
        add: String,
    },
    StepTail {
        id: String,
        tail: Tail,
    },
    StepEnd {
        id: String,
        state: StepState,
        code: Option<i32>,
        took: Option<Duration>,
    },
    Parent {
        id: String,
        parent: String,
    },
    Asks {
        id: String,
        what: What,
        reach: Reach,
    },
    Interaction {
        id: String,
        what: What,
        reach: Reach,
    },
    Withdrawn {
        id: String,
    },
    Usage(Usage),
    Note(Note),
    Title(String),
    End(EndOf),
    Deferred(String),
}
#[derive(Clone, PartialEq, Eq)]
pub enum Order {
    Say {
        text: String,
        model: Option<String>,
        effort: Option<String>,
    },
    Answer {
        id: String,
        choice: Choice,
    },
    Add {
        text: String,
    },
    Stop,
}
private_debug!(Event, Order);

pub const RESUME: &str = "A person used the sandbox in between. Look at the state again and go on.";
pub(super) const MAX_TEXT: usize = 256 * 1024;

pub struct Talk {
    provider: Provider,
    rights: Rights,
    shown: Shown,
    saved: usize,
    dirty: BTreeSet<usize>,
    rewrite: bool,
    seen: HashSet<String>,
    rows: HashMap<String, Vec<Reach>>,
    pending: HashMap<String, usize>,
    stopping: bool,
    interrupted: bool,
    restart: bool,
    first_waiting: bool,
    connecting: bool,
    ready: bool,
    queued: Option<Order>,
    returned: bool,
    turn_start: usize,
    finished_held: bool,
}

impl Talk {
    pub(super) fn connecting(&self) -> bool {
        self.connecting
    }
    pub(super) fn reconnect(&mut self) {
        self.seen.clear();
        self.ready = false;
        self.connecting = true;
    }
    pub(super) fn wait_for_ready(&mut self, orders: &mut Vec<Order>) {
        if self.connecting
            && let Some(i) = orders.iter().position(|o| matches!(o, Order::Say { .. }))
        {
            self.queued = Some(orders.remove(i));
        }
    }
    pub fn new(provider: Provider, rights: Rights) -> Self {
        Self::restore(provider, rights, Shown::default())
    }
    pub fn restore(provider: Provider, rights: Rights, shown: Shown) -> Self {
        Self {
            provider,
            rights,
            saved: shown.items.len(),
            dirty: BTreeSet::new(),
            rewrite: false,
            shown,
            seen: HashSet::new(),
            rows: HashMap::new(),
            pending: HashMap::new(),
            stopping: false,
            interrupted: false,
            restart: false,
            first_waiting: false,
            connecting: false,
            ready: false,
            queued: None,
            returned: false,
            turn_start: 0,
            finished_held: false,
        }
    }
    pub(super) fn saved(&mut self, success: bool) {
        self.shown.unsaved = !success;
        if !success {
            self.saved = 0;
            self.rewrite = true;
        }
    }
    pub(super) fn delta(&mut self, head: &Head) -> Delta {
        let len = self.shown.items.len();
        let mut items = std::mem::take(&mut self.dirty);
        items.extend(self.saved..len);
        self.saved = len;
        Delta {
            head: head.clone(),
            len,
            rewrite: std::mem::take(&mut self.rewrite),
            items: items
                .into_iter()
                .filter_map(|i| self.shown.items.get(i).map(|item| (i, item.clone())))
                .collect(),
        }
    }
    fn gap(&mut self, pos: usize) {
        self.saved = self.saved.min(pos);
        self.rewrite = true;
        for later in self.pending.values_mut().filter(|i| **i > pos) {
            *later -= 1;
        }
    }
    fn push(&mut self, item: Item) {
        self.shown.items.push(item);
        if self.shown.items.len() <= ITEMS {
            return;
        }
        let before = self.shown.items.len();
        let previous = match self.shown.items.first() {
            Some(Item::Note(Note::Older(n))) => *n,
            _ => 0,
        };
        let mut remove = before - KEEP + 1;
        let mut kept = Vec::with_capacity(ITEMS);
        kept.push(Item::Note(Note::Older(
            previous + remove - usize::from(previous > 0),
        )));
        let mut start = 1;
        for (i, item) in std::mem::take(&mut self.shown.items)
            .into_iter()
            .enumerate()
        {
            if remove > 0 && !matches!(&item,Item::Ask(a) if a.state==AskState::Open) {
                remove -= 1;
                continue;
            }
            if i < self.turn_start {
                start += 1;
            }
            if let Item::Ask(a) = &item
                && a.state == AskState::Open
            {
                self.pending.insert(a.id.clone(), kept.len());
            }
            kept.push(item);
        }
        self.turn_start = start;
        self.shown.items = kept;
        let ids: HashSet<_> = self
            .shown
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Step(step) => Some(&step.id),
                _ => None,
            })
            .collect();
        self.shown.parents.retain(|id, _| ids.contains(id));
        self.saved = 0;
        self.dirty.clear();
        self.rewrite = true;
        self.touched();
    }

    pub fn shown(&self) -> &Shown {
        &self.shown
    }
    pub fn rights(&self) -> Rights {
        self.rights
    }
    pub fn set_rights(&mut self, rights: Rights) {
        self.rights = rights;
        for (id, &i) in &self.pending {
            if let Item::Ask(ask) = &mut self.shown.items[i] {
                self.dirty.insert(i);
                ask.offer(rights, &self.rows[id]);
            }
        }
    }
    pub(super) fn tighten(&mut self) -> Vec<Order> {
        if self.stopping || self.shown.holder != Holder::Agent {
            return vec![];
        }
        self.restart = true;
        if let Some(order) = self.queued.take() {
            self.push(Item::Note(Note::RightsChanged));
            self.restart = false;
            return vec![order];
        }
        self.stopping = true;
        self.push(Item::Note(Note::RightsChanged));
        vec![Order::Stop]
    }
    pub fn select(&mut self, model: Option<String>, effort: Option<String>) {
        self.shown.model = model;
        self.shown.effort = effort;
    }

    pub fn say(&mut self, text: &str) -> Vec<Order> {
        if text.trim().is_empty() || self.shown.following.is_some() {
            return vec![];
        }
        let text = text[..text.floor_char_boundary(MAX_TEXT)].to_string();
        if self.shown.phase.running() {
            self.shown.waiting.push(text);
            return vec![];
        }
        self.start(text, true)
    }
    fn start(&mut self, text: String, person: bool) -> Vec<Order> {
        self.turn_start = self.shown.items.len();
        self.finished_held = false;
        self.shown.holder = Holder::Agent;
        self.shown.phase = Phase::Starting;
        self.stopping = false;
        if person {
            self.push(Item::Person(Said {
                text: text.clone(),
                ..Said::default()
            }));
        }
        vec![Order::Say {
            text,
            model: self.shown.model.clone(),
            effort: self.shown.effort.clone(),
        }]
    }

    pub fn remove_waiting(&mut self, index: usize) {
        if index < self.shown.waiting.len() {
            self.shown.waiting.remove(index);
            if index == 0 {
                self.first_waiting = false;
            }
            if self.shown.waiting.is_empty() {
                self.shown.unsent = false;
            }
            if self.finished_held && self.shown.waiting.is_empty() {
                self.end(EndOf::Done);
            }
        }
    }

    pub fn send_waiting(&mut self) -> Vec<Order> {
        if self.shown.phase.running()
            || self.shown.following.is_some()
            || self.shown.waiting.is_empty()
        {
            return vec![];
        }
        self.shown.unsent = false;
        let text = self.shown.waiting.remove(0);
        self.start(text, true)
    }

    pub fn add(&mut self, index: usize) -> Vec<Order> {
        if self.shown.unsent
            || self.shown.holder != Holder::Agent
            || self.stopping
            || index >= self.shown.waiting.len()
        {
            return vec![];
        }
        let text = self.shown.waiting.remove(index);
        self.push(Item::Person(Said {
            text: text.clone(),
            ..Said::default()
        }));
        vec![Order::Add { text }]
    }

    pub fn on(&mut self, event: Event, now: SystemTime) -> Vec<Order> {
        match event {
            Event::Ready {
                session,
                model,
                effort,
            } => {
                self.ready = true;
                self.connecting = false;
                if session.is_some() {
                    self.shown.session = session;
                }
                if model.is_some() {
                    self.shown.model = model;
                }
                if effort.is_some() {
                    self.shown.effort = effort;
                }
                if let Some(order) = self.queued.take() {
                    return vec![order];
                }
            }
            Event::Title(title) => self.shown.title = Some(title.chars().take(40).collect()),
            Event::Note(note) => self.push(Item::Note(note)),
            Event::Usage(usage) => self.shown.usage = Some(usage),
            Event::Deferred(text) => {
                if let Some(index) = self.shown.items[self.turn_start..]
                    .iter()
                    .rposition(|item| matches!(item, Item::Person(s) if s.text == text))
                {
                    let pos = self.turn_start + index;
                    self.shown.items.remove(pos);
                    self.gap(pos);
                    if self.shown.phase == Phase::Ended(EndOf::Done) && !self.shown.unsent {
                        return self.start(text, true);
                    }
                    self.shown.unsent |= !self.shown.phase.running();
                    self.shown.waiting.push(text);
                }
            }
            _ if !self.shown.phase.running() => return vec![],
            Event::End(end) => return self.end(end),
            Event::Withdrawn { id } => {
                self.rows.remove(&id);
                self.seen.insert(id.clone());
                if let Some(index) = self.pending.remove(&id)
                    && let Item::Ask(a) = &mut self.shown.items[index]
                {
                    self.dirty.insert(index);
                    a.state = AskState::Withdrawn;
                    shorten(&mut a.what, MAX_TEXT);
                    self.refresh();
                }
            }
            Event::Turn => self.refresh(),
            Event::Text { id, add } => self.text(id, add, false, false, 0),
            Event::Thought { id, add } => self.text(id, add, true, false, 0),
            Event::Message {
                said,
                thought,
                replace,
            } => self.text(said.id, said.text, thought, replace, said.cut),
            Event::Plan(lines) => self.push(Item::Plan(lines)),
            Event::Step(mut step) => {
                self.limit(&mut step.what);
                step.output.limit(Tail::LIMIT);
                if step.at == SystemTime::UNIX_EPOCH {
                    step.at = now;
                }
                if let Some(current) = self.step(&step.id) {
                    current.what = step.what;
                    current.reach = step.reach;
                    if !step.output.text.is_empty() {
                        current.output = step.output;
                    }
                    if current.state.active() {
                        current.state = step.state;
                    }
                } else {
                    self.push(Item::Step(step));
                }
                self.touched();
            }
            Event::StepOutput { id, add } => {
                if let Some(step) = self.step(&id)
                    && step.state.active()
                {
                    step.output.push(&add);
                }
            }
            Event::StepTail { id, mut tail } => {
                if let Some(step) = self.step(&id)
                    && step.state.active()
                {
                    tail.cut = tail
                        .cut
                        .saturating_add(step.output.cut)
                        .saturating_add(step.output.text.len());
                    step.output = tail;
                }
            }
            Event::StepEnd {
                id,
                state,
                code,
                took,
            } => {
                if let Some(step) = self.step(&id)
                    && step.state.active()
                {
                    step.state = state;
                    step.code = code;
                    step.took = took;
                    self.touched();
                }
            }
            Event::Parent { id, parent } => {
                self.shown.parents.insert(id, parent);
            }
            Event::Interaction { id, what, reach } => return self.ask(id, what, reach, true),
            Event::Asks { id, what, reach } => return self.ask(id, what, reach, false),
        }
        vec![]
    }
    fn step(&mut self, id: &str) -> Option<&mut Step> {
        self.shown.items[self.turn_start..]
            .iter_mut()
            .enumerate()
            .rev()
            .find_map(|(i, item)| match item {
                Item::Step(step) if step.id == id => {
                    self.dirty.insert(self.turn_start + i);
                    Some(step)
                }
                _ => None,
            })
    }
    fn touched(&mut self) {
        self.shown.touching = self.shown.items.iter().rev().find_map(|item| match item {
            Item::Step(s) if s.state == StepState::Running => Some(s.what.touched()),
            _ => None,
        });
    }
    fn text(&mut self, id: String, add: String, thought: bool, replace: bool, cut: usize) {
        let old = self.shown.items[self.turn_start..]
            .iter_mut()
            .enumerate()
            .rev()
            .find_map(|(i, item)| match item {
                Item::Agent(s) if !thought && s.id == id => {
                    self.dirty.insert(self.turn_start + i);
                    Some(s)
                }
                Item::Thought(s) if thought && s.id == id => {
                    self.dirty.insert(self.turn_start + i);
                    Some(s)
                }
                _ => None,
            });
        let mut fresh = Said {
            id,
            ..Said::default()
        };
        let is_new = old.is_none();
        let said = old.unwrap_or(&mut fresh);
        if replace {
            said.text.clear();
            said.cut = 0;
        }
        let n = add.floor_char_boundary(MAX_TEXT.saturating_sub(said.text.len()));
        said.text.push_str(&add[..n]);
        said.cut = said.cut.saturating_add(add.len() - n).saturating_add(cut);
        if is_new {
            self.push(if thought {
                Item::Thought(fresh)
            } else {
                Item::Agent(fresh)
            });
        }
    }
    fn limit(&mut self, what: &mut What) {
        what.limit_diffs();
        if shorten(what, MAX_TEXT) {
            self.push(Item::Note(Note::Cut));
        }
    }
    fn ask(&mut self, id: String, mut what: What, reach: Reach, manual: bool) -> Vec<Order> {
        if self.stopping || !self.seen.insert(id.clone()) {
            return vec![];
        }
        if self.pending.len() >= KEEP - 1 {
            self.push(Item::Note(Note::Cut));
            return self.stop();
        }
        let rows = if manual { vec![] } else { what.rows(&[reach]) };
        what.limit_diffs();
        if shorten(&mut what, super::MAX_COMMAND) {
            self.push(Item::Note(Note::Cut));
        }
        let mut ask = Ask {
            id: id.clone(),
            what,
            reach,
            always: vec![],
            choices: vec![],
            state: AskState::Open,
        };
        ask.offer(self.rights, &rows);
        self.rows.insert(id.clone(), rows);
        self.pending.insert(id.clone(), self.shown.items.len());
        self.push(Item::Ask(ask));
        self.refresh();
        self.auto(&id)
    }
    fn auto(&mut self, id: &str) -> Vec<Order> {
        if self.shown.holder == Holder::Person {
            return vec![];
        }
        let Some(rows) = self.rows.get(id) else {
            return vec![];
        };
        let Some(Item::Ask(ask)) = self.pending.get(id).and_then(|i| self.shown.items.get(*i))
        else {
            return vec![];
        };
        if rows.is_empty() {
            return vec![];
        }
        match decide(self.rights, &ask.what, rows) {
            Rule::Ask => vec![],
            Rule::Block => self.answer(id, Choice::No),
            Rule::Allow => self.answer(id, Choice::Once),
        }
    }
    fn refresh(&mut self) {
        self.shown.phase = if self.shown.holder == Holder::Person {
            Phase::Held
        } else if self.pending.is_empty() {
            Phase::Working
        } else {
            Phase::Asking
        };
    }
    pub fn answer(&mut self, id: &str, choice: Choice) -> Vec<Order> {
        if self.shown.holder != Holder::Agent || self.stopping {
            return vec![];
        }
        let Some(&i) = self.pending.get(id) else {
            return vec![];
        };
        let Item::Ask(ask) = &mut self.shown.items[i] else {
            return vec![];
        };
        if let Choice::Told(values) = &choice {
            let What::Question(queries) = &ask.what else {
                return vec![];
            };
            if values.len() != queries.len()
                || queries.iter().any(|q| {
                    !values.iter().any(|(k, v)| {
                        k == &q.id
                            && !v.is_empty()
                            && (q.many || v.len() == 1)
                            && v.iter()
                                .all(|s| q.free || q.options.iter().any(|(opt, _)| opt == s))
                    })
                })
            {
                return vec![];
            }
        } else if !ask.choices.contains(&choice) {
            return vec![];
        }
        self.dirty.insert(i);
        ask.state = match choice {
            Choice::Once => AskState::Allowed,
            Choice::Always => {
                for &row in &ask.always {
                    self.rights[row] = Rule::Allow;
                }
                AskState::Allowed
            }
            Choice::Told(_) => AskState::Answered,
            Choice::No | Choice::NoAndStop => AskState::Refused,
        };
        let cut = shorten(&mut ask.what, MAX_TEXT);
        if ask.state == AskState::Refused {
            let what = ask.what.clone();
            if let Some(step) = self
                .shown
                .items
                .iter_mut()
                .enumerate()
                .rev()
                .find_map(|(n, i)| match i {
                    Item::Step(step) if step.state.active() && step.what == what => {
                        self.dirty.insert(n);
                        Some(step)
                    }
                    _ => None,
                })
            {
                step.state = StepState::Refused;
                self.touched();
            }
        }
        self.rows.remove(id);
        self.pending.remove(id);
        if cut {
            self.push(Item::Note(Note::Cut));
        }
        self.refresh();
        if choice == Choice::NoAndStop {
            self.stopping = true;
        }
        vec![Order::Answer {
            id: id.into(),
            choice,
        }]
    }
    pub(super) fn idle_holder(&mut self, person: bool) {
        if !self.shown.phase.running() && self.shown.following.is_none() {
            self.shown.holder = if person {
                Holder::Person
            } else {
                Holder::Nobody
            };
        }
    }
    pub fn take(&mut self) -> Vec<Order> {
        if self.shown.holder != Holder::Agent || self.stopping {
            return vec![];
        }
        if !self.ready
            && self.shown.phase == Phase::Starting
            && matches!(self.shown.items.get(self.turn_start), Some(Item::Person(_)))
            && let Item::Person(s) = self.shown.items.remove(self.turn_start)
        {
            self.gap(self.turn_start);
            self.shown.waiting.insert(0, s.text);
            self.first_waiting = true;
        }
        self.shown.holder = Holder::Person;
        self.refresh();
        self.interrupted = self.provider == Provider::Codex || self.first_waiting;
        self.push(Item::Note(if self.interrupted && !self.first_waiting {
            Note::Interrupted
        } else {
            Note::Held
        }));
        if self.interrupted && self.queued.take().is_none() {
            self.stopping = true;
            vec![Order::Stop]
        } else {
            vec![]
        }
    }
    pub fn give(&mut self) -> Vec<Order> {
        if self.shown.holder != Holder::Person || self.returned {
            return vec![];
        }
        if self.interrupted && self.stopping {
            self.returned = true;
            return vec![];
        }
        self.shown.holder = Holder::Agent;
        self.push(Item::Note(Note::Resumed));
        if self.finished_held || self.first_waiting {
            self.first_waiting = false;
            self.interrupted = false;
            self.finished_held = false;
            let text = self.shown.waiting.remove(0);
            self.push(Item::Person(Said {
                text: text.clone(),
                ..Said::default()
            }));
            return self.start(format!("{RESUME}\n{text}"), false);
        }
        if self.interrupted {
            self.interrupted = false;
            return self.start(RESUME.into(), false);
        }
        self.refresh();
        let mut orders = vec![Order::Add {
            text: RESUME.into(),
        }];
        let ids: Vec<_> = self.shown.asks().map(|a| a.id.clone()).collect();
        for id in ids {
            orders.extend(self.auto(&id));
        }
        orders
    }
    pub fn stop(&mut self) -> Vec<Order> {
        if !self.shown.phase.running() {
            return vec![];
        }
        self.restart = false;
        let finished = self.queued.take().is_some()
            || self.finished_held
            || self.interrupted && !self.stopping;
        self.finished_held = false;
        self.interrupted = false;
        self.returned = false;
        if finished {
            return self.end(EndOf::Stopped);
        }
        if self.stopping {
            return vec![];
        }
        self.stopping = true;
        vec![Order::Stop]
    }
    fn end(&mut self, end: EndOf) -> Vec<Order> {
        if end == EndOf::Lost
            && !matches!(
                self.shown.items.last(),
                Some(Item::Note(Note::Lost | Note::Off | Note::Exited(_)))
            )
        {
            self.push(Item::Note(Note::Lost));
        }
        for (i, item) in self.shown.items.iter_mut().enumerate() {
            match item {
                Item::Step(s) if s.state.active() => {
                    self.dirty.insert(i);
                    s.state = StepState::Unknown
                }
                Item::Ask(a) if a.state == AskState::Open => {
                    self.dirty.insert(i);
                    a.state = AskState::Unanswered;
                    shorten(&mut a.what, MAX_TEXT);
                }
                _ => {}
            }
        }
        self.queued = None;
        self.pending.clear();
        self.rows.clear();
        self.shown.touching = None;
        self.stopping = false;
        if std::mem::take(&mut self.restart) && matches!(end, EndOf::Stopped | EndOf::Done) {
            return self.start(
                "Permissions changed. Check the sandbox again and continue.".into(),
                false,
            );
        }
        if self.interrupted && matches!(end, EndOf::Stopped | EndOf::Done) {
            if self.returned {
                self.returned = false;
                return self.give();
            }
            return vec![];
        }
        self.first_waiting = false;
        self.interrupted = false;
        self.returned = false;
        if end != EndOf::Done && !self.shown.waiting.is_empty() {
            self.shown.unsent = true;
        }
        self.finished_held = end == EndOf::Done
            && !self.shown.unsent
            && !self.shown.waiting.is_empty()
            && self.shown.holder == Holder::Person;
        if self.finished_held {
            return vec![];
        }
        self.shown.holder = Holder::Nobody;
        if end == EndOf::Done && !self.shown.unsent && !self.shown.waiting.is_empty() {
            let text = self.shown.waiting.remove(0);
            return self.start(text, true);
        }
        self.shown.phase = Phase::Ended(end);
        vec![]
    }
}

fn shorten(what: &mut What, limit: usize) -> bool {
    if let What::Command { line, .. } = what
        && line.len() > limit
    {
        line.truncate(line.floor_char_boundary(limit));
        return true;
    }
    false
}

impl Ask {
    fn offer(&mut self, rights: Rights, rows: &[Reach]) {
        self.always.clear();
        self.choices.clear();
        if !matches!(self.what, What::Question(_)) {
            self.choices.push(Choice::Once);
        }
        if !rows.contains(&Reach::Sandbox) && rights.rule(rows) == Rule::Ask {
            self.always
                .extend(rows.iter().copied().filter(|&r| rights[r] == Rule::Ask));
            if !self.always.is_empty() {
                self.choices.push(Choice::Always);
            }
        }
        self.choices.extend([Choice::No, Choice::NoAndStop]);
    }
}
