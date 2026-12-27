use super::worker::{Act, Job, Worker};
use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

enum Running {
    Checking(Instant),
    Sample(Sample),
    Program {
        started_with: Rights,
        has_screen: bool,
        actions: mpsc::Sender<Act>,
        events: mpsc::Receiver<Vec<Event>>,
    },
}

struct Open {
    revision: u64,
    vm: String,
    talk: Talk,
    driver: Option<Running>,
    idle: Option<Instant>,
}

#[cfg(test)]
mod recovery;

impl Open {
    fn send(
        &mut self,
        mut orders: Vec<Order>,
        head: &Head,
        worker: Option<&Worker>,
        run: Run,
        korean: bool,
        screen: bool,
    ) {
        let started_with = self.talk.rights();
        let has_screen = screen && started_with[Reach::Screen] != Rule::Block;
        let mut rights = started_with;
        if !has_screen {
            rights[Reach::Screen] = Rule::Block;
        }
        // Codex reads both the sandbox mode and the rules file at startup.
        let changed = matches!(&self.driver, Some(Running::Program { started_with:old,has_screen:available, .. })
            if (head.provider == Provider::Codex && *old != started_with)
               || old[Reach::Screen] != started_with[Reach::Screen] || *available!=has_screen);
        if matches!(self.driver, Some(Running::Checking(_)))
            || (self.driver.is_none() || changed)
                && orders
                    .iter()
                    .any(|order| matches!(order, Order::Say { .. }))
        {
            self.driver = Some(if let Some(w) = worker {
                self.talk.reconnect();
                let (actions, rx) = mpsc::channel();
                let (tx, events) = mpsc::sync_channel(16);
                let _ = w
                    .jobs
                    .send(Job::Start(Box::new(head.clone()), rights, rx, tx));
                Running::Program {
                    started_with,
                    has_screen,
                    actions,
                    events,
                }
            } else {
                Running::Sample(Sample::new(run, korean))
            });
        }
        match &mut self.driver {
            Some(Running::Sample(d)) => {
                for order in orders {
                    d.order(order);
                }
            }
            Some(Running::Program { actions, .. }) => {
                self.talk.wait_for_ready(&mut orders);
                let _ = actions.send(Act {
                    rights,
                    holder: self.talk.shown().holder,
                    orders,
                });
            }
            Some(Running::Checking(_)) | None => {}
        }
    }
}

enum Check {
    Waiting,
    Repeat,
}

/// The place of a task that was refused while a person held the screen.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Draft {
    /// The field that starts a chat in this sandbox.
    New(String),
    /// The field of a chat.
    Say(ChatId),
    /// The messages of a chat that were never sent.
    Queue(ChatId),
}

/// What the place of a refused task shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hold {
    /// This app holds the screen. The button gives it back and sends.
    Mine,
    /// Another place holds the screen, so no button here can help.
    Other,
    /// Given back. The helper has not confirmed it yet.
    Giving,
    /// The helper confirmed. The face sends the same text now, once.
    Ready,
    /// The helper did not confirm in time. The text stays and nothing is sent.
    Failed,
}

impl Hold {
    /// The sentence at the field, and the button if it can help.
    pub fn words(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Other => ("ai.screen.other", None),
            Self::Failed => ("screen.input_failed", Some("ai.hold.send")),
            Self::Mine | Self::Giving | Self::Ready => ("ai.hold.blocked", Some("ai.hold.send")),
        }
    }
}

/// The helper confirms a give back quickly; after this the person is told it did not.
const GIVE_BACK: Duration = Duration::from_secs(5);
/// A face that still shows the draft sends it on its next frame. A closed draft never does.
const PICK_UP: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Wait {
    Idle,
    /// Since when, and whether the text is still the one to send.
    Giving(Instant, bool),
    Given(Instant),
    Failed,
}

struct Refused {
    vm: String,
    text: String,
    wait: Wait,
}

pub struct Desk {
    pub screens: screen::Screens,
    taken: HashSet<String>,
    worker: Option<Worker>,
    examples: sample::Tasks,
    logins: HashMap<String, (Instant, Instant)>,
    checking: HashMap<String, Check>,
    refused: HashMap<Draft, Refused>,
    tasks: HashMap<(String, setup::Task), setup::Running>,
    index: Index,
    host: Option<Arc<dyn Host>>,
    heads: HashMap<String, Vec<Head>>,
    open: HashMap<ChatId, Open>,
    opening: HashSet<ChatId>,
    off: HashSet<String>,
    known: Option<HashSet<String>>,
    rights: HashMap<String, Rights>,
    models: HashMap<(String, Provider), View<Models>>,
    agents: HashMap<String, View<Vec<Agent>>>,
    news: Vec<News>,
    last: Option<Instant>,
    korean: bool,
    run: Run,
}

impl Desk {
    pub fn sample(korean: bool) -> Self {
        Self {
            taken: HashSet::new(),
            screens: {
                let mut screens = screen::Screens::sample();
                screens.language(if korean {
                    crate::words::Words::KO
                } else {
                    crate::words::Words::EN
                });
                screens
            },
            worker: None,
            examples: sample::Tasks::new(),
            logins: HashMap::new(),
            checking: HashMap::new(),
            refused: HashMap::new(),
            tasks: HashMap::new(),
            index: Index::default(),
            host: None,
            heads: HashMap::new(),
            open: HashMap::new(),
            opening: HashSet::new(),
            off: HashSet::new(),
            known: None,
            rights: HashMap::new(),
            models: HashMap::new(),
            agents: HashMap::new(),
            news: vec![],
            last: None,
            korean,
            run: Run::Page,
        }
    }
    pub fn connect(host: Arc<dyn Host>, folder: std::path::PathBuf, face: &str) -> Self {
        let mut d = Self::sample(false);
        d.worker = Some(Worker::new(host.clone(), folder, face.into()));
        d.screens = screen::Screens::new(host.clone());
        d.host = Some(host);
        d
    }
    pub(crate) fn read(&mut self, snapshot: &crate::host::Snapshot) -> Vec<News> {
        if let Some(host) = &self.host {
            host.update(snapshot);
        }
        let ids: HashSet<_> = snapshot.vms.iter().map(|vm| vm.id.clone()).collect();
        let mut news = vec![];
        if let Some(previous) = self.known.take() {
            for id in previous.difference(&ids) {
                news.extend(self.power(id, false));
            }
        }
        self.known = Some(ids);
        for vm in &snapshot.vms {
            news.extend(self.power(&vm.id, vm.state == crate::host::VmState::Running));
        }
        news
    }
    pub fn deleted(&self) -> impl Iterator<Item = &Head> {
        self.heads
            .iter()
            .filter(|(vm, _)| self.known.as_ref().is_some_and(|ids| !ids.contains(*vm)))
            .flat_map(|(_, heads)| heads)
    }
    pub fn find(&self, words: &str, limit: usize) -> Vec<Hit> {
        self.index.find(words, limit)
    }
    pub fn sample_run(&mut self, run: Run) {
        self.run = run;
    }
    pub fn chats(&self, vm: &str) -> &[Head] {
        self.heads.get(vm).map_or(&[], Vec::as_slice)
    }
    pub fn waiting(&self) -> usize {
        self.heads.values().flatten().filter(|h| h.asks > 0).count()
    }
    pub fn shown(&self, id: &ChatId) -> Option<&Shown> {
        self.open.get(id).map(|o| o.talk.shown())
    }
    pub fn revision(&self, chat: ChatId) -> u64 {
        self.open.get(&chat).map_or(0, |open| open.revision)
    }
    pub fn news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }
    pub fn rights(&self, vm: &str) -> Rights {
        self.rights
            .get(vm)
            .copied()
            .or_else(|| self.host.as_ref().map(|h| h.rights(vm)))
            .unwrap_or_default()
    }
    pub fn set_rights(&mut self, vm: &str, rights: Rights) -> Vec<News> {
        if let Some(w) = &self.worker {
            let _ = w.jobs.send(Job::Rights(vm.into(), rights));
        }
        self.change_rights(vm, rights)
    }
    fn change_rights(&mut self, vm: &str, rights: Rights) -> Vec<News> {
        self.rights.insert(vm.into(), rights);
        let mut restart = vec![];
        for (id, o) in self.open.iter_mut().filter(|(_, o)| o.vm == vm) {
            if o.talk.rights() != rights && o.talk.shown().asks().next().is_some() {
                o.revision = o.revision.wrapping_add(1);
            }
            o.talk.set_rights(rights);
            if let Some(Running::Program {
                actions,
                started_with,
                ..
            }) = &o.driver
            {
                if self.heads[vm]
                    .iter()
                    .any(|h| &h.chat == id && h.provider == Provider::Codex && h.phase.running())
                    && Reach::ALL.iter().any(|&r| rights[r] > started_with[r])
                {
                    restart.push(id.clone());
                } else {
                    let _ = actions.send(Act {
                        rights,
                        holder: o.talk.shown().holder,
                        orders: vec![],
                    });
                }
            }
        }
        let mut news = vec![News::AiRights {
            vm: vm.into(),
            rights,
        }];
        for id in restart {
            news.extend(self.act(&id, Talk::tighten));
        }
        news
    }
    fn on(&self, vm: &str) -> bool {
        self.known.as_ref().is_none_or(|ids| ids.contains(vm))
            && !self.off.contains(vm)
            && self.host.as_ref().is_none_or(|h| h.on(vm))
    }
    pub fn power(&mut self, vm: &str, on: bool) -> Vec<News> {
        if on {
            if self.off.remove(vm) {
                self.screens.close(vm);
                if self.worker.is_some() && self.agents.contains_key(vm) {
                    self.refresh_agents(vm);
                }
            }
            self.screens.power_on(vm);
            return vec![];
        }
        if !self.off.insert(vm.into()) {
            return vec![];
        }
        self.stop_setup(vm);
        self.refused.retain(|_, r| r.vm != vm);
        self.screens.close(vm);
        self.screens.hold(vm, false);
        self.taken.remove(vm);
        let chats: Vec<_> = self
            .open
            .iter()
            .filter(|(_, o)| o.vm == vm)
            .map(|(id, _)| id.clone())
            .collect();
        let mut news = vec![];
        for id in chats {
            if self.shown(&id).is_some_and(|s| s.phase.running()) {
                news.extend(self.act(&id, |t| {
                    let now = SystemTime::now();
                    t.on(Event::Note(Note::Off), now);
                    t.on(Event::End(EndOf::Lost), now)
                }));
            }
            if let Some(o) = self.open.get_mut(&id) {
                o.driver = None;
            }
        }
        news
    }
    pub fn open(&mut self, vm: &str, id: &ChatId) -> Vec<News> {
        if self.on(vm) {
            self.screens.need(vm);
        }
        if self.open.get(id).is_some_and(|o| o.vm == vm) || self.opening.contains(id) {
            return vec![];
        }
        if let Some(w) = &self.worker
            && self.chats(vm).iter().any(|h| &h.chat == id)
        {
            if w.jobs.send(Job::Open(vm.into(), id.clone())).is_err() {
                return vec![News::Problem("ai.storage")];
            }
            self.opening.insert(id.clone());
            return vec![];
        }
        vec![News::Problem("ai.offline")]
    }
    fn room(&mut self) -> bool {
        if self.open.values().filter(|o| o.driver.is_some()).count() < 6 {
            return true;
        }
        let Some(o) = self
            .open
            .values_mut()
            .filter(|o| o.driver.is_some() && !o.talk.shown().phase.running())
            .min_by_key(|o| o.idle)
        else {
            return false;
        };
        o.driver = None;
        true
    }
    pub fn start(&mut self, vm: &str, new: NewChat) -> Vec<News> {
        self.start_at(vm, new, SystemTime::now())
    }
    pub(super) fn start_at(&mut self, vm: &str, new: NewChat, made: SystemTime) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        if self.host.is_some()
            && (!matches!(new.provider, Provider::Codex | Provider::Claude)
                || new.account.is_some())
        {
            return vec![News::Problem("ai.offline")];
        }
        if self.held(vm) {
            return self.refuse(Draft::New(vm.into()), vm, &new.first);
        }
        self.refused.remove(&Draft::New(vm.into()));
        if new.first.trim().is_empty() {
            return vec![];
        }
        if !self.room() {
            return vec![News::Problem("ai.busy")];
        }
        let Ok(id) = ChatId::new() else {
            return vec![News::Problem("ai.storage")];
        };
        let head = Head::new(vm, id.clone(), &new, made);
        let mut talk = Talk::new(new.provider, self.rights(vm));
        talk.select(new.model, new.effort);
        if self.worker.is_none() {
            talk.on(
                Event::Usage(sample::usage(new.provider, head.made)),
                head.made,
            );
        }
        self.heads.entry(vm.into()).or_default().insert(0, head);
        self.open.insert(
            id.clone(),
            Open {
                revision: 0,
                vm: vm.into(),
                talk,
                driver: None,
                idle: None,
            },
        );
        self.say(&id, &new.first)
    }
    pub fn say(&mut self, id: &ChatId, text: &str) -> Vec<News> {
        let Some(o) = self.open.get(id) else {
            return vec![];
        };
        if o.talk.shown().following.is_some() || text.trim().is_empty() {
            return vec![];
        }
        if !self.on(&o.vm) {
            return vec![News::AiNeedsOn { vm: o.vm.clone() }];
        }
        if !o.talk.shown().phase.running() && self.held(&o.vm) {
            let vm = o.vm.clone();
            return self.refuse(Draft::Say(id.clone()), &vm, text);
        }
        self.refused.remove(&Draft::Say(id.clone()));
        if o.driver.is_none() && !self.room() {
            return vec![News::Problem("ai.busy")];
        }
        self.act(id, |t| t.say(text))
    }
    pub fn send_waiting(&mut self, id: &ChatId) -> Vec<News> {
        let Some(o) = self.open.get(id) else {
            return vec![];
        };
        let s = o.talk.shown();
        if s.following.is_some() || s.phase.running() || s.waiting.is_empty() {
            return vec![];
        }
        if !self.on(&o.vm) {
            return vec![News::AiNeedsOn { vm: o.vm.clone() }];
        }
        if self.held(&o.vm) {
            let (vm, first) = (o.vm.clone(), s.waiting[0].clone());
            return self.refuse(Draft::Queue(id.clone()), &vm, &first);
        }
        self.refused.remove(&Draft::Queue(id.clone()));
        if o.driver.is_none() && !self.room() {
            return vec![News::Problem("ai.busy")];
        }
        self.act(id, Talk::send_waiting)
    }
    pub fn add(&mut self, id: &ChatId, index: usize) -> Vec<News> {
        // There is no turn to steer until the first connection starts.
        if self
            .open
            .get(id)
            .is_some_and(|o| matches!(o.driver, Some(Running::Checking(_))))
        {
            return vec![];
        }
        self.act(id, |t| t.add(index))
    }
    pub fn remove_waiting(&mut self, id: &ChatId, index: usize) -> Vec<News> {
        self.act(id, |talk| {
            talk.remove_waiting(index);
            vec![]
        })
    }
    pub fn answer(&mut self, id: &ChatId, ask: &str, choice: Choice) -> Vec<News> {
        self.act(id, |t| t.answer(ask, choice))
    }
    fn held(&self, vm: &str) -> bool {
        self.taken.contains(vm) || self.screens.person(vm)
    }

    /// The face keeps the text and shows the reason at its field. Asking again keeps a running wait.
    fn refuse(&mut self, draft: Draft, vm: &str, text: &str) -> Vec<News> {
        let giving = self
            .refused
            .get(&draft)
            .filter(|r| r.text == text)
            .map(|r| r.wait);
        self.refused.insert(
            draft,
            Refused {
                vm: vm.into(),
                text: text.into(),
                wait: match giving {
                    Some(wait @ Wait::Giving(..)) => wait,
                    _ => Wait::Idle,
                },
            },
        );
        vec![News::Held]
    }

    fn hold_of(&self, r: &Refused) -> Option<Hold> {
        Some(match r.wait {
            Wait::Given(_) => Hold::Ready,
            Wait::Giving(..) => Hold::Giving,
            _ if !self.held(&r.vm) => return None,
            Wait::Failed => Hold::Failed,
            Wait::Idle if self.screens.person(&r.vm) && !self.screens.mine(&r.vm) => Hold::Other,
            Wait::Idle => Hold::Mine,
        })
    }

    /// What the field of a refused task shows. Another text than the refused one is not sent;
    /// the screen still goes back if it was asked to.
    pub fn blocked(&mut self, draft: &Draft, text: &str) -> Option<Hold> {
        let r = self.refused.get_mut(draft)?;
        if r.text != text {
            r.text = text.into();
            r.wait = match r.wait {
                Wait::Giving(since, _) => Wait::Giving(since, false),
                _ => Wait::Idle,
            };
        }
        self.hold_of(&self.refused[draft])
    }

    /// The refused tasks of a sandbox, for a face that keeps its texts elsewhere.
    pub fn blocked_in(&self, vm: &str) -> Vec<(Draft, Hold)> {
        self.refused
            .iter()
            .filter(|(_, r)| r.vm == vm)
            .filter_map(|(draft, r)| Some((draft.clone(), self.hold_of(r)?)))
            .collect()
    }

    /// Gives the screen back for a refused task, as the screen's own button does.
    /// `blocked` says `Ready` once the helper confirms; the face then sends the task again.
    pub fn give_back(&mut self, draft: &Draft, text: &str) -> Vec<News> {
        if !matches!(self.blocked(draft, text), Some(Hold::Mine | Hold::Failed)) {
            return vec![];
        }
        let now = self.last.unwrap_or_else(Instant::now);
        let Some(r) = self.refused.get_mut(draft) else {
            return vec![];
        };
        r.wait = Wait::Giving(now, true);
        let vm = r.vm.clone();
        self.screens.release(&vm);
        self.screens.give(&vm);
        if self.screens.person(&vm) {
            return vec![];
        }
        self.control(&vm, false)
    }

    /// Confirms, fails or drops the refused tasks. The line goes when nobody holds the screen.
    fn wait_for_screens(&mut self, now: Instant) -> bool {
        let before = self.refused.len();
        let mut changed = false;
        let (taken, screens) = (&self.taken, &self.screens);
        self.refused.retain(|_, r| {
            let held = taken.contains(&r.vm) || screens.person(&r.vm);
            r.wait = match r.wait {
                Wait::Giving(_, send) if !held => {
                    changed = true;
                    if !send {
                        return false;
                    }
                    Wait::Given(now)
                }
                Wait::Giving(since, _) if now.saturating_duration_since(since) >= GIVE_BACK => {
                    Wait::Failed
                }
                Wait::Giving(..) => return true,
                Wait::Given(at) => return now.saturating_duration_since(at) < PICK_UP,
                Wait::Idle | Wait::Failed => return held,
            };
            changed = true;
            true
        });
        changed || self.refused.len() != before
    }

    fn control(&mut self, vm: &str, person: bool) -> Vec<News> {
        if person {
            self.taken.insert(vm.into());
        } else {
            self.taken.remove(vm);
        }
        let mut active = vec![];
        for (id, o) in &mut self.open {
            if o.vm != vm || o.talk.shown().following.is_some() {
                continue;
            }
            if o.talk.shown().phase.running() {
                active.push(id.clone());
            } else {
                let holder = o.talk.shown().holder;
                o.talk.idle_holder(person);
                if holder != o.talk.shown().holder {
                    o.revision = o.revision.wrapping_add(1);
                }
            }
        }
        active
            .into_iter()
            .flat_map(|id| self.act(&id, if person { Talk::take } else { Talk::give }))
            .collect()
    }

    fn hold(&mut self, id: &ChatId, person: bool) -> Vec<News> {
        let Some(o) = self.open.get(id) else {
            return vec![];
        };
        if o.talk.shown().following.is_some() {
            return vec![];
        }
        let vm = o.vm.clone();
        self.screens.hold(&vm, person);
        if !person && self.screens.person(&vm) {
            return vec![];
        }
        self.control(&vm, person)
    }

    pub fn take(&mut self, id: &ChatId) -> Vec<News> {
        self.hold(id, true)
    }
    pub fn give(&mut self, id: &ChatId) -> Vec<News> {
        self.hold(id, false)
    }
    pub fn stop(&mut self, id: &ChatId) -> Vec<News> {
        let news = self.act(id, Talk::stop);
        if let Some(o) = self.open.get_mut(id)
            && o.talk.connecting()
        {
            o.driver = None;
        }
        news
    }
    pub fn rename(&mut self, id: &ChatId, title: &str) -> Vec<News> {
        if title.trim().is_empty() {
            return vec![];
        }
        if !self.open.contains_key(id) {
            return self.edit_closed(id, Some(title.trim().chars().take(40).collect()));
        }
        if self.shown(id).is_some_and(|s| s.following.is_some()) {
            return vec![News::Problem("ai.readonly")];
        }
        self.event(id, Event::Title(title.trim().into()))
    }
    fn edit_closed(&self, id: &ChatId, title: Option<String>) -> Vec<News> {
        if let Some(w) = &self.worker
            && let Some(head) = self.heads.values().flatten().find(|h| &h.chat == id)
            && w.jobs
                .send(Job::Edit(head.vm.clone(), id.clone(), title))
                .is_err()
        {
            return vec![News::Problem("ai.storage")];
        }
        vec![]
    }
    pub fn forget(&mut self, id: &ChatId) -> Vec<News> {
        if !self.open.contains_key(id) {
            return self.edit_closed(id, None);
        }
        if self.shown(id).is_some_and(|s| s.following.is_some()) {
            return vec![News::Problem("ai.readonly")];
        }
        if self
            .shown(id)
            .is_none_or(|s| s.following.is_some() || s.phase.running())
        {
            return vec![];
        }
        if let Some(o) = self.open.remove(id)
            && let Some(list) = self.heads.get_mut(&o.vm)
        {
            list.retain(|h| &h.chat != id);
            self.index.remove(id);
            if let Some(w) = &self.worker {
                let _ = w.jobs.send(Job::Forget(id.clone()));
            }
        }
        vec![]
    }
    fn act(&mut self, id: &ChatId, act: impl FnOnce(&mut Talk) -> Vec<Order>) -> Vec<News> {
        let Some(o) = self.open.get_mut(id) else {
            return vec![];
        };
        if o.talk.shown().following.is_some() {
            return vec![];
        }
        let rights = o.talk.rights();
        let mut orders = act(&mut o.talk);
        o.revision = o.revision.wrapping_add(1);
        let vm = o.vm.clone();
        o.talk.idle_holder(self.taken.contains(&vm));
        if orders
            .iter()
            .any(|order| matches!(order, Order::Say { .. }))
            && rights[Reach::Screen] != Rule::Block
            && self.screens.need(&vm).is_none()
            && o.driver.is_none()
            && self.screens.checking(&vm)
        {
            o.talk.reconnect();
            o.driver = Some(Running::Checking(Instant::now()));
        }
        let Some(head) = self
            .heads
            .get_mut(&vm)
            .and_then(|list| list.iter_mut().find(|h| &h.chat == id))
        else {
            return vec![];
        };
        let s = o.talk.shown();
        let mut news = vec![];
        if s.asks().count() > head.asks {
            news.push(News::AiAsks {
                vm: vm.clone(),
                chat: id.clone(),
            });
        }
        if let Phase::Ended(how) = &s.phase
            && head.phase.running()
        {
            news.push(News::AiEnded {
                vm: vm.clone(),
                chat: id.clone(),
                how: how.clone(),
            });
        }
        head.update(s);
        if self.worker.is_some() {
            head.changed = SystemTime::now();
        }
        if s.phase.running() {
            o.idle = None;
        }
        if let Some(w) = &self.worker {
            if !w.save(o.talk.delta(head)) {
                o.talk.saved(false);
                news.push(News::Problem("ai.storage"));
                if o.driver.is_none() {
                    o.talk
                        .on(Event::End(EndOf::Failed(String::new())), SystemTime::now());
                    head.update(o.talk.shown());
                    return news;
                }
            }
        } else if !s.phase.running() || matches!(s.phase, Phase::Starting | Phase::Asking) {
            self.index.remove(id);
            self.index.insert(head.clone(), &s.items);
        }
        if matches!(o.driver, Some(Running::Checking(_))) {
            o.talk.wait_for_ready(&mut orders);
        } else {
            o.send(
                orders,
                head,
                self.worker.as_ref(),
                self.run,
                self.korean,
                self.screens.ready(&vm),
            );
        }
        if let Some(list) = self.heads.get_mut(&vm) {
            list.sort_by_key(|h| std::cmp::Reverse(h.changed));
        }
        let changed = o.talk.rights();
        if changed != rights {
            news.extend(self.set_rights(&vm, changed));
        }
        news
    }
    fn event(&mut self, id: &ChatId, e: Event) -> Vec<News> {
        self.act(id, |t| t.on(e, SystemTime::now()))
    }
    pub fn apply(&mut self, msg: Msg) -> Vec<News> {
        let mut news = vec![];
        match msg {
            Msg::Rights(vm, rights) => return self.change_rights(&vm, rights),
            Msg::Saved(id, ok) => {
                if let Some(chat) = self.open.get_mut(&id) {
                    if chat.talk.shown().unsaved == ok {
                        chat.revision = chat.revision.wrapping_add(1);
                    }
                    chat.talk.saved(ok);
                }
            }
            Msg::OpenFailed(id) => {
                self.opening.remove(&id);
            }
            Msg::Removed(id) => {
                self.opening.remove(&id);
                if self
                    .open
                    .get(&id)
                    .is_none_or(|o| o.talk.shown().following.is_some())
                {
                    self.open.remove(&id);
                    for list in self.heads.values_mut() {
                        list.retain(|h| h.chat != id);
                    }
                    self.index.remove(&id);
                }
            }
            Msg::Catalog(index) => {
                for head in index.heads() {
                    if self.open.contains_key(&head.chat) {
                        continue;
                    }
                    let list = self.heads.entry(head.vm.clone()).or_default();
                    list.retain(|h| h.chat != head.chat);
                    let pos = list.partition_point(|h| h.changed > head.changed);
                    list.insert(pos, head.clone());
                }
                self.index.merge(index);
            }
            Msg::Loaded(h) => {
                let History { head, shown } = *h;
                let id = head.chat.clone();
                self.opening.remove(&id);
                if self
                    .open
                    .get(&id)
                    .is_some_and(|o| o.driver.is_some() || o.talk.shown().following.is_none())
                {
                    return news;
                }
                let revision = self.revision(id.clone()).wrapping_add(1);
                let vm = head.vm.clone();
                let mut talk = Talk::restore(head.provider, self.rights(&vm), shown);
                talk.idle_holder(self.held(&vm));
                let list = self.heads.entry(vm.clone()).or_default();
                if let Some(old) = list.iter_mut().find(|entry| entry.chat == id) {
                    *old = head;
                }
                self.open.insert(
                    id,
                    Open {
                        revision,
                        vm,
                        talk,
                        driver: None,
                        idle: None,
                    },
                );
            }
            Msg::Notice(n) => {
                match &*n {
                    News::LoggedIn { vm, provider } => self.account_changed(vm, *provider),
                    News::Prepared { vm, provider, step }
                        if step.state == StepState::Done
                            && matches!(step.what, What::Setup(SetupPhase::Install)) =>
                    {
                        self.account_changed(vm, *provider);
                    }
                    _ => {}
                }
                news.push(*n);
            }
            Msg::Recheck(vm, p) => self.account_changed(&vm, p),
            Msg::Fault {
                vm,
                provider,
                message,
            } => {
                if let Some(p) = provider {
                    self.models.insert((vm, p), View::Failed(message));
                } else if self.finish_check(&vm)
                    && !matches!(self.agents.get(&vm), Some(View::Ready(_)))
                {
                    self.agents.insert(vm, View::Failed(message));
                }
            }
            Msg::Events { chat, events } => {
                for event in events {
                    news.extend(self.event(&chat, event));
                }
            }
            Msg::Models {
                vm,
                provider,
                models,
            } => {
                self.models.insert((vm, provider), View::Ready(models));
            }
            Msg::Agents { vm, mut agents } => {
                if !self.finish_check(&vm) {
                    return news;
                }
                if agents.iter().any(|a| {
                    a.provider == Provider::Claude && matches!(a.state, Availability::Ready(_))
                }) && self.logins.remove(&vm).is_some()
                {
                    news.push(News::LoggedIn {
                        vm: vm.clone(),
                        provider: Provider::Claude,
                    });
                }
                if let Some(View::Ready(known)) = self.agents.get(&vm) {
                    for row in &mut agents {
                        if row.state == Availability::Unchecked
                            && let Some(old) = known.iter().find(|a| a.provider == row.provider)
                        {
                            row.clone_from(old);
                        }
                    }
                }
                self.agents.insert(vm, View::Ready(agents));
            }
        }
        news
    }
    pub fn cancel_setup(&mut self, vm: &str, provider: Provider) {
        use setup::Task;
        self.tasks.retain(|(id, task), _| {
            id != vm
                || match task {
                    Task::Prepare(p) | Task::Logout(p) | Task::Models(p) => *p != provider,
                    Task::Login => provider != Provider::Codex,
                    Task::Discover => true,
                }
        });
        if provider == Provider::Claude {
            self.logins.remove(vm);
        }
        let key = (vm.to_owned(), provider);
        self.examples.remove(&key);
        if matches!(self.models.get(&key), Some(View::Loading)) {
            self.models.remove(&key);
        }
    }

    pub fn stop_setup(&mut self, vm: &str) {
        self.checking.remove(vm);
        if matches!(self.agents.get(vm), Some(View::Loading)) {
            self.agents.remove(vm);
        }
        self.logins.remove(vm);
        self.tasks.retain(|(name, _), _| name != vm);
        self.examples.retain(|(name, _), _| name != vm);
        self.models.retain(|(name, _), _| name != vm);
    }
    fn setup(&mut self, vm: &str, task: setup::Task) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        if let (Some(host), Some(w)) = (&self.host, &self.worker) {
            let cancel = setup::spawn(host.clone(), vm.into(), task, w.send.clone());
            self.tasks.insert((vm.into(), task), cancel);
        }
        vec![]
    }
    fn example(&mut self, vm: &str, provider: Provider, action: sample::Action) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        if versions::oldest(provider).is_none() {
            return vec![News::Problem("ai.offline")];
        }
        self.agents(vm);
        self.examples.insert(
            (vm.into(), provider),
            sample::Pending::new(action, self.last),
        );
        vec![]
    }
    pub fn logout(&mut self, vm: &str, provider: Provider) -> Vec<News> {
        if self.worker.is_none() {
            return self.example(vm, provider, sample::Action::Logout);
        }
        if versions::oldest(provider).is_none() {
            return vec![News::Problem("ai.offline")];
        }
        self.setup(vm, setup::Task::Logout(provider))
    }
    pub fn preparing(&self, vm: &str, provider: Provider) -> bool {
        self.tasks
            .contains_key(&(vm.into(), setup::Task::Prepare(provider)))
            || self
                .examples
                .get(&(vm.into(), provider))
                .is_some_and(sample::Pending::installing)
    }
    pub fn prepare(&mut self, vm: &str, provider: Provider) -> Vec<News> {
        if self.preparing(vm, provider) {
            return vec![];
        }
        if self.worker.is_none() {
            return self.example(vm, provider, sample::Action::Install);
        }
        if setup::install(provider).is_none() {
            return vec![News::Problem("ai.offline")];
        }
        self.setup(vm, setup::Task::Prepare(provider))
    }
    pub fn login(&mut self, vm: &str, provider: Provider) -> Vec<News> {
        if self.worker.is_none() {
            return self.example(vm, provider, sample::Action::Login);
        }
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        match provider {
            Provider::Claude => {
                let now = self.last.unwrap_or_else(Instant::now);
                self.logins.insert(
                    vm.into(),
                    (now + Duration::from_secs(3), now + Duration::from_secs(600)),
                );
                vec![News::Terminal {
                    vm: vm.into(),
                    provider,
                    command: setup::login_line(provider).unwrap_or_default().into(),
                }]
            }
            Provider::Codex => self.setup(vm, setup::Task::Login),
            _ => vec![News::Problem("ai.offline")],
        }
    }
    fn account_changed(&mut self, vm: &str, provider: Provider) {
        if let Some(View::Ready(rows)) = self.agents.get_mut(vm)
            && let Some(row) = rows.iter_mut().find(|a| a.provider == provider)
        {
            row.state = Availability::Unchecked;
            row.email = None;
        }
        self.models.remove(&(vm.into(), provider));
        self.recheck(vm);
    }
    fn recheck(&mut self, vm: &str) {
        if self.on(vm) && self.worker.is_some() {
            self.models.retain(|(name, _), _| name != vm);
            // A result already queued before an install or login describes the old state.
            if self.tasks.contains_key(&(vm.into(), setup::Task::Discover)) {
                self.checking.insert(vm.into(), Check::Repeat);
            } else {
                self.checking.insert(vm.into(), Check::Waiting);
                self.refresh_agents(vm);
            }
        }
    }
    fn finish_check(&mut self, vm: &str) -> bool {
        self.tasks.remove(&(vm.into(), setup::Task::Discover));
        if matches!(self.checking.remove(vm), Some(Check::Repeat)) {
            self.recheck(vm);
            return false;
        }
        true
    }
    pub fn refresh_agents(&mut self, vm: &str) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        if self.worker.is_none() {
            self.agents
                .entry(vm.into())
                .or_insert_with(|| View::Ready(sample::agents(vm, SystemTime::now())));
            return vec![];
        }
        if self.tasks.contains_key(&(vm.into(), setup::Task::Discover)) {
            return vec![];
        }
        if !matches!(self.agents.get(vm), Some(View::Ready(_))) {
            self.agents.insert(vm.into(), View::Loading);
        }
        self.setup(vm, setup::Task::Discover)
    }
    pub fn models(&mut self, vm: &str, provider: Provider) -> View<Models> {
        if self.worker.is_none() {
            return View::Ready(sample::models(provider));
        }
        if self.on(vm) && !self.models.contains_key(&(vm.into(), provider)) {
            self.models.insert((vm.into(), provider), View::Loading);
            self.setup(vm, setup::Task::Models(provider));
        }
        self.models
            .get(&(vm.into(), provider))
            .cloned()
            .unwrap_or_default()
    }
    pub fn agents(&mut self, vm: &str) -> View<Vec<Agent>> {
        if !self.on(vm) {
            return match self.agents.get(vm) {
                Some(View::Ready(rows)) => View::Ready(rows.clone()),
                _ => View::Off,
            };
        }
        if self.checking.contains_key(vm) {
            return View::Loading;
        }
        if !self.agents.contains_key(vm) {
            self.refresh_agents(vm);
        }
        self.agents.get(vm).cloned().unwrap_or_default()
    }
    fn poll_logins(&mut self, now: Instant) -> bool {
        let mut due = vec![];
        let mut changed = false;
        self.logins.retain(|vm, (next, end)| {
            if now >= *end {
                self.news.push(News::LoginFailed {
                    vm: vm.clone(),
                    provider: Provider::Claude,
                    reason: "ai.login.timeout".into(),
                });
                changed = true;
                return false;
            }
            if now >= *next {
                *next = now + Duration::from_secs(3);
                due.push(vm.clone());
            }
            true
        });
        for vm in due {
            self.refresh_agents(&vm);
        }
        changed
    }
    pub fn frame(&mut self, now: Instant) -> bool {
        if self.last.is_some_and(|last| {
            now.saturating_duration_since(last) < Duration::from_nanos(16_666_667)
        }) {
            return false;
        }
        self.last = Some(now);
        let mut incoming = vec![];
        let messages: Vec<_> = self
            .worker
            .iter()
            .flat_map(|w| w.replies.try_iter().take(64))
            .collect();
        let mut draw = self.screens.frame(now) || !messages.is_empty();
        for (vm, person) in self.screens.holds() {
            if self.taken.contains(&vm) != person {
                let news = self.control(&vm, person);
                self.news.extend(news);
            }
        }
        draw |= self.wait_for_screens(now);
        self.examples.retain(|(vm, provider), pending| {
            let Some(View::Ready(agents)) = self.agents.get_mut(vm) else {
                return false;
            };
            let Some(agent) = agents.iter_mut().find(|a| a.provider == *provider) else {
                return false;
            };
            let before = self.news.len();
            let done = pending.advance(vm, agent, now, &mut self.news);
            draw |= done || before != self.news.len();
            !done
        });
        for msg in messages {
            let news = self.apply(msg);
            self.news.extend(news);
        }
        // Discover is retired with its reply, including a queued recheck.
        self.tasks
            .retain(|(_, task), job| *task == setup::Task::Discover || !job.finished());
        draw |= self.poll_logins(now);
        for (id, o) in &mut self.open {
            if o.talk.shown().phase.running() && o.talk.rights()[Reach::Screen] != Rule::Block {
                self.screens.retry(&o.vm, now);
            }
            // A held chat may finish connecting. Talk keeps its first request until Give.
            if let Some(Running::Checking(start)) = o.driver
                && o.talk.shown().phase.running()
                && (!self.screens.checking(&o.vm)
                    || now.saturating_duration_since(start) >= Duration::from_secs(3))
                && let Some(head) = self
                    .heads
                    .get(&o.vm)
                    .and_then(|list| list.iter().find(|h| &h.chat == id))
            {
                o.send(
                    vec![],
                    head,
                    self.worker.as_ref(),
                    self.run,
                    self.korean,
                    self.screens.ready(&o.vm),
                );
                draw = true;
            }
            if let Some(Running::Program { events, .. }) = &o.driver {
                match events.try_recv() {
                    Ok(batch) => incoming.push((id.clone(), batch)),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        o.driver = None;
                        if o.talk.shown().phase.running() {
                            incoming.push((id.clone(), vec![Event::End(EndOf::Lost)]));
                        }
                    }
                    Err(_) => {}
                }
            }
            if !o.talk.shown().phase.running() {
                if now.saturating_duration_since(*o.idle.get_or_insert(now))
                    >= Duration::from_secs(600)
                {
                    o.driver = None;
                }
                continue;
            }
            if let Some(Running::Sample(d)) = &mut o.driver
                && !(o.talk.shown().holder == Holder::Person && d.before_step())
                && let Some(e) = d.frame(now)
            {
                incoming.push((id.clone(), vec![e]));
            }
        }
        draw |= !incoming.is_empty();
        for (id, batch) in incoming {
            if batch.iter().all(|event| {
                matches!(
                    event,
                    Event::Text { .. }
                        | Event::Thought { .. }
                        | Event::StepOutput { .. }
                        | Event::StepTail { .. }
                        | Event::Message { replace: false, .. }
                        | Event::Usage(_)
                )
            }) && let Some(open) = self.open.get_mut(&id)
            {
                if batch.is_empty() {
                    continue;
                }
                let stamp = SystemTime::now();
                for event in batch {
                    open.talk.on(event, stamp);
                }
                open.revision = open.revision.wrapping_add(1);
                if let Some(head) = self
                    .heads
                    .get_mut(&open.vm)
                    .and_then(|v| v.iter_mut().find(|h| h.chat == id))
                {
                    head.update(open.talk.shown());
                }
                continue;
            }
            let news = self.act(&id, |talk| {
                batch
                    .into_iter()
                    .flat_map(|e| talk.on(e, SystemTime::now()))
                    .collect()
            });
            self.news.extend(news);
        }
        draw
    }
    pub fn quit(&self) -> Vec<ChatId> {
        self.open
            .iter()
            .filter(|(_, o)| o.talk.shown().phase.running() && o.talk.shown().following.is_none())
            .map(|(id, _)| id.clone())
            .collect()
    }
}
