use super::*;
use crate::look::grid::{self, Caption};
use crate::session::ssh::{self as keys, Act, Change, Op, Sandbox};
use podbag_ui::Color;
use std::time::{Duration, Instant};
mod editor;
use editor::Editor;

#[derive(Default)]
pub(super) struct Page {
    pub film: Option<scene::Card>,
    scroll: ScrollState,
    edit: Option<Editor>,
    picking: Option<std::sync::mpsc::Receiver<Option<String>>>,
    flash: Option<(String, Instant)>,
    scope_scroll: ScrollState,
}

fn text(ui: &mut Ui, at: &mut Rect, message: &str, color: Color) {
    at.y += look::paragraph(
        ui,
        (at.x, at.y),
        at.w,
        message,
        ui.style().with_size(12.5).line_height(18.),
        color,
    ) + 7.;
}

fn hint(ui: &mut Ui, id: Id, area: Rect, text: &str) {
    ui.p.hitbox(area, id, CursorIcon::Default);
    ui.tooltip(id, area, text);
}

fn cell(ui: &mut Ui, area: Rect, value: &str, color: Color) {
    let style = ui.style().with_size(12.5);
    let value = cut(ui, value, area.w - 4., style);
    ui.caption(area, &value, style, color);
}

fn failure(ui: &mut Ui, id: Id, area: Rect, message: &str, w: Words, dialog: &mut Option<Dialog>) {
    cell(ui, area, w.t("cell.failed"), ui.theme.red);
    if sidebar::hit(ui, id, area, message) {
        *dialog = Some(Dialog::Details(message.to_owned(), Default::default()));
    }
}

impl Desktop {
    pub(super) fn ssh_page(&mut self, ui: &mut Ui, mut area: Rect) {
        let w = self.words;
        let mut head = column(area.cut_top(TABS));
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(CAPTION * 3.);
        }
        self.ssh_updates(ui);
        if self.session.ssh.data.version >= 2 {
            let label = format!("＋ {}", w.t("ai.add"));
            let width = look::button_width(ui, &label);
            let at = head.cut_right(width).center_v(28.);
            self.ssh_add_menu(ui, at, None, &label);
            head.cut_right(6.);
        }
        if self.ssh.film.is_none()
            && let Some(film) = crate::scene::Scene::new("guide/ssh")
        {
            self.ssh.film = Some(scene::Card::new(
                film,
                crate::scene::Scene::new("use/ssh"),
                &self.preferences,
            ));
        }
        if let Some(card) = &mut self.ssh.film {
            card.title_button(ui, &mut head, w);
        }
        ui.caption(
            head,
            w.t("ssh.title"),
            ui.style().with_size(14.).weight(600),
            ui.theme.ink,
        );
        let mut scroll = std::mem::take(&mut self.ssh.scroll);
        scroll_view(ui, Id::of("ssh-list"), area, &mut scroll, |ui, area| {
            let mut at = column(area);
            let visible = !self.hidden && !self.quitting && self.dialog.is_none();
            let dark = self.dark(ui);
            if let Some(card) = &mut self.ssh.film {
                if !card.folded {
                    at.y += card.draw(ui, at, w, dark, visible) + 10.;
                }
                let fold = card.take_fold();
                if let Some(key) = card.take_seen() {
                    self.save(menu::Preference::Watched(key));
                }
                if let Some((key, folded)) = fold {
                    self.save(menu::Preference::Fold(key, folded));
                }
            }
            self.ssh_form(ui, &mut at, None);
            let heading = ui.style().with_size(13.).weight(600);
            ui.caption(
                at.cut_top(grid::HEAD),
                w.t("ssh.into"),
                heading,
                ui.theme.ink,
            );
            text(ui, &mut at, &self.session.ssh.data.intro(w), ui.theme.muted);
            self.ssh_local(ui, &mut at);
            at.y += grid::HEAD_GAP;
            let title = at.cut_top(grid::HEAD);
            ui.caption(title, w.t("ssh.out"), heading, ui.theme.ink);
            hint(ui, Id::of("ssh-warning"), title, w.t("ssh.warning"));
            text(ui, &mut at, w.t("ssh.push"), ui.theme.muted);
            let rows = self.session.ssh.data.sandboxes.clone();
            if rows.is_empty() {
                text(ui, &mut at, w.t("plan.vm logs.none"), ui.theme.muted);
            }
            for vm in &rows {
                let rect = at.cut_top(grid::PICTURE_ROW);
                ui.p.fill(rect.with_h(1.), ui.theme.line);
                self.ssh_remote(ui, grid::Row::new(rect, 104.), vm);
                self.ssh_form(ui, &mut at, Some(&vm.id));
            }
            at.y - area.y + 18. + self.foot
        });
        self.ssh.scroll = scroll;
    }

    fn ssh_local(&mut self, ui: &mut Ui, at: &mut Rect) {
        let w = self.words;
        let t = ui.theme;
        let keys = self.session.ssh.data.keys.clone();
        let free = self.session.ssh.busy.is_none();
        for key in &keys {
            let rect = at.cut_top(grid::ROW);
            ui.p.fill(rect.with_h(1.), t.line);
            let row = grid::Row::new(rect, 104.);
            let info = Id::of(("ssh-fingerprint", &key.path));
            ui.p.icon(Icon::Key.id(), row.icon.center(18., 18.), t.muted);
            if let Some((id, until)) = &self.ssh.flash
                && *id == key.id
                && *until > Instant::now()
            {
                ui.p.rounded(rect, 6., t.green.with_alpha(0.11));
                ui.wake_at(*until);
            }
            let mut cells = row.with_detail();
            if !self.ssh_rename(ui, cells.name, &key.path) {
                let style = ui.style().with_size(12.5).weight(600);
                let file = if key.file.is_empty() && self.session.ssh.data.version >= 2 {
                    w.t("ssh.pasted")
                } else {
                    &key.file
                };
                let title = if file == key.name || file.is_empty() {
                    cells.name
                } else {
                    let width =
                        (ui.text(&key.name, style).width.ceil() + 9.).min(cells.name.w * 0.72);
                    let title = cells.name.cut_left(width);
                    cell(ui, cells.name, file, t.muted);
                    title
                };
                let shown = cut(ui, &key.name, title.w - 3., style);
                ui.caption(title, &shown, style, t.ink);
                hint(ui, info, row.name, &key.tooltip(w));
            }
            cell(ui, cells.detail, &key.kind, t.muted);
            let switch = row.button.inset(row.button.w - 36., 0., 0., 0.);
            let status = row.state.with_w(switch.x - row.state.x);
            if self.session.ssh.data.version >= 2 {
                self.ssh_key_menu(ui, row.end, key);
            }
            let id = Id::of(("ssh-key", &key.path));
            if let Some(act) = self
                .session
                .ssh
                .busy
                .as_ref()
                .filter(|a| a.id() == key.path)
            {
                work::spinner(ui, switch);
                cell(ui, row.state, w.t(act.word()), t.muted);
            } else {
                let mut on = key.on;
                ui.tooltip(id, switch, &key.name);
                if grid::switch(ui, id, switch, &mut on, free && key.usable()) {
                    self.session.ssh_act(key.switch());
                    ui.repaint();
                }
                let issue = self.session.ssh.issue(&key.path);
                if let Some(msg) = issue.filter(|k| *k != "ssh.config") {
                    failure(
                        ui,
                        id.with("error"),
                        row.state,
                        w.t(msg),
                        w,
                        &mut self.dialog,
                    );
                } else if key.problem.is_some() {
                    failure(
                        ui,
                        id.with("error"),
                        row.state,
                        &key.detail(w),
                        w,
                        &mut self.dialog,
                    );
                } else {
                    let scope = key.scope(&self.session.ssh.data, w);
                    cell(ui, status, &scope, t.muted);
                    hint(ui, id.with("scope"), status, &scope);
                }
            }
        }
        let state = &self.session.ssh;
        if free && keys.is_empty() {
            text(ui, at, w.t("ssh.empty"), t.muted);
        }
        let error = state
            .issue("list")
            .or_else(|| state.issue("new"))
            .or_else(|| {
                keys.iter()
                    .find_map(|k| state.issue(&k.path).filter(|v| *v == "ssh.config"))
            });
        if let Some(problem) = error {
            text(ui, at, w.t(problem), t.red);
            if problem == "ssh.config" {
                let mut line = at.cut_top(32.);
                if look::icon_button(
                    ui,
                    Id::of("ssh-config-copy"),
                    line.cut_right(28.).center_v(28.),
                    Icon::Copy,
                    w.t("word.copy"),
                    false,
                    true,
                ) {
                    self.copy_ssh(ui, keys::CONFIG_LINE.into());
                }
                ui.caption(
                    line,
                    keys::CONFIG_LINE,
                    ui.style().mono().with_size(12.5),
                    t.ink,
                );
            }
        } else if let Some(note) = state.notice_text(w) {
            text(ui, at, &note, t.muted);
        }
    }

    pub(super) fn copy_ssh(&mut self, ui: &mut Ui, command: String) {
        ui.p.clipboard().write(command);
        self.messages.push(self.words.copied(None), false);
    }

    fn ssh_remote(&mut self, ui: &mut Ui, row: grid::Row, vm: &Sandbox) {
        let w = self.words;
        let t = ui.theme;
        let id = &vm.id;
        if let Some(sandbox) = self.session.vm(id) {
            self.sandbox_logo(ui, row.icon, sandbox);
        }
        let cells = row.with_detail();
        let mut name = cells.name;
        let style = ui
            .style()
            .with_size(if name.w < 134. { 11.5 } else { 12.5 });
        if !vm.running() {
            cell(ui, name, &vm.name, t.muted);
            hint(ui, Id::of(("ssh-name", id)), name, &vm.name);
            return;
        }
        if let Some(command) = self.session.ssh.command(id) {
            let suffix = if name.w > 152. { ".firecrab" } else { "" };
            let width = ui.text(suffix, style).width.ceil() + 1.;
            let wanted = ui.text(&vm.name, style).width.ceil() + 1.;
            let mut copy = name.with_w(name.w.min(wanted + width + 28.));
            let button = copy.cut_right(28.).center_v(28.);
            let ext = copy.cut_right(width);
            name = copy;
            ui.caption(ext, suffix, style, t.muted);
            let tip = format!(
                "{}\n{}\n{}",
                w.t("ssh.copy_command"),
                command,
                w.t("ssh.vscode")
            );
            if look::icon_button(
                ui,
                Id::of(("ssh-copy", id)),
                button,
                Icon::Copy,
                &tip,
                false,
                true,
            ) {
                self.copy_ssh(ui, command);
            }
        }
        let shown = cut(ui, &vm.name, name.w, style);
        ui.caption(name, &shown, style, t.ink);
        hint(ui, Id::of(("ssh-name", id)), name, &vm.name);
        let key = vm.github.as_ref();
        let connected = key.is_some_and(|k| k.connected());
        if !self.ssh_rename(ui, cells.detail, id) {
            let label = key.map_or(w.t("ssh.none"), |k| {
                k.label.as_deref().unwrap_or(w.t("ssh.github"))
            });
            cell(ui, cells.detail, label, t.muted);
            hint(ui, Id::of(("ssh-label", id)), cells.detail, label);
        }
        let free = self.session.ssh.busy.is_none();
        if let Some(act) = self.session.ssh.busy.as_ref().filter(|a| a.id() == id) {
            let mut state = row.state;
            work::spinner(ui, state.cut_left(22.).center_v(20.));
            cell(ui, state, w.t(act.word()), t.muted);
            return;
        }
        let status = Id::of(("ssh-status", id));
        if let Some(message) = self.session.ssh.issue(id).or_else(|| key?.issue()) {
            failure(ui, status, row.state, w.t(message), w, &mut self.dialog);
        } else if let Some(key) = key {
            let mut state = row.state;
            ui.p.rounded(
                state.cut_left(14.).with_w(7.).center_v(7.),
                3.5,
                if connected { t.green } else { t.amber },
            );
            let word = if key.encrypted {
                w.t("ssh.encrypted")
            } else if connected {
                key.name.as_deref().unwrap_or_default()
            } else {
                w.t("ssh.unchecked")
            };
            cell(ui, state, word, if connected { t.ink } else { t.muted });
            let tip = if key.encrypted {
                key.status(w)
            } else if connected {
                format!("{}\n{}", key.status(w), w.t("ssh.git"))
            } else {
                w.t("ssh.check").to_owned()
            };
            hint(ui, status, row.state, &tip);
        }
        if let Some(key) = key {
            let remove = Id::of(("ssh-remove", id));
            let public = Id::of(("ssh-public", id));
            let check = Id::of(("ssh-check", id));
            let rename = Id::of(("ssh-label-edit", id));
            let replace = Id::of(("ssh-replace", id));
            let mut entries = vec![];
            if !key.encrypted {
                entries.push(Entry::new(
                    check,
                    w.t(if connected { "ssh.again" } else { "ssh.check" }),
                    free,
                ));
            }
            entries.push(Entry::new(public, w.t("ssh.copy_public"), free));
            if self.session.ssh.data.version >= 2 {
                entries.push(Entry::new(rename, w.t("ssh.rename"), free));
                entries.push(Entry::new(replace, w.t("ssh.replace"), free));
            }
            entries.push(Entry {
                line_above: true,
                ..Entry::new(remove, w.t("ssh.remove"), free)
            });
            let result = look::menu(
                ui,
                Id::of(("ssh-more", id)),
                row.end,
                (Icon::More, w.t("word.more")),
                &entries,
                self.appearance,
                &mut self.menu,
            );
            if result == Some(rename) {
                self.ssh_edit(
                    ui,
                    Op::Label,
                    id,
                    key.label.as_deref().unwrap_or(w.t("ssh.github")),
                );
            } else if result == Some(replace) {
                self.ssh_edit(ui, Op::Generate, id, &vm.name);
            } else if result == Some(remove) {
                self.dialog = Some(Dialog::DeleteSshKey(id.clone()));
                ui.repaint();
            } else if result == Some(public) {
                self.copy_ssh(ui, key.public.clone());
            } else if result == Some(check) {
                self.session.ssh_act(Act::Check(id.clone()));
                ui.repaint();
            }
            if !connected {
                let add = Id::of(("ssh-add", id));
                let label = w.t("ssh.add");
                ui.tooltip(add, row.button, label);
                let short = if look::button_width(ui, label) > row.button.w + 8. {
                    "+ GitHub ↗"
                } else {
                    label
                };
                if look::button(ui, add, row.button, short, Kind::Soft, free) {
                    ui.p.clipboard().write(key.public.clone());
                    self.messages.push(w.t("ssh.paste").into(), false);
                    self.open_link(keys::ADD.into());
                }
            }
        } else {
            let make = Id::of(("ssh-make", id));
            ui.tooltip(
                make,
                row.button,
                &format!("{}\n{}", w.t("ssh.push"), w.t("ssh.warning")),
            );
            if self.session.ssh.data.version >= 2 {
                self.ssh_add_menu(ui, row.button, Some(vm), w.t("ssh.connect"));
            } else if look::button(ui, make, row.button, w.t("ssh.make"), Kind::Soft, free) {
                self.session.ssh_act(Act::Make(id.clone()));
                ui.repaint();
            }
        }
    }

    pub(super) fn delete_ssh_key(&mut self, ui: &mut Ui, vm: String) -> Option<Dialog> {
        let w = self.words;
        let name = &self
            .session
            .ssh
            .data
            .sandboxes
            .iter()
            .find(|v| v.id == vm && v.running())?
            .name;
        let mut answer = (false, false);
        let escape = dialog(
            ui,
            Id::of("ssh-delete"),
            420_f32.min(ui.bounds().w - 32.),
            |ui, r| {
                let mut at = r;
                at.y += title(ui, r, &w.fill("ssh.confirm", &[("name", name)]));
                let link = w.t("ssh.settings");
                let width = look::button_width(ui, link);
                if look::button(
                    ui,
                    Id::of("ssh-settings"),
                    at.with_w(width).with_h(28.),
                    link,
                    Kind::Quiet,
                    true,
                ) {
                    self.open_link(keys::SETTINGS.into());
                }
                at.y += 43.;
                answer = self.confirm(ui, r, at.y, w.t("ssh.remove"), Kind::Danger, true);
                at.y - r.y + 34.
            },
        );
        if answer.0 {
            self.session.ssh_act(Act::Remove(vm));
            return None;
        }
        (!escape && !answer.1).then_some(Dialog::DeleteSshKey(vm))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod samples;
