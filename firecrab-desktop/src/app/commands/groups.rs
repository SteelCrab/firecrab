use super::{At, CommandKind, Desktop, Form, Page, elsewhere, heading, problem};
use crate::commands::{Catalog, Command, Group, Table};
use crate::host::Vm;
use crate::icons::Icon;
use crate::look::{self, Entry, Kind, MenuState};
use crate::words::{Words, label};
use podbag_ui::ui::Ui;
use podbag_ui::widgets::scroll::scroll_view;
use podbag_ui::{CursorIcon, FocusKind, Id, NamedKey, Rect};

const STEP: f32 = 30.;
const ROW: f32 = 40.;

fn group_id(group: &Group) -> Id {
    Id::of(("group", group.key))
}

fn arrow(ui: &mut Ui, id: Id, index: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if ui.key_for(id, NamedKey::ArrowDown) {
        Some((index + 1) % len)
    } else if ui.key_for(id, NamedKey::ArrowUp) {
        Some((index + len - 1) % len)
    } else {
        None
    }
}

impl Page {
    pub(super) fn navigation(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        catalog: &Catalog,
        words: Words,
        blocked: bool,
    ) -> Option<&'static str> {
        let groups = &catalog.groups;
        let focused = groups.iter().position(|g| ui.has_focus(group_id(g)));
        let selected = groups.iter().position(|g| self.group == g.key);
        let mut chosen = None;
        if !blocked {
            let from = focused.or_else(|| {
                (self.find.content().is_empty() && ui.has_focus(self.find.id))
                    .then_some(selected.unwrap_or(0))
            });
            if let Some(at) = from
                && let Some(id) = ui.p.focused()
                && let Some(i) = arrow(ui, id, at, groups.len())
            {
                ui.focus(Some(group_id(&groups[i])));
                chosen = Some(groups[i].key);
            }
        }
        let current = if self.find.content().trim().is_empty() {
            Some(self.group)
        } else {
            None
        };
        if r.h < 60. {
            let id = Id::of("groups");
            ui.p.scroll_region(r, id);
            let (dx, dy) = ui.take_scroll_xy(id, 40.);
            self.across -= if dx.abs() > dy.abs() { dx } else { dy };
            let mut x = 0.;
            let mut seen = None;
            let mut buttons = Vec::new();
            for group in groups {
                let width = ui
                    .text(words.of(group.name), ui.style().weight(500))
                    .width
                    .ceil()
                    + 20.;
                if ui.has_focus(group_id(group))
                    || (focused.is_none() && Some(group.key) == current)
                {
                    seen = Some((group_id(group), x, x + width));
                }
                buttons.push(Rect::new(r.x + x, r.y, width, STEP));
                x += width;
            }
            if let Some((id, start, end)) = seen
                && self.seen != Some(id)
            {
                self.across = self.across.min(start).max(end - r.w);
                self.seen = Some(id);
            }
            self.across = self.across.clamp(0., (x - r.w).max(0.));
            ui.clip(r, |ui| {
                for (group, at) in groups.iter().zip(buttons) {
                    if group_button(ui, at.translate(-self.across, 0.), group, current, words) {
                        chosen = Some(group.key);
                    }
                }
            });
        } else {
            self.seen = None;
            scroll_view(ui, Id::of("groups"), r, &mut self.groups, |ui, area| {
                for (i, group) in groups.iter().enumerate() {
                    let row = area.with_h(STEP).translate(0., i as f32 * STEP);
                    if group_button(ui, row, group, current, words) {
                        chosen = Some(group.key);
                    }
                }
                groups.len() as f32 * STEP
            });
        }
        chosen
    }
}

fn group_button(
    ui: &mut Ui,
    row: Rect,
    group: &Group,
    current: Option<&str>,
    words: Words,
) -> bool {
    let id = group_id(group);
    let selected = Some(group.key) == current;
    let t = ui.theme;
    if selected {
        ui.p.rounded(row, 7., t.hover);
    }
    let ink = if selected || ui.hovered(id) {
        t.ink
    } else {
        t.ink2
    };
    let style = if selected {
        ui.style().weight(500)
    } else {
        ui.style()
    };
    ui.label(row.pad(10., 0.), words.of(group.name), style, ink);
    ui.p.hitbox(row, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, row.pad(4., 4.), 4.);
    ui.clicked(id)
}

mod panel;
mod search;

impl Desktop {
    pub(super) fn browse(&mut self, ui: &mut Ui, mut area: Rect) {
        let dark = self.dark(ui);
        let page = &mut self.commands;
        let words = self.words;
        let Some(catalog) = self.session.commands.catalog() else {
            return;
        };
        let Some(group) = catalog.group(page.group) else {
            return;
        };
        let management = matches!(self.nav.page(), crate::nav::Page::Manage(_));
        if !management && !page.all {
            let vms = self
                .session
                .snapshot()
                .map_or(&[][..], |s| s.vms.as_slice());
            let hits = catalog.search(
                words,
                page.find.content(),
                vms,
                &self.session.commands.recent,
            );
            if hits.is_empty()
                && self
                    .session
                    .ai
                    .as_ref()
                    .is_some_and(|d| !d.find(page.find.content(), 1).is_empty())
            {
                return;
            }
            if let Some(target) =
                page.results(ui, area, &hits, words, dark, (self.hints.icons(), vms))
            {
                self.visit(ui, target);
            }
            return;
        }

        if let Some(path) = group.list()
            && page.listed.as_deref() != Some(path)
        {
            page.listed = Some(path.to_owned());
            let path = path.to_owned();
            let news = self.session.load_table(&path, At::default());
            self.hear(news);
            ui.repaint();
            return;
        }
        if let Some(form) = group_header(ui, &mut area, group, words) {
            self.open_form(ui, form);
            return;
        }
        let target = catalog.elsewhere(group.key, &At::default());
        let mut chosen = None;
        let mut retry = false;
        let mut response = None;
        let vms = self
            .session
            .snapshot()
            .map_or(&[][..], |s| s.vms.as_slice());
        let mut table = Rows {
            icons: self.hints.icons(),
            picker: &mut self.picker,
            words,
            vms,
            group,
            dark,
            menu: &mut self.menu,
        };
        let scroll = area.inset(0., 0., -14., 0.);
        let card = management.then(|| self.session.panel(group.key)).flatten();
        let mut press = None;
        let visible = !self.hidden && !self.quitting && self.dialog.is_none();
        scroll_view(
            ui,
            Id::of("commands-list"),
            scroll,
            &mut self.commands.list,
            |ui, r| {
                let mut at = r.with_w(area.w);
                at.y += elsewhere(ui, at, words, target);
                if management {
                    if let Some(card) = &card {
                        let (height, button) = panel::draw(ui, at, card, self.commands.notes);
                        at.y += height;
                        press = button;
                    }
                    at.y += crate::app::scene::card(
                        ui,
                        at,
                        group.key,
                        words,
                        &self.preferences,
                        &mut self.commands.film,
                        visible,
                    );
                }
                if let Some(path) = group.list() {
                    at.y += 10.;
                    match self.session.commands.tables.get(path) {
                        Some(Ok(list)) => {
                            let (h, picked) = table.paint(ui, at, list);
                            at.y += h;
                            chosen = picked;
                        }
                        Some(Err(error)) => {
                            let (h, clicked) = problem(ui, at, words, error, &mut response);
                            at.y += h;
                            retry = clicked;
                        }
                        None => {
                            ui.label(
                                at.with_h(ROW),
                                words.of(label::LOADING),
                                ui.style(),
                                ui.theme.muted,
                            );
                            at.y += ROW;
                        }
                    }
                    at.y += 20.;
                    if management
                        && self
                            .session
                            .commands
                            .tables
                            .get(path)
                            .and_then(|r| r.as_ref().ok())
                            .is_some_and(|t| !t.items.is_empty())
                    {
                        let label = words.count("manage.commands", group.commands.len() as u64);
                        let bar = at.with_h(34.);
                        let id = Id::of(("commands", group.key));
                        if crate::app::sidebar::hit(ui, id, bar, &label) {
                            self.commands.unfolded = !self.commands.unfolded;
                        }
                        let mark = if self.commands.unfolded {
                            Icon::Down
                        } else {
                            Icon::Right
                        };
                        ui.p.icon(mark.id(), bar.with_w(16.).center_v(16.), ui.theme.muted);
                        ui.label(
                            bar.inset(21., 0., 0., 0.),
                            &label,
                            ui.style(),
                            ui.theme.ink2,
                        );
                        at.y += 34.;
                        if !self.commands.unfolded {
                            return at.y - r.y + 14.;
                        }
                    } else {
                        ui.label(
                            at.with_h(34.),
                            words.of(label::COMMANDS),
                            ui.style().with_size(12.),
                            ui.theme.muted,
                        );
                        at.y += 34.;
                    }
                } else {
                    at.y += 10.;
                }
                for command in &group.commands {
                    let code = group
                        .path()
                        .and_then(|root| command.display_path().strip_prefix(root))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| command.display_path());
                    if action(ui, at.with_h(ROW), command, words, code, false, dark) {
                        chosen = Some(Form::new(command));
                    }
                    at.y += ROW;
                }
                at.y - r.y + 14.
            },
        );
        if let Some(button) = press.and_then(|i| card.as_ref()?.buttons.get(i)) {
            if button.path == "notes" {
                self.commands.notes = !self.commands.notes;
                return;
            }
            if button.path == "check" {
                self.commands.notes = false;
                self.session.check_update(true);
                return;
            }
            if button.path == "retry" {
                self.session.retry_service();
                return;
            }
            if button.path == "start" {
                self.act(crate::host::Action::StartService);
                return;
            }
            chosen = button.form(catalog);
        }
        if let Some(key) = self
            .commands
            .film
            .as_mut()
            .and_then(|card| card.take_seen())
        {
            self.save(crate::app::menu::Preference::Watched(key));
        }
        if let Some((key, folded)) = self
            .commands
            .film
            .as_mut()
            .and_then(|card| card.take_fold())
        {
            self.save(crate::app::menu::Preference::Fold(key, folded));
        }
        if let Some(action) = response {
            self.respond(ui, action);
        }
        if retry {
            self.commands.listed = None;
        } else if let Some(form) = chosen {
            self.open_form(ui, form);
        }
    }
}

fn group_header(ui: &mut Ui, area: &mut Rect, group: &Group, words: Words) -> Option<Form> {
    let mut row = area.cut_top(STEP);
    if let Some(cmd) = group.commands.iter().find(|cmd| {
        matches!(
            cmd.path.split_whitespace().next_back(),
            Some("create" | "add" | "import")
        )
    }) {
        let text = cmd.name(words);
        let width = look::button_width(ui, text);
        if look::button(
            ui,
            Id::of("primary-command"),
            row.cut_right(width).center_v(28.),
            text,
            Kind::Strong,
            true,
        ) {
            return Some(Form::new(cmd));
        }
        row.cut_right(10.);
    }
    let name = if group.key == "image" {
        words.t("sidebar.linux_images")
    } else {
        words.of(group.name)
    };
    heading(ui, row, name, group.path());
    let h = ui.paragraph(
        area.x,
        area.y,
        area.w,
        words.of(group.about),
        ui.style().line_height(20.),
        ui.theme.ink2,
    );
    area.cut_top(h);
    None
}

fn command_id(command: &Command) -> Id {
    Id::of(("command", &command.path))
}

fn action(
    ui: &mut Ui,
    row: Rect,
    cmd: &Command,
    words: Words,
    path: &str,
    selected: bool,
    dark: bool,
) -> bool {
    let id = command_id(cmd);
    let t = ui.theme;
    ui.p.hitbox(row, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, row.pad(4., 4.), 4.);
    if row.intersect(&ui.p.current_clip()).h > 0. {
        if ui.hovered(id) || selected {
            ui.p.rounded(row, 7., t.hover);
        }
        ui.p.fill(row.with_h(1.), t.line);
        let mut area = row.pad(2., 0.);
        let mono = ui.style().with_size(12.).mono().line_height(18.);
        let width = (ui.text(path, mono).width.ceil() + 1.).min(area.w * 0.45);
        let code = area.cut_right(width);
        area.cut_right(14.);
        let name = area.cut_left(if ui.bounds().w >= 640. { 168. } else { area.w });
        let style = ui.style().weight(500);
        let baseline = look::baseline(ui, name, cmd.name(words), style);
        look::line(
            ui,
            (name.x, baseline),
            name.w,
            cmd.name(words),
            style,
            t.ink,
        );
        area.cut_left(14.);
        if area.w > 0. {
            look::line(
                ui,
                (area.x, baseline),
                area.w,
                cmd.about(words),
                ui.style().with_size(12.5),
                t.muted,
            );
        }
        look::line(
            ui,
            (code.x, baseline),
            code.w,
            path,
            mono,
            look::faint(dark),
        );
    }
    ui.clicked(id)
}

struct Rows<'a> {
    icons: &'a crate::identity::Icons,
    picker: &'a mut crate::app::icon_choice::Picker,
    words: Words,
    vms: &'a [Vm],
    group: &'a Group,
    menu: &'a mut MenuState,
    dark: bool,
}

impl Rows<'_> {
    fn paint(&mut self, ui: &mut Ui, mut r: Rect, table: &Table) -> (f32, Option<Form>) {
        let start = r.y;
        let t = ui.theme;
        if !table.warning.is_empty() {
            r.y += ui.paragraph(r.x, r.y, r.w, &table.warning, ui.style(), t.amber) + 8.;
        }
        if table.items.is_empty() {
            ui.label(
                r.with_h(ROW),
                self.group.empty(self.words),
                ui.style(),
                t.muted,
            );
            return (r.y + ROW - start, None);
        }
        let cols = columns(ui, table, self.words, r.w - 28.);
        for &(index, rect) in &cols {
            ui.label(
                rect.translate(r.x, r.y),
                table.columns[index].title(self.words),
                ui.style().with_size(12.),
                t.muted,
            );
        }
        r.y += STEP;
        let mut chosen = None;
        for item in &table.items {
            let row = r.with_h(ROW);
            r.y += ROW;
            let id = Id::of(("item", self.group.key, &item.choice.value));
            let button = id.with("more");
            let visible = ui.p.current_clip().intersect(&row).h > 0.;
            let cell = row.inset(0., 0., 28., 0.);
            ui.focusable(id, FocusKind::Activate, cell.pad(4., 4.), 4.);
            if !visible {
                if ui.popup_open(button) {
                    ui.open_popup(None);
                }
                ui.focusable(button, FocusKind::Activate, row, 7.);
                continue;
            }
            ui.p.hitbox(cell, id, CursorIcon::Default);
            ui.p.fill(row.with_h(1.), t.line);
            let cells = table.row(item, self.words, self.vms);
            for (i, &(index, rect)) in cols.iter().enumerate() {
                let Some(text) = cells.get(index) else {
                    continue;
                };
                if table.columns[index].name == "ALIAS"
                    && let Some(distro) = item.distro()
                {
                    let mut at = rect.translate(row.x, row.y).with_h(ROW);
                    ui.p.icon(
                        Icon::logo(distro.logo),
                        at.cut_left(18.).center_v(18.),
                        podbag_ui::rgb(distro.color(self.dark)),
                    );
                    at.cut_left(8.);
                    if let Some(alias) = item.alias() {
                        ui.label(at.cut_top(21.), &distro.name, ui.style().weight(500), t.ink);
                        ui.label(at, alias, ui.style().mono().with_size(11.5), t.muted);
                    } else {
                        ui.label(at, &distro.name, ui.style().weight(500), t.ink);
                    }
                    let version = table.get(item, "VERSION");
                    let tip = if version.starts_with("sha256:") {
                        format!("{text} · {version}")
                    } else {
                        text.clone()
                    };
                    ui.tooltip(id, cell, &tip);
                    continue;
                }
                let code = table.columns[index].code;
                let ink = if i == 0 { t.ink } else { t.ink2 };
                let style = if code {
                    ui.style().mono().with_size(12.5)
                } else if i == 0 {
                    ui.style().weight(500)
                } else {
                    ui.style()
                };
                let mut at = rect.translate(row.x, row.y).with_h(ROW);
                if i == 0 {
                    let value = &item.choice.value;
                    if item.kind == crate::commands::Value::Network {
                        self.picker.button(
                            ui,
                            self.icons,
                            self.words,
                            (id.with("icon"), at.cut_left(36.).with_w(28.).center_v(28.)),
                            crate::identity::Target::network(value),
                            true,
                        );
                    } else if item.kind == crate::commands::Value::Vm
                        && let Some(vm) = self.vms.iter().find(|vm| vm.id == *value)
                    {
                        self.icons.get(&crate::identity::Target::sandbox(vm)).paint(
                            ui,
                            at.cut_left(25.).center(17., 17.),
                            t.page,
                            crate::app::lit(vm),
                        );
                    }
                }
                ui.label(at, text, style, ink);
            }
            let actions = self.group.menu(item);
            if actions.is_empty() {
                continue;
            }
            if ui.entered(id) || ui.pressed(id).is_some_and(|p| p.clicks == 2) {
                *self.menu = MenuState::default();
                ui.focus(Some(button));
                ui.open_popup(Some(button));
            }
            let mut danger = false;
            let entries: Vec<_> = actions
                .iter()
                .map(|cmd| {
                    let mut entry = Entry::new(button.with(&cmd.path), cmd.name(self.words), true);
                    if !danger && cmd.kind == CommandKind::Danger {
                        entry.line_above = true;
                        danger = true;
                    }
                    entry
                })
                .collect();
            let at = row.with_w(28.).translate(row.w - 28., 0.).center_v(28.);
            let tip = (Icon::More, self.words.of(label::MORE));
            if let Some(choice) =
                look::menu(ui, button, at, tip, &entries, Some(self.dark), self.menu)
                && let Some(cmd) = actions.iter().find(|cmd| button.with(&cmd.path) == choice)
            {
                chosen = Some(Form::with(cmd, item));
            }
        }
        (r.y - start, chosen)
    }
}

/// Leave room for the short columns before sharing the rest with optional ones.
fn columns(ui: &mut Ui, table: &Table, words: Words, width: f32) -> Vec<(usize, Rect)> {
    let mut widths = Vec::new();
    for (i, col) in table.columns.iter().enumerate().filter(|(_, c)| !c.key) {
        let label = ui.text(col.title(words), ui.style().with_size(12.)).width;
        let min = if col.name == "ALIAS" {
            170.
        } else if col.code || col.name == "IPV4" {
            130.
        } else {
            78.
        };
        widths.push((i, (label + 16.).max(min)));
    }
    while (ui.bounds().w < 640. || widths.iter().map(|(_, w)| w).sum::<f32>() > width)
        && let Some(at) = widths.iter().rposition(|(i, _)| table.columns[*i].less)
    {
        widths.remove(at);
    }
    let total = widths.iter().map(|(_, w)| w).sum::<f32>().max(1.);
    let mut x = 0.;
    widths
        .into_iter()
        .map(|(i, w)| {
            let w = w * width / total;
            let r = Rect::new(x, 0., (w - 14.).max(1.), STEP);
            x += w;
            (i, r)
        })
        .collect()
}
