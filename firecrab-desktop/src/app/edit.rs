use super::*;
use crate::look::grid::Caption;
use crate::session::edit::{Draft, Field, OptionValue};

pub(super) struct Form {
    draft: Draft,
    name: TextInput,
}

impl Desktop {
    pub(super) fn paint_screen(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let dark = self.dark(ui);
        let window = std::mem::replace(&mut ui.theme, look::screen(dark));
        ui.p.rounded(r, 10., ui.theme.page);
        if self
            .edit
            .as_ref()
            .is_some_and(|form| form.draft.id != vm.id)
        {
            self.edit = None;
        }
        let mut top = r;
        let bar = top.cut_bottom(PROMPT);
        self.card_rows(ui, top, vm);
        self.card_bar(ui, bar, vm);

        let off = vm.state.can_start();
        let free = !self.session.is_busy(&vm.id) && !self.session.opening(&vm.id);
        let mut entries = Vec::new();
        if off {
            entries.push(Entry::new(
                Id::of("menu-terminal"),
                self.words.of(label::ON_AND_TERMINAL),
                free,
            ));
        }
        if !off && self.session.pending_edit(&vm.id) {
            entries.push(Entry::new(
                Id::of("menu-stop"),
                self.words.of(label::TURN_OFF),
                self.can_stop(&vm.id),
            ));
        }
        let icon = Id::of(("sandbox-icon", &vm.id));
        entries.push(Entry::new(
            icon.with("change"),
            self.words.t("icon.change"),
            true,
        ));
        entries.push(Entry::new(
            Id::of("delete"),
            self.words.of(if off {
                label::DELETE_SANDBOX
            } else {
                label::STOP_DELETE_MENU
            }),
            self.session.deletion(&vm.id).is_some(),
        ));
        let at = Rect::new(r.right() - 38., r.y + 10., 28., 28.);
        let tip = self.words.of(label::MORE);
        let chosen = look::menu(
            ui,
            Id::of("more"),
            at,
            (Icon::More, tip),
            &entries,
            self.appearance,
            &mut self.menu,
        );
        if chosen == Some(Id::of("menu-terminal")) {
            ui.focus(None);
            self.show_terminal(&vm.id, true);
        } else if chosen == Some(Id::of("menu-stop")) {
            self.stop_from_card(vm);
        } else if chosen == Some(icon.with("change")) {
            self.picker.open(
                ui,
                self.hints.icons(),
                icon,
                card_icon(top),
                crate::identity::Target::sandbox(vm),
            );
        } else if chosen == Some(Id::of("delete")) {
            self.dialog = self.session.deletion(&vm.id).map(Dialog::Delete);
        }
        ui.theme = window;
    }

    fn card_rows(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let t = ui.theme;
        let mono = ui.style().mono().with_size(13.).line_height(19.);
        let compact = r.w < 560.;
        let tight = r.h < 228.;
        let mut rows = r.pad(
            if compact { 18. } else { 32. },
            if tight { 5. } else { 20. },
        );
        let logo = card_icon(r);
        rows.cut_left(logo.w + if compact { 12. } else { 32. });
        self.picker.button(
            ui,
            self.hints.icons(),
            self.words,
            (Id::of(("sandbox-icon", &vm.id)), logo),
            crate::identity::Target::sandbox(vm),
            lit(vm),
        );
        let facts = self.words.facts(vm);
        let labels = [
            self.words.t("field.name"),
            facts[0].0,
            facts[1].0,
            facts[2].0,
            facts[3].0,
        ];
        let icons = [
            Icon::Tag.id(),
            Icon::logo(crate::distro::Logo::Linux),
            Icon::Chip.id(),
            Icon::Memory.id(),
            Icon::Drive.id(),
        ];
        let style = ui.style().with_size(13.);
        let width = labels
            .iter()
            .map(|key| ui.text(key, style).width.ceil() + 34.)
            .fold(78., f32::max)
            .min(rows.w * 0.4);
        let step = rows.h / labels.len() as f32;
        let draft = self.session.draft(vm);
        for (index, key) in labels.into_iter().enumerate() {
            let mut row = rows.cut_top(step).center_v(32_f32.min(step - 1.));
            let mut title = row.cut_left(width);
            ui.p.icon(
                icons[index],
                title.cut_left(24.).with_w(16.).center_v(16.),
                t.muted,
            );
            let short = cut(ui, key, title.w - 4., style);
            ui.caption(
                title,
                &short,
                style,
                if lit(vm) { t.muted } else { look::OFF_LABEL },
            );
            if short != key {
                ui.tooltip(Id::of(("field", index)), title, key);
            }
            let at = row.with_w((row.w - 26.).min(272.));
            let locked = vm.stack_managed() && matches!(index, 0 | 4);
            if !locked && let Some(form) = &mut self.edit {
                if index == 0 {
                    let bad = self.session.edit_problem(&form.draft).is_some();
                    ui.theme.line = if bad { t.red } else { rgb(0x4a473e) };
                    if bad {
                        ui.theme.accent = t.red;
                    }
                    ui.theme.surface = rgb(0x1a1916);
                    if text_field(ui, &mut form.name, at, None, true) {
                        form.draft.name = form.name.content().trim().into();
                    }
                    ui.theme = t;
                    continue;
                }
                if (2..=4).contains(&index) {
                    let field = Field::ALL[index - 2];
                    let options = self.session.options(vm, field);
                    if let Some(n) = toggle(
                        ui,
                        at,
                        index - 2,
                        form.draft.get(field),
                        options,
                        self.words,
                    ) {
                        form.draft.set(field, n);
                    }
                    if field != Field::Cpu && row.w - at.w > 30. {
                        let unit = self.words.gb(1).replace('1', "");
                        ui.label(
                            row.inset(at.w + 10., 0., 0., 0.),
                            unit.trim(),
                            style,
                            t.muted,
                        );
                    }
                    continue;
                }
            }
            let mut value = if index == 0 {
                vm.name.clone()
            } else {
                facts[index - 1].1.clone()
            };
            let mut ink = t.ink;
            let at = row.inset(11., 0., 24., 0.);
            let id = Id::of(("card-value", index));
            if locked && let Some(reason) = self.session.stack_reason(vm) {
                ui.p.hitbox(at, id, CursorIcon::Default);
                ui.tooltip(id, at, &reason);
            } else if (2..=4).contains(&index) {
                let field = Field::ALL[index - 2];
                if draft.get(field) != field.get(vm) {
                    ink = t.amber;
                    ui.p.hitbox(at, id, CursorIcon::Default);
                    ui.tooltip(id, at, &value);
                    value = field.text(draft.get(field), self.words);
                }
            }
            let short = cut(ui, &value, at.w, mono);
            ui.caption(at, &short, mono, ink);
            if !locked && short != value {
                ui.tooltip(id, at, &value);
            }
        }
    }

    fn card_bar(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let t = ui.theme;
        ui.p.fill(r.with_h(1.), t.line);
        let mut line = r
            .inset(if r.w < 560. { 12. } else { 32. }, 0., 12., 0.)
            .center_v(30.);
        if r.w < 560. {
            line.y = r.bottom() - 33.;
        }
        let notice = if r.w < 560. && self.edit.is_none() && self.session.pending_edit(&vm.id) {
            Some(r.inset(12., 2., 12., 34.))
        } else {
            None
        };
        let mut button = |ui: &mut Ui, key: &str, label: &str, kind, enabled| {
            let width = look::button_width(ui, label);
            let width = if r.w < 560. {
                (width - 12.).max(38.)
            } else {
                width.max(72.)
            }
            .min((r.w / 3. - 18.).max(72.));
            let rect = line.cut_right(width);
            line.cut_right(if r.w < 560. { 4. } else { 8. });
            let short = cut(
                ui,
                label,
                width - 12.,
                ui.style().with_size(12.5).weight(500),
            );
            let id = Id::of(key);
            if short != label {
                ui.tooltip(id, rect, label);
            }
            look::button(ui, id, rect, &short, kind, enabled)
        };
        if let Some(form) = &self.edit {
            let can = self.session.can_save_edit(&form.draft);
            let problem = self.session.edit_problem(&form.draft);
            let save = button(
                ui,
                "edit-save",
                self.words.t("edit.save"),
                Kind::Strong,
                can,
            );
            let cancel = button(
                ui,
                "edit-cancel",
                self.words.t("word.cancel"),
                Kind::Soft,
                true,
            );
            if let Some(text) = problem {
                bar_text(ui, line, text, t.red);
            }
            if save
                || cancel
                || (self.port.is_none()
                    && self.network.form.is_none()
                    && ui.key_pressed(NamedKey::Escape).is_some())
            {
                ui.focus(None);
                if let Some(form) = self.edit.take()
                    && save
                {
                    let news = self.session.save_edit(form.draft);
                    self.hear(news);
                }
            }
            return;
        }
        if let Some(wait) = self.session.wait_text(vm) {
            bar_text(ui, line, &wait, t.muted);
            return;
        }
        if vm.state.moving() {
            bar_text(ui, line, self.session.state_text(vm), t.muted);
            return;
        }
        let busy = self.session.is_busy(&vm.id);
        let free = !busy && !self.session.opening(&vm.id) && !vm.state.moving();
        let off = vm.state.can_start();
        let pending = self.session.pending_edit(&vm.id);
        let terminal = self.words.of(if off {
            label::ON_AND_TERMINAL
        } else {
            label::TERMINAL
        });
        if button(
            ui,
            "terminal",
            terminal,
            Kind::Strong,
            free && (off || vm.state == VmState::Running) && !(off && pending),
        ) {
            ui.focus(None);
            self.show_terminal(&vm.id, true);
        }
        if pending {
            if button(
                ui,
                "restart",
                self.words.t(if off {
                    "edit.save"
                } else {
                    "containers.restart"
                }),
                Kind::Soft,
                free,
            ) {
                if let Some(text) = self.session.restart_question(&vm.id) {
                    self.dialog = Some(Dialog::Restart(vm.id.clone(), text));
                } else {
                    let news = self.session.restart_edit(&vm.id);
                    self.hear(news);
                }
            }
        } else if off {
            if button(ui, "start", self.words.of(label::TURN_ON), Kind::Soft, free) {
                self.act(Action::Start(vm.id.clone()));
            }
        } else if button(
            ui,
            "stop",
            self.words.of(label::TURN_OFF),
            Kind::Soft,
            self.can_stop(&vm.id),
        ) {
            self.stop_from_card(vm);
        }
        if button(ui, "edit", self.words.t("edit.open"), Kind::Soft, free) {
            let draft = self.session.draft(vm);
            let mut name = TextInput::new(
                Id::of("edit-name"),
                "",
                ui.style().mono().with_size(13.),
                t.ink,
            );
            name.set_content(&draft.name);
            self.edit = Some(Form { draft, name });
            let news = self.session.load_limits();
            self.hear(news);
        }
        if !busy
            && self.session.boot_log(&vm.id).is_some()
            && button(
                ui,
                "boot-log",
                self.words.t("power.boot_log"),
                Kind::Soft,
                true,
            )
        {
            self.open_boot_log(ui, &vm.id);
        }
        if pending && !busy {
            let undo = self.words.t("edit.undo");
            let width = (look::button_width(ui, undo) - if r.w < 560. { 16. } else { 0. })
                .min(line.w.max(0.));
            let rect = line.cut_right(width);
            if look::button(ui, Id::of("edit-undo"), rect, undo, Kind::Quiet, free) {
                self.session.undo_edit(&vm.id);
            }
        }
        let mut line = notice.unwrap_or(line);
        if let Some(error) = self.session.edit_error(&vm.id) {
            bar_text(ui, line, error, t.red);
        } else if let Some(status) = self.session.editing_status(vm) {
            bar_text(ui, line, &status, t.muted);
        } else if pending {
            ui.p.rounded(line.cut_left(16.).with_w(7.).center_v(7.), 3.5, t.amber);
            bar_text(ui, line, self.words.t("edit.pending"), t.muted);
        } else if vm.state != VmState::Running || busy {
            bar_text(
                ui,
                line,
                self.session.state_text(vm),
                if vm.state == VmState::Error {
                    t.amber
                } else {
                    t.muted
                },
            );
        } else if line.w >= 54. {
            let mono = ui.style().mono();
            let end = ui.text(":~$", mono).width;
            let prompt = cut(ui, &vm.name, line.w - 16. - end, mono) + ":~$";
            let width = ui.text(&prompt, mono).width.ceil() + 1.;
            let text = line.with_w(width);
            ui.label(text, &prompt, mono, t.ink);
            let cursor = Rect::new(text.right() + 7., line.y, 8., line.h);
            ui.p.fill(cursor.center_v(16.), t.ink2);
            if free
                && sidebar::hit(
                    ui,
                    Id::of("shell-prompt"),
                    line,
                    self.words.of(label::TERMINAL),
                )
            {
                ui.focus(None);
                self.show_terminal(&vm.id, true);
            }
        }
    }

    fn stop_from_card(&mut self, vm: &Vm) {
        if self.session.stop_question(&vm.id).is_some() {
            self.ask_to_stop(vm.id.clone());
        } else {
            self.act(Action::Stop(vm.id.clone()));
        }
    }

    pub(super) fn restart_dialog(
        &mut self,
        ui: &mut Ui,
        id: String,
        text: String,
    ) -> Option<Dialog> {
        let (yes, cancel) = self.sandbox_question(
            ui,
            "restart-dialog",
            self.words.t("containers.restart"),
            &text,
            "containers.restart",
            Kind::Strong,
        );
        if yes {
            let news = self.session.restart_edit(&id);
            self.hear(news);
            return None;
        }
        (!cancel).then_some(Dialog::Restart(id, text))
    }
}

fn bar_text(ui: &mut Ui, at: Rect, text: &str, ink: podbag_ui::Color) {
    let style = ui.style().with_size(if at.w < 148. { 11.5 } else { 12.5 });
    let short = cut(ui, text, at.w.max(0.), style);
    ui.caption(at, &short, style, ink);
    if short != text {
        let id = Id::of("edit-status");
        ui.p.hitbox(at, id, CursorIcon::Default);
        ui.tooltip(id, at, text);
    }
}

fn toggle(
    ui: &mut Ui,
    r: Rect,
    index: usize,
    selected: u32,
    options: [OptionValue; 4],
    words: Words,
) -> Option<u32> {
    let field = Field::ALL[index];
    let group = Id::of(("edit-group", index));
    let mut next = None;
    let t = ui.theme;
    ui.p.rounded(r, 7., rgb(0x34322c));
    let width = (r.w - 4.) / 4.;
    for (i, option) in options.iter().enumerate() {
        let id = Id::of(("edit-value", index, option.value));
        let at = r.pad(2., 2.).with_w(width).translate(i as f32 * width, 0.);
        let on = option.value == selected;
        let style = ui
            .style()
            .mono()
            .with_size(13.)
            .weight(if on { 600 } else { 400 });
        let label = field.short(option.value);
        let w = ui.text(&label, style).width.ceil() + 1.;
        let mut ink = t.ink2;
        if on {
            ui.p.rounded(at, 5.5, t.accent);
            ui.focusable(group, FocusKind::Group, at, 5.5);
            ink = t.accent_ink;
        }
        if let Some(reason) = option.reason {
            ink = ink.with_alpha(0.32);
            ui.p.hitbox(at, id, CursorIcon::Default);
            ui.tooltip(id, at, words.t(reason));
        } else {
            if !on && ui.hovered(id) {
                ui.p.rounded(at, 5.5, t.hover);
            }
            ui.p.hitbox(at, id, CursorIcon::Pointer);
            ui.focus_alias(id, group);
            if ui.clicked(id) {
                ui.focus(Some(group));
                next = Some(option.value);
            }
        }
        ui.label(at.center_h(w), &label, style, ink);
    }
    let allowed = || {
        options
            .iter()
            .filter(|o| o.reason.is_none())
            .map(|o| o.value)
    };
    if ui.key_for(group, NamedKey::ArrowRight) || ui.key_for(group, NamedKey::ArrowDown) {
        allowed()
            .find(|&n| n > selected)
            .or_else(|| allowed().next())
    } else if ui.key_for(group, NamedKey::ArrowLeft) || ui.key_for(group, NamedKey::ArrowUp) {
        allowed()
            .rev()
            .find(|&n| n < selected)
            .or_else(|| allowed().next_back())
    } else {
        next
    }
}
