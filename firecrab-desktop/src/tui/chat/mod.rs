//! Agent controls share the session and its sandbox selection with the main page.

mod accounts;
mod actions;
mod column;
mod pages;
mod rows;
mod transcript;
mod work;

use super::form::Edit;
use super::input::Hit;
use super::pictures::Picture;
use super::screen::{BOLD, DIM, NORMAL, REVERSE, Screen, Width};
use super::sidebar::{Link, middle};
use super::{Effect, Tui};
use crate::ai::{self, ChatId, Choice, Desk, Head, Item, News, Provider, Shown, What, view};
use crate::guest::access::Access;
use crate::host::{Host, VmState};
use crate::nav::{Page as Place, Section};
use crate::session::inside::Guests;
use crate::words::Words;
use ratatui::crossterm::event::{
    KeyCode::{self, *},
    KeyEvent, KeyModifiers,
};
use ratatui::style::Style;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Page {
    All,
    Scope,
    Accounts,
}

pub(super) const LIST_ICON: &str = "⋮≡";
pub(super) const WORK_KEY: &str = "0";

impl Page {
    pub const ALL: [Self; 3] = [Self::All, Self::Scope, Self::Accounts];
    pub fn sign(self) -> &'static str {
        match self {
            Self::All => "@",
            Self::Scope => "R",
            Self::Accounts => "L",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "ai.all",
            Self::Scope => "ai.scope",
            Self::Accounts => "ai.accounts",
        }
    }
    fn route(self) -> &'static str {
        match self {
            Self::All => "ai/all",
            Self::Scope => "ai/ctl",
            Self::Accounts => "ai/acct",
        }
    }
}

#[derive(Clone)]
pub(super) enum Act {
    Toggle,
    Focus,
    Work,
    New,
    Chats,
    More,
    Back,
    End,
    Full,
    Folder,
    Select(String, ChatId),
    Suggest(&'static str),
    Menu(usize),
    Switch(Page),
    Send,
    Stop,
    Now(usize),
    Remove(usize),
    Resume,
    Model,
    ExpandModels(Provider),
    PickModel(Provider, String, Option<String>),
    Providers,
    Choose(String, ChatId, String, usize),
    Query(usize),
    Code(usize, usize),
    Read(usize, usize),
    CopyCode,
    CloseCode,
    Tab(usize),
    Step(String),
    Earlier(usize),
    Live,
    OffList(Provider, bool),
    OffRow(Provider, String),
    Source,
    Row(usize),
    RowMenu(usize),
    Inspect(String, ChatId),
    Presets,
    Preset(ai::Preset),
    Rules(ai::Reach),
    Rule(ai::Reach, ai::Rule),
    Sandbox(String),
    Sandboxes,
    Account(String, Provider, Account),
    LoginCopy(bool),
    StopAll,
    ConfirmStop,
    RemoveScreen(String),
    ConfirmRemoveScreen(String),
    Retry(view::Help),
}

#[derive(Clone, Copy)]
pub(super) enum Account {
    Retry,
    RefreshModels,
    Details,
    Another,
    Key,
    CopyCode,
    Login,
    Ready,
    Logout,
    ConfirmLogout,
    Install,
    Prepare,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Discover,
    Install,
    Login,
}

struct Draft {
    edit: Edit,
    provider: Provider,
    folder: Edit,
    model: Option<String>,
    effort: Option<String>,
    turn_on: bool,
    wait: Option<Wait>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            edit: Edit::default(),
            provider: Provider::Claude,
            folder: Edit::new("/root".into()),
            model: None,
            effort: None,
            turn_on: false,
            wait: None,
        }
    }
}

#[derive(Default)]
struct Column {
    id: Option<ChatId>,
    open: bool,
    draft: Draft,
    new_draft: Option<Draft>,
    history: transcript::History,
}
struct Code {
    text: String,
    at: usize,
}
struct Menu {
    groups: Vec<(usize, String)>,
    search: Option<String>,
    source: bool,
    title: String,
    entries: Vec<(String, Act)>,
    at: usize,
}
pub(super) struct Gate {
    vm: String,
    chat: ChatId,
    ask: String,
    since: Instant,
    pub(super) visible: bool,
    offset: usize,
    answers: Vec<Vec<String>>,
    index: usize,
    edit: Edit,
    typing: bool,
    full: bool,
}
struct Login {
    vm: String,
    provider: Provider,
    url: String,
    code: Option<String>,
}

struct Service {
    guests: Arc<Guests>,
    access: Option<Arc<Access>>,
}

#[derive(Default)]
pub(super) struct State {
    service: Option<Service>,
    columns: HashMap<String, Column>,
    focus: bool,
    alone: bool,
    folder: bool,
    pub(super) gate: Option<Gate>,
    menu: Option<Menu>,
    code: Option<Code>,
    unavailable: Option<&'static str>,
    work: Option<String>,
    tab: Option<usize>,
    step: Option<String>,
    scroll: usize,
    page_at: usize,
    actions: Vec<rows::Action>,
    origin: Option<(crate::nav::Nav, bool, bool)>,
    login: Option<Login>,
    credential: Option<accounts::Field>,
    providers: bool,
    provider_find: Option<String>,
    account_details: Option<(String, Provider)>,
    setup: HashMap<(String, Provider), accounts::Progress>,
    off: HashMap<Provider, bool>,
    pub(super) animate: Option<Instant>,
    update: Option<Instant>,
    pub(super) terminal: Option<(String, String)>,
    pub(super) private_copy: Option<String>,
    pub(super) signing_in: Option<String>,
}

impl State {
    pub(super) fn attach(
        session: &mut crate::session::Session,
        store: &crate::settings::Store,
        host: &dyn Host,
        w: Words,
    ) -> Self {
        let guests = host.guests();
        if host.sample_data() {
            session.attach_ai(crate::mock::Mock::chats(w));
        } else if guests.sample_podbag().is_some() {
            session.attach_ai(Desk::sample(w == Words::KO));
        } else {
            let access = guests.access();
            return Self::desktop(session, store, Service { guests, access });
        }
        Self::default()
    }

    fn desktop(
        session: &mut crate::session::Session,
        store: &crate::settings::Store,
        service: Service,
    ) -> Self {
        let unavailable =
            match session.desktop_ai(store.clone(), "terminal", service.access.clone()) {
                Ok(()) => None,
                Err(crate::guest::Lack::Elsewhere) => Some("guest.elsewhere"),
                Err(_) => Some("ai.offline"),
            };
        Self {
            service: Some(service),
            unavailable,
            ..Default::default()
        }
    }

    pub(super) fn current(&self, vm: &str) -> Option<&ChatId> {
        self.columns.get(vm)?.id.as_ref()
    }

    pub(super) fn in_panel(&self) -> bool {
        self.menu.is_some() || self.code.is_some()
    }

    pub(super) fn leave_work(&mut self) {
        self.work = None;
        self.step = None;
        self.tab = None;
        self.scroll = 0;
        self.focus = false;
    }

    pub(super) fn forget(&mut self, vm: &str) {
        self.columns.remove(vm);
        self.disconnect(vm);
    }

    pub(super) fn disconnect(&mut self, vm: &str) {
        if self.work.as_deref() == Some(vm) {
            self.leave_work();
        }
        if self.gate.as_ref().is_some_and(|g| g.vm == vm) {
            self.gate = None;
        }
        if self.login.as_ref().is_some_and(|l| l.vm == vm) {
            self.login = None;
        }
        self.setup.retain(|(v, _), _| v != vm);
        self.menu = None;
    }
}

fn ink(s: &Screen<'_>, tone: view::Tone) -> Style {
    match tone {
        view::Tone::Now => s.colors.agent(),
        view::Tone::Warn => s.colors.attention(),
        view::Tone::Good => s.colors.distro(crate::distro::Logo::Rocky),
        view::Tone::Bad => s.colors.error(),
        view::Tone::Quiet => DIM,
        view::Tone::Plain => NORMAL,
    }
}

fn button(s: &mut Screen<'_>, x: usize, y: usize, name: &str, style: Style, action: Act) -> usize {
    let end = s.put(x, y, name, style);
    if x < end {
        s.hit(x, y, end, Hit::Chat(action));
    }
    end + 2
}

impl Tui {
    fn chat_vm(&self) -> Option<&str> {
        self.session.chosen().map(|v| v.id.as_str())
    }

    fn head(&self) -> Option<&Head> {
        let vm = self.chat_vm()?;
        let heads = self.session.ai.as_ref()?.chats(vm);
        if let Some(c) = self.chat.columns.get(vm) {
            heads.iter().find(|h| Some(&h.chat) == c.id.as_ref())
        } else {
            heads.first()
        }
    }

    fn conversation(&self) -> Option<(&Head, &Shown)> {
        let head = self.head()?;
        Some((head, self.session.ai.as_ref()?.shown(&head.chat)?))
    }

    pub(super) fn has_chat(&self) -> bool {
        self.chat_vm().is_some_and(|vm| {
            self.session
                .ai
                .as_ref()
                .is_some_and(|d| !d.chats(vm).is_empty())
        })
    }

    pub(super) fn chat_open(&self) -> bool {
        self.nav.page() == &Place::Sandbox
            && !self.cmd.active
            && self
                .chat_vm()
                .is_some_and(|vm| self.chat.columns.get(vm).is_some_and(|c| c.open))
    }

    pub(super) fn work_open(&self) -> bool {
        self.nav.page() == &Place::Sandbox
            && self.chat.work.is_some()
            && self.chat.work.as_deref() == self.chat_vm()
            && self.head().is_some()
    }

    pub(super) fn finding_provider(&self) -> bool {
        self.ai_page() == Some(Page::Accounts) && self.chat.provider_find.is_some()
    }

    pub(super) fn ai_page(&self) -> Option<Page> {
        let Place::Manage(key) = self.nav.page() else {
            return None;
        };
        Page::ALL.into_iter().find(|p| p.route() == key)
    }

    pub(super) fn chat_width(&mut self, columns: usize, width: usize) -> usize {
        self.chat.alone = columns < 120;
        if !self.chat_open() {
            return 0;
        }
        if self.chat.alone {
            self.chat.focus = true;
            width
        } else {
            40
        }
    }

    pub(super) fn chat_input(&self) -> bool {
        self.dialog.is_none()
            && self.hints.guide().is_none()
            && self.bar.focus.is_none()
            && (self.chat.credential.is_some()
                || self.chat.menu.is_some()
                || self.chat_open() && (self.chat.focus || self.chat.alone))
    }

    fn service_changed(&mut self) -> bool {
        let Some(old) = &self.chat.service else {
            return false;
        };
        let access = old.guests.access();
        if match (&old.access, &access) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        } {
            return false;
        }
        let service = Service {
            guests: old.guests.clone(),
            access,
        };
        let reopen = self.chat_open();
        self.chat = State::desktop(&mut self.session, &self.hints.store(), service);
        if reopen && let Some(vm) = self.session.chosen() {
            self.chat.columns.entry(vm.id.clone()).or_default().open = true;
            self.chat.focus = true;
        }
        true
    }

    pub(super) fn chat_tick(&mut self, now: Instant) -> bool {
        if self.chat.update.is_some_and(|at| at == now) {
            return false;
        }
        self.chat.update = Some(now);
        let switched = self.service_changed();
        let (dirty, news) = self.session.ai_frame(now);
        let changed = switched || dirty || !news.is_empty();
        self.hear(news);
        if changed {
            self.continue_setup();
            self.hits.clear();
        }
        changed || self.chat.animate.is_some_and(|t| now >= t)
    }

    pub(super) fn open_chat(&mut self, vm: &str, id: Option<ChatId>) {
        if self.session.vm(vm).is_none() {
            return;
        }
        self.open_link(Link::Sandbox(vm.into()));
        self.chat.code = None;
        self.chat.leave_work();
        let column = self.chat.columns.entry(vm.into()).or_default();
        if column.id != id || id.is_none() && column.draft.edit.text.is_empty() {
            column.history = Default::default();
            if column.id.is_none()
                && id.is_some()
                && (column.open || !column.draft.edit.text.is_empty())
            {
                column.new_draft = Some(std::mem::take(&mut column.draft));
            }
            column.draft = Draft::default();
            if id.is_none()
                && let Some(saved) = column.new_draft.take()
            {
                column.draft = saved;
            } else if id.is_none()
                && let Some(last) = self
                    .session
                    .ai
                    .as_ref()
                    .and_then(|desk| desk.chats(vm).first())
            {
                column.draft.provider = last.provider;
                column.draft.model.clone_from(&last.model);
                column.draft.effort.clone_from(&last.effort);
            }
            self.chat.gate = None;
        }
        column.open = true;
        column.id = id.clone();
        self.chat.focus = true;
        self.chat.folder = false;
        if let Some(desk) = &mut self.session.ai
            && let Some(id) = id
        {
            let news = desk.open(vm, &id);
            self.ai_news(news);
        }
    }

    pub(super) fn toggle_chat(&mut self) {
        let Some(vm) = self.chat_vm().map(str::to_owned) else {
            return;
        };
        self.chat.menu = None;
        self.chat.code = None;
        if self.chat_open() {
            if let Some(c) = self.chat.columns.get_mut(&vm) {
                c.open = false;
            }
            self.chat.focus = false;
            self.chat.gate = None;
            self.chat.folder = false;
        } else if self.chat.columns.contains_key(&vm) {
            self.open_link(Link::Sandbox(vm.clone()));
            self.chat.columns.entry(vm).or_default().open = true;
            self.chat.focus = true;
        } else {
            let id = self.head().map(|h| h.chat.clone());
            self.open_chat(&vm, id);
        }
    }

    pub(super) fn chat_links(&self, vm: &str, links: &mut Vec<Link>) {
        let Some(desk) = self.session.ai.as_ref() else {
            return;
        };
        let heads = desk.chats(vm);
        let open = if (self.chat_open() || self.work_open()) && self.chat_vm() == Some(vm) {
            self.chat.current(vm)
        } else {
            None
        };
        let shown = crate::session::sidebar_chats(heads, open);
        let other = heads.len() - shown.len();
        links.extend(
            shown
                .into_iter()
                .map(|h| Link::Chat(vm.into(), h.chat.clone())),
        );
        if other > 0 {
            links.push(Link::More(vm.into(), format!("+{other}")));
        }
    }

    pub(super) fn chat_link(
        &self,
        s: &mut Screen<'_>,
        vm: &str,
        id: &ChatId,
        y: usize,
        style: Style,
    ) {
        let Some(desk) = &self.session.ai else {
            return;
        };
        let Some(head) = desk.chats(vm).iter().find(|h| h.chat == *id) else {
            return;
        };
        let row = view::row(head, desk.shown(id), self.words);
        let picture = Picture::provider(head.provider, self.pictures.light, style == REVERSE);
        if !picture.is_some_and(|pic| s.picture(2, y, pic)) {
            let sign = if head.provider == Provider::Claude {
                "✳"
            } else {
                "◇"
            };
            s.put(3, y, sign, style);
        }
        let room = self.bar.width.saturating_sub(9);
        s.put(5, y, &crate::cells::shorten(&row.title, room), style);
        let (sign, mark) = match view::activity(head, desk.shown(id)) {
            view::Tone::Now => ("◌", DIM),
            view::Tone::Warn => ("●", s.colors.attention()),
            view::Tone::Bad => ("●", s.colors.error()),
            _ => return,
        };
        s.put(self.bar.width - 3, y, sign, mark.patch(style));
    }

    pub(super) fn ai_news(&mut self, news: Vec<News>) {
        for item in news {
            self.chat_news(item);
        }
    }

    pub(super) fn chat_news(&mut self, item: News) {
        match item {
            News::Problem(key) => self.say(self.words.t(key).into(), true),
            News::Program(text) => self.say(view::detail(&text), true),
            News::Login {
                vm,
                provider,
                url,
                code,
            } => {
                if self.ai_page() == Some(Page::Accounts)
                    && let Some(i) = self.chat.actions.iter().position(
                        |row| matches!(&row.run,Act::Account(v,p,_) if *v==vm && *p==provider),
                    )
                {
                    self.chat.page_at = i;
                }
                if provider.entry().sign_in == ai::SignIn::Paste
                    && self.ai_page() == Some(Page::Accounts)
                    && self.chat.credential.is_none()
                {
                    self.account(&vm, provider, Account::Key);
                }
                self.chat.login = Some(Login {
                    vm,
                    provider,
                    url,
                    code,
                })
            }
            News::LoginFailed {
                vm,
                provider,
                reason,
            } => {
                self.cancel_wait(&vm, provider);
                self.clear_login(&vm, provider);
                let text = match reason.as_str() {
                    "" => self.words.t("ai.login.failed").into(),
                    "ai.login.timeout" => self.words.t("ai.login.timeout").into(),
                    "ai.forwarding" => self.words.t("ai.forwarding").into(),
                    _ => view::detail(&reason),
                };
                self.say(text, true);
            }
            News::LoginStopped { vm, provider } => {
                self.cancel_wait(&vm, provider);
                self.clear_login(&vm, provider);
            }
            News::LoggedIn { vm, provider } => self.clear_login(&vm, provider),
            News::Terminal { vm, command, .. } => self.login_terminal(vm, command),
            News::Prepared { vm, provider, step } => {
                if step.state == ai::StepState::Running {
                    self.chat.setup.insert(
                        (vm, provider),
                        accounts::Progress::new(step, self.chat.update.unwrap_or(self.now)),
                    );
                } else if step.state != ai::StepState::Done
                    || !matches!(step.id.as_str(), "check" | "download")
                {
                    if step.state != ai::StepState::Done {
                        self.cancel_wait(&vm, provider);
                    }
                    self.chat.setup.remove(&(vm, provider));
                }
            }
            News::AiNeedsOn { vm } => {
                if let Some(c) = self.chat.columns.get_mut(&vm) {
                    c.draft.turn_on = false;
                }
            }
            News::AiEnded { vm, how, .. } if self.covered => {
                let name = self.session.vm(&vm).map_or(vm.as_str(), |v| &v.name);
                let key = if how == ai::EndOf::Done {
                    "ai.notice.done"
                } else {
                    "ai.notice.stop"
                };
                self.say(self.words.fill(key, &[("vm", name)]), false);
            }
            News::AiAsks { .. } | News::AiEnded { .. } | News::AiRights { .. } => {}
        }
    }

    fn cancel_wait(&mut self, vm: &str, provider: Provider) {
        if let Some(c) = self.chat.columns.get_mut(vm)
            && c.draft.provider == provider
        {
            c.draft.wait = None;
        }
    }

    fn clear_login(&mut self, vm: &str, provider: Provider) {
        self.chat.setup.remove(&(vm.to_owned(), provider));
        if self
            .chat
            .login
            .as_ref()
            .is_some_and(|l| l.vm == vm && l.provider == provider)
        {
            self.chat.login = None;
        }
    }
}

#[cfg(test)]
mod tests;
