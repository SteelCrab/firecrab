use super::*;
use crate::look::grid::{self, Caption};
use crate::session::ssh::{self as keys, Act, Sandbox};
use podbag_ui::Color;

#[derive(Default)]
pub(super) struct Page {
    pub film: Option<scene::Card>,
    scroll: ScrollState,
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
        let at = head.cut_right(28.).center_v(28.);
        let id = Id::of("ssh-new");
        if self.session.ssh.busy == Some(Act::New) {
            work::spinner(ui, at);
        } else if look::icon_button(
            ui,
            id,
            at,
            Icon::Plus,
            w.t("ssh.new"),
            false,
            self.session.ssh.busy.is_none(),
        ) {
            self.session.ssh_act(Act::New);
            ui.repaint();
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
            ui.style().with_size(15.).weight(600),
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
            self.ssh_local(ui, &mut at);
            at.y += grid::HEAD_GAP;
            let row = grid::Row::new(at.cut_top(grid::HEAD), 104.);
            let heading = ui.style().with_size(13.).weight(600);
            ui.caption(row.title(), w.t("scene.all.sandbox"), heading, ui.theme.ink);
            ui.caption(row.state, "GitHub", heading, ui.theme.ink);
            hint(ui, Id::of("ssh-warning"), row.state, w.t("ssh.warning"));
            let rows = self.session.ssh.data.sandboxes.clone();
            if rows.is_empty() {
                text(ui, &mut at, w.t("plan.vm logs.none"), ui.theme.muted);
            }
            for vm in &rows {
                let rect = at.cut_top(grid::PICTURE_ROW);
                ui.p.fill(rect.with_h(1.), ui.theme.line);
                self.ssh_remote(ui, grid::Row::new(rect, 104.), vm);
            }
            at.y - area.y + 18.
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
            cell(ui, row.title(), &key.name, t.ink);
            let details = [key.name.as_str(), &key.detail(w), &key.fingerprint]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            hint(ui, info, row.title(), &details);
            let id = Id::of(("ssh-key", &key.path));
            if let Some(act) = self
                .session
                .ssh
                .busy
                .as_ref()
                .filter(|a| a.id() == key.path)
            {
                work::spinner(ui, row.end);
                cell(ui, row.state, w.t(act.word()), t.muted);
            } else {
                let mut on = key.on;
                ui.tooltip(id, row.end, w.t("ssh.private"));
                if grid::switch(ui, id, row.end, &mut on, free && key.usable()) {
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
                    cell(ui, row.state, &key.kind, t.muted);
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
        let mut name = row.title();
        let style = ui
            .style()
            .with_size(if name.w < 134. { 11.5 } else { 12.5 });
        if !vm.running() {
            cell(ui, name, &vm.name, t.muted);
            hint(ui, Id::of(("ssh-name", id)), name, &vm.name);
            return;
        }
        if let Some(command) = self.session.ssh.command(id) {
            let suffix = ".firecrab";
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
            let word = if connected {
                key.name.as_deref().unwrap_or_default()
            } else {
                w.t("ssh.unchecked")
            };
            cell(ui, state, word, if connected { t.ink } else { t.muted });
            let tip = if connected {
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
            let entries = [
                Entry::new(
                    check,
                    w.t(if connected { "ssh.again" } else { "ssh.check" }),
                    free,
                ),
                Entry::new(public, w.t("ssh.copy_public"), free),
                Entry::new(remove, w.t("ssh.remove"), free),
            ];
            let result = look::menu(
                ui,
                Id::of(("ssh-more", id)),
                row.end,
                (Icon::More, w.t("word.more")),
                &entries,
                self.appearance,
                &mut self.menu,
            );
            if result == Some(remove) {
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
            if look::button(ui, make, row.button, w.t("ssh.make"), Kind::Soft, free) {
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
