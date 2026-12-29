//! The same guest rows serve one sandbox and the management pages.

mod draw;
mod frames;
mod rows;
pub(super) use rows::size;
mod panel;
#[cfg(test)]
mod tests;

use super::form::Edit;
use super::{Dialog, Effect, Tui};
use crate::guest::{
    apps,
    podbag::{self, Act as Pod},
};
use crate::host::{Action, VmState};
use crate::nav::{Page, Section, Shelf, Tab as Group};
use crate::session::inside::{Draft, Key, Look, News, Plan, Secret, What};
use crate::words::{Text, label};
use ratatui::crossterm::event::KeyCode::{self, *};
use std::process::Command;
use std::time::{Duration, Instant};

const TABS: [Group; 6] = [
    Group::Containers,
    Group::Images,
    Group::Volumes,
    Group::Networks,
    Group::Projects,
    Group::Engine,
];
const SHELVES: [Shelf; 4] = [Shelf::Installed, Shelf::Running, Shelf::Updates, Shelf::Add];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Do {
    Start,
    Retry,
    Check,
    Prepare,
    PrepareApps,
    NewSandbox,
    UpdateKernel,
    Open,
    Address,
    Restart,
    Stop,
    TurnOn,
    OffList,
    Terminal,
    Logs,
    Info,
    Processes,
    Remove,
    Dismiss,
    CancelCheck,
    New,
    Pull,
    PullAgain,
    DropImage,
    Clean,
    Volume,
    DropVolume,
    Measure,
    DropNetwork,
    Compose,
    Up,
    Down,
    StopProject,
    DropData,
    Starts(bool),
    Update,
    Storage,
    Settings,
    App,
    Close,
    Launcher(bool),
    Uninstall,
    Install,
    InstallCard,
    Upgrade,
    UpgradeAll,
    Shell,
    Repair,
    Details,
    AddApps,
}

struct Row {
    vm: String,
    name: String,
    title: String,
    detail: String,
    image: String,
    mark: Option<crate::identity::Art>,
    app_icon: Option<std::sync::Arc<apps::Icon>>,
    on: bool,
    address: Option<u16>,
    value: String,
    actions: Vec<(Text, Do)>,
    heading: bool,
    busy: bool,
    /// What a program printed for the failure in this row.
    lines: Vec<String>,
}

impl Row {
    fn new(vm: &str, name: &str, title: impl Into<String>) -> Self {
        Self {
            vm: vm.into(),
            name: name.into(),
            title: title.into(),
            detail: String::new(),
            image: String::new(),
            mark: None,
            app_icon: None,
            on: true,
            address: None,
            value: String::new(),
            actions: Vec::new(),
            heading: false,
            busy: false,
            lines: Vec::new(),
        }
    }
    fn primary(&self) -> Option<&(Text, Do)> {
        // The installed engine has a menu, with no default action.
        self.actions
            .first()
            .filter(|(_, action)| *action != Do::Storage)
    }

    fn action(&mut self, key: Text, action: Do) {
        self.actions.push((key, action));
    }
}

struct Card {
    vm: String,
    name: String,
    value: Secret,
}

pub(in crate::tui) enum Out {
    Shell(String, Box<Command>),
    Address(String, bool),
    CopySecret,
}

#[derive(Default)]
pub(super) struct State {
    about: Option<String>,
    rows: Vec<Row>,
    page: Option<(What, Option<String>)>,
    places: std::collections::HashMap<Option<String>, Place>,
    at: usize,
    offset: usize,
    detail: Option<Do>,
    read: Option<Instant>,
    first: Option<Instant>,
    pub out: std::collections::VecDeque<Out>,
    off: Option<bool>,
    secret: Option<Card>,
    search: Option<Search>,
    kernel: Option<Key>,
    last: Option<String>,
    expanded: bool,
    plans: std::collections::VecDeque<(Key, Plan)>,
    /// The lines of a failure on the whole page, and the first one shown.
    report: Option<(Vec<String>, usize)>,
}

struct Place {
    vm: String,
    name: String,
    detail: Option<Do>,
    offset: usize,
}

impl State {
    /// The lines of a failure fill the page and take its keys.
    pub(super) fn reading(&self) -> bool {
        self.report.is_some()
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.places.retain(|_, place| place.vm != id);
        self.disconnect(id);
    }

    pub(super) fn disconnect(&mut self, id: &str) {
        self.plans.retain(|(key, _)| key.vm != id);
        if self.secret.as_ref().is_some_and(|s| s.vm == id) {
            self.secret = None;
        }
        if self.search.as_ref().is_some_and(|s| s.key.vm == id) {
            self.search = None;
        }
        if self.last.as_deref() == Some(id) {
            self.last = None;
        }
    }
}

struct Search {
    key: Key,
    text: String,
    found: Option<Vec<apps::Found>>,
}

#[derive(Clone, Copy)]
enum Add {
    Find,
    New,
    Pull,
    Volume,
    Compose,
}

pub(super) struct Entry {
    id: String,
    kind: Add,
    draft: Draft,
    edit: Edit,
    selected: usize,
    chosen: bool,
    expanded: bool,
    field: usize,
    values: Vec<Edit>,
    error: Option<String>,
}

pub(super) enum Popup {
    Edit(Box<Entry>),
    Menu {
        vm: String,
        name: String,
        actions: Vec<(Text, Do)>,
        at: usize,
    },
    Choose {
        ids: Vec<String>,
        at: usize,
        add: bool,
    },
    Plan(Key, Plan),
}

impl Row {
    /// `o` shows the lines of a failure, unless it shows the facts of a container.
    fn details_key(&self) -> bool {
        let has = |action| self.actions.iter().any(|(_, a)| *a == action);
        has(Do::Details) && !has(Do::Info)
    }

    fn busy_name(&self, what: Option<What>) -> std::borrow::Cow<'_, str> {
        if matches!(what, Some(What::Apps(_))) && self.name != "@find" {
            format!("app:{}", self.name).into()
        } else {
            self.name.as_str().into()
        }
    }
}

impl Tui {
    pub(super) fn guest_page(&self) -> Option<What> {
        if self.work_open() {
            return None;
        }
        match self.nav.page() {
            Page::Containers(tab) => Some(What::Podbag(*tab)),
            Page::Apps(shelf) => Some(What::Apps(*shelf)),
            Page::Sandbox => match self.section() {
                Section::Containers => Some(What::Podbag(Group::Containers)),
                Section::Images => Some(What::Podbag(Group::Images)),
                Section::Apps => Some(What::Apps(Shelf::Installed)),
                _ => None,
            },
            _ => None,
        }
    }

    fn guest_filter(&self) -> Option<&str> {
        if self.nav.page() == &Page::Sandbox {
            self.session.chosen().map(|v| v.id.as_str())
        } else {
            self.nav.filter()
        }
    }

    pub(super) fn guest_tick(&self, now: Instant) -> bool {
        self.guest.read.is_some_and(|t| now >= t) && !self.covered && self.dialog.is_none()
    }

    pub(super) fn read_guest(&mut self, now: Instant) {
        self.session.package_page(&self.nav);
        let visible =
            self.dialog.is_none() && !self.covered && !self.small && self.hints.guide().is_none();
        if !visible {
            self.session.inside.pause(now);
            self.guest.read = None;
            return;
        }
        let Some(what) = self.guest_page() else {
            self.session.inside.frame(now, &[]);
            self.guest.read = None;
            return;
        };
        let filter = self.guest_filter().map(str::to_owned);
        let page = (what, filter.clone());
        if self.guest.page.as_ref() != Some(&page) {
            self.guest.about = None;
            if let Some((What::Podbag(Group::Containers), filter)) = self.guest.page.take()
                && let Some(row) = self.guest.rows.get(self.guest.at)
                && !row.actions.is_empty()
            {
                self.guest.places.insert(
                    filter,
                    Place {
                        vm: row.vm.clone(),
                        name: row.name.clone(),
                        detail: self.guest.detail,
                        offset: self.guest.offset,
                    },
                );
            }
            self.guest.page = Some(page);
            self.guest.off = None;
            self.guest.at = 0;
            self.guest.offset = 0;
            self.guest.rows.clear();
            self.guest.detail = None;
            self.guest.report = None;
            self.guest.first = Some(now);
        }
        let ids: Vec<_> = self
            .session
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|v| filter.as_ref().is_none_or(|id| v.id == *id))
            .map(|v| v.id.clone())
            .collect();
        let looks: Vec<_> = ids.iter().map(|vm| Look { vm, what }).collect();
        self.session.inside.frame(now, &looks);
        let waiting = self
            .guest
            .first
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(200));
        self.guest.read = Some(if waiting {
            self.guest.first.unwrap_or(now) + Duration::from_millis(200)
        } else {
            now + Duration::from_secs(1)
        });
        let rows = self.guest_rows(&ids, what, waiting);
        let old = self.guest.rows.get(self.guest.at);
        let mut selected = old.and_then(|old| {
            rows.iter()
                .position(|r| r.vm == old.vm && r.name == old.name && !r.actions.is_empty())
        });
        if what == What::Podbag(Group::Containers)
            && let Some(place) = self.guest.places.get(&filter)
            && let Some(at) = rows
                .iter()
                .position(|r| r.vm == place.vm && r.name == place.name && !r.actions.is_empty())
        {
            self.guest.offset = place.offset;
            self.guest.detail = place.detail;
            self.guest.places.remove(&filter);
            selected = Some(at);
        } else if what == What::Podbag(Group::Containers)
            && let Some(place) = self.guest.places.get(&filter)
            && self.session.inside.containers(&place.vm).known().is_some()
        {
            self.guest.places.remove(&filter);
        }
        let first = rows.iter().position(|r| {
            r.actions.iter().any(|(_, a)| *a == Do::Logs)
                && r.actions.first().is_some_and(|(_, a)| *a != Do::Start)
        });
        if selected.is_none() {
            self.guest.detail = None;
        }
        self.guest.at = selected
            .or(first)
            .or_else(|| rows.iter().position(|r| !r.actions.is_empty()))
            .unwrap_or_default();
        if let Some(id) = &self.guest.about
            && self.nav.page() != &Page::Sandbox
            && !rows.iter().any(|r| r.name == "@vm" && r.vm == *id)
        {
            self.guest.about = None;
        }
        self.guest.rows = rows;
        if what == What::Podbag(Group::Containers)
            && let Some(r) = self.guest.rows.get(self.guest.at)
            && r.actions.iter().any(|(_, a)| *a == Do::Logs)
            && (self.guest.detail.is_some() || first == Some(self.guest.at))
        {
            self.guest.detail.get_or_insert(Do::Logs);
            if self.session.inside.chosen(&r.vm) != Some(r.name.as_str()) {
                self.session.inside.choose(&r.vm, Some(&r.name));
            }
        }
        self.guest_news();
    }

    pub(super) fn guest_news(&mut self) {
        self.session.package_page(&self.nav);
        for news in self.session.inside.news() {
            if let News::Done { key, .. } | News::Found { key, .. } = &news
                && self.message.as_ref().and_then(|m| m.guest.as_ref()) == Some(&key.vm)
            {
                self.message = None;
            }
            match news {
                News::Plan { key, plan } => self.guest.plans.push_back((key, plan)),
                News::Found { key, rows } => {
                    if let Some(search) = &mut self.guest.search
                        && search.key == key
                    {
                        search.found = Some(rows);
                    }
                }
                News::Failed { key, text, .. }
                    if self.guest.search.as_ref().is_some_and(|s| s.key == key) =>
                {
                    self.guest.search = None;
                    self.say(text, true);
                    if let Some(m) = &mut self.message {
                        m.guest = Some(key.vm);
                    }
                }
                News::Failed {
                    key,
                    lack: Some(crate::guest::Lack::Kernel(_)),
                    ..
                } => self.guest.kernel = Some(key),
                News::Secret {
                    vm,
                    container,
                    value,
                    ..
                } => {
                    self.guest.secret = Some(Card {
                        vm,
                        name: container,
                        value,
                    })
                }
                News::Shell {
                    vm,
                    container,
                    command,
                } => {
                    let name = self.session.vm(&vm).map_or(vm.as_str(), |v| &v.name);
                    self.guest.out.push_back(Out::Shell(
                        format!("{name} · {container}"),
                        Box::new(command),
                    ));
                }
                News::Address {
                    address, browser, ..
                } => self.guest.out.push_back(Out::Address(address, browser)),
                News::Done {
                    key,
                    notice: Some(label),
                    ..
                } => self.say(self.session.inside.notice(&key, label), false),
                News::Failed { key, .. } if key.reads_processes() => {}
                News::Failed { key, text, .. }
                    if !self
                        .guest
                        .rows
                        .iter()
                        .any(|r| r.vm == key.vm && r.busy_name(self.guest_page()) == key.name) =>
                {
                    self.say(text, true);
                    if let Some(m) = &mut self.message {
                        m.guest = Some(key.vm);
                    }
                }
                _ => {}
            }
        }
        while self.dialog.is_none()
            && let Some((key, plan)) = self.guest.plans.pop_front()
        {
            if self.session.inside.question(&key).is_none() {
                continue;
            }
            self.guest.expanded = false;
            self.show(Dialog::Guest(Box::new(Popup::Plan(key, plan))));
            self.hits.clear();
        }
    }

    fn row_icon(&self, row: &Row) -> Option<crate::identity::Target> {
        use crate::identity::Target;
        if row.name.starts_with('@') {
            return None;
        }
        match self.guest_page()? {
            What::Podbag(Group::Containers) => {
                Some(Target::container(&row.vm, &row.name, &row.image))
            }
            What::Podbag(Group::Networks) => {
                let net = self
                    .session
                    .inside
                    .networks(&row.vm)
                    .known()?
                    .iter()
                    .find(|n| n.name == row.name)?;
                Some(Target::network(&net.id))
            }
            _ => None,
        }
    }

    pub(super) fn guest_icon(&self) -> Option<crate::identity::Target> {
        self.row_icon(self.guest.rows.get(self.guest.at)?)
    }

    pub(super) fn toggle_podbag_guide(&mut self, row: Option<usize>) {
        let target = self.guest.rows.get(row.unwrap_or(self.guest.at));
        let vm = target
            .filter(|r| !r.vm.is_empty() && r.name != "@off")
            .map(|r| r.vm.clone())
            .or_else(|| self.guest_filter().map(str::to_owned))
            .or_else(|| {
                self.guest
                    .rows
                    .iter()
                    .skip(self.guest.offset)
                    .find(|r| r.name == "@vm")
                    .map(|r| r.vm.clone())
            });
        if self.guest.about.is_some() && (row.is_none() || self.guest.about == vm) {
            self.guest.about = None;
        } else {
            self.guest.about = vm;
        }
        self.scene = None;
    }

    pub(super) fn guest_key(&mut self, key: KeyCode) -> Option<Effect> {
        let what = self.guest_page()?;
        if matches!(what, What::Podbag(_))
            && let Some((_, foot)) = self.container_kernel_foot()
            && self.kernel_answer(key, &foot)
        {
            return Some(Effect::Redraw);
        }
        let manage = self.nav.page() != &Page::Sandbox;
        if let Some((lines, top)) = &mut self.guest.report {
            match key {
                Esc => self.guest.report = None,
                Char('c') => return Some(Effect::CopyOutput(lines.join("\n"))),
                Up | PageUp => *top = top.saturating_sub(if key == Up { 1 } else { 10 }),
                Down | PageDown => *top += if key == Down { 1 } else { 10 },
                Home => *top = 0,
                _ => return None,
            }
            return Some(Effect::Redraw);
        }
        let rows = &self.guest.rows;
        match key {
            Char('1'..='6') if manage => {
                let Char(c) = key else { return None };
                let at = c as usize - '1' as usize;
                match what {
                    What::Podbag(_) => self.nav.containers(*TABS.get(at)?),
                    What::Apps(_) => self.nav.apps(*SHELVES.get(at)?),
                }
            }
            Char('f') if manage => self.choose_guest(false),
            Char('v') if manage => self.choose_pictures(),
            Char('q') => return Some(self.quit()),
            Char('?') => self.show(Dialog::Help),
            Char('a') => self.choose_guest(true),
            Char('x') if self.secret_visible() => self.guest.secret = None,
            Char('C') if self.secret_visible() => self.guest.out.push_back(Out::CopySecret),
            Esc if self.session.inside.cancel_package_check() => {}
            Esc if what == What::Apps(Shelf::Add) && self.guest.search.is_some() => {
                self.guest.search = None
            }
            Esc => self.focus_sidebar(),
            Up | Down | Home | End | PageUp | PageDown => {
                let choices: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| !r.actions.is_empty())
                    .map(|(i, _)| i)
                    .collect();
                let n = choices
                    .iter()
                    .position(|i| *i == self.guest.at)
                    .unwrap_or_default();
                self.guest.at = *choices.get(super::commands::moved(key, n, choices.len()))?;
                self.guest.detail = rows[self.guest.at]
                    .actions
                    .iter()
                    .any(|(_, a)| *a == Do::Logs)
                    .then_some(Do::Logs);
            }
            Char('s' | 't') if !manage => {
                return self.sandbox_key(if key == Char('t') { Enter } else { key });
            }
            _ => {
                let row = rows.get(self.guest.at).filter(|r| !r.busy)?;
                let action = match key {
                    Char(' ') if row.name == "@stopped" => Do::OffList,
                    Enter if let Some((_, action)) = row.primary() => *action,
                    Enter | Char(' ' | '.') | Right if !row.actions.is_empty() => {
                        self.show(Dialog::Guest(Box::new(Popup::Menu {
                            vm: row.vm.clone(),
                            name: row.name.clone(),
                            actions: row.actions.clone(),
                            at: 0,
                        })));
                        return Some(Effect::Redraw);
                    }
                    Char('d') => {
                        row.actions
                            .iter()
                            .find(|(_, a)| {
                                matches!(
                                    a,
                                    Do::Remove
                                        | Do::DropImage
                                        | Do::DropVolume
                                        | Do::DropNetwork
                                        | Do::Down
                                        | Do::Uninstall
                                )
                            })?
                            .1
                    }
                    Char('r') => Do::Measure,
                    Char('x') => Do::Dismiss,
                    Char('p') => Do::Processes,
                    Char('o') if row.details_key() => Do::Details,
                    Char('o') => Do::Info,
                    Char('z') => Do::Logs,
                    _ => return None,
                };
                if action == Do::Measure || row.actions.iter().any(|(_, a)| *a == action) {
                    return self.perform(action);
                }
            }
        }
        Some(Effect::Redraw)
    }

    pub(super) fn guest_click(&mut self, at: usize, key: KeyCode) -> Option<Effect> {
        if key == F(6) {
            self.toggle_podbag_guide(Some(at));
            return Some(Effect::Redraw);
        }
        self.guest.at = at;
        self.guest.detail = self
            .guest
            .rows
            .get(at)
            .filter(|r| r.actions.iter().any(|(_, a)| *a == Do::Logs))
            .map(|_| Do::Logs);
        if key != Null {
            return self.guest_key(key);
        }
        Some(Effect::Redraw)
    }

    fn perform(&mut self, action: Do) -> Option<Effect> {
        use Do::*;
        let r = self.guest.rows.get(self.guest.at)?;
        let vm = r.vm.clone();
        let n = r.name.clone();
        let what = self.guest_page();
        let value = r.value.clone();
        let inside = &mut self.session.inside;
        match action {
            TurnOn => self.act(Action::Start(vm)),
            OffList => {
                let expanded = self.guest.rows.iter().any(|r| r.name == "@off");
                self.guest.off = Some(!expanded);
                self.hits.clear();
                self.guest.detail = None;
            }
            Storage | Settings => {
                self.nav.containers(if action == Storage {
                    Group::Images
                } else {
                    Group::Engine
                });
                self.nav.narrow_to(Some(&vm));
            }
            Measure | Retry => inside.refresh(&vm),
            Check => {
                inside.act(&vm, Pod::Check);
            }
            UpdateKernel => {
                let news = self
                    .session
                    .kernel_action(crate::session::kernels::Action::Repair { id: vm });
                self.hear(news);
            }
            NewSandbox => self.new_form(Default::default()),
            CancelCheck => {
                inside.cancel_package_check();
            }
            Dismiss => {
                if let Some((key, _)) = inside.error(&vm, &r.busy_name(what)) {
                    inside.dismiss(&key.clone());
                }
            }
            Details => self.guest.report = Some((r.lines.clone(), 0)),
            AddApps => self.add_to(&vm),
            Open | Address => {
                inside.address(&vm, &n, r.address?, action == Open);
            }
            Terminal => {
                inside.terminal(&vm, &n);
            }
            Logs | Info | Processes => {
                self.guest.detail = Some(action);
                inside.choose(&vm, Some(&n));
                if action == Processes {
                    inside.read_processes(&vm, &n);
                }
            }
            New => self.entry(&vm, Add::New, &value),
            Pull => self.entry(&vm, Add::Pull, &value),
            Volume => self.entry(&vm, Add::Volume, ""),
            Compose => self.entry(&vm, Add::Compose, ""),
            Shell => {
                let sandbox = self.session.vm(&vm)?;
                if self.opening.is_some() {
                    return None;
                }
                self.opening = Some(super::Opening::Sandbox(vm.clone()));
                return Some(Effect::Shell {
                    vm,
                    name: sandbox.name.clone(),
                    folder: None,
                });
            }
            App | Close | Launcher(_) | Install | InstallCard | Uninstall | Upgrade
            | UpgradeAll | PrepareApps | Repair => {
                use apps::Act;
                let act = match action {
                    App => Act::Launch(n),
                    Close => Act::Close(n),
                    Launcher(put) => Act::Launcher { id: n, put },
                    Uninstall => Act::Remove(value),
                    Install => Act::Install(value),
                    InstallCard => Act::Shelf {
                        key: n,
                        language: self.words.lang.tag().into(),
                    },
                    Upgrade => Act::Update(Some(value)),
                    UpgradeAll => Act::Update(None),
                    PrepareApps => Act::PrepareWindows,
                    _ => Act::Repair,
                };
                if matches!(action, App | Close | Launcher(_)) {
                    inside.act(&vm, act);
                } else {
                    inside.package_plan(&vm, act);
                }
                if action == App {
                    self.say(self.words.t(self.system_key()).into(), false);
                }
            }
            _ => {
                let act = match action {
                    Prepare => Pod::Prepare,
                    Update => Pod::Update,
                    Starts(on) => Pod::StartWithSandbox(on),
                    Start => Pod::Start(n),
                    Restart => Pod::Restart(n),
                    Stop => Pod::Stop(n),
                    Remove => Pod::Remove {
                        name: n,
                        data: false,
                    },
                    PullAgain => Pod::Pull(value),
                    DropImage => Pod::RemoveImage(n),
                    Clean => Pod::Clean(podbag::What::Images),
                    DropVolume => Pod::RemoveVolume(n),
                    DropNetwork => Pod::RemoveNetwork(n),
                    StopProject => Pod::StopProject(n),
                    DropData => Pod::RemoveProjectData(n),
                    Up => Pod::Up(podbag::Compose {
                        name: n,
                        file: value,
                    }),
                    Down => Pod::Down(podbag::Compose {
                        name: n,
                        file: value,
                    }),
                    _ => return None,
                };
                inside.act(&vm, act);
            }
        }
        self.guest_news();
        Some(Effect::Redraw)
    }

    fn can_add_to(&self, vm: &crate::host::Vm) -> bool {
        vm.state == VmState::Running
            && self.guest_filter().is_none_or(|id| vm.id == id)
            && (!matches!(self.guest_page(), Some(What::Podbag(_)))
                || !self.session.inside.needs_update(&vm.id))
    }

    fn choose_guest(&mut self, add: bool) {
        let mut ids: Vec<_> = self
            .session
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|vm| !add || self.can_add_to(vm))
            .map(|v| v.id.clone())
            .collect();
        if add && ids.len() == 1 {
            self.add_to(&ids[0]);
            return;
        }
        if !add {
            ids.insert(0, String::new());
        }
        if ids.is_empty() {
            if !self.session.snapshot().is_some_and(|s| {
                s.vms.iter().any(|v| {
                    self.guest_filter().is_none_or(|id| v.id == id)
                        && self.session.inside.needs_update(&v.id)
                })
            }) {
                self.say(self.words.t("guest.off").into(), true);
            }
            return;
        }
        let current = if add {
            self.guest.last.as_deref()
        } else {
            self.guest_filter()
        };
        let at = ids
            .iter()
            .position(|s| Some(s.as_str()) == current)
            .unwrap_or_default();
        self.show(Dialog::Guest(Box::new(Popup::Choose { ids, at, add })));
    }

    fn add_to(&mut self, vm: &str) {
        self.guest.last = Some(vm.to_owned());
        match self.guest_page() {
            Some(What::Apps(Shelf::Add)) => self.entry(vm, Add::Find, ""),
            Some(What::Apps(_)) => {
                self.guest.search = None;
                self.nav.apps(Shelf::Add);
                self.nav.narrow_to(Some(vm));
            }
            Some(What::Podbag(tab)) => match tab {
                Group::Containers => self.entry(vm, Add::New, ""),
                Group::Images => self.entry(vm, Add::Pull, ""),
                Group::Volumes => self.entry(vm, Add::Volume, ""),
                Group::Projects => self.entry(vm, Add::Compose, ""),
                Group::Engine => {
                    self.session.inside.act(vm, Pod::Check);
                    self.guest_news();
                }
                _ => self.session.inside.refresh(vm),
            },
            None => {}
        }
    }

    fn secret_visible(&self) -> bool {
        self.guest_page() == Some(What::Podbag(Group::Containers))
            && self
                .guest
                .secret
                .as_ref()
                .is_some_and(|secret| self.guest_filter().is_none_or(|id| id == secret.vm))
    }

    pub(super) fn copy_secret(&self) -> Option<String> {
        self.guest
            .secret
            .as_ref()
            .map(|c| c.value.expose().to_owned())
    }
}
