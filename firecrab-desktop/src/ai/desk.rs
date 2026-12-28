mod accounts;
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
            if (head.provider.first() == Provider::Codex && *old != started_with)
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
                let _ = actions.send(Act { rights, orders });
            }
            Some(Running::Checking(_)) | None => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodeState {
    Checking,
    Rejected,
}

enum Check {
    Waiting,
    Repeat,
}

struct ModelRead {
    job: setup::Running,
    replies: mpsc::Receiver<Msg>,
    preview: bool,
}

pub struct Desk {
    pub screens: screen::Screens,
    worker: Option<Worker>,
    examples: sample::Tasks,
    after_install: HashSet<(String, Provider)>,
    codes: HashMap<(String, Provider), CodeState>,
    logins: HashMap<(String, Provider), (Instant, Instant)>,
    fetched: HashMap<(String, Provider), Instant>,
    reading: HashMap<(String, Provider), ModelRead>,
    checking: HashMap<String, Check>,
    tasks: HashMap<(String, setup::Task), setup::Running>,
    index: Index,
    host: Option<Arc<dyn Host>>,
    heads: HashMap<String, Vec<Head>>,
    open: HashMap<ChatId, Open>,
    opening: HashSet<ChatId>,
    off: HashSet<String>,
    known: Option<HashSet<String>>,
    rights: HashMap<String, Rights>,
    allowances: HashMap<(String, Provider), Usage>,
    rejected: HashSet<(String, Provider)>,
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
            after_install: HashSet::new(),
            codes: HashMap::new(),
            logins: HashMap::new(),
            fetched: HashMap::new(),
            reading: HashMap::new(),
            checking: HashMap::new(),
            tasks: HashMap::new(),
            index: Index::default(),
            host: None,
            heads: HashMap::new(),
            open: HashMap::new(),
            opening: HashSet::new(),
            off: HashSet::new(),
            known: None,
            rights: HashMap::new(),
            allowances: HashMap::new(),
            rejected: HashSet::new(),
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
    pub(crate) fn screen_agent(&self, vm: &str) -> Option<Provider> {
        self.chats(vm).iter().find_map(|head| {
            let shown = self.shown(&head.chat)?;
            matches!(shown.touching, Some(What::Screen(_))).then_some(head.provider)
        })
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
                if self.heads[vm].iter().any(|h| {
                    &h.chat == id && h.provider.first() == Provider::Codex && h.phase.running()
                }) && Reach::ALL.iter().any(|&r| rights[r] > started_with[r])
                {
                    restart.push(id.clone());
                } else {
                    let _ = actions.send(Act {
                        rights,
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
        self.screens.close(vm);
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
    pub(super) fn start_at(&mut self, vm: &str, mut new: NewChat, made: SystemTime) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        if let Some(value) = new.account.take() {
            let Some(p) = value.parse().ok().and_then(|n| new.provider.numbered(n)) else {
                return vec![News::Problem("ai.offline")];
            };
            new.provider = p;
        }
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
        // Resolve the account default for this turn only. Persist the person's choice.
        if head.provider.program().engine == Engine::Acp
            && let Some(Order::Say { model, .. }) = orders
                .iter_mut()
                .find(|o| matches!(o, Order::Say { model: None, .. }))
            && let Some(View::Ready(models)) = self.models.get(&(vm.clone(), head.provider))
        {
            *model = Model::selected(models, None).map(|m| m.id.clone());
            o.talk.running_model(model.clone());
        }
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
        if matches!(e, Event::Note(Note::InvalidKey))
            && let Some(o) = self.open.get(id)
            && let Some(h) = self.chats(&o.vm).iter().find(|h| h.chat == *id)
            && matches!(
                h.provider.entry().sign_in,
                SignIn::Key | SignIn::DeviceOrKey
            )
        {
            self.rejected.insert((o.vm.clone(), h.provider));
        }
        if let Event::Models(models) = e {
            if !models.is_empty()
                && let Some(o) = self.open.get(id)
                && let Some(h) = self.chats(&o.vm).iter().find(|h| h.chat == *id)
            {
                self.learn_models((o.vm.clone(), h.provider), models);
            }
            return vec![];
        }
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
                let talk = Talk::restore(head.provider, self.rights(&vm), shown);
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
                    News::Login { vm, provider, .. } => {
                        if let Some(code) = self.codes.get_mut(&(vm.clone(), *provider)) {
                            *code = CodeState::Rejected;
                        }
                    }
                    News::LoginFailed { vm, provider, .. } => {
                        self.codes.remove(&(vm.clone(), *provider));
                    }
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
                    let key = (vm, p);
                    if self.on(&key.0) && !matches!(self.models.get(&key), Some(View::Ready(_))) {
                        self.models.insert(key, View::Failed(message));
                    }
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
            Msg::Limits(vm, provider, limits) => {
                self.allowances.insert(
                    (vm, provider),
                    Usage {
                        limits,
                        ..Default::default()
                    },
                );
            }
            Msg::Models {
                vm,
                provider,
                models,
            } => {
                let key = (vm, provider);
                if models.is_empty() {
                    if !matches!(self.models.get(&key), Some(View::Ready(_))) {
                        self.models.insert(key, View::Failed(String::new()));
                    }
                } else {
                    let mut models = models;
                    if let Some(View::Ready(old)) = self.models.get(&key) {
                        for m in models.iter_mut().filter(|m| m.efforts.is_empty()) {
                            if let Some(prev) = old.iter().find(|prev| prev.id == m.id) {
                                m.efforts.clone_from(&prev.efforts);
                            }
                        }
                    }
                    self.models.insert(key, View::Ready(models));
                }
            }
            Msg::Agents { vm, mut agents } => {
                if !self.finish_check(&vm) {
                    return news;
                }
                for agent in &agents {
                    if agent.provider.first() == Provider::Claude
                        && matches!(agent.state, Availability::Ready(_))
                        && self.logins.remove(&(vm.clone(), agent.provider)).is_some()
                    {
                        news.push(News::LoggedIn {
                            vm: vm.clone(),
                            provider: agent.provider,
                        });
                    }
                }
                if let Some(View::Ready(known)) = self.agents.get(&vm) {
                    for row in &mut agents {
                        // Keep a usable login, but never hide a newly detected program.
                        if row.state == Availability::Unchecked
                            && let Some(old) = known.iter().find(|a| a.provider == row.provider)
                            && matches!(old.state, Availability::Ready(_))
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
                    Task::Login(p) => *p != provider,
                    Task::Discover => true,
                }
        });
        self.logins.remove(&(vm.to_owned(), provider));
        let key = (vm.to_owned(), provider);
        self.after_install.remove(&key);
        self.codes.remove(&key);
        self.examples.remove(&key);
        self.reading.remove(&key);
        if matches!(self.models.get(&key), Some(View::Loading)) {
            self.models.remove(&key);
        }
    }

    pub fn stop_setup(&mut self, vm: &str) {
        self.checking.remove(vm);
        if matches!(self.agents.get(vm), Some(View::Loading)) {
            self.agents.remove(vm);
        }
        self.logins.retain(|(name, _), _| name != vm);
        self.codes.retain(|(name, _), _| name != vm);
        self.after_install.retain(|(name, _)| name != vm);
        self.tasks.retain(|(name, _), _| name != vm);
        self.examples.retain(|(name, _), _| name != vm);
        self.models.retain(|(name, _), _| name != vm);
        self.reading.retain(|(name, _), _| name != vm);
        self.fetched.retain(|(name, _), _| name != vm);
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
        if let Some(View::Ready(agents)) = self.agents.get_mut(vm)
            && !agents.iter().any(|a| a.provider == provider)
        {
            agents.push(Agent {
                provider,
                known: SystemTime::now(),
                state: Availability::Missing,
                path: None,
                email: None,
            });
        }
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
    pub fn add_provider(&mut self, vm: &str, p: Provider) -> Vec<News> {
        if self.preparing(vm, p) || self.busy_signing_in(vm, p) {
            return vec![];
        }
        if matches!(self.agents.get(vm), Some(View::Ready(rows)) if rows.iter().any(|a| a.provider==p && a.state!=Availability::Missing))
        {
            return self.prepare(vm, p);
        }
        if matches!(
            p.entry().sign_in,
            SignIn::ChatGpt
                | SignIn::Claude
                | SignIn::Paste
                | SignIn::Device
                | SignIn::Matching
                | SignIn::DeviceOrKey
        ) && p.first() != Provider::Kimi
        {
            self.after_install.insert((vm.to_owned(), p));
        }
        self.prepare(vm, p)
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
        if self.busy_signing_in(vm, provider) {
            return vec![];
        }
        if self.worker.is_none() {
            return self.example(vm, provider, sample::Action::Login);
        }
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        match provider.first() {
            Provider::Claude => {
                let now = self.last.unwrap_or_else(Instant::now);
                self.logins.insert(
                    (vm.into(), provider),
                    (
                        now + Duration::from_secs(3),
                        now + Duration::from_secs(3600),
                    ),
                );
                vec![News::Terminal {
                    vm: vm.into(),
                    provider,
                    command: setup::login_line(provider).unwrap_or_default(),
                }]
            }
            Provider::Codex => self.setup(vm, setup::Task::Login(provider)),
            _ => self.sign_in(vm, provider, setup::Credentials::default()),
        }
    }
    pub fn sign_in(
        &mut self,
        vm: &str,
        provider: Provider,
        input: setup::Credentials,
    ) -> Vec<News> {
        if !self.on(vm) {
            return vec![News::AiNeedsOn { vm: vm.into() }];
        }
        let paste = provider.entry().sign_in == SignIn::Paste && !input.value.is_empty();
        if !paste && self.busy_signing_in(vm, provider) {
            return vec![];
        }
        let key = (vm.to_owned(), setup::Task::Login(provider));
        if paste {
            let pair = (vm.to_owned(), provider);
            if self.codes.get(&pair) == Some(&CodeState::Checking) {
                return vec![];
            }
            if self.worker.is_none()
                || self
                    .tasks
                    .get(&key)
                    .and_then(|job| job.input.as_ref())
                    .is_some_and(|tx| tx.try_send(input.value).is_ok())
            {
                self.codes.insert(pair, CodeState::Checking);
                return vec![];
            }
            return vec![News::Problem("ai.login.failed")];
        }
        self.codes.remove(&(vm.to_owned(), provider));
        let (Some(host), Some(worker)) = (&self.host, &self.worker) else {
            return self.example(vm, provider, sample::Action::Login);
        };
        let job = setup::login::spawn(
            host.clone(),
            vm.into(),
            provider,
            input,
            worker.send.clone(),
        );
        self.tasks.insert(key, job);
        vec![]
    }
    fn account_changed(&mut self, vm: &str, provider: Provider) {
        self.codes.remove(&(vm.to_owned(), provider));
        if let Some(View::Ready(rows)) = self.agents.get_mut(vm)
            && let Some(row) = rows.iter_mut().find(|a| a.provider == provider)
        {
            row.state = Availability::Unchecked;
            row.email = None;
        }
        self.models.remove(&(vm.into(), provider));
        self.reading.remove(&(vm.into(), provider));
        self.fetched.remove(&(vm.into(), provider));
        self.rejected.remove(&(vm.into(), provider));
        self.allowances.remove(&(vm.into(), provider));
        self.recheck(vm);
    }
    fn recheck(&mut self, vm: &str) {
        if self.on(vm) && self.worker.is_some() {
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
        if let Some(View::Ready(rows)) = self.agents.get(vm) {
            if rows.iter().any(|a| a.state == Availability::Unchecked) {
                self.checking.insert(vm.into(), Check::Waiting);
            }
        } else {
            self.agents.insert(vm.into(), View::Loading);
        }
        self.setup(vm, setup::Task::Discover)
    }
    pub fn models(&mut self, vm: &str, provider: Provider) -> View<Models> {
        if self.worker.is_none() {
            return self
                .models
                .get(&(vm.into(), provider))
                .cloned()
                .unwrap_or_else(|| View::Ready(sample::models(provider)));
        }
        self.request_models(vm, provider, false);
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
        self.logins.retain(|(vm, provider), (next, end)| {
            if now >= *end {
                self.news.push(News::LoginStopped {
                    vm: vm.clone(),
                    provider: *provider,
                });
                changed = true;
                return false;
            }
            if now >= *next {
                let interval = if *end - now > Duration::from_secs(3000) {
                    3
                } else {
                    15
                };
                *next = now + Duration::from_secs(interval);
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
        let mut proceed = vec![];
        for msg in messages {
            let news = self.apply(msg);
            self.news.extend(news);
        }
        draw |= self.model_replies();
        for event in &self.news {
            if let News::Prepared { vm, provider, step } = event
                && (step.state == StepState::Failed
                    || (step.state == StepState::Done
                        && matches!(step.what, What::Setup(SetupPhase::Install))))
                && self.after_install.remove(&(vm.clone(), *provider))
                && step.state == StepState::Done
            {
                proceed.push((vm.clone(), *provider));
            }
        }
        for (vm, p) in proceed {
            let news = self.login(&vm, p);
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
    pub(crate) fn setup_count(&self, terminals: &crate::terminals::Terminals) -> usize {
        let jobs = self
            .tasks
            .iter()
            .filter(|((_, task), job)| {
                !job.finished()
                    && matches!(
                        task,
                        setup::Task::Prepare(_) | setup::Task::Login(_) | setup::Task::Logout(_)
                    )
            })
            .count();
        // The terminal already represents an interactive sign-in while it is open.
        let logins = self
            .logins
            .keys()
            .filter(|(vm, p)| !terminals.signing_in(vm, *p))
            .count();
        let screens = self.screens.package_jobs();
        jobs + logins + screens + self.examples.len()
    }

    pub fn quit(&self) -> Vec<ChatId> {
        self.open
            .iter()
            .filter(|(_, o)| o.talk.shown().phase.running() && o.talk.shown().following.is_none())
            .map(|(id, _)| id.clone())
            .collect()
    }
}
