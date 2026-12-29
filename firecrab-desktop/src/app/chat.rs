//! Sandbox chats keep their drafts and reading positions when another page opens.

use super::*;
use crate::ai::{self, ChatId, Desk, Head, Provider, Shown, view};
use crate::look::grid::Caption;
use podbag_ui::Color;
use std::collections::HashMap;
use std::time::Instant;

const EDGE: f32 = 16.;

pub(super) mod choices;
mod compose;
mod detail;
mod history;
pub(super) mod question;
#[cfg(test)]
mod tests;

pub(super) use question::Questions;
pub(super) const WIDTH: f32 = crate::nav::CHAT_MIN as f32;

#[derive(Default)]
pub(super) struct Chats {
    pub screen: live::Screen,
    pub covered: bool,
    pub repair: Option<crate::session::inside::Key>,
    pub rooms: HashMap<String, Room>,
    pub access: Option<Arc<crate::guest::access::Access>>,
    pub pages: ai_pages::Pages,
    pub lack: Option<crate::guest::Lack>,
    pub questions: Questions,
    pub setup: HashMap<(String, Provider), Setup>,
    pub stop_all: Option<Vec<ChatId>>,
    drafts: HashMap<(String, Option<ChatId>), compose::Draft>,
    history: HashMap<ChatId, history::History>,
    list: ScrollState,
    focus: bool,
    drag: Option<(f32, u16, u16)>,
}

pub(super) enum Setup {
    Installing(Vec<ai::Step>),
    Login(String, Option<String>),
    Failed(String),
}

#[derive(Default)]
pub(super) struct Room {
    pub open: bool,
    pub work: bool,
    pub selected: Option<ChatId>,
    pub watch: Option<(ChatId, Option<usize>)>,
    pub list: bool,
    new: bool,
}

pub(super) fn coral(dark: bool) -> Color {
    rgb(if dark { 0xff5b48 } else { 0xde2f1c })
}

pub(super) fn tone(ui: &Ui, dark: bool, tone: view::Tone) -> Color {
    match tone {
        view::Tone::Plain => ui.theme.ink,
        view::Tone::Now => coral(dark),
        view::Tone::Warn => ui.theme.amber,
        view::Tone::Good => rgb(if dark { 0x4cc27c } else { 0x247f4f }),
        view::Tone::Bad => ui.theme.danger_bg,
        view::Tone::Quiet => ui.theme.muted,
    }
}

pub(super) fn mark(ui: &mut Ui, r: Rect, provider: Provider, dark: bool) {
    model_mark(ui, r.center(16., 16.), provider, "", dark, ui.theme.ink);
}

fn model_mark(ui: &mut Ui, r: Rect, provider: Provider, name: &str, dark: bool, ink: Color) {
    Icon::model(provider, name).paint(ui.p, r, dark, ink);
}

pub(super) fn right(
    ui: &mut Ui,
    row: &mut Rect,
    id: Id,
    text: &str,
    kind: Kind,
    enabled: bool,
) -> bool {
    let w = look::button_width(ui, text);
    let at = row.cut_right(w).center_v(28.);
    row.cut_right(5.);
    look::button(ui, id, at, text, kind, enabled)
}

fn entry(
    ui: &mut Ui,
    mut r: Rect,
    head: &Head,
    shown: Option<&Shown>,
    w: Words,
    dark: bool,
    lit: bool,
) -> bool {
    let row = view::row(head, shown, w);
    let id = Id::of(("conversation", &head.chat));
    let at = r;
    sidebar::highlight(ui, id, r, lit, dark);
    r = r.pad(8., 0.);
    mark(ui, r.cut_left(19.), head.provider, dark);
    r.cut_left(5.);
    if r.h <= 30. {
        let mark = r.cut_right(18.);
        let style = ui
            .style()
            .with_size(12.)
            .weight(if lit { 500 } else { 400 });
        let name = cut(ui, &row.title, r.w, style);
        ui.caption(r, &name, style, ui.theme.ink);
        match view::activity(head, shown) {
            view::Tone::Now => work::spinner(ui, mark),
            view::Tone::Warn => ui.p.rounded(mark.center(7., 7.), 3.5, ui.theme.amber),
            view::Tone::Bad => ui.p.rounded(mark.center(7., 7.), 3.5, ui.theme.red),
            _ => {}
        }
        if name == row.title {
            return sidebar::press(ui, id, at);
        }
        let mut tip = row.title;
        if !row.line.is_empty() {
            tip.push_str(" · ");
            tip.push_str(&row.line);
        }
        return sidebar::hit(ui, id, at, &tip);
    }
    let mut text = r.center_v(35.);
    let style = ui.style().with_size(12.5).weight(500);
    let name = cut(ui, &row.title, text.w, style);
    ui.label(text.cut_top(18.), &name, style, ui.theme.ink);
    ui.label(
        text,
        &row.line,
        ui.style().with_size(11.5),
        tone(ui, dark, row.tone),
    );
    sidebar::hit(ui, id, r.pad(-8., 0.), &view::detail(&head.title))
}

impl Chats {
    /// The person types in a chat: its field or the screen of the sandbox has the keys.
    pub(super) fn typing(&self, ui: &Ui) -> bool {
        self.screen.focused(ui) || self.drafts.values().any(|d| d.has_keys(ui))
    }
}

impl Desktop {
    pub(super) fn chat_service(&mut self) {
        let Some(guests) = &self.local else {
            return;
        };
        let access = guests.access();
        match (&access, &self.chats.access) {
            (None, None) => return,
            (Some(next), Some(old)) if Arc::ptr_eq(next, old) => return,
            _ => (),
        }
        // Sandbox ids can be reused at a different service.
        if let Some(desk) = self.session.ai.as_mut() {
            self.chats.screen.disconnect(desk);
        }
        if matches!(
            self.dialog,
            Some(Dialog::InstallAgent { .. } | Dialog::RemoveScreen(..))
        ) {
            self.dialog = None;
        }
        self.chats = Chats::default();
        self.guest.secrets.clear();
        self.chats.access = access;
        self.chats.lack = self
            .session
            .desktop_ai(self.hints.store(), "window", self.chats.access.clone())
            .err();
    }

    pub fn advance_chats(&mut self, now: Instant) -> bool {
        let (draw, news) = self.session.ai_frame(now);
        let paste_done = self.chats.screen.advance(now);
        if !news.is_empty() {
            self.hear(news);
        }
        if draw {
            self.show_tray();
        }
        draw || paste_done
    }

    pub(super) fn tell(&mut self, action: impl FnOnce(&mut Desk) -> Vec<ai::News>) {
        if let Some(d) = &mut self.session.ai {
            for event in action(d) {
                self.chat_news(event);
            }
            self.show_tray();
        }
    }

    pub(super) fn chat_news(&mut self, event: ai::News) {
        use ai::News::*;
        match event {
            AiNeedsOn { vm } => self.act(Action::Start(vm)),
            AiRights { .. } => (),
            Problem(key) => self.messages.push(self.words.t(key).into(), true),
            Program(text) => self.messages.push(text, true),
            AiAsks { vm, .. } => self.chat_notice(&vm, "ai.notice.ask"),
            AiEnded { vm, how, .. } => {
                self.chat_notice(
                    &vm,
                    if how == ai::EndOf::Done {
                        "ai.notice.done"
                    } else {
                        "ai.notice.stop"
                    },
                );
            }
            Login {
                vm,
                provider,
                url,
                code,
            } => {
                self.chats
                    .setup
                    .insert((vm, provider), Setup::Login(url, code));
            }
            LoginFailed {
                vm,
                provider,
                reason,
            } => {
                self.chats
                    .setup
                    .insert((vm, provider), Setup::Failed(reason));
            }
            LoginStopped { vm, provider } => {
                self.chats.setup.remove(&(vm, provider));
            }
            LoggedIn { vm, provider } => {
                self.signed_in(&vm, provider);
                self.chats.setup.remove(&(vm, provider));
            }
            Prepared { vm, provider, step } => {
                if matches!(step.what, ai::What::Setup(ai::SetupPhase::Install))
                    && step.state == ai::StepState::Done
                {
                    self.chats.setup.remove(&(vm, provider));
                    return;
                }
                let state = self
                    .chats
                    .setup
                    .entry((vm, provider))
                    .or_insert_with(|| Setup::Installing(Vec::new()));
                if let Setup::Installing(steps) = state {
                    steps.retain(|s| s.id != step.id);
                    steps.push(step);
                }
            }
            Terminal {
                vm,
                provider,
                command,
            } => {
                if !self.sign_in(&vm, provider)
                    && let menu::Opener::Background(open) = &self.open
                    && let Some(vm) = self.session.vm(&vm)
                {
                    let _ = open.send(menu::Open::Login(vm.into(), command, self.words));
                }
            }
        }
    }

    fn chat_notice(&mut self, vm: &str, key: Text) {
        #[cfg(target_os = "macos")]
        if !self.hidden
            && matches!(self.open, menu::Opener::Background(_))
            && let Some(main) = objc2::MainThreadMarker::new()
            && objc2_app_kit::NSApplication::sharedApplication(main).isActive()
        {
            return;
        }
        if let Some(vm) = self.session.vm(vm)
            && let menu::Opener::Background(open) = &self.open
        {
            let text = self.words.fill(key, &[("vm", &vm.short_name())]);
            let _ = open.send(menu::Open::Notice(text, self.hidden));
        }
    }

    pub(super) fn chat_open(&self) -> bool {
        self.nav.page() == &Page::Sandbox
            && self
                .session
                .chosen()
                .and_then(|v| self.chats.rooms.get(&v.id))
                .is_some_and(|r| r.open)
    }

    pub(super) fn chat_container(&self, vm: &str) -> bool {
        if self.chat_open()
            && let Some(h) = self.selected_chat(vm)
            && let Some(history) = self.chats.history.get(&h.chat)
            && let Some(shown) = self
                .session
                .ai
                .as_ref()
                .and_then(|desk| desk.shown(&h.chat))
        {
            history.container(&shown.items)
        } else {
            false
        }
    }

    pub(super) fn selected_chat(&self, vm: &str) -> Option<&Head> {
        let heads = self.session.ai.as_ref()?.chats(vm);
        self.chats
            .rooms
            .get(vm)
            .and_then(|r| r.selected.as_ref())
            .and_then(|id| heads.iter().find(|h| h.chat == *id))
            .or_else(|| heads.first())
    }

    pub(super) fn show_step(&mut self, h: &Head, step: &str) {
        let Some(items) = self
            .session
            .ai
            .as_ref()
            .and_then(|d| d.shown(&h.chat))
            .map(|s| &s.items)
        else {
            return;
        };
        if let Some(i) = items
            .iter()
            .rposition(|item| matches!(item,ai::Item::Step(s) if s.id==step))
        {
            if let ai::Item::Step(s) = &items[i]
                && let ai::What::Screen(act) = &s.what
            {
                self.chats.screen.show_picture(&h.vm, act.window());
                self.show_work(&h.vm);
            } else {
                self.chats
                    .history
                    .entry(h.chat.clone())
                    .or_default()
                    .show(i);
            }
        }
    }

    pub(super) fn toggle_chat(&mut self, ui: &mut Ui) {
        let Some(vm) = self.session.chosen().map(|v| v.id.clone()) else {
            return;
        };
        if self.chat_open() {
            self.chats.rooms.entry(vm).or_default().open = false;
            self.chats.focus = false;
            ui.focus(None);
            ui.open_popup(None);
            ui.repaint();
        } else {
            let id = self.selected_chat(&vm).map(|h| h.chat.clone());
            let new = self.chats.rooms.get(&vm).is_some_and(|r| r.new);
            self.open_chat(ui, &vm, if new { None } else { id });
        }
    }

    pub(super) fn open_chat(&mut self, ui: &mut Ui, vm: &str, id: Option<ChatId>) {
        self.choose(vm.into());
        let room = self.chats.rooms.entry(vm.into()).or_default();
        room.open = true;
        room.list = false;
        room.new = id.is_none();
        room.watch = None;
        if let Some(id) = id {
            room.watch = Some((
                id.clone(),
                self.session
                    .ai
                    .as_ref()
                    .and_then(|d| d.shown(&id))
                    .map(|s| s.items.len()),
            ));
            room.selected = Some(id.clone());
            self.tell(|desk| desk.open(vm, &id));
        }
        self.chats.focus = true;
        ui.open_popup(None);
        ui.focus(None);
        ui.repaint();
    }

    pub(super) fn sidebar_chats(
        &self,
        ui: &mut Ui,
        list: &mut Rect,
        vm: &Vm,
    ) -> Option<Option<ChatId>> {
        let desk = self.session.ai.as_ref()?;
        let heads = desk.chats(&vm.id);
        let open = if self.is_chosen(vm) && (self.chat_open() || self.work_open()) {
            self.selected_chat(&vm.id).map(|h| &h.chat)
        } else {
            None
        };
        let shown = crate::session::sidebar_chats(heads, open);
        let dark = self.dark(ui);
        for head in &shown {
            let at = list.with_h(28.).inset(29., 0., 10., 0.);
            list.y += 29.;
            if entry(
                ui,
                at,
                head,
                desk.shown(&head.chat),
                self.words,
                dark,
                Some(&head.chat) == open,
            ) {
                return Some(Some(head.chat.clone()));
            }
        }
        let other = heads.len() - shown.len();
        if other > 0 {
            let at = list.with_h(26.).inset(29., 0., 10., 0.);
            list.y += 27.;
            let id = Id::of(("more-chats", &vm.id));
            let tip = self
                .words
                .fill("sidebar.chats", &[("count", &other.to_string())]);
            sidebar::highlight(ui, id, at, false, dark);
            ui.caption(
                at.inset(32., 0., 0., 0.),
                &format!("+{other}"),
                ui.style().with_size(12.),
                ui.theme.muted,
            );
            if sidebar::hit(ui, id, at, &tip) {
                return Some(None);
            }
        }
        None
    }

    pub(super) fn with_chat(&mut self, ui: &mut Ui, mut r: Rect) {
        let vm = self.session.chosen().cloned();
        if let Some(vm) = &vm
            && let Some(room) = self.chats.rooms.get_mut(&vm.id)
            && let Some((id, first)) = &mut room.watch
            && let Some(shown) = self.session.ai.as_ref().and_then(|d| d.shown(id))
        {
            // Loading an old transcript must not replay its screen actions.
            let start = *first.get_or_insert(shown.items.len());
            if shown.items.iter().skip(start).any(
                |item| matches!(item, ai::Item::Step(s) if matches!(s.what, ai::What::Screen(_))),
            ) {
                room.work = true;
                room.watch = None;
            } else {
                *first = Some(shown.items.len());
            }
        }
        let overlay = r.w < WIDTH + crate::nav::PAGE_MIN;
        if self.chat_open()
            && self.dialog.is_none()
            && !self.quitting
            && !self.chats.screen.focused(ui)
            && !self.chats.screen.editing(ui)
            && !self.terminal_keys(ui)
            && ui.key_pressed(NamedKey::Escape).is_some()
        {
            if let Some(room) = vm.as_ref().and_then(|v| self.chats.rooms.get_mut(&v.id))
                && room.list
            {
                room.list = false;
                ui.repaint();
            } else {
                self.toggle_chat(ui);
            }
        }
        let Some(vm) = vm.filter(|_| self.chat_open()) else {
            self.paint_page(ui, r);
            self.chat_banner(ui, r, None);
            return;
        };
        let new = self
            .chats
            .rooms
            .get(&vm.id)
            .is_some_and(|room| room.new && !room.list);
        if new {
            self.new_chat(ui, r, &vm);
            self.chat_banner(ui, r, None);
            return;
        }
        let current = self.selected_chat(&vm.id).map(|h| h.chat.clone());
        if overlay {
            self.chats.covered = true;
            self.paint_page(ui, r);
            ui.on_layer(layer::POPUP, |ui| {
                let shade = Id::of("chat-shade");
                ui.p.fill(r, rgb(0x17160f).with_alpha(0.27));
                ui.p.hitbox(r, shade, CursorIcon::Default);
                if ui.clicked(shade) {
                    self.toggle_chat(ui);
                }
                self.chat_column(ui, r.cut_right(WIDTH), &vm);
            });
            self.chats.covered = false;
        } else {
            let width = self.chat_width(ui, r);
            self.chat_column(ui, r.cut_right(width), &vm);
            self.paint_page(ui, r);
            self.chat_banner(ui, r, current.as_ref());
            let id = Id::of("chat-handle");
            let zone = Rect::new(r.x + r.w - 4., r.y, 8., r.h);
            ui.focusable(id, FocusKind::Group, zone.pad(3., 3.), 1.);
            ui.tooltip(id, zone, self.words.t("ai.chat.handle"));
            ui.on_layer(layer::POPUP, |ui| {
                ui.p.hitbox(zone, id, CursorIcon::ColResize);
                if self.chats.drag.is_some() || ui.hovered(id) {
                    ui.p.fill(
                        zone.pad(3., 0.),
                        if self.chats.drag.is_some() {
                            ui.theme.ink
                        } else {
                            look::raised(self.dark(ui)).line
                        },
                    );
                }
            });
        }
    }

    fn chat_width(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        use crate::nav::{CHAT_MAX, CHAT_MIN, PAGE_MIN, STEP};
        let id = Id::of("chat-handle");
        let max = ((r.w - PAGE_MIN) as u16).clamp(CHAT_MIN, CHAT_MAX);
        let before = self.preferences.chat_width;
        let shown = before.min(max);
        let mut next = before;
        let mut save = false;
        if let Some(press) = ui.pressed(id) {
            ui.focus(Some(id));
            if press.clicks == 2 {
                next = CHAT_MIN;
                self.chats.drag = None;
            } else {
                self.chats.drag = Some((press.pos.x, shown, before));
            }
        }
        if let Some((start, width, original)) = self.chats.drag {
            if (ui.is_active(id) || ui.released(id))
                && let Some(p) = ui.pointer()
                && ((p.x - start).abs() >= 3. || original != before)
            {
                next = ((f32::from(width) + start - p.x).round() as u16).clamp(CHAT_MIN, max);
            }
            if !ui.is_active(id) || ui.released(id) {
                self.chats.drag = None;
                save = next != original;
            }
        }
        if ui.key_for(id, NamedKey::Home) || ui.key_for(id, NamedKey::Enter) {
            next = CHAT_MIN;
        } else if ui.key_for(id, NamedKey::End) {
            next = max;
        } else if ui.key_for(id, NamedKey::ArrowRight) {
            next = shown.saturating_add_signed(-STEP).max(CHAT_MIN);
        } else if ui.key_for(id, NamedKey::ArrowLeft) {
            next = shown.saturating_add_signed(STEP).min(max);
        }
        if self.chats.drag.is_some() {
            self.preferences.chat_width = next;
        } else if save || next != before {
            self.save(menu::Preference::ChatWidth(next));
        }
        f32::from(next.min(max))
    }

    fn chat_banner(&mut self, ui: &mut Ui, r: Rect, current: Option<&ChatId>) {
        let foot = if self.paint_banner(ui, r, current) {
            92.
        } else {
            0.
        };
        if self.foot != foot {
            self.foot = foot;
            ui.repaint();
        }
    }

    /// Whether a question floats over the page.
    fn paint_banner(&mut self, ui: &mut Ui, r: Rect, current: Option<&ChatId>) -> bool {
        let Some(d) = &self.session.ai else {
            return false;
        };
        if d.waiting() == 0 || self.agent_page() == Some("ai.all") {
            return false;
        }
        let Some((vm, h, ask)) = self
            .session
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .find_map(|vm| {
                d.chats(&vm.id).iter().find_map(|h| {
                    if h.asks == 0 || current == Some(&h.chat) {
                        return None;
                    }
                    Some((vm, h, d.shown(&h.chat)?.asks().next()?))
                })
            })
        else {
            return false;
        };
        let title = view::card(ask, &vm.name, self.words).title;
        let id = Id::of(("chat-banner", &h.chat, &ask.id));
        let t = ui.theme;
        let w = 320_f32.min(r.w - 32.);
        let at = Rect::new(
            r.right() - 16. - w,
            r.bottom() - self.messages.tip_height - 92.,
            w,
            76.,
        );
        self.messages.question_top = Some(at.y);
        let mut clicked = false;
        ui.on_layer(layer::POPUP, |ui| {
            ui.p.shadow(at, 9., 14., t.shadow);
            ui.p.bordered(at, 9., t.surface, 1., t.line);
            let mut inner = at.pad(12., 8.);
            let mut row = inner.cut_top(28.);
            let open = self.words.t("word.open");
            let button = row.cut_right(look::button_width(ui, open));
            ui.p.rounded(
                button,
                7.,
                if ui.hovered(id) { t.hover } else { t.gray_soft },
            );
            ui.label(
                button.pad(10., 0.),
                open,
                ui.style().with_size(12.5).weight(500),
                t.ink,
            );
            mark(ui, row.cut_left(18.), h.provider, self.dark(ui));
            row.cut_left(8.);
            let style = ui.style().weight(600);
            let name = cut(ui, &vm.short_name(), row.w - 6., style);
            ui.caption(row, &name, style, t.ink);
            let text = cut(ui, &title, inner.w, ui.style());
            ui.caption(inner, &text, ui.style(), t.ink);
            clicked = sidebar::hit(ui, id, at, &format!("{}\n{title}", vm.name));
        });
        if clicked {
            let vm = vm.id.clone();
            let chat = h.chat.clone();
            self.open_chat(ui, &vm, Some(chat));
        }
        true
    }

    fn chat_column(&mut self, ui: &mut Ui, mut r: Rect, vm: &Vm) {
        let t = ui.theme;
        ui.p.fill(r, t.page);
        ui.p.fill(r.with_w(1.), t.line);
        let mut head = r.cut_top(TABS);
        let bar = head;
        ui.p.hitbox(head, TITLEBAR, CursorIcon::Default);
        let title = Id::of("chat-title");
        let mut tools = head.cut_right(64. + EDGE);
        tools.cut_right(EDGE);
        let plus = tools.cut_left(32.).center(28., 28.);
        let close = tools.center(28., 28.);
        let w = self.words;
        let selected = self.selected_chat(&vm.id).cloned();
        let list = self.chats.rooms.get(&vm.id).is_some_and(|room| room.list);
        let text = if list {
            w.t("ai.chat").into()
        } else if let Some(h) = &selected {
            view::name(&h.title, w)
        } else {
            w.t("ai.new_chat").into()
        };
        if sidebar::hit(ui, title, head, &text) {
            self.chats.rooms.entry(vm.id.clone()).or_default().list = !list;
            ui.repaint();
        }
        head.cut_left(EDGE);
        self.sandbox_logo(ui, head.cut_left(24.).with_w(16.).center_v(16.), vm);
        if let Some(h) = &selected {
            mark(
                ui,
                head.cut_left(24.).with_w(16.),
                h.provider,
                self.dark(ui),
            );
        }
        ui.p.icon(
            Icon::Down.id(),
            head.cut_right(17.).center(13., 13.),
            t.muted,
        );
        ui.caption(head, &text, ui.style().weight(600), t.ink);
        if look::icon_button(
            ui,
            Id::of("chat-new"),
            plus,
            Icon::Plus,
            w.t("ai.new_chat"),
            false,
            true,
        ) {
            self.open_chat(ui, &vm.id, None);
        }
        if look::icon_button(
            ui,
            Id::of("chat-close"),
            close,
            Icon::Close,
            w.t("word.close"),
            false,
            true,
        ) {
            self.toggle_chat(ui);
        }
        if list {
            let Some(d) = &self.session.ai else { return };
            let mut chosen = None;
            let dark = self.dark(ui);
            scroll_view(
                ui,
                Id::of("chat-list"),
                r,
                &mut self.chats.list,
                |ui, mut at| {
                    let y = at.y;
                    for h in d.chats(&vm.id) {
                        if entry(
                            ui,
                            at.with_h(42.).pad(8., 0.),
                            h,
                            d.shown(&h.chat),
                            w,
                            dark,
                            selected.as_ref().is_some_and(|s| s.chat == h.chat),
                        ) {
                            chosen = Some(h.chat.clone());
                        }
                        at.y += 43.;
                    }
                    at.y - y
                },
            );
            if let Some(id) = chosen {
                self.open_chat(ui, &vm.id, Some(id));
            }
        } else if let Some(h) = selected {
            self.conversation(ui, r, &h, vm);
        } else {
            self.open_chat(ui, &vm.id, None);
        }
        ui.p.fill(bar.with_h(1.).translate(0., bar.h - 1.), t.line);
    }

    fn conversation(&mut self, ui: &mut Ui, mut r: Rect, h: &Head, vm: &Vm) {
        let w = self.words;
        let key = (vm.id.clone(), Some(h.chat.clone()));
        let Some(shown) = self.session.ai.as_ref().and_then(|d| d.shown(&h.chat)) else {
            ui.label(
                r.pad(EDGE, 0.),
                w.t("guest.checking"),
                ui.style(),
                ui.theme.muted,
            );
            return;
        };
        let follows = shown.following.is_some();
        let running = shown.phase.running();
        if follows {
            ui.label(
                r.cut_bottom(38.).pad(EDGE, 0.),
                &view::row(h, Some(shown), w).line,
                ui.style(),
                ui.theme.muted,
            );
        } else {
            let mut draft = self
                .chats
                .drafts
                .remove(&key)
                .unwrap_or_else(|| compose::Draft::new(ui, vm, Some(h), w));
            let box_area = r.cut_bottom(draft.height(ui) + 20.).pad(EDGE, 10.);
            self.composer(ui, box_area, vm, &mut draft, Some(h), running);
            self.chats.drafts.insert(key, draft);
        }
        let Some(d) = &self.session.ai else { return };
        let Some(shown) = d.shown(&h.chat) else {
            return;
        };
        let mut display = h.clone();
        display.vm.clone_from(&vm.name);
        let dark = self.dark(ui);
        let containers = self.session.inside.containers(&vm.id);
        let rows = containers.known().unwrap_or_default();
        let hist = self.chats.history.entry(h.chat.clone()).or_default();
        let action = hist.paint(
            ui,
            r,
            &display,
            shown,
            &mut self.chats.questions,
            (
                w,
                dark,
                d.revision(h.chat.clone()),
                detail::Containers {
                    vm: &vm.id,
                    rows,
                    icons: self.hints.icons(),
                },
            ),
        );
        if let Some(action) = action {
            self.chat_action(ui, h, action);
        }
    }
}
