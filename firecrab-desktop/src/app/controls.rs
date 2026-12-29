use super::*;
use crate::look::grid::Caption;
use crate::session::controls::{Control, Entry as Command};
use crate::session::edit::Draft;

#[derive(Default)]
pub(super) struct Controls {
    repeat: bool,
    menu: Option<Menu>,
    state: MenuState,
    rows: Vec<(Id, Rect)>,
    rename: Option<Rename>,
    save: Option<Draft>,
}

impl Desktop {
    pub(super) fn chat_button(&mut self, ui: &mut Ui, at: Rect, narrow: bool) {
        let id = Id::of("chat-toggle");
        let t = ui.theme;
        let enabled = self.session.chosen().is_some();
        let open = self.chat_open();
        let ground = if !enabled {
            t.gray_soft
        } else if open {
            t.accent_soft
        } else if ui.hovered(id) {
            t.ink2
        } else {
            t.ink
        };
        let ink = if !enabled {
            t.muted
        } else if open {
            t.ink
        } else {
            t.surface
        };
        ui.p.rounded(at, 8., ground);
        let title = self.words.t("ai.chat");
        let mut row = at.pad(10., 0.);
        let bubble = if narrow {
            at.center(17., 17.)
        } else {
            row.cut_left(17.).center_v(17.)
        };
        ui.p.icon(Icon::Chat.id(), bubble, ink);
        if !narrow {
            row.cut_left(8.);
            let shortcut = self.words.t(if cfg!(target_os = "macos") {
                "controls.chat_mac"
            } else {
                "controls.chat_key"
            });
            let small = ui.style().with_size(11.);
            let width = ui.text(shortcut, small).width.ceil() + 1.;
            ui.caption(row.cut_right(width), shortcut, small, ink.with_alpha(0.8));
            ui.caption(row, title, ui.style().with_size(13.).weight(600), ink);
        }
        if enabled {
            if sidebar::hit(ui, id, at, title) {
                self.toggle_chat(ui);
            }
        } else {
            ui.p.hitbox(at, id, CursorIcon::Default);
            ui.tooltip(id, at, self.words.t("controls.add_first"));
        }
    }

    pub(super) fn title_controls(
        &mut self,
        ui: &mut Ui,
        mut head: Rect,
        style: TextStyle,
        vm: &Vm,
    ) {
        let t = ui.theme;
        let power = self.session.power(vm);
        let progress = self.session.wait_text(vm);
        if progress.is_some() {
            ui.repaint_at(ui.now() + std::time::Duration::from_secs(1));
        }
        let state = progress.as_deref().unwrap_or_else(|| self.short_state(vm));
        let small = ui.style().with_size(12.5);
        let width = ui.text(state, small).width.ceil() + 1.;
        let reserve = 48. + if head.w > width + 74. { width } else { 0. };
        let name = cut(ui, &vm.name, (head.w - reserve).max(0.), style);
        let span = ui.text(&name, style).width.ceil() + 1.;
        let at = head.cut_left(span);
        ui.caption(at, &name, style, t.ink);
        if name != vm.name {
            ui.tooltip(Id::of(("section-name", &vm.id)), at, &vm.name);
        }
        head.cut_left(5.);
        let area = head.cut_left(36.).center_v(28.);
        head.cut_left(5.);
        if head.w >= width {
            ui.caption(head, state, small, t.muted);
        }
        let id = Id::of("title-power");
        grid::switch_track(ui, area, power.on, power.enabled, power.moving);
        let tip = self
            .words
            .fill("controls.power", &[("name", &vm.name), ("state", state)]);
        ui.tooltip(id, area, &tip);
        ui.p.hitbox(
            area,
            id,
            if power.enabled {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            },
        );
        if power.enabled || ui.has_focus(id) {
            ui.focusable(id, FocusKind::Activate, area.center(28., 16.), 8.);
        }
        if let Some(press) = ui.pressed(id) {
            self.controls.repeat = press.clicks > 1;
        }
        if ui.clicked(id) && power.enabled && !(ui.released(id) && self.controls.repeat) {
            if power.on {
                self.stop_from_card(vm);
            } else {
                self.act(Action::Start(vm.id.clone()));
            }
        }
    }
}

struct Rename {
    draft: Draft,
    original: String,
    ids: Vec<String>,
    field: TextInput,
    show_error: bool,
}

struct Menu {
    vm: String,
    opener: Id,
    previous: Option<Id>,
    at: Option<Rect>,
    pointer: Option<Point>,
}

fn item(vm: &str, entry: &Command, words: Words) -> Entry<'static> {
    let (id, icon) = match entry.name {
        Control::Terminal => (Id::of("menu-terminal"), Icon::Prompt),
        Control::Start => (Id::of("menu-start"), Icon::Power),
        Control::Stop => (Id::of("menu-stop"), Icon::Power),
        Control::Log => (Id::of("menu-log"), Icon::Prompt),
        Control::Restart => (Id::of("menu-restart"), Icon::Again),
        Control::Rename => (Id::of("menu-rename"), Icon::Pencil),
        Control::Icon => (Id::of(("sandbox-icon", vm)).with("change"), Icon::Image),
        Control::Resources => (Id::of("menu-resources"), Icon::Chip),
        Control::Copy => (Id::of("ssh-copy"), Icon::Copy),
        Control::Delete => (Id::of("delete"), Icon::Trash),
    };
    let mut row = Entry::new(id, words.t(entry.key), entry.enabled);
    row.line_above = entry.separate;
    row.mark = Some(look::Mark::Icon(icon));
    row
}

impl Controls {
    pub(super) fn begin(&mut self, ui: &mut Ui, s: &Session) {
        self.rows.clear();
        if let Some(menu) = &mut self.menu {
            menu.at = None;
        }
        if let Some(rename) = &self.rename
            && (s.sandbox_ids() != rename.ids
                || s.vm(&rename.draft.id)
                    .is_none_or(|v| v.name != rename.original))
        {
            self.rename = None;
            if ui.has_focus(Id::of("sandbox-rename")) {
                ui.focus(None);
            }
        }
    }

    pub(super) fn renaming(&self, vm: &Vm) -> bool {
        self.rename.as_ref().is_some_and(|r| r.draft.id == vm.id)
    }

    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    fn open(&mut self, ui: &mut Ui, vm: &Vm, opener: Id, at: Rect, pointer: Option<Point>) {
        let previous = self.menu.as_ref().map_or(ui.p.focused(), |m| m.previous);
        self.menu = Some(Menu {
            vm: vm.id.clone(),
            opener,
            previous,
            at: Some(at),
            pointer,
        });
        self.state = MenuState::default();
        ui.open_popup(Some(opener));
        ui.focus(Some(opener));
    }

    pub(super) fn more(&mut self, ui: &mut Ui, vm: &Vm, at: Rect, words: Words, card: bool) {
        let id = if card {
            Id::of("more")
        } else {
            tab_id(&vm.id).with("more")
        };
        let label = words.fill("controls.menu", &[("name", &vm.name)]);
        let open = ui.popup_open(id);
        if let Some(menu) = &mut self.menu
            && menu.opener == id
            && menu.vm == vm.id
            && ui.p.current_clip().intersect(&at).h >= at.h / 2.
        {
            menu.at = Some(at);
        }
        if look::icon_button(ui, id, at, Icon::More, &label, open, true) {
            if open {
                ui.open_popup(None);
            } else {
                self.open(ui, vm, id, at, None);
            }
        }
    }

    pub(super) fn row(
        &mut self,
        ui: &mut Ui,
        vm: &Vm,
        row: Rect,
        picker: &mut icon_choice::Picker,
    ) {
        let id = tab_id(&vm.id);
        let more = id.with("more");
        let visible = ui.p.current_clip().intersect(&row);
        if visible.h < row.h / 2. || visible.w < row.w / 2. {
            return;
        }
        self.rows.push((id, row));
        picker.anchor(id, row);
        if let Some(menu) = &mut self.menu
            && menu.opener == id
        {
            menu.at = Some(row);
        }
        let pointer = ui.right_clicked(id).or_else(|| ui.right_clicked(more));
        let key = if ui.has_focus(id) || ui.has_focus(more) {
            ui.keys()
                .find(|(_, k)| {
                    k.plain()
                        && (k.is(NamedKey::ContextMenu)
                            || (k.is(NamedKey::F10) && k.mods.shift_key()))
                })
                .map(|(i, _)| i)
        } else {
            None
        };
        if let Some(i) = key {
            ui.consume_key(i);
        }
        if pointer.is_some() || key.is_some() {
            self.open(ui, vm, id, row, pointer);
        }
    }

    pub(super) fn field(
        &mut self,
        ui: &mut Ui,
        s: &Session,
        at: Rect,
        row: Rect,
        tab: bool,
    ) -> f32 {
        let Some(rename) = &mut self.rename else {
            return 0.;
        };
        let id = rename.field.id;
        if ui.key_for(id, NamedKey::Escape) {
            ui.focus(Some(tab_id(&rename.draft.id)));
            self.rename = None;
            return 0.;
        }
        let submit = ui.key_for(id, NamedKey::Enter) || !ui.has_focus(id);
        if text_field(ui, &mut rename.field, at.center_v(26.), None, true) {
            rename.draft.name = rename.field.content().trim().into();
        }
        if submit {
            rename.show_error = true;
        }
        let error = s.edit_problem(&rename.draft);
        if let Some(text) = error.filter(|_| rename.show_error) {
            if submit {
                ui.focus(Some(id));
            }
            let style = ui.style().with_size(11.5).line_height(16.);
            let draw = |ui: &mut Ui, width| {
                let x = row.x.min(ui.bounds().right() - width - 6.);
                let y = row.bottom();
                if tab {
                    let h = ui.text(text, style).width / (width - 14.);
                    ui.p.rounded(
                        Rect::new(x, y, width, 14. + 16. * (1. + h.ceil())),
                        6.,
                        ui.theme.surface,
                    );
                }
                look::paragraph(ui, (x + 6., y + 3.), width - 12., text, style, ui.theme.red) + 8.
            };
            if tab {
                ui.on_layer(layer::POPUP, |ui| draw(ui, 256.));
                return 0.;
            }
            return draw(ui, row.w);
        }
        if submit && error.is_none() {
            if ui.has_focus(id) {
                ui.focus(Some(tab_id(&rename.draft.id)));
            }
            self.save = self.rename.take().map(|r| r.draft);
        }
        0.
    }
}

impl Desktop {
    pub(super) fn sandbox_popup(&mut self, ui: &mut Ui) {
        if let Some(draft) = self.controls.save.take() {
            let news = self.session.rename(&draft);
            self.hear(news);
            ui.repaint();
        }
        let Some(menu) = self.controls.menu.take() else {
            return;
        };
        let id = menu.opener;
        if !ui.popup_open(id) || menu.at.is_none() {
            if ui.popup_open(id) {
                ui.open_popup(None);
            }
            if ui.has_focus(id) {
                ui.focus(menu.previous);
            }
            return;
        }
        let Some(vm) = self.session.vm(&menu.vm).cloned() else {
            ui.open_popup(None);
            return;
        };
        let Some(at) = menu.at else {
            return;
        };
        let list = self.session.sandbox_menu(&vm);
        let entries: Vec<_> = list.iter().map(|e| item(&vm.id, e, self.words)).collect();
        self.controls.state.pointer = menu.pointer;
        let choice = look::popup(
            ui,
            id,
            at,
            &entries,
            self.appearance,
            &mut self.controls.state,
        );
        let Some(index) = entries.iter().position(|entry| Some(entry.id) == choice) else {
            self.controls.menu = Some(menu);
            return;
        };
        ui.focus(menu.previous);
        let row_id = tab_id(&vm.id);
        let row = self
            .controls
            .rows
            .iter()
            .find(|(id, _)| *id == row_id)
            .map(|(_, r)| *r);
        match list[index].name {
            Control::Terminal => {
                ui.focus(None);
                self.show_terminal(&vm.id, true);
            }
            Control::Start => self.act(Action::Start(vm.id)),
            Control::Stop => self.stop_from_card(&vm),
            Control::Log => self.open_console(ui, &vm.id, false),
            Control::Restart => {
                let news = self.session.restart_sandbox(&vm.id);
                self.hear(news);
            }
            Control::Rename => {
                let id = Id::of("sandbox-rename");
                let mut field = TextInput::new(id, "", ui.style().with_size(13.), ui.theme.ink);
                field.set_content(&vm.name);
                field.select_all();
                self.controls.rename = Some(Rename {
                    draft: self.session.draft(&vm),
                    original: vm.name,
                    ids: self.session.sandbox_ids(),
                    field,
                    show_error: false,
                });
                ui.focus(Some(id));
            }
            Control::Resources => {
                self.choose(vm.id.clone());
                self.chats.rooms.entry(vm.id.clone()).or_default().work = false;
                self.nav.show(&vm.id, Section::Overview);
                self.open_edit(ui, &vm, true);
            }
            Control::Icon => {
                let (anchor, pos) =
                    row.map_or((Id::of(("sandbox-icon", &vm.id)), at), |r| (row_id, r));
                self.picker.open(
                    ui,
                    self.hints.icons(),
                    anchor,
                    pos,
                    crate::identity::Target::sandbox(&vm),
                );
            }
            Control::Copy => {
                if let Some(command) = self.session.ssh.command(&vm.id) {
                    self.copy_ssh(ui, command);
                }
            }
            Control::Delete => self.dialog = self.session.deletion(&vm.id).map(Dialog::Delete),
        }
    }
}
