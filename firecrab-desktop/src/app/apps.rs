//! Programs on the sandbox desktop and packages from its software catalog.

use super::inside::{input, pair, size};
use super::*;
use crate::guest::apps::{self, Act, App, Family};
use crate::nav::Shelf;

pub(super) fn decode(icon: &apps::Icon) -> Option<Image> {
    if !icon.bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    for bytes in icon.bytes.get(16..24)?.as_chunks::<4>().0 {
        if !(1..=512).contains(&u32::from_be_bytes(*bytes)) {
            return None;
        }
    }
    Image::png(&icon.bytes).ok()
}

pub(super) fn meter(ui: &mut Ui, at: Rect, line: &apps::install::Progress) {
    ui.label(at, &line.text, ui.style().with_size(12.), ui.theme.ink2);
    if let Some(fraction) = line.fraction {
        let bar = Rect::new(at.x, at.bottom() - 3., at.w, 3.);
        ui.p.rounded(bar, 1.5, ui.theme.line);
        ui.p.rounded(bar.with_w(bar.w * fraction), 1.5, ui.theme.accent);
    }
}

impl Desktop {
    pub(super) fn install_in_list(&self, id: &str, shelf: Shelf, manage: bool) -> bool {
        let pages = &self.session.inside;
        let Some(data) = pages.programs(id, shelf).known() else {
            return false;
        };
        let tracked = |key: &str| pages.installing(id, Some(&format!("app:{key}"))).is_some();
        if !manage {
            return false;
        }
        match shelf {
            Shelf::Add => {
                if let Some(found) = self.guest.results.get(id) {
                    return found.iter().any(|row| {
                        tracked(row.shelf.as_ref().map_or(&row.package.name, |(key, _)| key))
                    });
                }
            }
            Shelf::Updates => {
                return data.updates.iter().flatten().any(|row| tracked(&row.name));
            }
            Shelf::Running | Shelf::Installed => {
                return data.rows.iter().any(|row| {
                    (shelf != Shelf::Running || row.runs.is_some())
                        && row.package.as_deref().is_some_and(tracked)
                });
            }
        }
        let Some(items) = pages.shelf(id).known() else {
            return false;
        };
        choices(items, &data.rows, data.family, self.words, pages.added(id))
            .iter()
            .any(|(key, ..)| tracked(key))
    }

    fn install_status(
        &mut self,
        ui: &mut Ui,
        tools: &mut Tools,
        id: &str,
        key: &str,
        package: &str,
    ) -> bool {
        let pages = &mut self.session.inside;
        if pages.added(id).iter().any(|p| p == package) {
            let app = pages
                .apps(id)
                .known()
                .unwrap_or_default()
                .iter()
                .find(|a| a.package.as_deref() == Some(package));
            if let Some(a) = app
                && tools.button(
                    ui,
                    Id::of(("open-added", id, key)),
                    self.words.t("word.open"),
                    Kind::Soft,
                    true,
                )
            {
                let name = a.id.clone();
                self.open_app(id, name);
            }
            ui.label(
                Rect::new(tools.right - 85., tools.middle - 14., 85., 28.),
                self.words.t("apps.installed"),
                ui.style(),
                ui.theme.muted,
            );
            tools.right -= 92.;
            return true;
        }
        if let Some(line) = pages.installing(id, Some(&format!("app:{key}"))) {
            meter(
                ui,
                Rect::new(tools.right - 175., tools.middle - 15., 175., 30.),
                &line,
            );
            tools.right -= 187.;
            return true;
        }
        false
    }

    pub(super) fn programs(
        &mut self,
        ui: &mut Ui,
        r: &mut Rect,
        vm: &Vm,
        shelf: Shelf,
        manage: bool,
    ) {
        let id = vm.id.as_str();
        let w = self.words;
        self.cache_icons(id);
        let Some(data) = self.session.inside.programs(id, shelf).known() else {
            return;
        };
        let family = data.family;
        let count = data.rows.len();
        if !manage {
            let key = if cfg!(target_os = "macos") {
                "apps.system_mac"
            } else if cfg!(windows) {
                "apps.system_windows"
            } else {
                "apps.system_linux"
            };
            ui.label(r.with_h(28.), w.t(key), ui.style(), ui.theme.muted);
            r.y += 40.;
            self.tiles(ui, r, id, count);
        } else {
            match shelf {
                Shelf::Installed | Shelf::Running => {
                    let mut empty = true;
                    for i in 0..count {
                        let Some(app) = self
                            .session
                            .inside
                            .programs(id, shelf)
                            .known()
                            .and_then(|p| p.rows.get(i))
                        else {
                            break;
                        };
                        if shelf == Shelf::Running && app.runs.is_none() {
                            continue;
                        }
                        empty = false;
                        if inside::visible(ui, r.with_h(52.)) {
                            self.app_row(ui, r, id, &app.clone());
                        } else {
                            r.y += 52.;
                            let name = format!("app:{}", app.id);
                            if self.session.inside.error(id, &name).is_some() {
                                self.row_error(ui, r, id, &name);
                            }
                        }
                    }
                    if empty {
                        let text = w.t(if shelf == Shelf::Running {
                            "apps.none_running"
                        } else {
                            "apps.empty"
                        });
                        ui.label(r.with_h(38.), text, ui.style(), ui.theme.muted);
                        r.y += 38.;
                    }
                }
                Shelf::Updates => {
                    let Some(updates) = data.updates.as_ref() else {
                        return;
                    };
                    let len = updates.len();
                    if updates.is_empty() {
                        ui.label(
                            r.with_h(38.),
                            w.t("apps.no_updates"),
                            ui.style(),
                            ui.theme.muted,
                        );
                    } else {
                        let mut tools = Tools {
                            right: r.right(),
                            middle: r.y + 16.,
                        };
                        if tools.button(
                            ui,
                            Id::of(("update-all", id)),
                            w.t("apps.update_all"),
                            Kind::Strong,
                            true,
                        ) {
                            self.session.inside.plan(id, Act::Update(None));
                        }
                    }
                    r.y += 38.;
                    for i in 0..len {
                        if !inside::visible(ui, r.with_h(48.)) {
                            r.y += 48.;
                            continue;
                        }
                        let Some(package) = self
                            .session
                            .inside
                            .updates(id)
                            .known()
                            .and_then(|rows| rows.get(i))
                            .cloned()
                        else {
                            break;
                        };
                        let mut tools = Tools {
                            right: r.right(),
                            middle: r.y + 24.,
                        };
                        if let Some(line) = self
                            .session
                            .inside
                            .installing(id, Some(&format!("app:{}", package.name)))
                        {
                            meter(
                                ui,
                                Rect::new(tools.right - 175., tools.middle - 15., 175., 30.),
                                &line,
                            );
                            tools.right -= 187.;
                        } else if tools.button(
                            ui,
                            Id::of(("update", id, &package.name)),
                            w.t("command.update.name"),
                            Kind::Soft,
                            true,
                        ) {
                            self.session
                                .inside
                                .plan(id, Act::Update(Some(package.name.clone())));
                        }
                        let (name, versions) = package
                            .update_label(self.session.inside.apps(id).known().unwrap_or_default());
                        pair(ui, r.with_h(48.).with_w(tools.right - r.x), name, &versions);
                        r.y += 48.;
                    }
                }
                Shelf::Add => {
                    self.app_search(ui, r, id);
                    if !self.guest.results.contains_key(id) {
                        self.install_list(ui, r, id, family);
                    }
                }
            }
        }
    }

    /// Icons are decoded once, off the UI thread when the window has one.
    pub(super) fn cache_icons(&mut self, id: &str) {
        let Some(data) = self.session.inside.programs(id, Shelf::Installed).known() else {
            return;
        };
        for (key, icon) in &data.icons {
            if self.guest.icons.len() >= 256 {
                break;
            }
            self.guest
                .icons
                .entry(key.clone())
                .or_insert_with(|| match &self.open {
                    menu::Opener::Inline(_) => decode(icon),
                    menu::Opener::Background(tx) => {
                        let _ = tx.send(menu::Open::Icon(icon.clone()));
                        None
                    }
                });
        }
    }

    fn app_mark(&self, ui: &mut Ui, at: Rect, app: &App) {
        if let Some(Some(image)) = app.icon.as_ref().and_then(|key| self.guest.icons.get(key)) {
            ui.p.image(*image, at);
            return;
        }
        let icon = if app.id.contains("Editor") || app.id.contains("writer") {
            Icon::Doc
        } else if app.categories.iter().any(|v| v == "Graphics")
            || app.id.contains("gimp")
            || app.id.contains("inkscape")
        {
            Icon::Image
        } else if app.is_terminal() {
            Icon::Prompt
        } else {
            Icon::Win
        };
        ui.p.icon(icon.id(), at, ui.theme.ink2);
    }

    fn tiles(&mut self, ui: &mut Ui, r: &mut Rect, id: &str, len: usize) {
        let w = self.words;
        let t = ui.theme;
        let count = (r.w / 94.).floor().max(1.) as usize;
        if len == 0 {
            ui.label(r.with_h(32.), w.t("apps.empty"), ui.style(), t.muted);
            r.y += 36.;
            let text = w.t("apps.add");
            let button = r.with_h(30.).with_w(look::button_width(ui, text));
            if look::button(ui, Id::of(("add-apps", id)), button, text, Kind::Soft, true) {
                self.nav.apps(Shelf::Add);
                self.nav.narrow_to(Some(id));
                ui.repaint();
            }
            r.y += 42.;
        }
        for start in (0..len).step_by(count) {
            let Some(rows) = self.session.inside.apps(id).known() else {
                break;
            };
            let Some(chunk) = rows.get(start..(start + count).min(rows.len())) else {
                break;
            };
            let errors = chunk
                .iter()
                .map(|a| format!("app:{}", a.id))
                .filter(|name| self.session.inside.error(id, name).is_some())
                .collect::<Vec<_>>();
            let mut launch = None;
            if inside::visible(ui, r.with_h(88.)) {
                for (i, app) in chunk.iter().enumerate() {
                    let tile = Rect::new(r.x + i as f32 * 94., r.y, 92., 88.);
                    let key = Id::of(("launch", id, &app.id));
                    let busy = self
                        .session
                        .inside
                        .busy(id, &format!("app:{}", app.id))
                        .is_some();
                    let square = tile.with_h(52.).center(52., 52.);
                    ui.p.bordered(
                        square,
                        12.,
                        if ui.hovered(key) { t.hover } else { t.sunken },
                        1.,
                        t.line,
                    );
                    self.app_mark(ui, square.center(32., 32.), app);
                    if app.runs.is_some() {
                        sidebar::dot(
                            ui,
                            Rect::new(square.right() - 5., square.bottom() - 5., 8., 8.),
                            self.dark(ui),
                        );
                    }
                    let style = ui.style().with_size(12.);
                    let mut ink = t.ink;
                    let name = if let Some(text) = self.touched(id, Section::Apps, Some(&app.id)) {
                        ink = chat::coral(self.dark(ui));
                        ui.p.bordered(tile, 8., podbag_ui::Color::TRANSPARENT, 2., ink);
                        cut(ui, &text, tile.w - 2., style)
                    } else if busy {
                        w.t("apps.opening").into()
                    } else {
                        cut(ui, &app.name, tile.w - 2., style)
                    };
                    let text = ui.text(&name, style);
                    ui.p.draw_text(
                        &text,
                        tile.x + (tile.w - text.width) / 2.,
                        tile.y + 58.,
                        ink,
                    );
                    if !busy && sidebar::hit(ui, key, tile, &app.name) {
                        launch = Some(app.id.clone());
                    }
                }
            }
            if let Some(app) = launch {
                self.open_app(id, app);
            }
            r.y += 92.;
            for name in errors {
                self.row_error(ui, r, id, &name);
            }
        }
    }

    fn open_app(&mut self, vm: &str, name: String) {
        if self
            .session
            .inside
            .apps(vm)
            .known()
            .is_some_and(|rows| rows.iter().any(|app| app.id == name && app.is_terminal()))
        {
            self.show_terminal(vm, true);
        } else {
            self.session.inside.act(vm, Act::Launch(name));
        }
    }

    fn app_row(&mut self, ui: &mut Ui, r: &mut Rect, id: &str, app: &App) {
        let w = self.words;
        let key = Id::of(("program", id, &app.id));
        let mut row = r.with_h(52.);
        ui.p.fill(row.with_h(1.), ui.theme.line);
        let outline = row.pad(-6., 1.);
        self.app_mark(ui, row.cut_left(28.).center_v(28.), app);
        row.cut_left(10.);
        if let Some(package) = &app.package
            && let Some(line) = self
                .session
                .inside
                .installing(id, Some(&format!("app:{package}")))
        {
            meter(ui, row.cut_right(175.).center_v(30.), &line);
            pair(ui, row, &app.name, "");
            r.y += 52.;
            return;
        }
        let menu = row.cut_right(28.).center_v(28.);
        let busy = self
            .session
            .inside
            .busy(id, &format!("app:{}", app.id))
            .is_some();
        let mut tools = Tools {
            right: menu.x - 6.,
            middle: r.y + 26.,
        };
        let label = if busy {
            "apps.opening"
        } else if app.runs.is_some() && !app.is_terminal() {
            "apps.window"
        } else {
            "word.open"
        };
        if tools.button(ui, key.with("launch"), w.t(label), Kind::Soft, !busy) {
            self.open_app(id, app.id.clone());
        }
        row.w = tools.right - row.x;
        let launcher = w.t(if cfg!(windows) {
            "apps.start_menu"
        } else if cfg!(target_os = "macos") {
            "apps.launchpad"
        } else {
            "apps.desktop_menu"
        });
        let launch = format!("{} · {launcher}", w.t("apps.launcher"));
        if app.runs.is_some() {
            sidebar::dot(ui, row.cut_left(14.), self.dark(ui));
        }
        let mut detail = app.version.clone().unwrap_or_default();
        if let Some(bytes) = app.runs.as_ref().map(|run| run.memory).or(app.bytes) {
            if !detail.is_empty() {
                detail.push_str("  ·  ");
            }
            detail.push_str(&size(w, bytes));
        }
        if app.in_launcher {
            if !detail.is_empty() {
                detail.push_str("  ·  ");
            }
            detail.push_str(w.t("apps.in_launcher"));
        }
        if let Some(line) = self.touched(id, Section::Apps, Some(&app.id)) {
            let ink = chat::coral(self.dark(ui));
            ui.p.bordered(outline, 8., podbag_ui::Color::TRANSPARENT, 2., ink);
            let mut labels = row.center_v(36.);
            ui.label(
                labels.cut_top(19.),
                &app.name,
                ui.style().weight(600),
                ui.theme.ink,
            );
            ui.label(labels, &line, ui.style().with_size(12.), ink);
        } else {
            pair(ui, row, &app.name, &detail);
        }
        let window = key.with("launch-window");
        let entries = [
            Entry::new(window, w.t("apps.open_window"), !busy),
            Entry {
                checked: Some(app.in_launcher),
                ..Entry::new(key.with(("launcher", app.in_launcher)), &launch, !busy)
            },
            Entry::new(
                key.with("close"),
                w.of(label::CLOSE),
                app.runs.is_some() && !busy,
            ),
            Entry::new(
                key.with("remove"),
                w.t("guest.uninstall"),
                app.package.is_some() && !busy,
            ),
        ];
        if let Some(choice) = look::menu(
            ui,
            key,
            menu,
            (Icon::More, w.of(label::MORE)),
            if app.is_terminal() {
                &entries
            } else {
                &entries[1..]
            },
            self.appearance,
            &mut self.menu,
        ) {
            if choice == window {
                self.session.inside.act(id, Act::Launch(app.id.clone()));
            } else if choice == entries[1].id {
                self.session.inside.act(
                    id,
                    Act::Launcher {
                        id: app.id.clone(),
                        put: !app.in_launcher,
                    },
                );
            } else if choice == entries[2].id {
                self.session.inside.plan(id, Act::Close(app.id.clone()));
            } else if let Some(package) = &app.package {
                self.session.inside.plan(id, Act::Remove(package.clone()));
            }
        }
        r.y += 52.;
        self.row_error(ui, r, id, &format!("app:{}", app.id));
        if let Some(package) = &app.package {
            self.row_error(ui, r, id, &format!("app:{package}"));
        }
    }

    fn app_search(&mut self, ui: &mut Ui, r: &mut Rect, id: &str) {
        let w = self.words;
        let key = Id::of(("find-app", id));
        let field = self
            .guest
            .fields
            .entry(key)
            .or_insert_with(|| input(key, w.t("apps.find")));
        let mut tools = Tools {
            right: r.right(),
            middle: r.y + 16.,
        };
        let find = tools.button(
            ui,
            key.with("find"),
            w.t("word.find"),
            Kind::Soft,
            !field.content().is_empty(),
        );
        if text_field(
            ui,
            field,
            r.with_h(32.).with_w(tools.right - r.x),
            Some(Icon::Search.id()),
            true,
        ) {
            self.guest.results.remove(id);
            let hits = self.session.inside.shelf_hits(id, field.content());
            if !hits.is_empty() {
                self.guest.results.insert(id.into(), hits);
            }
        }
        if (find || ui.key_for(key, NamedKey::Enter)) && !field.content().trim().is_empty() {
            self.session.inside.find(id, field.content());
        }
        r.y += 40.;
        if let Some(found) = self.guest.results.get(id).cloned() {
            if found.is_empty() {
                r.y += ui.paragraph(
                    r.x,
                    r.y,
                    r.w,
                    w.t("apps.not_found"),
                    ui.style(),
                    ui.theme.muted,
                ) + 8.;
            }
            for result in found {
                let name = &result.package.name;
                let mut tools = Tools {
                    right: r.right(),
                    middle: r.y + 24.,
                };
                let target = result.shelf.as_ref().map_or(name, |(key, _)| key);
                if !self.install_status(ui, &mut tools, id, target, name)
                    && tools.button(
                        ui,
                        key.with(name),
                        w.t("guest.install"),
                        Kind::Soft,
                        !result.snap,
                    )
                {
                    let act = match &result.shelf {
                        Some((key, _)) => Act::Shelf {
                            key: key.clone(),
                            language: w.lang.tag().into(),
                        },
                        None => Act::Install(name.clone()),
                    };
                    self.session.inside.plan(id, act);
                }
                pair(
                    ui,
                    r.with_h(48.).with_w(tools.right - r.x),
                    result.shelf.as_ref().map_or(name, |(_, title)| title),
                    if result.snap {
                        w.t("apps_snap")
                    } else {
                        &result.about
                    },
                );
                r.y += 48.;
            }
        }
    }

    fn install_list(&mut self, ui: &mut Ui, r: &mut Rect, id: &str, family: Family) {
        let w = self.words;
        let Some(shelf) = self.session.inside.shelf(id).known() else {
            return;
        };
        let rows = self.session.inside.apps(id).known().unwrap_or_default();
        let available = choices(shelf, rows, family, w, self.session.inside.added(id));
        for (key, package, title, kind) in available {
            if !inside::visible(ui, r.with_h(48.)) {
                r.y += 48.;
                self.row_error(ui, r, id, &format!("app:{key}"));
                continue;
            }
            let mut row = r.with_h(48.);
            ui.p.fill(row.with_h(1.), ui.theme.line);
            let mut tools = Tools {
                right: row.right(),
                middle: row.y + 24.,
            };
            if !self.install_status(ui, &mut tools, id, &key, &package) {
                let busy = self.session.inside.busy(id, &format!("app:{key}"));
                let label = busy.map_or_else(
                    || w.t("guest.install").into(),
                    |(_, step)| inside::progress(w, step),
                );
                if tools.button(
                    ui,
                    Id::of(("install", id, &package)),
                    &label,
                    Kind::Soft,
                    busy.is_none(),
                ) {
                    self.session.inside.plan(
                        id,
                        Act::Shelf {
                            key: key.clone(),
                            language: w.lang.tag().into(),
                        },
                    );
                }
            }
            ui.p.icon(
                Icon::Win.id(),
                row.cut_left(24.).center_v(24.),
                ui.theme.ink2,
            );
            row.cut_left(12.);
            pair(ui, row.with_w(tools.right - row.x), &title, kind);
            r.y += 48.;
            self.row_error(ui, r, id, &format!("app:{key}"));
        }
    }
}

pub(super) fn choices(
    shelf: &[apps::Choice],
    rows: &[App],
    family: Family,
    w: Words,
    added: &[String],
) -> Vec<(String, String, String, Text)> {
    shelf
        .iter()
        .filter_map(|app| {
            let package = app.packages.get(&family)?;
            if !added.contains(package)
                && rows.iter().any(|row| row.package.as_ref() == Some(package))
            {
                return None;
            }
            Some((
                app.key.clone(),
                package.clone(),
                app.title(w).to_owned(),
                w.t(app.kind),
            ))
        })
        .collect()
}
