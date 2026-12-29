use super::*;
use crate::look::grid::Caption;
use crate::session::edit::{Draft, Field};

pub(super) struct Form {
    draft: Draft,
    name: TextInput,
    numbers: numbers::Fields,
}

impl Desktop {
    pub(super) fn paint_screen(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        if self.edit.is_none() && self.session.take_memory_rejection(&vm.id) {
            self.open_edit(ui, vm, false);
            ui.repaint();
        }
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
        if self.edit.is_some() {
            ui.theme = window;
            self.edit_rows(ui, r, vm);
            return;
        }
        let mut top = r;
        let card = self.session.kernel_card(vm);
        let foot = card.as_ref().and_then(|c| c.foot.as_ref());
        let mut bar = top.cut_bottom(kernels::footer(ui, self.words, r.w, foot));
        let actions = foot
            .is_none_or(|f| !f.blocking())
            .then(|| bar.cut_bottom(PROMPT));
        self.card_rows(ui, top, vm, card.as_ref());
        if let Some(foot) = foot {
            ui.p.fill(bar.with_h(1.), ui.theme.line);
            self.kernel_foot(ui, bar.pad(14., 8.), foot, None);
        }
        if let Some(actions) = actions {
            self.card_bar(ui, actions, vm);
        }

        let at = Rect::new(r.right() - 38., r.y + 10., 28., 28.);
        self.controls.more(ui, vm, at, self.words, true);
        ui.theme = window;
    }

    fn card_rows(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        vm: &Vm,
        kernel: Option<&crate::session::kernels::Card>,
    ) {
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
        self.picker.clear_facts(Id::of(("sandbox-icon", &vm.id)), r);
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
            .chain(kernel.map(|_| self.words.t("kernels.name")).iter())
            .map(|key| ui.text(key, style).width.ceil() + 34.)
            .fold(78., f32::max)
            .min(rows.w * 0.4);
        let step = rows.h / (labels.len() + usize::from(kernel.is_some())) as f32;
        let draft = self.session.draft(vm);
        let readings = self.session.vm_usage(vm);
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
            let locked = vm.stack_managed() && matches!(index, 0 | 4);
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
            let mut at = at;
            if (2..=4).contains(&index) {
                let capacity = at.cut_left(if at.w < 220. { 65. } else { 81. });
                self.usage.detail(
                    ui,
                    at,
                    id.with(&vm.id),
                    &readings[index - 2],
                    index == 2,
                    self.words,
                );
                at = capacity;
            }
            let short = cut(ui, &value, at.w, mono);
            ui.caption(at, &short, mono, ink);
            if !locked && short != value {
                ui.tooltip(id, at, &value);
            }
        }
        if let Some(card) = kernel {
            self.kernel_row(ui, rows, width, vm, card);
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
        if pending
            && button(
                ui,
                "restart",
                self.words.t(if off {
                    "edit.save"
                } else {
                    "containers.restart"
                }),
                Kind::Soft,
                free,
            )
        {
            let news = self.session.restart_edit(&vm.id);
            self.hear(news);
        }
        if button(ui, "edit", self.words.t("edit.open"), Kind::Soft, free) {
            self.open_edit(ui, vm, false);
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
        } else if vm.state == VmState::Running && !busy && line.w >= 54. {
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

    pub(super) fn stop_from_card(&mut self, vm: &Vm) {
        if self.session.stop_question(&vm.id).is_some() {
            self.ask_to_stop(vm.id.clone());
        } else {
            self.act(Action::Stop(vm.id.clone()));
        }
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

impl Desktop {
    pub(super) fn open_edit(&mut self, ui: &mut Ui, vm: &Vm, cpu: bool) {
        if let Some(form) = self.edit.as_mut().filter(|form| form.draft.id == vm.id) {
            if cpu {
                let input = &mut form.numbers.0[0].input;
                input.select_all();
                ui.focus(Some(input.id));
            }
            return;
        }
        let draft = self.session.draft(vm);
        let mut name = TextInput::new(
            Id::of("edit-name"),
            "",
            ui.style().with_size(13.),
            ui.theme.ink,
        );
        name.set_content(&draft.name);
        let mut numbers = numbers::Fields::new(
            ["edit-cpu", "edit-ram", "edit-disk"],
            [draft.cpu, draft.ram, draft.disk_gb],
            self.session.edit_rules(vm),
            self.words,
        );
        let refused = !cpu && self.session.memory_error(&vm.id).is_some();
        if cpu || vm.stack_managed() || refused {
            let input = &mut numbers.0[usize::from(refused)].input;
            input.select_all();
            ui.focus(Some(input.id));
        } else {
            name.select_all();
            ui.focus(Some(name.id));
        }
        self.edit = Some(Form {
            draft,
            name,
            numbers,
        });
        let news = self.session.load_limits();
        self.hear(news);
    }

    fn edit_rows(&mut self, ui: &mut Ui, mut r: Rect, vm: &Vm) {
        let Some(form) = &mut self.edit else { return };
        let t = ui.theme;
        let w = self.words;
        ui.p.fill(r, t.page);
        let rules = self.session.edit_rules(vm);
        let style = ui.style().with_size(13.);
        let labels = [
            "field.name",
            "sandbox.size",
            "field.cpu",
            "field.memory",
            "field.disk",
        ];
        let width = labels
            .iter()
            .map(|k| ui.text(w.t(k), style).width.ceil() + 14.)
            .fold(76., f32::max)
            .min(r.w * 0.28);
        let lock = self.session.stack_reason(vm);
        let mut valid = true;
        let mut rejected = false;
        for (i, key) in labels.into_iter().enumerate() {
            let mut row = r.cut_top(if i == 1 { 62. } else { 50. });
            ui.p.border_bottom(row, t.line);
            ui.label(
                row.cut_left(width).with_w(width - 8.),
                w.t(key),
                style,
                t.muted,
            );
            if let Some(reason) = &lock
                && (i == 0 || i == 4)
            {
                let id = Id::of(("card-value", i));
                let text = if i == 0 {
                    vm.name.clone()
                } else {
                    w.gb(vm.disk_gb)
                };
                ui.label(row, &text, style, t.ink);
                ui.p.hitbox(row, id, CursorIcon::Default);
                ui.tooltip(id, row, reason);
            } else if i == 0 {
                if text_field(
                    ui,
                    &mut form.name,
                    row.with_w(row.w.min(260.)).center_v(32.),
                    None,
                    true,
                ) {
                    form.draft.name = form.name.content().trim().into();
                }
            } else if i == 1 {
                form.numbers
                    .size(ui, Id::of("edit-size"), row, rules, w, true);
            } else {
                let index = i - 2;
                let field = Field::ALL[index];
                let rule = rules[index];
                let number = &mut form.numbers.0[index];
                let error = self
                    .session
                    .memory_error(&vm.id)
                    .filter(|_| field == Field::Ram && number.value(rule, w) == rule.original);
                rejected |= error.is_some();
                if let (Some(n), _) = number.show(ui, row, rule, w, error, true) {
                    form.draft.set(field, n);
                } else {
                    valid = false;
                }
            }
        }
        let problem = self.session.edit_problem(&form.draft);
        let can = valid && !rejected && self.session.can_save_edit(&form.draft);
        let mut line = r.center_v(30.);
        let mut button = |ui: &mut Ui, id: &str, text: &str, kind, active: bool| {
            let width = look::button_width(ui, text).max(72.);
            let rect = line.cut_right(width);
            line.cut_right(8.);
            if !active {
                ui.tooltip(
                    Id::of(id),
                    rect,
                    w.t(if form.draft.untouched() && valid {
                        "sizes.unchanged"
                    } else {
                        "sizes.invalid"
                    }),
                );
            }
            look::button(ui, Id::of(id), rect, text, kind, active)
        };
        let save = button(ui, "edit-save", w.t("edit.save"), Kind::Strong, can)
            || (can && (ui.key_for(form.name.id, NamedKey::Enter) || form.numbers.enter(ui)));
        let cancel = button(ui, "edit-cancel", w.t("word.cancel"), Kind::Soft, true)
            || (self.port.is_none()
                && self.network.form.is_none()
                && ui.key_pressed(NamedKey::Escape).is_some());
        if let Some(problem) = problem {
            bar_text(ui, line, problem, t.red);
        } else if can && !vm.state.can_start() {
            bar_text(ui, line, w.t("edit.pending"), t.muted);
        }
        if save || cancel {
            ui.focus(None);
            if let Some(form) = self.edit.take()
                && save
            {
                let news = self.session.save_edit(form.draft);
                self.hear(news);
            }
        }
    }
}
