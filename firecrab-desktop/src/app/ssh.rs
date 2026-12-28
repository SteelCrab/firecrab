use super::*;
use crate::session::ssh::{self as keys, Act, Sandbox};
use podbag_ui::Color;
use podbag_ui::widgets::switch::switch;

#[derive(Default)]
pub(super) struct Page {
    pub film: Option<scene::Card>,
    scroll: ScrollState,
    selected: Option<String>,
}

fn text(ui: &mut Ui, at: &mut Rect, text: &str, color: Color) {
    at.y += look::paragraph(
        ui,
        (at.x, at.y),
        at.w,
        text,
        ui.style().with_size(12.5).line_height(18.),
        color,
    ) + 7.;
}

fn heading(ui: &mut Ui, at: &mut Rect, name: &str, help: &str) {
    at.y += 14.;
    at.y += look::paragraph(
        ui,
        (at.x, at.y),
        at.w,
        name,
        ui.style().with_size(14.).weight(600).line_height(20.),
        ui.theme.ink,
    ) + 3.;
    text(ui, at, help, ui.theme.muted);
}

fn border(ui: &mut Ui, start: Rect, end: f32) {
    ui.p.bordered(
        start.with_h(end - start.y),
        9.,
        Color::TRANSPARENT,
        1.,
        ui.theme.line,
    );
}

fn line(ui: &mut Ui, at: Rect) {
    ui.p.fill(at.with_h(1.), ui.theme.line);
}

fn label(
    ui: &mut Ui,
    mut at: Rect,
    name: &str,
    detail: &str,
    style: TextStyle,
    ink: Color,
    off: bool,
) {
    let name_style = ui.style().weight(600);
    let shown = cut(ui, name, at.w, name_style);
    let row = at.cut_top(19.);
    ui.label(
        row,
        &shown,
        name_style,
        if off { ui.theme.muted } else { ui.theme.ink },
    );
    if shown != name {
        ui.tooltip(Id::of(("ssh-name", name)), row, name);
    }
    let shown = cut(ui, detail, at.w, style);
    ui.label(at, &shown, style, ink);
    if shown != detail {
        ui.tooltip(Id::of(("ssh-value", name)), at, detail);
    }
}

fn action_width(ui: &mut Ui, label: &str, busy: Option<&str>) -> f32 {
    let width = look::button_width(ui, label);
    let Some(word) = busy else {
        return width;
    };
    let style = ui.style().with_size(12.);
    width.max(22. + ui.text(word, style).width.ceil())
}

fn action(
    ui: &mut Ui,
    area: Rect,
    id: Id,
    label: &str,
    kind: Kind,
    busy: Option<&str>,
    enabled: bool,
) -> bool {
    if let Some(word) = busy {
        let mut row = area;
        work::spinner(ui, row.cut_left(20.));
        let style = ui.style().with_size(12.);
        if ui.text(word, style).width <= row.w {
            ui.label(row, word, style, ui.theme.muted);
        } else {
            ui.p.hitbox(area, id, CursorIcon::Default);
            ui.tooltip(id, area, word);
        }
        false
    } else {
        look::button(ui, id, area, label, kind, enabled)
    }
}

impl Desktop {
    pub(super) fn ssh_page(&mut self, ui: &mut Ui, mut area: Rect) {
        let mut head = column(area.cut_top(TABS));
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(CAPTION * 3.);
        }
        ui.label(
            head,
            self.words.t("ssh.title"),
            ui.style().with_size(15.).weight(600),
            ui.theme.ink,
        );
        let mut scroll = std::mem::take(&mut self.ssh.scroll);
        scroll_view(ui, Id::of("ssh-list"), area, &mut scroll, |ui, area| {
            let mut at = column(area);
            at.y += 10.;
            self.ssh_guide(ui, &mut at);
            self.ssh_local(ui, &mut at);
            self.ssh_remotes(ui, &mut at);
            at.y - area.y + 18.
        });
        self.ssh.scroll = scroll;
    }

    fn ssh_guide(&mut self, ui: &mut Ui, at: &mut Rect) {
        use crate::scene::Scene;
        if self.ssh.film.is_none()
            && let Some(film) = Scene::new("guide/ssh")
        {
            self.ssh.film = Some(scene::Card::new(
                film,
                Scene::new("use/ssh"),
                &self.preferences,
            ));
        }
        let visible = !self.hidden && !self.quitting && self.dialog.is_none();
        let dark = self.dark(ui);
        let Some(card) = &mut self.ssh.film else {
            return;
        };
        at.y += card.draw(ui, *at, self.words, dark, visible) + 4.;
        let fold = card.take_fold();
        if let Some(key) = card.take_seen() {
            self.save(menu::Preference::Watched(key));
        }
        if let Some((key, folded)) = fold {
            self.save(menu::Preference::Fold(key, folded));
        }
    }

    fn ssh_error(&self, ui: &mut Ui, at: &mut Rect, id: &str) {
        if let Some(message) = self.session.ssh.issue(id) {
            let mut inner = at.pad(if id == "list" { 0. } else { 12. }, 0.);
            text(ui, &mut inner, self.words.t(message), ui.theme.amber);
            at.y = inner.y + 3.;
        }
    }

    fn ssh_local(&mut self, ui: &mut Ui, at: &mut Rect) {
        let w = self.words;
        let t = ui.theme;
        heading(ui, at, w.t("ssh.into"), w.t("ssh.private"));
        self.ssh_error(ui, at, "list");
        let keys = self.session.ssh.data.keys.clone();
        let start = *at;
        let free = self.session.ssh.busy.is_none();
        let empty = keys.is_empty();
        if empty {
            let mut row = at.pad(12., 0.);
            row.y += 12.;
            text(
                ui,
                &mut row,
                w.t(if free { "ssh.empty" } else { "word.loading" }),
                t.muted,
            );
            at.y = row.y - 5.;
        }
        for key in keys {
            let mut row = at.with_h(56.).pad(12., 0.);
            let mark = row.cut_right(50.).center(44., 26.);
            row.cut_right(10.);
            let ink = if key.problem.is_some() {
                t.amber
            } else {
                t.muted
            };
            label(
                ui,
                row.center_v(38.),
                &key.name,
                &key.detail(w),
                ui.style().with_size(12.),
                ink,
                false,
            );
            if !key.fingerprint.is_empty() {
                let id = Id::of(("ssh-fingerprint", &key.path));
                ui.p.hitbox(row, id, CursorIcon::Default);
                ui.tooltip(id, row, &key.fingerprint);
            }
            let id = Id::of(("ssh-key", &key.path));
            if let Some(act) = self
                .session
                .ssh
                .busy
                .as_ref()
                .filter(|a| a.id() == key.path)
            {
                work::spinner(ui, mark);
                ui.tooltip(id, mark, w.t(act.word()));
            } else {
                let mut on = key.on;
                ui.tooltip(id, mark, &key.name);
                if switch(ui, id, mark, &mut on, free && key.usable()) {
                    self.session.ssh_act(key.switch());
                    ui.repaint();
                }
            }
            at.y += 56.;
            self.ssh_error(ui, at, &key.path);
            line(ui, *at);
        }
        let new = w.t("ssh.new");
        let busy = self
            .session
            .ssh
            .busy
            .as_ref()
            .filter(|a| **a == Act::New)
            .map(|a| w.t(a.word()));
        let width = action_width(ui, new, busy).min(at.w - 24.);
        if action(
            ui,
            at.with_h(48.).pad(12., 0.).with_w(width).center_v(28.),
            Id::of("ssh-new"),
            new,
            if empty { Kind::Strong } else { Kind::Soft },
            busy,
            free,
        ) {
            self.session.ssh_act(Act::New);
            ui.repaint();
        }
        at.y += 48.;
        self.ssh_error(ui, at, "new");
        border(ui, start, at.y);
        if let Some(message) = self.session.ssh.notice_text(w) {
            at.y += 7.;
            text(ui, at, &message, t.muted);
        }
        let state = &self.session.ssh;
        if !state.enabled() || state.data.sandboxes.is_empty() {
            return;
        }
        at.y += 8.;
        let vms = &state.data.sandboxes;
        let current = vms
            .iter()
            .position(|v| Some(&v.id) == self.ssh.selected.as_ref())
            .unwrap_or(0);
        let mut row = at.with_h(46.).pad(10., 0.);
        let parts = vms
            .iter()
            .map(|v| (Id::of(("ssh-vm", &v.id)), v.name.as_str(), None))
            .collect::<Vec<_>>();
        let width = chat::choices::width(ui, &parts, Some(current));
        let menu = parts.len() > 4 || width > row.w;
        let split = !menu && width + 215. > row.w;
        let height = if split { 84. } else { 46. };
        let width = if menu {
            row.w.min(144.).min(row.w * 0.36)
        } else {
            width
        };
        let place = row.cut_left(width).center_v(28.);
        ui.p.rounded(at.with_h(height), 8., t.sunken);
        let pick = if menu {
            let items = vms
                .iter()
                .map(|v| Item::Option(&v.name))
                .collect::<Vec<_>>();
            select(ui, Id::of("ssh-select"), place, &items, current, true)
        } else {
            chat::choices::segments(ui, place, &parts, Some(current), chat::choices::Mode::Bar)
        };
        if let Some(i) = pick {
            self.ssh.selected = Some(vms[i].id.clone());
            ui.repaint();
        }
        if split {
            row = at.with_h(40.).pad(12., 0.);
            row.y += 40.;
        } else {
            row.cut_left(12.);
        }
        if let Some(command) = state.command(&vms[current].id) {
            self.ssh_command(ui, row, &command);
        }
        at.y += height + 6.;
        text(ui, at, w.t("ssh.vscode"), t.muted);
    }

    pub(super) fn ssh_overview(&mut self, ui: &mut Ui, at: &mut Rect, id: &str) {
        if let Some(command) = self.session.ssh.command(id) {
            at.y += 12.;
            let mut row = at.with_h(44.).pad(12., 0.);
            ui.p.rounded(at.with_h(44.), 8., ui.theme.sunken);
            ui.label(
                row.cut_left(54.),
                "SSH",
                ui.style().weight(600),
                ui.theme.ink,
            );
            self.ssh_command(ui, row, &command);
            at.y += 44.;
        }
    }

    fn ssh_command(&mut self, ui: &mut Ui, mut row: Rect, command: &str) {
        let copy = self.words.t("word.copy");
        let width = look::button_width(ui, copy);
        if look::button(
            ui,
            Id::of("ssh-copy"),
            row.cut_right(width).center_v(28.),
            copy,
            Kind::Soft,
            true,
        ) {
            ui.p.clipboard().write(command.into());
            self.messages.push(self.words.copied(None), false);
        }
        row.cut_right(6.);
        let style = ui.style().mono().with_size(12.5);
        let visible = cut(ui, command, row.w, style);
        ui.label(row, &visible, style, ui.theme.ink);
        if visible != command {
            ui.tooltip(Id::of("ssh-command"), row, command);
        }
    }

    fn ssh_remotes(&mut self, ui: &mut Ui, at: &mut Rect) {
        let w = self.words;
        heading(ui, at, w.t("ssh.out"), w.t("ssh.push"));
        let rows = self.session.ssh.data.sandboxes.clone();
        if rows.is_empty() {
            text(ui, at, w.t("plan.vm logs.none"), ui.theme.muted);
            return;
        }
        let start = *at;
        let mut connected = false;
        let mut has_key = false;
        for vm in &rows {
            if at.y != start.y {
                line(ui, *at);
            }
            self.ssh_remote(ui, at, vm);
            connected |= vm.github.as_ref().is_some_and(|k| k.connected());
            has_key |= vm.github.is_some();
        }
        border(ui, start, at.y);
        at.y += 8.;
        if connected {
            text(ui, at, w.t("ssh.git"), ui.theme.muted);
        }
        if has_key {
            text(ui, at, w.t("ssh.warning"), ui.theme.muted);
        }
    }

    fn ssh_remote(&mut self, ui: &mut Ui, at: &mut Rect, vm: &Sandbox) {
        let w = self.words;
        let t = ui.theme;
        let id = &vm.id;
        let key = vm.github.as_ref();
        let connected = key.is_some_and(|k| k.connected());
        let copy = w.t("word.copy");
        let add = w.t("ssh.add");
        let main = w.t(if key.is_none() {
            "ssh.make"
        } else if connected {
            "ssh.again"
        } else {
            "ssh.check"
        });
        let ready = vm.running();
        let free = self.session.ssh.busy.is_none();
        let busy = self
            .session
            .ssh
            .busy
            .as_ref()
            .filter(|a| a.id() == id)
            .map(|a| w.t(a.word()));
        let mut width = look::button_width(ui, main) + 10.;
        if key.is_some() {
            width += 34.;
            if !connected {
                width += look::button_width(ui, copy) + look::button_width(ui, add) + 14.;
            }
        }
        let status = vm.status(w);
        let style = ui.style().with_size(12.);
        let style = if key.is_some() && ready && !connected {
            style.mono()
        } else {
            style
        };
        let sandbox = self.session.vm(id);
        let logo_width = if sandbox.is_some() { 26. } else { 0. };
        let stack =
            ready && width + ui.text(&status, style).width.min(350.) + logo_width + 34. > at.w;
        let height = if stack { 94. } else { 56. };
        let mut row = at.with_h(height).pad(12., 0.);
        if let Some(sandbox) = sandbox {
            self.sandbox_logo(
                ui,
                row.cut_left(logo_width).with_h(56.).center(18., 18.),
                sandbox,
            );
        }
        let mut tools = Tools {
            right: row.right(),
            middle: row.y + if stack { 70. } else { 28. },
        };
        if ready {
            if let Some(key) = key {
                let mark = tools.take(28.);
                let remove = Id::of(("ssh-remove", id));
                let public = Id::of(("ssh-public-menu", id));
                let entries = [
                    Entry::new(public, copy, free),
                    Entry::new(remove, w.t("ssh.remove"), free),
                ];
                let chosen = look::menu(
                    ui,
                    Id::of(("ssh-more", id)),
                    mark,
                    (Icon::More, w.t("word.more")),
                    &entries,
                    self.appearance,
                    &mut self.menu,
                );
                if chosen == Some(remove) {
                    self.dialog = Some(Dialog::DeleteSshKey(id.clone()));
                    ui.repaint();
                }
                if chosen == Some(public) {
                    ui.p.clipboard().write(key.public.clone());
                    self.messages.push(w.copied(None), false);
                }
            }
            let spare = if stack {
                row.w - width
            } else {
                row.w - width - ui.text(&status, style).width.min(350.)
            };
            let main_width =
                action_width(ui, main, busy).min(look::button_width(ui, main) + spare.max(0.));
            if action(
                ui,
                tools.take(main_width),
                Id::of((
                    if key.is_some() {
                        "ssh-check"
                    } else {
                        "ssh-make"
                    },
                    id,
                )),
                main,
                if key.is_none() {
                    Kind::Strong
                } else {
                    Kind::Soft
                },
                busy,
                free,
            ) {
                self.session.ssh_act(if key.is_none() {
                    Act::Make(id.clone())
                } else {
                    Act::Check(id.clone())
                });
                ui.repaint();
            }
            if let Some(key) = key.filter(|_| !connected) {
                if tools.button(ui, Id::of(("ssh-add", id)), add, Kind::Strong, free) {
                    ui.p.clipboard().write(key.public.clone());
                    self.messages.push(w.t("ssh.paste").into(), false);
                    self.open_link(keys::ADD.into());
                }
                if tools.button(ui, Id::of(("ssh-public", id)), copy, Kind::Quiet, free) {
                    ui.p.clipboard().write(key.public.clone());
                    self.messages.push(w.copied(None), false);
                }
            }
            if !stack {
                row.w = tools.right - row.x;
            }
        }
        let ink = if connected && ready { t.green } else { t.muted };
        label(
            ui,
            row.with_h(56.).center_v(38.),
            &vm.name,
            &status,
            style,
            ink,
            !ready,
        );
        at.y += height;
        if let Some(issue) = self
            .session
            .ssh
            .issue(id)
            .or_else(|| key.filter(|_| ready).and_then(|k| k.issue()))
        {
            let mut inner = at.pad(12., 0.);
            text(ui, &mut inner, w.t(issue), t.amber);
            at.y = inner.y + 3.;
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
