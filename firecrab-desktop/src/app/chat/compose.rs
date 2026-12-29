use super::*;

mod picker;
use ai::{Availability, NewChat, View};
use picker::Picker;
use podbag_ui::widgets::text_field::plain_field;

pub(super) struct Draft {
    text: TextInput,
    folder: TextInput,
    provider: Provider,
    model: Option<String>,
    effort: Option<String>,
    picker: Picker,
    sending: bool,
    scroll: ScrollState,
}

impl Draft {
    /// One of its fields has the keys.
    pub(super) fn has_keys(&self, ui: &Ui) -> bool {
        ui.has_focus(self.text.id) || ui.has_focus(self.folder.id)
    }

    pub(super) fn new(ui: &Ui, vm: &Vm, h: Option<&Head>, w: Words) -> Self {
        let mut folder = TextInput::new(
            Id::of(("chat-folder", &vm.id)),
            w.t("folder.one"),
            ui.style().mono(),
            ui.theme.ink,
        );
        folder.set_content(h.map_or("/root", |h| &h.folder));
        Self {
            folder,
            provider: h.map_or(Provider::Claude, |h| h.provider),
            model: h.and_then(|h| h.model.clone()),
            effort: h.and_then(|h| h.effort.clone()),
            text: TextInput::new(
                Id::of(("chat-input", &vm.id, h.map(|h| &h.chat))),
                w.t("ai.chat_prompt"),
                ui.style().line_height(20.),
                ui.theme.ink,
            )
            .multiline(),
            picker: Picker::default(),
            sending: false,
            scroll: ScrollState::default(),
        }
    }

    pub(super) fn height(&self, ui: &mut Ui) -> f32 {
        let height =
            ui.p.layout_wrapped(self.text.content(), self.text.style, WIDTH - 48.)
                .height;
        height.clamp(40., 160.) + 54.
    }

    fn field(&mut self, ui: &mut Ui, area: Rect) -> bool {
        let mut enter = false;
        if ui.has_focus(self.text.id) {
            let composing = self.text.edit.marked.is_some();
            let ime = ui.take_ime();
            let active = composing || !ime.is_empty();
            for event in ime {
                self.text.ime(&event);
            }
            let key = ui
                .keys()
                .find(|(_, k)| {
                    k.is(NamedKey::Enter) && k.plain() && (!k.mods.shift_key() || active)
                })
                .map(|(i, _)| i);
            if let Some(i) = key {
                ui.consume_key(i);
                enter = !active;
            }
        }
        if plain_field(ui, &mut self.text, area, None, true) {
            ui.repaint();
        }
        enter
    }
}

impl Desktop {
    pub(in crate::app) fn new_chat(&mut self, ui: &mut Ui, mut area: Rect, vm: &Vm) {
        let w = self.words;
        let key = (vm.id.clone(), None);
        let mut draft = self.chats.drafts.remove(&key).unwrap_or_else(|| {
            let mut draft = Draft::new(ui, vm, None, w);
            if let Some(h) = self
                .session
                .ai
                .as_ref()
                .and_then(|d| d.chats(&vm.id).first())
            {
                draft.provider = h.provider;
                draft.model.clone_from(&h.model);
                draft.effort.clone_from(&h.effort);
            }
            draft
        });
        let mut head = area.cut_top(TABS);
        ui.p.hitbox(head, TITLEBAR, CursorIcon::Default);
        if area.y == TABS
            && let WindowFrame::Client { maximized } = ui.p.window_frame()
        {
            self.paint_caption(ui, head.cut_right(CAPTION * 3.), maximized);
        }
        head.cut_right(10.);
        if look::icon_button(
            ui,
            Id::of("chat-close"),
            head.cut_right(30.).center_v(28.),
            Icon::Close,
            w.t("word.close"),
            false,
            true,
        ) {
            self.toggle_chat(ui);
        }
        if let Some(lack) = &self.chats.lack {
            ui.label(column(area), &lack.message(w), ui.style(), ui.theme.muted);
            return;
        }
        let mut reveal = false;
        let mut scroll = std::mem::take(&mut draft.scroll);
        scroll_view(ui, Id::of("new-chat-page"), area, &mut scroll, |ui, r| {
            let mut at = column(r).center(560_f32.min(r.w - 46.), r.h);
            at.y += (r.h - 465.).max(0.) * 0.4 + 10.;
            let mut heading = at.with_h(48.);
            reveal = self.guide_title(ui, &mut heading, "ai.new_chat");
            let title = w.fill("ai.new_title", &[("vm", &vm.short_name())]);
            let style = ui.style().weight(600).with_size(19.);
            let width = ui.text(&title, style).width.ceil().min(heading.w);
            ui.label(heading.center(width, 48.), &title, style, ui.theme.ink);
            at.y += 54.;
            let height = draft.height(ui);
            self.composer(ui, at.with_h(height), vm, &mut draft, None, false);
            at.y += height + 9.;
            let mut target = at.with_h(30.);
            ui.tooltip(
                Id::of("chat-sandbox"),
                target.with_w(148.),
                w.t("ai.start_here"),
            );
            if let Some(snapshot) = self.session.snapshot() {
                let items: Vec<_> = snapshot.vms.iter().map(|v| Item::Option(&v.name)).collect();
                let index = snapshot
                    .vms
                    .iter()
                    .position(|v| v.id == vm.id)
                    .unwrap_or_default();
                if let Some(pick) = select(
                    ui,
                    Id::of("chat-sandbox"),
                    target.cut_left(148.),
                    &items,
                    index,
                    true,
                ) {
                    let to = snapshot.vms[pick].id.clone();
                    if to != vm.id {
                        let make = (to.clone(), None);
                        let mut next = self
                            .chats
                            .drafts
                            .remove(&make)
                            .unwrap_or_else(|| Draft::new(ui, &snapshot.vms[pick], None, w));
                        if next.text.content().is_empty() {
                            next.text.set_content(draft.text.content());
                            next.provider = draft.provider;
                            draft.text.set_content("");
                        }
                        self.chats.drafts.insert(make, next);
                        self.open_chat(ui, &to, None);
                    }
                }
            }
            target.cut_left(10.);
            text_field(ui, &mut draft.folder, target, Some(Icon::Folder.id()), true);
            at.y += 44.;
            if vm.state != VmState::Running {
                let mut line = at.with_h(34.);
                let off = w.fill("ai.sandbox_off", &[("vm", &vm.short_name())]);
                if right(
                    ui,
                    &mut line,
                    Id::of(("chat-start", &vm.id)),
                    w.t("ai.turn_on_send"),
                    Kind::Strong,
                    vm.state.can_start()
                        && !self.session.is_busy(&vm.id)
                        && !draft.text.content().trim().is_empty(),
                ) {
                    draft.sending = true;
                    self.act(Action::Start(vm.id.clone()));
                }
                ui.label(line, &off, ui.style(), ui.theme.muted);
                at.y += 40.;
            } else {
                self.preparation(ui, &mut at, vm, draft.provider);
            }
            for (i, key) in [
                "ai.suggest.contents",
                "ai.suggest.disk",
                "ai.suggest.stopped",
            ]
            .into_iter()
            .enumerate()
            {
                let text = w.t(key);
                let id = Id::of(key);
                let mut row = at.with_h(34.);
                if ui.hovered(id) {
                    ui.p.rounded(row, 7., ui.theme.hover);
                }
                if sidebar::hit(ui, id, row, text) {
                    draft.text.set_content(text);
                    ui.focus(Some(draft.text.id));
                    ui.repaint();
                }
                ui.p.icon(
                    [Icon::Prompt, Icon::Disk, Icon::Box][i].id(),
                    row.cut_left(32.).center(15., 15.),
                    ui.theme.muted,
                );
                ui.label(row, text, ui.style(), ui.theme.ink2);
                at.y += 35.;
            }
            at.y += 22.;
            self.ai_guide(ui, &mut at, "ai.new_chat");
            at.y - r.y + self.guide_tail() + self.foot
        });
        if reveal {
            scroll.to_bottom();
            ui.repaint();
        }
        draft.scroll = scroll;
        self.chats.drafts.insert(key, draft);
    }

    pub(super) fn composer(
        &mut self,
        ui: &mut Ui,
        mut at: Rect,
        vm: &Vm,
        draft: &mut Draft,
        h: Option<&Head>,
        running: bool,
    ) {
        let t = ui.theme;
        let w = self.words;
        if self.chats.focus {
            ui.focus(Some(draft.text.id));
            self.chats.focus = false;
        }
        let Some(d) = &mut self.session.ai else {
            return;
        };
        if let Some(head) = h {
            draft.model.clone_from(&head.model);
            draft.effort.clone_from(&head.effort);
        }
        let running_model = h
            .and_then(|h| d.shown(&h.chat))
            .and_then(|s| s.running_model.clone());
        let rights = d.rights(&vm.id);
        let models = d.models(&vm.id, draft.provider);
        let ready = running
            || vm.state == VmState::Running
                && matches!(d.agents(&vm.id),View::Ready(ref agents) if agents.iter().any(|a|a.provider==draft.provider && matches!(a.state,Availability::Ready(_))));
        ui.p.bordered(
            at,
            12.,
            t.sunken,
            1.,
            if ui.has_focus(draft.text.id) {
                t.muted
            } else {
                t.line
            },
        );
        let mut row = at.cut_bottom(38.).pad(7., 0.);
        let send = row.cut_right(30.).center(28., 28.);
        let enter = draft.field(ui, at.pad(12., 1.));
        let valid =
            !draft.text.content().trim().is_empty() && !draft.folder.content().trim().is_empty();
        let id = Id::of(("chat-send", &vm.id, h.map(|h| &h.chat), running));
        let enabled = running || valid && ready;
        let ink = if enabled { t.accent } else { t.muted };
        ui.p.rounded(send, 14., ink);
        if running {
            ui.p.rounded(send.center(10., 10.), 2., t.accent_ink);
        } else {
            ui.p.icon(Icon::Up.id(), send.center(18., 18.), t.accent_ink);
        }
        let pressed = enabled
            && sidebar::hit(
                ui,
                id,
                send,
                w.t(if running { "ai.stop" } else { "ai.send" }),
            );
        if pressed
            && running
            && let Some(h) = h
        {
            self.tell(|d| d.stop(&h.chat));
        } else if valid && (pressed || enter || draft.sending && ready) {
            if ready {
                self.submit_chat(ui, vm, draft, h);
            } else if vm.state == VmState::Running {
                draft.sending = true;
            }
        }
        row.cut_left(5.);
        let models = match models {
            View::Ready(models) => models,
            _ => vec![],
        };
        let mut picker = std::mem::take(&mut draft.picker);
        picker.paint(
            ui,
            self,
            row.center_v(27.),
            draft,
            picker::Context {
                vm,
                models: &models,
                running_model: running_model.as_deref(),
                preset: rights.preset(),
                running,
                chat: h.map(|h| &h.chat),
            },
        );
        draft.picker = picker;
    }

    fn submit_chat(&mut self, ui: &mut Ui, vm: &Vm, draft: &mut Draft, h: Option<&Head>) {
        let Some(desk) = self.session.ai.as_mut() else {
            return;
        };
        let text = draft.text.content();
        let news = if let Some(h) = h {
            desk.say(&h.chat, text)
        } else {
            let mut new = NewChat::new(draft.provider, text);
            new.model = draft.model.clone();
            new.effort = draft.effort.clone();
            new.folder = draft.folder.content().to_string();
            desk.start(&vm.id, new)
        };
        draft.sending = false;
        if !news.iter().any(|e| {
            matches!(
                e,
                ai::News::Problem(_) | ai::News::AiNeedsOn { .. } | ai::News::Program(_)
            )
        }) {
            draft.text.set_content("");
            if h.is_none()
                && let Some(chat) = desk.chats(&vm.id).first().map(|h| h.chat.clone())
            {
                self.open_chat(ui, &vm.id, Some(chat));
            } else {
                ui.focus(Some(draft.text.id));
            }
        }
        for event in news {
            self.chat_news(event);
        }
        ui.repaint();
    }

    pub(super) fn resume_chat(&mut self, ui: &mut Ui, h: &Head) {
        let Some(vm) = self.session.vm(&h.vm) else {
            return;
        };
        let key = (vm.id.clone(), Some(h.chat.clone()));
        let draft = self
            .chats
            .drafts
            .entry(key)
            .or_insert_with(|| Draft::new(ui, vm, Some(h), self.words));
        if draft.text.content().is_empty() {
            draft.text.set_content(self.words.t("ai.continue"));
            draft.sending = true;
        } else {
            ui.focus(Some(draft.text.id));
        }
        if vm.state.can_start() {
            self.act(Action::Start(vm.id.clone()));
        }
        ui.repaint();
    }
}
