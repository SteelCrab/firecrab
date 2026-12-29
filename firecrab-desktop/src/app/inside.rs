//! One set of rows for the sandbox sections and the two management pages.

use super::*;
use crate::look::grid::{self, Caption};
#[cfg(test)]
mod tests;
use crate::guest::{Lack, apps};
use crate::nav::{Shelf, Tab};
use crate::session::inside::{Key, News, Plan, Secret, View, What};
use podbag_ui::widgets::logs::LogView;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Place {
    scroll: ScrollState,
    selected: Option<(String, String)>,
    detail: usize,
}

#[derive(Default)]
pub(super) struct State {
    pub scroll: ScrollState,
    pub log: LogView,
    log_id: Option<Id>,
    log_count: u64,
    log_error: bool,
    off: Option<bool>,
    pub deleting: HashMap<Key, Vec<String>>,
    pub detail: usize,
    pub selected: Option<(String, String)>,
    pub fields: HashMap<Id, TextInput>,
    pub icons: HashMap<String, Option<Image>>,
    pub results: HashMap<String, Vec<apps::Found>>,
    pub picker: HashMap<String, images::Picker>,
    pub last: Option<String>,
    pub secrets: Vec<(String, String, Secret)>,
    pub checks: Vec<Key>,
    kernel: Vec<Key>,
    positions: HashMap<String, f32>,
    plans: VecDeque<(Key, Plan)>,
    loading: HashMap<String, Instant>,
    pub about: Option<(String, scene::Card)>,
    pub containers: Option<scene::Card>,
    pub apps: Option<scene::Card>,
    here: Option<(What, Option<String>)>,
    places: HashMap<Option<String>, Place>,
    /// The failed rows painted on the screen in this frame: they need no notice.
    pub shown: HashSet<Key>,
    pub row_detail: Option<Key>,
    report: Option<(Id, ScrollState)>,
}

impl State {
    pub(super) fn forget(&mut self, id: &str) {
        self.places
            .retain(|filter, _| filter.as_deref() != Some(id));
        self.here
            .take_if(|(_, filter)| filter.as_deref() == Some(id));
    }
}

pub(super) fn input(id: Id, hint: &str) -> TextInput {
    TextInput::new(
        id,
        hint,
        TextStyle::new(13.).line_height(19.),
        look::window(false).ink,
    )
}

pub(super) fn size(w: Words, n: u64) -> String {
    let (key, value) = if n >= 1_000_000_000 {
        (
            "unit.gb",
            format!("{:.1}", n as f64 / 1e9).replace('.', w.t("number.decimal")),
        )
    } else {
        ("unit.mb", n.div_ceil(1_000_000).to_string())
    };
    w.amount(key, &value)
}

pub(super) use crate::session::inside::progress;

pub(super) fn pair(ui: &mut Ui, mut at: Rect, name: &str, detail: &str) {
    let t = ui.theme;
    let style = ui.style().weight(600);
    let shown = cut(ui, name, at.w, style);
    if detail.is_empty() {
        ui.label(at, &shown, style, t.ink);
    } else {
        at = at.center_v(36.);
        ui.label(at.cut_top(19.), &shown, style, t.ink);
        ui.label(at, detail, ui.style().with_size(12.), t.muted);
    }
}

impl Desktop {
    pub(super) fn inside_news(&mut self, ui: &mut Ui) {
        self.session.package_page(&self.nav);
        if self.dialog.is_none() && ui.keys().any(|(_, key)| key.is(NamedKey::Escape)) {
            self.session.inside.cancel_package_check();
        }
        let pages = &self.session.inside;
        let current = |key: &Key| {
            pages
                .error(&key.vm, &key.name)
                .is_some_and(|(current, _)| current == key)
        };
        self.guest.kernel.retain(current);
        self.guest.row_detail.take_if(|k| !current(k));
        self.messages.keep_guest(current);
        for news in self.session.inside.news() {
            match news {
                News::Plan { key, plan } => {
                    self.guest.deleting.remove(&key);
                    self.guest.plans.push_back((key, plan));
                }
                News::Secret {
                    vm,
                    container,
                    value,
                    ..
                } => self.guest.remember(vm, container, value),
                News::Address {
                    address, browser, ..
                } => {
                    if browser {
                        if let menu::Opener::Background(open) = &self.open {
                            let _ = open.send(menu::Open::Page(address, self.words));
                        }
                    } else {
                        self.messages.push(self.words.copied(Some(&address)), false);
                        ui.p.clipboard().write(address);
                    }
                }
                News::Shell {
                    vm,
                    command,
                    container,
                } => self.container_terminal(&vm, container, command),
                News::Found { key, rows } => {
                    self.messages.clear_guest(&key.vm);
                    self.guest.results.insert(key.vm, rows);
                }
                News::Failed { key, .. } if key.reads_processes() => {}
                News::Failed {
                    key, text, lack, ..
                } => {
                    if self.chats.repair.as_ref() == Some(&key) {
                        self.chats.repair = None;
                    }
                    self.guest.deleting.remove(&key);
                    self.guest.checks.retain(|k| k != &key);
                    if matches!(lack, Some(Lack::Kernel(_))) {
                        self.guest.kernel.push(key);
                    } else {
                        let row = self.session.inside.error(&key.vm, &key.name).is_some();
                        self.messages
                            .guest_error(key.vm.clone(), row.then_some(key), text);
                    }
                }
                News::Done { key, notice, .. } => {
                    self.messages.clear_guest(&key.vm);
                    if self.chats.repair.as_ref() == Some(&key) {
                        self.chats.repair = None;
                        if let Some(desk) = self.session.ai.as_mut()
                            && !desk.screens.check(&key.vm)
                        {
                            let key = desk.screens.problem(&key.vm).unwrap_or("screen.check_busy");
                            self.messages.push(self.words.t(key).into(), true);
                        }
                    }
                    if let Some(names) = self.guest.deleting.remove(&key) {
                        self.guest
                            .secrets
                            .retain(|(owner, name, _)| *owner != key.vm || !names.contains(name));
                    }
                    if let Some(i) = self.guest.checks.iter().position(|k| k == &key) {
                        self.guest.checks.remove(i);
                        self.messages
                            .push(self.words.t("guest.podbag_checked").to_owned(), false);
                    } else if let Some(label) = notice {
                        self.messages
                            .push(self.session.inside.notice(&key, label), false);
                    }
                }
                News::Processes { .. } => {}
            }
            ui.repaint();
        }
        while self.dialog.is_none()
            && !self.quitting
            && let Some((key, plan)) = self.guest.plans.pop_front()
        {
            if self.session.inside.question(&key).is_some() {
                ui.open_popup(None);
                ui.focus(Some(Id::of(("review", &key)).with("cancel")));
                self.dialog = Some(Dialog::Review(Box::new(review::Review::new(key, plan))));
            }
        }
    }

    pub(super) fn guest_page(
        &mut self,
        ui: &mut Ui,
        mut area: Rect,
        vms: &[Vm],
        what: What,
        manage: bool,
    ) {
        let w = self.words;
        let here = (
            what,
            if manage {
                self.nav.filter().map(str::to_owned)
            } else {
                vms.first().map(|v| v.id.clone())
            },
        );
        if self.guest.here.as_ref() != Some(&here) {
            self.guest.about = None;
            if let Some((What::Podbag(Tab::Containers), filter)) = self.guest.here.take() {
                self.guest.places.insert(
                    filter,
                    Place {
                        scroll: std::mem::take(&mut self.guest.scroll),
                        selected: self.guest.selected.take(),
                        detail: self.guest.detail,
                    },
                );
            }
            let current = |id: &str| {
                self.session
                    .snapshot()
                    .is_some_and(|s| s.vms.iter().any(|v| v.id == id))
            };
            let place = if what == What::Podbag(Tab::Containers) {
                self.guest.places.remove(&here.1).unwrap_or_default()
            } else {
                Place::default()
            };
            self.guest.scroll = place.scroll;
            self.guest.selected = place.selected.filter(|(vm, _)| current(vm));
            self.guest.detail = place.detail;
            self.guest.here = Some(here);
            self.guest.off = None;
            self.guest.log_id = None;
            self.guest.loading.clear();
            self.guest.positions.clear();
        }
        if manage {
            self.guest_head(ui, area.cut_top(TABS), what);
        } else {
            area.cut_top(18.);
        }
        let mut scroll = std::mem::take(&mut self.guest.scroll);
        let visible = !self.hidden && !self.quitting && self.dialog.is_none();
        let mut positions = HashMap::new();
        let mut anchor = None;
        scroll_view(ui, Id::of("guest-scroll"), area, &mut scroll, |ui, r| {
            let mut body = column(r);
            if manage {
                self.guest_tabs(ui, &mut body, what, vms);
                let state = match what {
                    What::Podbag(_) => &mut self.guest.containers,
                    What::Apps(_) => &mut self.guest.apps,
                };
                if state.as_ref().is_some_and(|film| !film.folded) {
                    body.y += 10.;
                }
                body.y += scene::card(ui, body, w, state, visible);
                let fold = state.as_mut().and_then(|card| card.take_fold());
                if let Some(key) = state.as_mut().and_then(|card| card.take_seen()) {
                    self.save(super::menu::Preference::Watched(key));
                }
                if let Some((key, folded)) = fold {
                    self.save(super::menu::Preference::Fold(key, folded));
                }
            }
            if vms.is_empty() {
                let text = w.t("containers.none");
                ui.label(body.with_h(46.), text, ui.style(), ui.theme.muted);
                body.y += 46.;
            }
            let all = manage && self.nav.filter().is_none();
            let mut inactive = Vec::new();
            for vm in vms {
                let foot = if matches!(what, What::Podbag(_)) {
                    self.session.kernel_card(vm).and_then(|card| card.foot)
                } else {
                    None
                };
                if !manage
                    && foot.is_none()
                    && let Some(text) = self.session.wait_text(vm)
                {
                    let width = ui.text(&text, ui.style()).width.ceil() + 2.;
                    let at = body.with_h(area.h * 0.75).center(width.min(body.w), 26.);
                    ui.label(at, &text, ui.style(), ui.theme.muted);
                    body.y += area.h * 0.75;
                    continue;
                }
                if all && vm.state.can_start() && foot.as_ref().is_none_or(|f| !f.blocking()) {
                    inactive.push(vm);
                    continue;
                }
                if manage {
                    let offset = body.y - r.y;
                    positions.insert(vm.id.clone(), offset);
                    if let Some(&old) = self.guest.positions.get(&vm.id)
                        && old <= area.y - r.y
                    {
                        anchor = Some((offset - old, area.y - r.y));
                    }
                    let mut group = body.with_h(42.);
                    if what == What::Apps(Shelf::Updates)
                        && self
                            .session
                            .inside
                            .updates(&vm.id)
                            .known()
                            .is_some_and(|rows| !rows.is_empty())
                    {
                        let checking = self
                            .session
                            .inside
                            .busy(&vm.id, "app:@packages")
                            .is_some_and(|(key, _)| self.session.inside.checking_packages(key));
                        let text = if checking {
                            w.of(label::CANCEL)
                        } else {
                            w.t("apps.update_all")
                        };
                        let action = group.cut_right(look::button_width(ui, text)).center_v(28.);
                        group.cut_right(8.);
                        if look::button(
                            ui,
                            Id::of(("update-all", vm.id.as_str())),
                            action,
                            text,
                            Kind::Soft,
                            self.session
                                .inside
                                .installing(&vm.id, Some("app:@packages"))
                                .is_none(),
                        ) {
                            if checking {
                                self.session.inside.cancel_package_check();
                            } else {
                                self.session
                                    .inside
                                    .package_plan(&vm.id, apps::Act::Update(None));
                            }
                        }
                    }
                    self.sandbox_logo(ui, group.cut_left(17.).center_v(17.), vm);
                    group.cut_left(9.);
                    let detail = format!(
                        "{}  ·  {} CPU  ·  {}",
                        Distro::of(&vm.template).name,
                        vm.cpu,
                        w.memory(vm.ram)
                    );
                    let style = ui.style().weight(600);
                    let name = cut(ui, &vm.name, group.w * 0.45, style);
                    let width = ui.text(&name, style).width.ceil() + 12.;
                    let at = group.cut_left(width);
                    ui.label(at, &name, style, ui.theme.ink);
                    if name != vm.name {
                        ui.tooltip(Id::of(("group-name", &vm.id)), at, &vm.name);
                    }
                    match what {
                        What::Podbag(Tab::Engine) => {}
                        What::Podbag(Tab::Containers) => self.podbag_heading(ui, group, vm),
                        What::Podbag(_) => self.engine_version(ui, group, vm),
                        _ => {
                            ui.label(group, &detail, ui.style().with_size(12.), ui.theme.muted);
                        }
                    }
                    body.y += 42.;
                }
                if let Some(foot) = foot {
                    let h = super::kernels::height(ui, w, body.w, &foot);
                    self.kernel_foot(ui, body.with_h(h), &foot, Some(&vm.id));
                    body.y += h + 12.;
                    if foot.blocking() {
                        continue;
                    }
                }
                if manage && what == What::Podbag(Tab::Containers) {
                    self.podbag_guide(ui, &mut body, &vm.id);
                }
                self.guest_rows(ui, &mut body, vm, what, manage);
                body.y += 14.;
            }
            if !inactive.is_empty() {
                self.off_group(ui, &mut body, &inactive, inactive.len() == vms.len());
            }
            body.y - r.y + 12. + self.foot
        });
        self.guest.positions = positions;
        if let Some((dy, top)) = anchor
            && dy.abs() > 0.5
            && (scroll.offset - top).abs() < 0.5
        {
            scroll.offset = (scroll.offset + dy).max(0.);
            ui.repaint();
        }
        self.guest.scroll = scroll;
        if visible
            && matches!(
                what,
                What::Podbag(Tab::Containers | Tab::Images) | What::Apps(_)
            )
        {
            ui.repaint_at(ui.now() + Duration::from_secs(3));
        }
    }

    pub(super) fn off_group(&mut self, ui: &mut Ui, r: &mut Rect, vms: &[&Vm], alone: bool) {
        let w = self.words;
        let t = ui.theme;
        let open = self.guest.off.get_or_insert(alone);
        off_toggle(
            ui,
            r,
            Id::of("manage-off"),
            w.t("manage.off"),
            vms.len(),
            open,
        );
        if !*open {
            return;
        }
        let on = w.t(label::TURN_ON);
        let width = look::button_width(ui, on);
        for vm in vms {
            let mut row = r.with_h(30.);
            r.y += 31.;
            if !visible(ui, row) {
                continue;
            }
            self.sandbox_logo(ui, row.cut_left(24.).center(15., 15.), vm);
            let at = row.cut_right(width).center_v(26.);
            if look::button(
                ui,
                Id::of(("off-start", &vm.id)),
                at,
                on,
                Kind::Soft,
                !self.session.is_busy(&vm.id),
            ) {
                self.act(Action::Start(vm.id.clone()));
            }
            let name = cut(ui, &vm.name, row.w * 0.55, ui.style());
            let width = ui.text(&name, ui.style()).width.ceil() + 10.;
            let at = row.cut_left(width);
            ui.label(at, &name, ui.style(), t.ink);
            if name != vm.name {
                ui.tooltip(Id::of(("off-name", &vm.id)), at, &vm.name);
            }
            ui.label(
                row,
                &Distro::of(&vm.template).name,
                ui.style().with_size(12.),
                t.muted,
            );
        }
    }

    fn guest_head(&mut self, ui: &mut Ui, mut head: Rect, what: What) {
        let w = self.words;
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(3. * CAPTION);
        }
        let mut head = column(head);
        let pod = matches!(what, What::Podbag(_));
        let (key, state) = if pod {
            ("container", &mut self.guest.containers)
        } else {
            ("app", &mut self.guest.apps)
        };
        scene::title(ui, &mut head, key, w, &self.preferences, state);
        let name = w.t(if pod {
            "sidebar.containers"
        } else {
            "sidebar.apps"
        });
        let style = ui.style().with_size(14.).weight(600);
        let width = ui.text(name, style).width.ceil() + 12.;
        ui.caption(head.cut_left(width), name, style, ui.theme.ink);
        let mut tools = Tools {
            right: head.right(),
            middle: head.y + 22.,
        };
        if pod
            && tools.button(
                ui,
                Id::of("add-container"),
                w.t("containers.add"),
                Kind::Strong,
                self.session.snapshot().is_some_and(|s| {
                    s.vms.iter().any(|vm| {
                        vm.state == VmState::Running
                            && self.nav.filter().is_none_or(|id| id == vm.id)
                            && !self.session.inside.needs_update(&vm.id)
                    })
                }),
            )
        {
            self.open_add(ui, None, "");
        }
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        if snapshot.vms.len() > 1 {
            let mut items = vec![Item::Option(w.t("containers.all"))];
            items.extend(snapshot.vms.iter().map(|vm| Item::Option(&vm.name)));
            let selected = snapshot
                .vms
                .iter()
                .position(|vm| Some(vm.id.as_str()) == self.nav.filter())
                .map_or(0, |i| i + 1);
            let at = tools.take((tools.right - head.x).clamp(74., 170.));
            if let Some(i) = select(ui, Id::of("filter"), at, &items, selected, true) {
                self.nav.narrow_to(
                    i.checked_sub(1)
                        .and_then(|i| snapshot.vms.get(i))
                        .map(|vm| vm.id.as_str()),
                );
                ui.repaint();
            }
        }
    }

    fn guest_tabs(&mut self, ui: &mut Ui, r: &mut Rect, what: What, vms: &[Vm]) {
        let mut line = r.with_h(39.);
        r.y += 40.;
        ui.p.fill(line.with_h(1.).translate(0., 39.), ui.theme.line);
        let tabs: &[(What, &str)] = match what {
            What::Podbag(_) => &[
                (What::Podbag(Tab::Containers), "sidebar.containers"),
                (What::Podbag(Tab::Images), "group.image.name"),
                (What::Podbag(Tab::Volumes), "group.volume.name"),
                (What::Podbag(Tab::Networks), "group.network.name"),
                (What::Podbag(Tab::Projects), "containers.projects"),
                (What::Podbag(Tab::Engine), "containers.engine"),
            ],
            What::Apps(_) => &[
                (What::Apps(Shelf::Installed), "apps.installed"),
                (What::Apps(Shelf::Running), "state.running"),
                (What::Apps(Shelf::Updates), "apps.updates"),
                (What::Apps(Shelf::Add), "apps.add"),
            ],
        };
        for &(target, label) in tabs {
            let name = self.words.t(label);
            let pages = &self.session.inside;
            let mut total = None;
            for vm in vms {
                let id = &vm.id;
                let count = match target {
                    What::Podbag(Tab::Containers) => pages.containers(id).known().map(<[_]>::len),
                    What::Podbag(Tab::Images) => pages.images(id).known().map(<[_]>::len),
                    What::Podbag(Tab::Volumes) => pages.volumes(id).known().map(<[_]>::len),
                    What::Podbag(Tab::Networks) => pages.networks(id).known().map(<[_]>::len),
                    What::Podbag(Tab::Projects) => pages.projects(id).known().map(<[_]>::len),
                    What::Apps(Shelf::Installed) => pages.apps(id).known().map(<[_]>::len),
                    What::Apps(Shelf::Running) => pages
                        .apps(id)
                        .known()
                        .map(|apps| apps.iter().filter(|a| a.runs.is_some()).count()),
                    What::Apps(Shelf::Updates) => pages.updates(id).known().map(<[_]>::len),
                    _ => None,
                };
                if let Some(n) = count {
                    *total.get_or_insert(0) += n;
                }
            }
            let count = sections::tab_count(
                total,
                !matches!(target, What::Apps(Shelf::Add) | What::Podbag(Tab::Engine)),
            );
            let (_, width) = sections::tab_width(ui, name, count.as_deref(), what == target);
            if line.w < width && line.x != r.x {
                line = r.with_h(39.);
                r.y += 40.;
            }
            if sections::tab(
                ui,
                &mut line,
                Id::of(("guest-tab", target)),
                name,
                count.as_deref(),
                what == target,
            ) {
                match target {
                    What::Podbag(tab) => self.nav.containers(tab),
                    What::Apps(shelf) => self.nav.apps(shelf),
                }
                ui.repaint();
            }
        }
    }

    fn guest_rows(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, what: What, manage: bool) {
        let id = &vm.id;
        let show_progress = match what {
            What::Apps(shelf) => !self.install_in_list(id, shelf),
            What::Podbag(tab) => tab == Tab::Images,
        };
        if show_progress && let Some(progress) = self.session.inside.installing(id, None) {
            super::meter::line(ui, r.with_h(30.), &progress);
            r.y += 42.;
        } else if matches!(what, What::Apps(_))
            && let Some(label) = self.session.inside.activity(id)
        {
            ui.label(
                r.with_h(30.),
                self.words.t(label),
                ui.style(),
                ui.theme.muted,
            );
            r.y += 30.;
        }
        let view = match what {
            What::Podbag(tab) => status(self.session.inside.snapshot(id, tab)),
            What::Apps(shelf) => status(self.session.inside.programs(id, shelf)),
        };
        match view {
            View::Reading => {
                let due = *self
                    .guest
                    .loading
                    .entry(id.clone())
                    .or_insert(ui.now() + Duration::from_millis(200));
                if ui.now() < due {
                    ui.repaint_at(due);
                } else {
                    for i in 0..3 {
                        ui.p.rounded(
                            Rect::new(
                                r.x,
                                r.y + 12. + i as f32 * 36.,
                                r.w * (0.8 - 0.13 * i as f32),
                                10.,
                            ),
                            5.,
                            ui.theme.sunken,
                        );
                    }
                }
                r.y += 108.;
            }
            View::Lack(lack @ Lack::Podbag { .. })
                if !manage || what != What::Podbag(Tab::Containers) =>
            {
                self.engine_panel(ui, r, vm, Some(&lack.clone()))
            }
            View::Lack(lack) => self.guest_lack(ui, r, vm, lack.clone()),
            View::Failed(error, details) => {
                let (error, details) = (error.to_owned(), details.to_vec());
                self.guest_lack(ui, r, vm, Lack::NoAnswer(error));
                self.report(ui, r, Id::of(("read-details", id, what)), &details);
            }
            View::Known { .. } => {
                self.guest.loading.remove(id);
                match what {
                    What::Podbag(tab) => {
                        if let Some(data) = self.session.inside.snapshot(id, tab).known() {
                            if data.skipped > 0 {
                                let text = self.words.fill(
                                    "guest.podbag_skipped",
                                    &[("count", &data.skipped.to_string())],
                                );
                                r.y +=
                                    ui.paragraph(r.x, r.y, r.w, &text, ui.style(), ui.theme.amber)
                                        + 8.;
                            }
                            match tab {
                                Tab::Containers => self.containers(ui, r, vm, manage),
                                Tab::Images => self.images(ui, r, vm),
                                _ => self.storage(ui, r, vm, tab),
                            }
                        }
                    }
                    What::Apps(shelf) => self.programs(ui, r, vm, shelf, manage),
                }
            }
        }
    }

    fn guest_lack(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, lack: Lack) {
        let w = self.words;
        let id = &vm.id;
        let t = ui.theme;
        let update = matches!(lack, Lack::Kernel(_)) && self.session.container_update(id);
        let pending = matches!(lack, Lack::Kernel(_))
            .then(|| self.session.container_pending(id))
            .flatten();
        let message = if update || pending.is_some() {
            w.t("kernels.need").into()
        } else {
            lack.message(w)
        };
        let mut tools = Tools {
            right: r.right(),
            middle: r.y + 19.,
        };
        let label = match &lack {
            Lack::Off => Some(label::TURN_ON),
            Lack::Starting | Lack::Podbag { .. } => None,
            Lack::Windows => Some(lack.prepare_label()),
            Lack::Kernel(_) if pending.is_some() => None,
            Lack::Kernel(_) if update => Some("kernels.update"),
            Lack::Kernel(_) => Some(label::NEW),
            _ => Some(label::TRY_AGAIN),
        };
        if let Some((_, step)) = self
            .session
            .inside
            .busy(id, "@engine")
            .or_else(|| self.session.inside.busy(id, "app:@packages"))
        {
            if let Some(line) = self.session.inside.installing(id, None) {
                super::meter::line(ui, tools.take(r.w * 0.55), &line);
            } else {
                let text = progress(w, step);
                let width = ui.text(&text, ui.style()).width.ceil().min(r.w * 0.65);
                ui.label(tools.take(width), &text, ui.style(), t.muted);
            }
        } else if let Some(key) = label
            && tools.button(
                ui,
                Id::of(("lack", id, key)),
                w.t(key),
                Kind::Soft,
                !self.session.is_busy(id),
            )
        {
            match &lack {
                Lack::Off => self.act(Action::Start(id.clone())),
                Lack::Windows => {
                    self.session
                        .inside
                        .package_plan(id, apps::Act::PrepareWindows);
                }
                Lack::Kernel(_) if update => {
                    self.repair_kernel(ui, id, Id::of(("lack", id, "kernels.update")))
                }
                Lack::Kernel(_) => self.open_new(Default::default()),
                _ => self.session.inside.refresh(id),
            }
            ui.repaint();
        }
        let height = ui.paragraph(
            r.x,
            r.y + 9.,
            tools.right - r.x,
            &message,
            ui.style(),
            t.muted,
        );
        r.y += (height + 18.).max(38.);
        if let Some(detail) = pending.or_else(|| lack.kernel_parts()) {
            r.y += ui.paragraph(r.x, r.y, r.w, &detail, ui.style().with_size(12.), t.muted) + 8.;
        }
        if matches!(lack, Lack::Starting | Lack::Busy) {
            ui.repaint_at(ui.now() + Duration::from_secs(1));
        }
    }

    /// Keep a failure in the row until the person asks for its details.
    pub(super) fn row_failure(
        &mut self,
        ui: &mut Ui,
        state: Rect,
        vm: &str,
        name: &str,
        id: Id,
    ) -> bool {
        let Some((key, fault)) = self.session.inside.error(vm, name) else {
            return false;
        };
        if visible(ui, state) {
            self.guest.shown.insert(key.clone());
            ui.caption(state, self.words.t("cell.failed"), ui.style(), ui.theme.red);
            if sidebar::hit(ui, id, state, &fault.text) {
                let open = self.guest.row_detail.as_ref() == Some(key);
                self.guest.row_detail = (!open).then(|| key.clone());
                ui.repaint();
            }
        }
        true
    }

    pub(super) fn open_row_error(&mut self, ui: &mut Ui, r: &mut Rect, vm: &str, name: &str) {
        if self
            .guest
            .row_detail
            .as_ref()
            .is_some_and(|key| key.vm == vm && key.name == name)
            && self
                .session
                .inside
                .error(vm, name)
                .is_some_and(|(key, _)| self.guest.row_detail.as_ref() == Some(key))
        {
            self.row_error(ui, r, vm, name);
        }
    }

    pub(super) fn row_error(&mut self, ui: &mut Ui, at: &mut Rect, vm: &str, name: &str) {
        let Some((key, fault)) = self.session.inside.error(vm, name) else {
            return;
        };
        let kernel = self.guest.kernel.contains(key);
        let update = kernel && self.session.container_update(vm);
        let pending = kernel.then(|| self.session.container_pending(vm)).flatten();
        let (key, details) = (key.clone(), fault.details.clone());
        let top = at.y;
        // The first line is level with the close button.
        let h = ui.paragraph(
            at.x,
            at.y + 5.,
            at.w - 36.,
            if update || pending.is_some() {
                self.words.t("kernels.need")
            } else {
                &fault.text
            },
            ui.style(),
            ui.theme.red,
        ) + 5.;
        let close = Rect::new(at.right() - 28., at.y, 28., 28.);
        if look::icon_button(
            ui,
            Id::of(("dismiss", &key)),
            close,
            Icon::Close,
            self.words.of(label::CLOSE),
            false,
            true,
        ) {
            self.session.inside.dismiss(&key);
        }
        at.y += h.max(28.) + 6.;
        let mut line = at.with_h(28.);
        let open = Id::of(("details", &key));
        if !details.is_empty() {
            self.details_button(ui, &mut line, open);
        }
        if let Some(pending) = pending {
            ui.caption(line, &pending, ui.style(), ui.theme.muted);
            line.cut_left(line.w);
        } else if kernel {
            let label = self
                .words
                .t(if update { "kernels.update" } else { label::NEW });
            let button = line.cut_left(look::button_width(ui, label));
            if look::button(
                ui,
                Id::of(("kernel-new", vm, name)),
                button,
                label,
                Kind::Soft,
                true,
            ) {
                if update {
                    self.repair_kernel(ui, vm, Id::of(("kernel-new", vm, name)));
                } else {
                    self.open_new(Default::default());
                }
            }
        } else if self
            .guest
            .here
            .as_ref()
            .is_some_and(|(what, _)| matches!(what, What::Apps(_)))
        {
            let text = self.words.of(label::TERMINAL);
            let button = line.cut_left(look::button_width(ui, text));
            if look::button(
                ui,
                Id::of(("package-terminal", &key)),
                button,
                text,
                Kind::Soft,
                !self.session.opening(vm),
            ) {
                self.show_terminal(vm, true);
            }
        }
        if line.x > at.x {
            at.y += 34.;
        }
        self.details_box(ui, at, open, &details);
        if visible(ui, Rect::new(at.x, top, at.w, at.y - top)) {
            self.guest.shown.insert(key);
        }
    }

    /// The button that shows or hides what a program printed.
    fn details_button(&mut self, ui: &mut Ui, line: &mut Rect, id: Id) {
        let text = self.words.t("word.details");
        let button = line.cut_left(look::button_width(ui, text));
        line.cut_left(8.);
        let open = self.guest.report.as_ref().is_some_and(|(at, _)| *at == id);
        if look::button(ui, id, button, text, Kind::Soft, true) {
            self.guest.report = (!open).then(|| (id, ScrollState::default()));
            ui.repaint();
        }
    }

    /// A button for the lines of a failed read, and the lines while it is open.
    fn report(&mut self, ui: &mut Ui, at: &mut Rect, id: Id, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let mut line = at.with_h(28.);
        self.details_button(ui, &mut line, id);
        at.y += 34.;
        self.details_box(ui, at, id, lines);
    }

    /// What a program printed: selectable, in at most 200 pixels that scroll.
    fn details_box(&mut self, ui: &mut Ui, at: &mut Rect, id: Id, lines: &[String]) {
        let Some((_, scroll)) = self.guest.report.as_mut().filter(|(open, _)| *open == id) else {
            return;
        };
        let t = ui.theme;
        let text = lines.join("\n");
        let mut head = at.with_h(28.);
        let copy = self.words.of(label::COPY);
        let button = head.cut_right(look::button_width(ui, copy));
        if look::button(ui, id.with("copy"), button, copy, Kind::Quiet, true) {
            ui.p.clipboard().write(text.clone());
            self.messages.push(self.words.copied(None), false);
        }
        let title = self.words.t("guest.details_title");
        ui.label(head, title, ui.style().with_size(12.).weight(600), t.muted);
        at.y += 32.;
        let style = ui.style().mono().with_size(12.);
        let height = ui.p.layout_wrapped(&text, style, at.w - 24.).height;
        let area = at.with_h((height + 16.).min(200.));
        ui.p.rounded(area, 8., t.sunken);
        scroll_view(ui, id.with("scroll"), area.pad(12., 8.), scroll, |ui, r| {
            selectable_text(
                ui,
                id.with("lines"),
                Point::new(r.x, r.y),
                r.w,
                &text,
                style,
                t.ink,
            )
        });
        at.y += area.h + 10.;
    }
}

fn status<T>(view: View<'_, T>) -> View<'_, ()> {
    match view {
        View::Known { at, again, .. } => View::Known {
            what: &(),
            at,
            again,
        },
        View::Lack(lack) => View::Lack(lack),
        View::Failed(error, details) => View::Failed(error, details),
        View::Reading => View::Reading,
    }
}

/// Keep actions in the same columns when switching between programs and containers.
pub(super) fn columns(ui: &mut Ui, line: Rect, w: Words) -> grid::Row {
    let width = [
        "word.open",
        label::COPY,
        label::TURN_ON,
        "containers.log",
        "guest.install",
        "command.update.name",
    ]
    .into_iter()
    .map(|k| look::button_width(ui, w.t(k)))
    .fold(72., f32::max);
    grid::Row::new(line, width)
}

pub(super) fn off_toggle(
    ui: &mut Ui,
    r: &mut Rect,
    id: Id,
    title: &str,
    count: usize,
    open: &mut bool,
) -> bool {
    let mut bar = r.with_h(36.);
    r.y += 36.;
    let clicked = sidebar::hit(ui, id, bar, title);
    if clicked {
        *open = !*open;
        ui.repaint();
    }
    let icon = if *open { Icon::Down } else { Icon::Right };
    ui.p.icon(
        icon.id(),
        bar.cut_left(22.).with_w(14.).center_v(14.),
        ui.theme.muted,
    );
    counted_title(ui, bar, title, count);
    clicked
}

pub(super) fn counted_title(ui: &mut Ui, mut bar: Rect, title: &str, count: usize) {
    let style = ui.style().weight(600);
    let width = ui.text(&look::isolate(title), style).width.ceil() + 8.;
    ui.caption(bar.cut_left(width), title, style, ui.theme.ink);
    if count > 0 {
        ui.caption(
            bar,
            &count.to_string(),
            ui.style().with_size(11.5),
            ui.theme.muted,
        );
    }
}

pub(super) fn visible(ui: &Ui, rect: Rect) -> bool {
    ui.p.current_clip().intersect(&rect).h > 0.
}

impl State {
    fn remember(&mut self, vm: String, name: String, value: Secret) {
        self.secrets
            .retain(|(owner, container, _)| owner != &vm || container != &name);
        self.secrets.push((vm, name, value));
    }

    pub(super) fn select_log(&mut self, id: Id) {
        if self.log_id != Some(id) {
            self.log_id = Some(id);
            self.log.clear();
            self.log.follow = true;
            self.log_count = 0;
            self.log_error = false;
        }
    }

    pub(super) fn paint_log(&mut self, ui: &mut Ui, id: Id, area: Rect, empty: &str) {
        // LogView always jumps on push while follow is set, even during a selection.
        if ui.hovered(id) || ui.selection(id).is_some() {
            self.log.follow = false;
        }
        podbag_ui::widgets::logs::log_view(ui, id, area, &mut self.log, empty);
    }

    pub(super) fn append_log(
        &mut self,
        id: Id,
        dropped: u64,
        kept: &VecDeque<String>,
        error: Option<&str>,
    ) {
        self.select_log(id);
        let arrived = dropped.saturating_add(kept.len() as u64);
        if arrived > self.log_count {
            let skip = self.log_count.saturating_sub(dropped) as usize;
            self.log.push(kept.iter().skip(skip).cloned());
            self.log_count = arrived;
        }
        if let Some(line) = error
            && !self.log_error
        {
            self.log.push([line.to_owned()]);
            self.log_error = true;
        }
    }
}
