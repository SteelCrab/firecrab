//! The bar keeps the requested width separate from the space the window can give it.

use super::*;
use crate::look::grid::Caption;
use crate::nav::{self, Shelf, Sidebar, Tab};
use std::time::{Duration, Instant};

const STRIP: f32 = 52.;
const PINNED: &[(&str, Icon)] = &[
    ("container", Icon::Bag),
    ("app", Icon::Win),
    ("image", Icon::Box),
    ("kernel", Icon::Kernel),
    ("ssh", Icon::Key),
];
const MANAGE: &[(&str, Icon)] = &[
    ("network", Icon::Net),
    ("volume", Icon::Disk),
    ("schedule", Icon::Clock),
    ("host", Icon::Host),
    ("service", Icon::Gear),
    ("check", Icon::Check),
    ("update", Icon::Up),
];

pub(super) fn destination_icon(page: &str) -> Icon {
    let key = match page {
        "containers" => "container",
        "apps" => "app",
        _ => page,
    };
    PINNED
        .iter()
        .chain(MANAGE)
        .find(|(name, _)| *name == key)
        .map_or(Icon::Prompt, |&(_, icon)| icon)
}

pub(super) struct Bar {
    wish: Sidebar,
    grab: Option<(f32, f32, Sidebar)>,
    slide: Option<(Instant, f32)>,
    edge: f32,
    scroll: ScrollState,
    reached: Option<Id>,
}

impl Bar {
    pub(super) fn new(wish: Sidebar) -> Self {
        Self {
            wish,
            grab: None,
            slide: None,
            edge: 0.,
            scroll: ScrollState::default(),
            reached: None,
        }
    }

    fn move_edge(&mut self, ui: &mut Ui, toggle: bool, animate: bool) -> bool {
        let id = Id::of("sidebar-handle");
        let mut save = false;
        let mut twice = false;
        if let Some(press) = ui.pressed(id) {
            save = self
                .grab
                .take()
                .is_some_and(|(_, _, before)| before != self.wish);
            self.slide = None;
            twice = press.clicks == 2;
            if !twice {
                self.grab = Some((press.pos.x, self.edge, self.wish));
            }
        }
        if let Some((start, edge, original)) = self.grab {
            if (ui.is_active(id) || ui.released(id))
                && let Some(p) = ui.pointer()
                && ((p.x - start).abs() >= 3. || original != self.wish)
            {
                self.wish = nav::dragged_in(self.wish, edge + p.x - start, ui.bounds().w);
            }
            if !ui.is_active(id) || ui.released(id) {
                self.grab = None;
                save |= original != self.wish;
            }
        }
        let before = self.wish;
        if toggle || twice || ui.key_for(id, NamedKey::Enter) {
            self.wish.narrow = !self.wish.narrow;
            self.slide = ((twice || animate) && !crate::settings::reduced_motion())
                .then_some((ui.now(), self.edge));
        } else if ui.key_for(id, NamedKey::Home) {
            self.wish.narrow = true;
        } else if ui.key_for(id, NamedKey::End) {
            self.wish = Sidebar {
                width: nav::WIDTH_MAX,
                narrow: false,
            };
        } else if ui.key_for(id, NamedKey::ArrowLeft) {
            self.wish = nav::step(before, -nav::STEP);
        } else if ui.key_for(id, NamedKey::ArrowRight) {
            self.wish = nav::step(before, nav::STEP);
        }
        if before != self.wish && !toggle && !twice {
            self.slide = None;
        }
        save || before != self.wish
    }

    fn width(&mut self, ui: &mut Ui, chat: bool) -> bool {
        let needs = nav::PAGE_MIN + if chat { chat::WIDTH } else { 0. };
        let shown = nav::shown(self.wish, ui.bounds().w, needs);
        self.edge = if shown.narrow {
            STRIP
        } else {
            f32::from(shown.width)
        };
        if let Some((start, from)) = self.slide {
            let t = ui.now().saturating_duration_since(start).as_secs_f32() / 0.14;
            if t < 1. && ui.bounds().w >= nav::WINDOW_MIN {
                self.edge += (from - self.edge) * (1. - t).powi(3);
                ui.repaint_at(ui.now() + Duration::from_millis(17));
            } else {
                self.slide = None;
            }
        }
        self.edge < nav::EXPAND
    }
}

impl Desktop {
    pub(super) fn paint_sidebar(&mut self, ui: &mut Ui, area: &mut Rect) {
        let t = ui.theme;
        let blocked = self.dialog.is_some() || self.quitting;
        let toggle = Id::of("sidebar-toggle");
        let key = !blocked
            && (cfg!(target_os = "macos")
                || !(self.chats.screen.focused(ui) || self.terminal_keys(ui)))
            && ui.shortcut('b', false);
        let enter = ui.entered(toggle);
        let click = ui.clicked(toggle);
        if !blocked && self.sidebar.move_edge(ui, key || click || enter, click) {
            self.save(menu::Preference::Sidebar(self.sidebar.wish));
        }
        let narrow = self.sidebar.width(ui, self.chat_open());
        let strip = narrow.then(|| area.cut_top(TABS));
        let mut side = area.cut_left(self.sidebar.edge);
        ui.p.fill(side, t.sunken);
        let zone = Rect::new(side.right() - 4., side.y, 8., side.h);
        let mut head = side.cut_top(TABS);
        ui.p.hitbox(head, TITLEBAR, CursorIcon::Default);
        let button = if narrow {
            head.center(36., 34.)
        } else {
            head.cut_right(10.);
            let button = head.cut_right(28.).center_v(28.);
            head.cut_left(match ui.p.window_frame() {
                WindowFrame::Overlay(lights) => lights.right() + 12.,
                _ => 20.,
            });
            if let Some(label) = self.session.sample_label() {
                ui.caption(head, label, ui.style().with_size(11.), t.muted);
            }
            button
        };
        look::icon_button(
            ui,
            toggle,
            button,
            Icon::Side,
            self.words.t("sidebar.toggle"),
            false,
            true,
        );
        let find = Id::of("sidebar-find");
        let at = if narrow {
            side.cut_top(37.).center(36., 34.)
        } else {
            side.cut_top(2.);
            let row = side.cut_top(30.).pad(10., 0.);
            side.cut_top(8.);
            row
        };
        let label = self.words.of(label::FIND_COMMAND);
        if narrow {
            if look::icon_button(
                ui,
                find,
                at,
                Icon::Search,
                label,
                self.nav.page() == &Page::Search,
                true,
            ) {
                self.open_commands(ui);
            }
        } else {
            ui.p.bordered(
                at,
                7.,
                t.page,
                1.,
                if ui.hovered(find) || self.nav.page() == &Page::Search {
                    t.muted
                } else {
                    t.line
                },
            );
            let mut field = at.pad(9., 0.);
            ui.p.icon(
                Icon::Search.id(),
                field.cut_left(15.).center_v(15.),
                t.muted,
            );
            field.cut_left(7.);
            let shortcut = self.words.t(if cfg!(target_os = "macos") {
                "sidebar.shortcut_mac"
            } else {
                "sidebar.shortcut"
            });
            let small = ui.style().with_size(11.);
            let width = ui.text(shortcut, small).width.ceil() + 1.;
            ui.caption(field.cut_right(width), shortcut, small, t.muted);
            field.cut_right(4.);
            let tip = row_label(ui, Some(field), label, ui.style().with_size(12.5), t.muted);
            if hit(ui, find, at, tip) {
                self.open_commands(ui);
            }
        }
        let chat = if narrow {
            side.cut_top(38.).center(34., 34.)
        } else {
            side.cut_top(34.).pad(10., 0.)
        };
        self.chat_button(ui, chat, narrow);
        side.cut_top(6.);
        side.cut_bottom(10.);
        let menu = if narrow {
            side.cut_bottom(34.).center(36., 34.)
        } else {
            side.cut_bottom(30.).pad(10., 0.)
        };
        side.cut_bottom(6.);
        if !narrow {
            self.update_sidebar(ui, &mut side)
        }
        let mut scroll = std::mem::take(&mut self.sidebar.scroll);
        scroll_view(
            ui,
            Id::of("sidebar-list"),
            side,
            &mut scroll,
            |ui, mut list| {
                let start = list.y;
                if !narrow {
                    self.sandbox_list(ui, &mut list);
                    list.y += 8.;
                    caption(ui, &mut list, self.words.t("sidebar.ai"));
                } else {
                    self.usage_link(ui, &mut list, true);
                }
                self.agent_links(ui, &mut list, narrow);
                let open = self.preferences.manage_more;
                let has_more = self.session.commands.catalog().is_some();
                if !narrow {
                    list.y += 8.;
                    let mut title = list.with_h(30.);
                    if open && has_more {
                        let id = Id::of("manage-more");
                        let label = self.words.t("scene.card.fold");
                        let style = ui.style().with_size(11.5);
                        let width = (ui.text(label, style).width.ceil() + 16.).min(title.w * 0.55);
                        title.cut_right(10.);
                        let at = title.cut_right(width);
                        let ink = highlight(ui, id, at, false, self.dark(ui));
                        let tip = row_label(ui, Some(at.pad(7., 0.)), label, style, ink);
                        if hit(ui, id, at, tip) {
                            self.save(menu::Preference::ManageMore(false));
                            ui.repaint();
                        }
                    }
                    caption(ui, &mut title, self.words.t("sidebar.manage"));
                    list.y += 30.;
                }
                let current = self.nav.origin().unwrap_or_else(|| self.nav.page());
                let extra = MANAGE
                    .iter()
                    .filter(|(key, _)| {
                        open || (*key == "update" && self.session.has_update())
                            || matches!(current,Page::Manage(group) if group==key)
                    })
                    .copied()
                    .collect::<Vec<_>>();
                let mut items = PINNED.to_vec();
                if has_more {
                    if !open {
                        items.push(("more", Icon::Right));
                    } else if narrow {
                        items.insert(0, ("more", Icon::Down));
                    }
                    items.extend(extra);
                }
                for (key, icon) in items {
                    if key == "more" {
                        self.manage_more(ui, &mut list, narrow, icon);
                        continue;
                    }
                    let label = match key {
                        "container" => "sidebar.containers",
                        "app" => "sidebar.apps",
                        "image" => "sidebar.linux_images",
                        "kernel" => "kernels.title",
                        "ssh" => "ssh.title",
                        _ => {
                            let Some(group) =
                                self.session.commands.catalog().and_then(|c| c.group(key))
                            else {
                                continue;
                            };
                            group.name
                        }
                    };
                    let name = self.words.t(label);
                    let current = self.nav.origin().unwrap_or_else(|| self.nav.page());
                    let selected = match current {
                        Page::Containers(_) => key == "container",
                        Page::Apps(_) => key == "app",
                        Page::Manage(group) => group == key,
                        _ => false,
                    };
                    let id = Id::of(("manage", key));
                    let row = if narrow {
                        list.with_h(34.).center(36., 34.)
                    } else {
                        list.with_h(30.).pad(10., 0.)
                    };
                    let mut inner = row.pad(10., 0.);
                    let ink = highlight(ui, id, row, selected, self.dark(ui));
                    let mark = if narrow {
                        row.center(18., 18.)
                    } else {
                        inner.cut_left(15.).center_v(15.)
                    };
                    ui.p.icon(icon.id(), mark, ink);
                    if key == "update" && self.session.has_update() {
                        let dot = if narrow {
                            Rect::new(row.right() - 10., row.y + 6., 6., 6.)
                        } else {
                            inner.cut_right(6.).center_v(6.)
                        };
                        ui.p.rounded(dot, 3., ui.theme.red);
                    }
                    let style = ui.style().weight(if selected { 500 } else { 400 });
                    let tip = row_label(
                        ui,
                        (!narrow).then(|| inner.inset(9., 0., 0., 0.)),
                        name,
                        style,
                        ink,
                    );
                    if hit(ui, id, row, tip) {
                        ui.open_popup(None);
                        match key {
                            "container" => self.nav.containers(Tab::Containers),
                            "app" => self.nav.apps(Shelf::Installed),
                            _ => self.open_group(key),
                        }
                        ui.repaint();
                    }
                    list.y += if narrow { 37. } else { 31. };
                }
                list.y - start
            },
        );
        self.sidebar.scroll = scroll;
        if self.session.snapshot().is_some() || self.nav.page() != &Page::Sandbox {
            self.paint_menu(ui, menu);
        } else if ui.popup_open(Id::of("menu")) {
            ui.open_popup(None);
        }
        let id = Id::of("sidebar-handle");
        ui.focusable(id, FocusKind::Group, zone.pad(3., 3.), 1.);
        ui.tooltip(id, zone, self.words.t("sidebar.handle"));
        let edge = look::raised(self.dark(ui)).line;
        ui.on_layer(layer::POPUP, |ui| {
            if !ui.popup_open(Id::of("menu")) && !self.controls.menu_open() {
                ui.p.hitbox(zone, id, CursorIcon::ColResize);
            }
            let held = self.sidebar.grab.is_some();
            if held || ui.hovered(id) {
                ui.p.fill(zone.pad(3., 0.), if held { t.ink } else { edge });
            } else if narrow {
                ui.p.fill(zone.pad(3.5, 0.), t.line);
            }
        });
        if let Some(strip) = strip {
            self.paint_tabs(ui, strip);
        }
    }

    fn manage_more(&mut self, ui: &mut Ui, list: &mut Rect, narrow: bool, icon: Icon) {
        let open = self.preferences.manage_more;
        let label = self
            .words
            .t(if open { "scene.card.fold" } else { "word.more" });
        let id = Id::of("manage-more");
        let row = if narrow {
            list.with_h(34.).center(36., 34.)
        } else {
            list.with_h(30.).pad(10., 0.)
        };
        list.y += if narrow { 37. } else { 31. };
        let ink = highlight(ui, id, row, false, self.dark(ui));
        let area = if narrow {
            ui.p.icon(icon.id(), row.center(18., 18.), ink);
            None
        } else {
            let mut line = row.pad(10., 0.);
            ui.p.icon(icon.id(), line.cut_left(15.).center_v(15.), ink);
            line.cut_left(9.);
            Some(line)
        };
        let tip = row_label(ui, area, label, ui.style(), ink);
        if hit(ui, id, row, tip) {
            self.save(menu::Preference::ManageMore(!open));
            ui.repaint();
        }
    }

    fn sandbox_list(&mut self, ui: &mut Ui, list: &mut Rect) {
        let t = ui.theme;
        let mut cap = list.with_h(30.);
        caption(
            ui,
            &mut cap.inset(0., 0., 30., 0.),
            self.words.t("group.sandbox.name"),
        );
        list.y += 30.;
        if self.session.snapshot().is_none() {
            return;
        }
        cap.cut_right(10.);
        if look::icon_button(
            ui,
            Id::of("new"),
            cap.cut_right(28.).center_v(28.),
            Icon::Plus,
            self.words.of(label::NEW),
            false,
            !self.session.is_busy(CREATE),
        ) {
            self.open_new(Size::default());
        }
        self.usage_link(ui, list, false);
        let dark = self.dark(ui);
        let mut choice = None;
        let mut conversation = None;
        if let Some(snapshot) = self.session.snapshot() {
            for vm in &snapshot.vms {
                let id = tab_id(&vm.id);
                let selected =
                    self.nav.page() == &Page::Sandbox && self.is_chosen(vm) && !self.chat_open();
                let row = list.with_h(30.).pad(10., 0.);
                if selected && self.sidebar.reached != Some(id) {
                    self.sidebar.reached = Some(id);
                    let clip = ui.p.current_clip();
                    if row.bottom() > clip.bottom() || row.y < clip.y {
                        ui.focus(Some(id));
                    }
                }
                list.y += 31.;
                let name_style = ui.style().weight(if selected { 500 } else { 400 });
                let ink = highlight(ui, id, row, selected, dark);
                let mut line = row.pad(10., 0.);
                let ground = if selected {
                    if dark {
                        rgb(0x3a382f)
                    } else {
                        ui.theme.accent_soft
                    }
                } else {
                    ui.theme.page
                };
                self.hints
                    .icons()
                    .get(&crate::identity::Target::sandbox(vm))
                    .paint(ui, line.cut_left(15.).center_v(15.), ground, lit(vm));
                line.cut_left(9.);
                self.controls.row(ui, vm, row, &mut self.picker);
                if self.controls.renaming(vm) {
                    list.y += self.controls.field(ui, &self.session, line, row, false);
                } else {
                    let more = id.with("more");
                    let visible = selected
                        || ui.hovered(id)
                        || ui.hovered(more)
                        || ui.has_focus(id)
                        || ui.has_focus(more)
                        || ui.popup_open(id);
                    let slot = row.inset(0., 0., 4., 0.).cut_right(26.).center_v(26.);
                    let slot_end = line.cut_right(30.);
                    let state = line.cut_right(8.);
                    let status = if visible {
                        state
                    } else {
                        slot_end.translate(22., 0.).with_w(8.)
                    };
                    if lit(vm) {
                        dot(ui, status, dark);
                    } else {
                        let t = ui.theme;
                        ui.p.bordered(
                            status.center(7., 7.),
                            3.5,
                            ground,
                            1.5,
                            if vm.state == VmState::Error {
                                t.amber
                            } else {
                                t.muted.with_alpha(0.55)
                            },
                        );
                    }
                    let tip = row_label(
                        ui,
                        Some(line.inset(0., 0., 6., 0.)),
                        &vm.name,
                        name_style,
                        ink,
                    );
                    if hit(ui, id, row, tip) {
                        choice = Some(vm.id.clone());
                    }
                    if visible {
                        self.controls.more(ui, vm, slot, self.words, false);
                    }
                }
                if let Some(next) = self.sidebar_chats(ui, list, vm) {
                    conversation = Some((vm.id.clone(), next));
                }
            }
        }
        if let Some((vm, which)) = conversation {
            let list = which.is_none();
            self.open_chat(ui, &vm, which);
            if list {
                self.chats.rooms.entry(vm).or_default().list = true;
            }
        }
        if let Some(vm) = choice {
            self.choose(vm);
        }
        if let Some(name) = self.session.making() {
            let row = list.with_h(30.).pad(20., 0.);
            if let Some(meter) = self.session.making_meter() {
                meter::compact(ui, row, name, &meter);
            } else {
                ui.caption(
                    row,
                    &self.session.making_text(name),
                    ui.style().with_size(12.),
                    t.muted,
                );
            }
            list.y += 31.;
        }
    }

    pub(super) fn short_state(&self, vm: &Vm) -> &'static str {
        if self.session.is_busy(&vm.id) {
            return self.session.state_text(vm);
        }
        match vm.state {
            VmState::Error => self.words.t("sidebar.error"),
            _ => self.session.state_text(vm),
        }
    }
}

fn caption(ui: &mut Ui, list: &mut Rect, text: &str) -> Rect {
    let row = list.with_h(30.);
    list.y += 30.;
    let style = ui.style().with_size(11.5);
    let at = row.inset(20., 0., 10., 0.);
    let name = cut(ui, text, at.w, style);
    ui.caption(at, &name, style, ui.theme.muted);
    row
}

/// Return a tooltip only for a name the sidebar cannot show in full.
pub(super) fn row_label<'a>(
    ui: &mut Ui,
    at: Option<Rect>,
    text: &'a str,
    style: TextStyle,
    ink: podbag_ui::Color,
) -> &'a str {
    let Some(at) = at else { return text };
    let shown = cut(ui, text, at.w, style);
    ui.caption(at, &shown, style, ink);
    if shown == text { "" } else { text }
}

pub(super) fn highlight(
    ui: &mut Ui,
    id: Id,
    at: Rect,
    selected: bool,
    dark: bool,
) -> podbag_ui::Color {
    let t = ui.theme;
    if selected {
        ui.p.rounded(at, 7., if dark { rgb(0x3a382f) } else { t.accent_soft });
    } else if ui.hovered(id) {
        ui.p.rounded(at, 7., t.hover);
    }
    if selected || ui.hovered(id) {
        t.ink
    } else {
        t.ink2
    }
}

pub(super) fn hit(ui: &mut Ui, id: Id, at: Rect, tip: &str) -> bool {
    let clicked = press(ui, id, at);
    ui.tooltip(id, at, tip);
    clicked
}

/// The same for a thing that shows all its words: no tooltip repeats them.
pub(super) fn press(ui: &mut Ui, id: Id, at: Rect) -> bool {
    ui.p.hitbox(at, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, at.pad(2., 2.), 6.);
    ui.clicked(id)
}

pub(super) fn dot(ui: &mut Ui, at: Rect, dark: bool) {
    ui.p.rounded(
        at.center(6., 6.),
        3.,
        rgb(if dark { 0x4cc27c } else { 0x2f9e5b }),
    );
}
