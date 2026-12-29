//! Programs on the sandbox desktop and packages from its software catalog.

use super::inside::{input, size};
use super::*;
use crate::guest::apps::{self, Act, App, Family};
use crate::look::grid::{self, Caption};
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

use super::meter::line as meter;

struct Install<'a> {
    key: &'a str,
    package: &'a str,
    name: &'a str,
    about: &'a str,
    button: Id,
    shelf: bool,
    snap: bool,
}

fn program_label(ui: &mut Ui, cells: grid::Row, id: Id, name: &str, detail: &str, tip: &str) {
    let style = ui.style().weight(600);
    let area = if detail.is_empty() {
        cells.title()
    } else {
        cells.name
    };
    let title = cut(ui, name, area.w - 5., style);
    ui.caption(area, &title, style, ui.theme.ink);
    if cells.detail.w > 0. && !detail.is_empty() {
        let style = ui.style().with_size(12.);
        let text = cut(ui, detail, cells.detail.w - 5., style);
        ui.caption(cells.detail, &text, style, ui.theme.muted);
    }
    ui.p.hitbox(cells.title(), id, CursorIcon::Default);
    ui.tooltip(id, cells.title(), tip);
}

impl Desktop {
    pub(super) fn install_in_list(&self, id: &str, shelf: Shelf) -> bool {
        let pages = &self.session.inside;
        let Some(data) = pages.programs(id, shelf).known() else {
            return false;
        };
        let tracked = |key: &str| pages.installing(id, Some(&format!("app:{key}"))).is_some();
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

    fn install_row(&mut self, ui: &mut Ui, r: &mut Rect, vm: &str, item: Install<'_>) {
        let w = self.words;
        let Install {
            key,
            package,
            name,
            about,
            button,
            shelf,
            snap,
        } = item;
        let line = r.with_h(grid::PICTURE_ROW);
        r.y += grid::PICTURE_ROW;
        let status = format!("app:{key}");
        if inside::visible(ui, line) {
            let cells = inside::columns(ui, line, w);
            ui.p.fill(line.with_h(1.), ui.theme.line);
            let pages = &self.session.inside;
            let installed = pages
                .apps(vm)
                .known()
                .unwrap_or_default()
                .iter()
                .find(|a| a.package.as_deref() == Some(package));
            if let Some(app) = installed {
                self.app_mark(ui, cells.icon, app);
            } else if shelf
                && let Some(art) = crate::identity::program::choice(
                    pages.shelf(vm).known().unwrap_or_default(),
                    key,
                )
            {
                art.paint(ui, cells.icon, ui.theme.page, true);
            } else {
                ui.p.icon(Icon::Win.id(), cells.icon, ui.theme.ink2);
            }
            let title = button.with("title");
            program_label(ui, cells, title, name, about, &format!("{name}\n{about}"));
            if self.session.inside.added(vm).iter().any(|p| p == package) {
                ui.caption(
                    cells.state,
                    w.t("apps.installed"),
                    ui.style(),
                    ui.theme.muted,
                );
                if let Some(app) = installed
                    && look::button(
                        ui,
                        Id::of(("open-added", vm, key)),
                        cells.button,
                        w.t("word.open"),
                        Kind::Soft,
                        true,
                    )
                {
                    self.open_app(vm, app.id.clone());
                }
            } else if let Some(progress) = self.session.inside.installing(vm, Some(&status)) {
                meter(
                    ui,
                    cells
                        .state
                        .with_w(cells.state.w + cells.button.w)
                        .center_v(30.),
                    &progress,
                );
            } else if let Some((key, step)) = self.session.inside.busy(vm, &status) {
                let mut at = cells.state;
                work::spinner(ui, at.cut_left(20.));
                ui.caption(at, &inside::progress(w, step), ui.style(), ui.theme.muted);
                if self.session.inside.checking_packages(key)
                    && look::button(
                        ui,
                        button.with("cancel"),
                        cells.button,
                        w.of(label::CANCEL),
                        Kind::Soft,
                        true,
                    )
                {
                    self.session.inside.cancel_package_check();
                }
            } else {
                if snap {
                    ui.caption(cells.state, w.t("apps_snap"), ui.style(), ui.theme.muted);
                } else {
                    self.row_failure(ui, cells.state, vm, &status, button.with("error"));
                }
                if look::button(
                    ui,
                    button,
                    cells.button,
                    w.t("guest.install"),
                    Kind::Soft,
                    !snap,
                ) {
                    self.session.inside.package_plan(
                        vm,
                        if shelf {
                            Act::Shelf {
                                key: key.into(),
                                language: w.lang.tag().into(),
                            }
                        } else {
                            Act::Install(package.into())
                        },
                    );
                }
            }
        }
        self.open_row_error(ui, r, vm, &status);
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
                    if inside::visible(ui, r.with_h(grid::PICTURE_ROW)) {
                        self.app_row(ui, r, id, &app.clone());
                    } else {
                        r.y += grid::PICTURE_ROW;
                        let name = format!("app:{}", app.id);
                        if self.session.inside.error(id, &name).is_some() {
                            self.open_row_error(ui, r, id, &name);
                        }
                    }
                }
                if empty {
                    let text = w.t(if shelf == Shelf::Running {
                        "apps.none_running"
                    } else {
                        "apps.empty"
                    });
                    ui.caption(r.with_h(38.), text, ui.style(), ui.theme.muted);
                    r.y += 38.;
                    if !manage {
                        let text = w.t("apps.add");
                        let width = look::button_width(ui, text);
                        if look::button(
                            ui,
                            Id::of(("add-apps", id)),
                            r.with_h(30.).with_w(width),
                            text,
                            Kind::Soft,
                            true,
                        ) {
                            self.nav.apps(Shelf::Add);
                            self.nav.narrow_to(Some(id));
                            ui.repaint();
                        }
                        r.y += 42.;
                    }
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
                    r.y += 38.;
                }
                for i in 0..len {
                    if !inside::visible(ui, r.with_h(grid::PICTURE_ROW)) {
                        r.y += grid::PICTURE_ROW;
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
                    let row = r.with_h(grid::PICTURE_ROW);
                    let cells = inside::columns(ui, row, self.words);
                    ui.p.fill(row.with_h(1.), ui.theme.line);
                    let rows = self.session.inside.apps(id).known().unwrap_or_default();
                    if let Some(app) = rows
                        .iter()
                        .find(|a| a.package.as_deref() == Some(&package.name))
                    {
                        self.app_mark(ui, cells.icon, app);
                    } else {
                        ui.p.icon(Icon::Box.id(), cells.icon, ui.theme.ink2);
                    }
                    let (name, versions) = package.update_label(rows);
                    let key = Id::of(("update", id, &package.name));
                    program_label(
                        ui,
                        cells.with_detail(),
                        key.with("label"),
                        name,
                        &versions,
                        &format!("{name}\n{versions}"),
                    );
                    let target = format!("app:{}", package.name);
                    if let Some(line) = self.session.inside.installing(id, Some(&target)) {
                        meter(
                            ui,
                            cells
                                .state
                                .with_w(cells.state.w + cells.button.w)
                                .center_v(30.),
                            &line,
                        );
                    } else if let Some((job, step)) = self.session.inside.busy(id, &target)
                        && self.session.inside.checking_packages(job)
                    {
                        ui.caption(
                            cells.state,
                            &inside::progress(w, step),
                            ui.style(),
                            ui.theme.muted,
                        );
                        if look::button(
                            ui,
                            key.with("cancel"),
                            cells.button,
                            w.of(label::CANCEL),
                            Kind::Soft,
                            true,
                        ) {
                            self.session.inside.cancel_package_check();
                        }
                    } else {
                        self.row_failure(ui, cells.state, id, &target, key.with("error"));
                        if look::button(
                            ui,
                            key,
                            cells.button,
                            w.t("command.update.name"),
                            Kind::Soft,
                            true,
                        ) {
                            self.session
                                .inside
                                .package_plan(id, Act::Update(Some(package.name.clone())));
                        }
                    }
                    r.y += grid::PICTURE_ROW;
                    self.open_row_error(ui, r, id, &target);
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
        let logo = crate::identity::program::fallback(app);
        crate::identity::program::art(logo).paint(ui, at, ui.theme.page, true);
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
        let row = r.with_h(grid::PICTURE_ROW);
        r.y += grid::PICTURE_ROW;
        ui.p.fill(row.with_h(1.), ui.theme.line);
        let cells = inside::columns(ui, row, self.words);
        self.app_mark(ui, cells.icon, app);
        let name = format!("app:{}", app.id);
        let package = app.package.as_ref().map(|p| format!("app:{p}"));
        let job = self.session.inside.busy(id, &name);
        let busy = job.is_some();
        let making = matches!(job, Some((_, crate::guest::Step::Account)));
        let running = app.runs.is_some();
        let where_open = w.t(if cfg!(target_os = "macos") {
            "apps.system_mac"
        } else if cfg!(windows) {
            "apps.system_windows"
        } else {
            "apps.system_linux"
        });
        let mut tip = vec![app.name.clone()];
        let version = app.version.as_deref().unwrap_or_default();
        if !version.is_empty() {
            tip.push(version.to_owned());
        }
        if let Some(package) = &app.package {
            tip.push(package.clone());
        }
        if let Some(bytes) = app.bytes {
            tip.push(size(w, bytes));
        }
        if let Some(run) = &app.runs {
            tip.push(size(w, run.memory));
        }
        if app.in_launcher {
            tip.push(w.t("apps.in_launcher").to_owned());
        }
        if app.update.is_some() {
            tip.push(w.t("apps.update_available").to_owned());
        }
        tip.push(where_open.to_string());
        let title = Id::of(("launch", id, &app.id));
        program_label(ui, cells, title, &app.name, version, &tip.join("\n"));
        if let Some(progress) = package
            .as_ref()
            .and_then(|p| self.session.inside.installing(id, Some(p)))
        {
            meter(
                ui,
                cells
                    .state
                    .with_w(cells.state.w + cells.button.w)
                    .center_v(30.),
                &progress,
            );
            return;
        }
        if making {
            let mut at = cells.state.with_w(cells.state.w + cells.button.w);
            work::spinner(ui, at.cut_left(20.));
            let text = w.t("term.account");
            let style = ui.style().with_size(12.);
            let height = ui.p.layout_wrapped(text, style, at.w).height;
            ui.paragraph(
                at.x,
                at.center_v(height).y,
                at.w,
                text,
                style,
                ui.theme.muted,
            );
            return;
        }
        let failure = package
            .as_deref()
            .filter(|p| self.session.inside.error(id, p).is_some())
            .unwrap_or(&name);
        if !self.row_failure(ui, cells.state, id, failure, key.with("problem")) {
            let mut at = cells.state;
            if busy {
                work::spinner(ui, at.cut_left(20.));
                ui.caption(at, w.t("apps.opening"), ui.style(), ui.theme.muted);
            } else if let Some(touch) = self.touched(id, Section::Apps, Some(&app.id)) {
                work::spinner(ui, at.cut_left(20.));
                ui.caption(at, &touch, ui.style(), ui.theme.ink2);
            } else if running {
                sidebar::dot(ui, at.cut_left(7.), self.dark(ui));
            }
        }
        let launch_id = key.with("launch");
        let tip = if running && !app.is_terminal() {
            format!("{}\n{where_open}", w.t("apps.window"))
        } else {
            where_open.into()
        };
        ui.tooltip(launch_id, cells.button, &tip);
        if look::button(
            ui,
            launch_id,
            cells.button,
            w.t("word.open"),
            Kind::Soft,
            !busy,
        ) || (!busy && sidebar::press(ui, title, cells.title()))
        {
            self.open_app(id, app.id.clone());
        }
        let menu = cells.end;
        let launcher = w.t(if cfg!(windows) {
            "apps.start_menu"
        } else if cfg!(target_os = "macos") {
            "apps.launchpad"
        } else {
            "apps.desktop_menu"
        });
        let launch = format!("{} · {launcher}", w.t("apps.launcher"));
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
                self.session
                    .inside
                    .package_plan(id, Act::Remove(package.clone()));
            }
        }
        self.open_row_error(ui, r, id, failure);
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
                self.install_row(
                    ui,
                    r,
                    id,
                    Install {
                        key: result.shelf.as_ref().map_or(name, |(k, _)| k),
                        package: name,
                        name: result.shelf.as_ref().map_or(name, |(_, title)| title),
                        about: &result.about,
                        button: key.with(name),
                        shelf: result.shelf.is_some(),
                        snap: result.snap,
                    },
                );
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
            self.install_row(
                ui,
                r,
                id,
                Install {
                    key: &key,
                    package: &package,
                    name: &title,
                    about: kind,
                    button: Id::of(("install", id, &package)),
                    shelf: true,
                    snap: false,
                },
            );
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
