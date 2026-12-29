use super::*;
use crate::distro::Distro;
use crate::guest::{
    Lack,
    podbag::{Snapshot, State},
};
use crate::identity::program;
use crate::session::inside::{Programs, View, progress};
use crate::words::Words;

pub(in crate::tui) fn size(w: Words, bytes: u64) -> String {
    let (unit, amount) = if bytes >= 1_000_000_000 {
        (
            "unit.gb",
            format!("{:.1}", bytes as f64 / 1e9).replace('.', w.t("number.decimal")),
        )
    } else {
        ("unit.mb", bytes.div_ceil(1_000_000).to_string())
    };
    w.amount(unit, &amount)
}

use crate::tui::meter;

fn used(w: Words, names: &[String]) -> String {
    if names.is_empty() {
        w.t("cimages.unused").into()
    } else {
        w.fill("cimages.used_by", &[("names", &names.join(", "))])
    }
}

impl Row {
    fn open_app(&mut self, app: &apps::App) {
        if app.is_terminal() {
            self.action("word.open", Do::Shell);
            self.action("apps.open_window", Do::App);
        } else {
            self.action(
                if app.runs.is_some() {
                    "apps.window"
                } else {
                    "word.open"
                },
                Do::App,
            );
        }
    }
}

impl Tui {
    pub(super) fn system_key(&self) -> Text {
        if self.remote {
            "apps.remote"
        } else if cfg!(target_os = "macos") {
            "apps.system_mac"
        } else if cfg!(windows) {
            "apps.system_windows"
        } else {
            "apps.system_linux"
        }
    }

    pub(super) fn guest_rows(&self, ids: &[String], what: What, waiting: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut off = Vec::new();
        let all = self.nav.page() != &Page::Sandbox && self.guest_filter().is_none();
        for id in ids {
            let Some(vm) = self.session.vm(id) else {
                continue;
            };
            if all && vm.state.can_start() {
                off.push(vm);
                continue;
            }
            if self.nav.page() != &Page::Sandbox {
                let mut row = Row::new(id, "@vm", vm.short_name());
                row.heading = true;
                row.detail = Distro::of(&vm.template).name;
                if let What::Podbag(tab) = what
                    && let Some(data) = self.session.inside.snapshot(id, tab).known()
                {
                    let cpu: u64 = data
                        .containers
                        .iter()
                        .filter_map(|c| c.r#use.as_ref())
                        .map(|s| u64::from(s.cpu))
                        .sum();
                    let memory = data
                        .containers
                        .iter()
                        .filter_map(|c| c.r#use.as_ref())
                        .map(|s| s.memory)
                        .sum();
                    if memory > 0 {
                        row.detail.push_str(&format!(
                            "   {:.1}% · {}",
                            cpu as f64 / 100.,
                            size(self.words, memory)
                        ));
                    }
                }
                rows.push(row);
            }
            if matches!(what, What::Apps(_) | What::Podbag(Group::Images))
                && let Some(line) = self.session.inside.installing(id, None)
            {
                rows.push(Row::new(id, "@activity", meter(line)));
            } else if let Some(label) = self.session.inside.activity(id) {
                rows.push(Row::new(id, "@activity", self.words.t(label)));
            }
            match what {
                What::Podbag(tab) => match self.session.inside.snapshot(id, tab) {
                    View::Known { what: data, .. } => {
                        if data.skipped > 0 {
                            rows.push(Row::new(
                                id,
                                "@skipped",
                                self.words.fill(
                                    "guest.podbag_skipped",
                                    &[("count", &data.skipped.to_string())],
                                ),
                            ));
                        }
                        if tab == Group::Containers && self.nav.page() == &Page::Sandbox {
                            let mut engine = Row::new(
                                id,
                                "@engine",
                                self.words.fill(
                                    "containers.service",
                                    &[("version", &data.engine.version)],
                                ),
                            );
                            engine.action("containers.storage", Do::Storage);
                            engine.action("containers.settings", Do::Settings);
                            if !self.session.is_busy(id)
                                && self.session.inside.busy(id, "@engine").is_none()
                            {
                                engine.action("command.update.name", Do::Update);
                            }
                            rows.push(engine);
                        }
                        self.podbag_rows(&mut rows, id, tab, data);
                    }
                    other => self.guest_notice(&mut rows, id, other, waiting),
                },
                What::Apps(shelf) => match self.session.inside.programs(id, shelf) {
                    View::Known { what: data, .. } => self.program_rows(&mut rows, id, shelf, data),
                    other => self.guest_notice(&mut rows, id, other, waiting),
                },
            }
        }
        if !off.is_empty() {
            let expanded = self.guest.off.unwrap_or(rows.is_empty());
            let arrow = if expanded { "▾" } else { "▸" };
            let mut heading = Row::new(
                "",
                "@stopped",
                format!("{arrow} {} {}", self.words.t("manage.off"), off.len()),
            );
            heading.heading = true;
            heading.action(
                if expanded {
                    "manage.hide"
                } else {
                    "manage.show"
                },
                Do::OffList,
            );
            rows.push(heading);
            if expanded {
                for vm in off {
                    let mut row = Row::new(&vm.id, "@off", vm.short_name());
                    row.detail = Distro::of(&vm.template).name;
                    row.action(label::TURN_ON, Do::TurnOn);
                    rows.push(row);
                }
            }
        }
        let mut metered = std::collections::HashSet::new();
        for row in &mut rows {
            let name = row.busy_name(Some(what));
            if matches!(what, What::Apps(_))
                && !row.value.is_empty()
                && let Some(line) = self
                    .session
                    .inside
                    .installing(&row.vm, Some(&format!("app:{}", row.value)))
            {
                row.busy = true;
                metered.insert(row.vm.clone());
                row.detail = meter(line);
            } else if let Some((key, step)) = self.session.inside.busy(&row.vm, &name) {
                row.detail =
                    if let Some(line) = self.session.inside.installing(&row.vm, Some(&name)) {
                        metered.insert(row.vm.clone());
                        meter(line)
                    } else if !matches!(step, crate::guest::Step::Account)
                        && row.actions.iter().any(|(_, a)| *a == Do::App)
                    {
                        self.words.t("apps.opening").into()
                    } else {
                        progress(self.words, step)
                    };
                if self.session.inside.checking_packages(key) {
                    row.actions.clear();
                    row.action(label::CANCEL, Do::CancelCheck);
                } else {
                    row.busy = !row.actions.iter().any(|(_, a)| *a == Do::Storage);
                }
            } else if let Some((key, fault)) = self.session.inside.error(&row.vm, &name) {
                row.detail = format!("! {}", fault.text);
                if self.guest.kernel.as_ref() == Some(key) {
                    if let Some(pending) = self.session.container_pending(&row.vm) {
                        row.detail = format!("{} · {pending}", self.words.t("kernels.need"));
                    } else if self.session.container_update(&row.vm) {
                        row.detail = self.words.t("kernels.need").into();
                        row.actions.insert(0, ("kernels.update", Do::UpdateKernel));
                    } else {
                        row.actions.insert(0, (label::NEW, Do::NewSandbox));
                    }
                    if row.name == "@engine" {
                        std::mem::swap(&mut row.title, &mut row.detail);
                    }
                }
                if !fault.details.is_empty() {
                    row.lines.clone_from(&fault.details);
                    row.action("word.details", Do::Details);
                }
                row.action(label::CLOSE, Do::Dismiss);
                row.action(label::TERMINAL, Do::Shell);
            }
        }
        rows.retain(|row| row.name != "@activity" || !metered.contains(&row.vm));
        rows
    }

    fn guest_notice<T: ?Sized>(
        &self,
        rows: &mut Vec<Row>,
        vm: &str,
        view: View<'_, T>,
        waiting: bool,
    ) {
        let w = self.words;
        let mut r = Row::new(vm, "@engine", "");
        match view {
            View::Lack(lack) => {
                r.title = lack.message(w);
                match lack {
                    Lack::Off => r.action(label::TURN_ON, Do::TurnOn),
                    Lack::Starting => {}
                    Lack::Podbag { .. } => {
                        if self.nav.page() != &Page::Containers(Group::Containers) {
                            r.action(lack.prepare_label(), Do::Prepare);
                        }
                    }
                    Lack::Kernel(_) => {
                        r.detail = lack.kernel_parts().unwrap_or_default();
                        if let Some(pending) = self.session.container_pending(vm) {
                            r.title = w.t("kernels.need").into();
                            r.detail = pending;
                        } else if self.session.container_update(vm) {
                            r.title = w.t("kernels.need").into();
                            r.action("kernels.update", Do::UpdateKernel);
                        } else {
                            r.action(label::NEW, Do::NewSandbox);
                        }
                    }
                    Lack::Windows => {
                        r.name = "@packages".into();
                        r.action("guest.prepare", Do::PrepareApps);
                    }
                    _ => r.action(label::TRY_AGAIN, Do::Retry),
                }
            }
            View::Failed(error, details) => {
                r.title = error.to_owned();
                r.action(label::TRY_AGAIN, Do::Retry);
                if !details.is_empty() {
                    r.lines = details.to_vec();
                    r.action("word.details", Do::Details);
                }
                if error == w.t("apps_repair") {
                    r.action("guest.repair", Do::Repair);
                }
                r.action(label::TERMINAL, Do::Shell);
            }
            View::Reading => {
                for width in [24, 18, 28] {
                    let mut line = Row::new(
                        vm,
                        "@reading",
                        if waiting {
                            String::new()
                        } else {
                            "─".repeat(width)
                        },
                    );
                    line.busy = true;
                    rows.push(line);
                }
                return;
            }
            _ => return,
        }
        rows.push(r);
    }

    fn podbag_rows(&self, rows: &mut Vec<Row>, vm: &str, tab: Group, data: &Snapshot) {
        let w = self.words;
        let before = rows.len();
        match tab {
            Group::Containers => {
                for p in self.session.inside.pending(vm) {
                    if !data.containers.iter().any(|c| c.name == p.key.name) {
                        let mut row = Row::new(vm, &p.key.name, &p.key.name);
                        row.image = p.image.clone();
                        row.detail = p
                            .error
                            .clone()
                            .unwrap_or_else(|| w.t("state.starting").into());
                        rows.push(row);
                    }
                }
                for c in &data.containers {
                    let name = if c.name.is_empty() { &c.id } else { &c.name };
                    let mut row = Row::new(vm, name, name);
                    row.image = c.image.clone();
                    row.on = c.state == State::Running;
                    let state = match c.state {
                        State::Running => "state.running",
                        State::Paused => "state.paused",
                        State::Stopped { .. } => "state.off",
                        State::Starting => "state.starting",
                        State::Unknown => "state.unknown",
                    };
                    let port = c
                        .ports
                        .iter()
                        .flatten()
                        .find(|p| p.protocol == "tcp" && p.outside != 0);
                    let address = port.map_or(String::new(), |p| {
                        format!(":{0} → {1}", p.outside, p.inside)
                    });
                    row.detail = format!(
                        "{}  {address}  {} {}",
                        c.image,
                        w.t(state),
                        w.container_time(&c.since)
                    );
                    if matches!(c.state, State::Stopped { .. }) {
                        row.action(label::TURN_ON, Do::Start);
                    }
                    if c.state == State::Running {
                        if let Some(p) = port {
                            row.address = Some(p.outside);
                            if matches!(p.inside, 80 | 443 | 3000 | 8000 | 8080 | 2368) {
                                row.action("word.open", Do::Open);
                            } else {
                                row.action("sandbox.copy_address", Do::Address);
                            }
                        }
                        row.action("containers.terminal", Do::Terminal);
                        row.action("containers.restart", Do::Restart);
                        row.action(label::TURN_OFF, Do::Stop);
                    }
                    row.action("containers.log", Do::Logs);
                    row.action("word.details", Do::Info);
                    if c.state == State::Running {
                        row.action("containers.processes", Do::Processes);
                    }
                    if row.address.is_some() && !row.actions.iter().any(|(_, a)| *a == Do::Address)
                    {
                        row.action("sandbox.copy_address", Do::Address);
                    }
                    row.action(label::DELETE, Do::Remove);
                    rows.push(row);
                }
            }
            Group::Images => {
                if !data.images.is_empty() {
                    let bytes = data.images.iter().map(|i| i.bytes).sum();
                    let mut summary = Row::new(
                        vm,
                        "@clean",
                        w.fill("cimages.used", &[("size", &size(w, bytes))]),
                    );
                    if let Some(free) = data.engine.disk_free {
                        summary.detail = w.fill("cimages.free", &[("size", &size(w, free))]);
                    }
                    if data.images.iter().any(|i| i.used_by.is_empty()) {
                        summary.action("cimages.clean", Do::Clean);
                    }
                    rows.push(summary);
                }
                for i in &data.images {
                    let named = !i.name.is_empty() && !i.name.starts_with("<none>");
                    let name = if named { &i.name } else { &i.id };
                    let mut row = Row::new(
                        vm,
                        name,
                        if named {
                            name
                        } else {
                            w.t("containers.untagged")
                        },
                    );
                    row.value = name.to_string();
                    row.image = i.name.clone();
                    row.detail = format!("{}   {}", size(w, i.bytes), used(w, &i.used_by));
                    if named {
                        row.action("containers.add", Do::New);
                        row.action("cimages.again", Do::PullAgain);
                    }
                    if i.used_by.is_empty() {
                        row.action(label::DELETE, Do::DropImage);
                    }
                    rows.push(row);
                }
            }
            Group::Volumes => {
                for v in &data.volumes {
                    let mut r = Row::new(vm, &v.name, &v.name);
                    r.detail = format!(
                        "{}   {}",
                        v.bytes.map_or_else(|| "—".into(), |bytes| size(w, bytes)),
                        used(w, &v.used_by)
                    );
                    r.action("containers.measure", Do::Measure);
                    if v.used_by.is_empty() {
                        r.action(label::DELETE, Do::DropVolume);
                    }
                    rows.push(r);
                }
            }
            Group::Networks => {
                for n in &data.networks {
                    let mut r = Row::new(vm, &n.name, &n.name);
                    r.detail = format!("{}   {}", n.subnet, used(w, &n.members));
                    if n.members.is_empty() {
                        r.action(label::DELETE, Do::DropNetwork);
                    } else {
                        r.action("containers.check", Do::Retry);
                    }
                    rows.push(r);
                }
            }
            Group::Projects => {
                for p in &data.projects {
                    let mut r = Row::new(vm, &p.name, &p.name);
                    r.detail = p
                        .members
                        .iter()
                        .map(|m| m.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if let Some(path) = &p.file {
                        r.value = path.clone();
                        r.action("guest.up", Do::Up);
                        r.action("guest.down", Do::Down);
                    }
                    r.action(label::TURN_OFF, Do::StopProject);
                    r.action("containers.project_data", Do::DropData);
                    rows.push(r);
                }
            }
            Group::Engine => {
                let e = &data.engine;
                let mut r = Row::new(
                    vm,
                    "@engine",
                    w.fill("containers.service", &[("version", &e.version)]),
                );
                if let Some(bytes) = e.disk_used {
                    r.detail = w.fill("cimages.used", &[("size", &size(w, bytes))]);
                }
                if let Some(bytes) = e.disk_free {
                    r.detail.push_str(&format!(
                        "  {}",
                        w.fill("cimages.free", &[("size", &size(w, bytes))])
                    ));
                }
                r.action("containers.check", Do::Check);
                r.action("command.update.name", Do::Update);
                rows.push(r);
                let mut start = Row::new(
                    vm,
                    "@start",
                    format!(
                        "[{}] {}",
                        if e.starts_with_sandbox { "x" } else { " " },
                        w.t("containers.starts")
                    ),
                );
                start.action("word.change", Do::Starts(!e.starts_with_sandbox));
                rows.push(start);
            }
        }
        if before == rows.len() {
            let key = match tab {
                Group::Containers => "containers.empty",
                Group::Images => "cimages.empty",
                Group::Volumes => "containers.no_volumes",
                Group::Networks => "containers.no_networks",
                Group::Projects => "containers.no_projects",
                Group::Engine => return,
            };
            let mut r = Row::new(vm, "@empty", w.t(key));
            match tab {
                Group::Containers => r.action("containers.add", Do::New),
                Group::Images => r.action("sandbox.download", Do::Pull),
                Group::Volumes => r.action("containers.volume_add", Do::Volume),
                Group::Projects => r.action("guest.up", Do::Compose),
                _ => r.action(label::TRY_AGAIN, Do::Retry),
            }
            rows.push(r);
            if matches!(tab, Group::Containers | Group::Images) {
                for name in ["nginx", "postgres", "redis", "mysql"] {
                    let mut r = Row::new(vm, name, name);
                    r.image = name.into();
                    r.value = name.into();
                    if tab == Group::Containers {
                        r.action("containers.add", Do::New);
                    } else {
                        r.action("sandbox.download", Do::PullAgain);
                    }
                    rows.push(r);
                }
            }
        }
    }

    fn program_rows(&self, rows: &mut Vec<Row>, vm: &str, shelf: Shelf, data: &Programs) {
        let w = self.words;
        let before = rows.len();
        let installed_mark = |row: &mut Row, app: &apps::App| {
            row.app_icon = app
                .icon
                .as_ref()
                .and_then(|key| data.icons.get(key))
                .cloned();
            row.mark = Some(program::art(program::fallback(app)));
        };
        if shelf == Shelf::Updates {
            let updates = data.updates.as_deref().unwrap_or_default();
            if !updates.is_empty() {
                let mut r = Row::new(vm, "@packages", w.t("apps.update_all"));
                r.action("apps.update_all", Do::UpgradeAll);
                rows.push(r);
            }
            for update in updates {
                let (title, versions) = update.update_label(&data.rows);
                let mut r = Row::new(vm, &update.name, title);
                let app = data
                    .rows
                    .iter()
                    .find(|a| a.package.as_deref() == Some(&update.name));
                if let Some(app) = app {
                    installed_mark(&mut r, app);
                } else {
                    r.mark = Some(program::art("box"));
                }
                r.detail = versions;
                r.value = update.name.clone();
                r.action("command.update.name", Do::Upgrade);
                rows.push(r);
            }
        } else if shelf != Shelf::Add {
            for a in &data.rows {
                if shelf == Shelf::Running && a.runs.is_none() {
                    continue;
                }
                let mut r = Row::new(vm, &a.id, &a.name);
                r.detail = a.version.as_deref().unwrap_or(&a.about).to_owned();
                installed_mark(&mut r, a);
                r.on = a.runs.is_some();
                r.open_app(a);
                if r.on {
                    r.action(label::CLOSE, Do::Close);
                }
                let launcher = if cfg!(windows) {
                    "apps.start_menu"
                } else if cfg!(target_os = "macos") {
                    "apps.launchpad"
                } else {
                    "apps.desktop_menu"
                };
                r.action(
                    if a.in_launcher {
                        "guest.unpin"
                    } else {
                        launcher
                    },
                    Do::Launcher(!a.in_launcher),
                );
                if let Some(package) = &a.package {
                    r.value = package.clone();
                    if a.update.is_some() {
                        r.action("command.update.name", Do::Upgrade);
                    }
                    if a.ours == Some(true) {
                        r.action("guest.uninstall", Do::Uninstall);
                    }
                }
                rows.push(r);
            }
        }
        if rows.len() == before && shelf != Shelf::Add {
            let key = match shelf {
                Shelf::Updates => "apps.no_updates",
                Shelf::Running => "apps.none_running",
                _ => "apps.empty",
            };
            let mut r = Row::new(vm, "@empty", w.t(key));
            if shelf == Shelf::Installed {
                r.action("apps.add", Do::AddApps);
            }
            rows.push(r);
        }
        if shelf == Shelf::Add {
            let installed = |row: &mut Row, pkg: &str| {
                if !self.session.inside.added(vm).iter().any(|p| p == pkg) {
                    return false;
                }
                row.detail = w.t("apps.installed").into();
                if let Some(app) = data.rows.iter().find(|a| a.package.as_deref() == Some(pkg)) {
                    installed_mark(row, app);
                    row.name.clone_from(&app.id);
                    row.open_app(app);
                }
                true
            };
            if let Some(search) = &self.guest.search
                && search.key.vm == vm
            {
                let mut heading = Row::new(vm, "@search", &search.text);
                heading.heading = true;
                rows.push(heading);
                let Some(found) = &search.found else {
                    rows.push(Row::new(vm, "@searching", w.of(label::LOADING)));
                    return;
                };
                if found.is_empty() {
                    rows.push(Row::new(vm, "@empty", w.t("apps.not_found")));
                }
                for result in found {
                    let name = &result.package.name;
                    let (mut r, action) = if let Some((key, title)) = &result.shelf {
                        (Row::new(vm, key, title), Do::InstallCard)
                    } else {
                        let mut row = Row::new(vm, name, name);
                        row.value = name.clone();
                        (row, Do::Install)
                    };
                    r.mark = Some(
                        result
                            .shelf
                            .as_ref()
                            .and_then(|(key, _)| {
                                program::choice(data.shelf.as_deref().unwrap_or_default(), key)
                            })
                            .unwrap_or_else(|| program::art("window")),
                    );
                    r.detail = result.about.clone();
                    if !installed(&mut r, name) {
                        r.action("guest.install", action);
                    }
                    rows.push(r);
                }
                return;
            }
            let choices = match self.session.inside.shelf(vm) {
                View::Known { what, .. } => what,
                other => {
                    self.guest_notice(rows, vm, other, false);
                    return;
                }
            };
            for choice in choices {
                let Some(pkg) = choice.packages.get(&data.family) else {
                    continue;
                };
                let mut r = Row::new(vm, &choice.key, choice.title(w));
                r.mark = Some(program::art(&choice.logo));
                if installed(&mut r, pkg) {
                    rows.push(r);
                    continue;
                }
                if data.rows.iter().any(|a| a.package.as_ref() == Some(pkg)) {
                    continue;
                }
                r.detail = w.t(choice.kind).into();
                r.action("guest.install", Do::InstallCard);
                rows.push(r);
            }
        }
    }
}

#[test]
fn downloads_show_whole_megabytes_and_image_pulls_count_layers() {
    use crate::guest::Step;
    let mb = |part| {
        progress(
            Words::EN,
            &Step::Downloading {
                part,
                of: Some(51_320_736),
            },
        )
    };
    assert_eq!(mb(8_974_336), "Downloading  9 / 51 MB");
    assert_eq!(mb(8_974_336).len(), mb(21_100_000).len());
    let layer = Step::Layer {
        done: 4,
        of: 7,
        size: 0,
    };
    assert!(progress(Words::EN, &layer).ends_with("4/7 layers"));
    assert!(progress(Words::KO, &layer).ends_with("레이어 4/7"));
}
