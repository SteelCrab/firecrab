use super::*;
use crate::look::grid::Caption;
use crate::session::kernels::{Action as Kernel, Card, Foot};

impl Desktop {
    pub(super) fn kernel_action(&mut self, ui: &mut Ui, action: Kernel) {
        let news = self.session.kernel_action(action);
        self.hear(news);
        ui.repaint();
    }

    pub(super) fn repair_kernel(&mut self, ui: &mut Ui, id: &str, origin: Id) {
        self.kernels.repair_origin = Some(origin);
        self.kernel_action(ui, Kernel::Repair { id: id.into() });
        ui.focus_visibly(Id::of(("kernel-cancel", id)));
    }

    pub(super) fn kernel_row(
        &mut self,
        ui: &mut Ui,
        mut row: Rect,
        width: f32,
        vm: &Vm,
        card: &Card,
    ) {
        let t = ui.theme;
        let style = ui.style().with_size(13.);
        let mut title = row.cut_left(width);
        ui.p.icon(
            Icon::Kernel.id(),
            title.cut_left(24.).with_w(16.).center_v(16.),
            t.muted,
        );
        ui.caption(title, self.words.t("kernels.name"), style, t.muted);
        row.cut_left(11.);
        let mono = style.mono();
        let span = ui.text(&card.version, mono).width.ceil() + 1.;
        ui.caption(row.cut_left(span), &card.version, mono, t.ink);
        row.cut_left(9.);
        if let Some(text) = &card.update {
            let id = Id::of("kernel-offer");
            let style = style.with_size(12.).weight(500);
            let width = (ui.text(text, style).width.ceil() + 30.).min(row.w);
            let mut at = row.with_w(width).center_v(row.h.min(25.));
            let clicked = sidebar::hit(ui, id, at, text);
            ui.p.rounded(
                at,
                6.,
                if ui.hovered(id) {
                    t.accent_soft
                } else {
                    t.gray_soft
                },
            );
            at.cut_left(9.);
            ui.p.rounded(at.cut_left(12.).with_w(6.).center_v(6.), 3., t.amber);
            ui.caption(at, text, style, t.ink);
            if clicked {
                self.kernel_action(ui, Kernel::Offer { id: vm.id.clone() });
                if vm.state == VmState::Running {
                    ui.focus_visibly(Id::of("kernel-cancel"));
                }
            }
        } else if let Some(text) = &card.pending {
            ui.caption(row, &format!("→ {text}"), style.with_size(12.), t.ink2);
        } else if card.updated {
            ui.caption(
                row,
                &format!("✓ {}", self.words.t("kernels.updated")),
                style,
                rgb(0x71d39f),
            );
        }
    }

    pub(super) fn kernel_foot(&mut self, ui: &mut Ui, r: Rect, foot: &Foot, scope: Option<&str>) {
        let control = |key: &str| match scope {
            Some(id) => Id::of((key, id)),
            None => Id::of(key),
        };
        let t = ui.theme;
        let w = self.words;
        let token = foot.token;
        let mut line = r;
        if let Some(meter) = &foot.meter {
            if foot.cancel {
                let label = w.t("word.cancel");
                let width = look::button_width(ui, label);
                if look::button(
                    ui,
                    control("kernel-cancel"),
                    line.cut_right(width).center_v(30.),
                    label,
                    Kind::Quiet,
                    true,
                ) {
                    self.kernel_action(ui, Kernel::Cancel { token });
                }
                line.cut_right(10.);
            }
            let body = line.center_v(36.);
            let style = ui.style().with_size(12.);
            ui.caption(body.with_h(25.), &meter.text, style, t.ink2);
            meter::bar(ui, body, meter.fraction, meter.working);
            return;
        }
        let layout = foot_layout(ui, w, r.w, foot);
        if layout.stack {
            line = line.cut_bottom(30.);
        }
        let mut button = |ui: &mut Ui, id, label: &str, kind| {
            let width = look::button_width(ui, label);
            let hit = look::button(
                ui,
                control(id),
                line.cut_right(width).center_v(30.),
                label,
                kind,
                true,
            );
            line.cut_right(6.);
            hit
        };
        if let Some(label) = foot.accept {
            let after = match self.nav.page() {
                crate::nav::Page::Containers(tab) => {
                    Id::of(("guest-tab", crate::session::inside::What::Podbag(*tab)))
                }
                crate::nav::Page::Manage(_) => Id::of("kernel-all"),
                _ => Id::of("terminal"),
            };
            if button(
                ui,
                "kernel-accept",
                label,
                if foot.deleting {
                    Kind::Danger
                } else {
                    Kind::Strong
                },
            ) {
                self.kernel_action(
                    ui,
                    Kernel::Accept {
                        token,
                        restart: true,
                    },
                );
                ui.focus_visibly(after);
            }
            if foot.later && button(ui, "kernel-later", w.t("kernels.later"), Kind::Soft) {
                self.kernel_action(
                    ui,
                    Kernel::Accept {
                        token,
                        restart: false,
                    },
                );
                ui.focus_visibly(after);
            }
            if button(ui, "kernel-cancel", w.t("word.cancel"), Kind::Quiet) {
                self.kernel_action(ui, Kernel::Cancel { token });
                if foot.later {
                    ui.focus_visibly(if scope.is_some() {
                        self.kernels.repair_origin.take().unwrap_or(after)
                    } else {
                        Id::of("kernel-offer")
                    });
                }
            }
        } else {
            if button(ui, "kernel-close", w.t("word.close"), Kind::Quiet) {
                self.kernel_action(
                    ui,
                    Kernel::Dismiss {
                        id: foot.log.clone().unwrap_or_default(),
                    },
                );
            }
            if let Some(id) = &foot.log
                && button(ui, "kernel-why", w.t("kernels.why"), Kind::Soft)
            {
                self.open_console(ui, id, true);
            }
        }
        let y = r.y
            + if layout.stack {
                0.
            } else {
                ((r.h - layout.text) / 2.).max(0.)
            };
        let style = ui.style().with_size(12.5).line_height(18.);
        let height = ui.paragraph(
            r.x,
            y,
            layout.width,
            &foot.title,
            style,
            if foot.error { t.red } else { t.ink },
        );
        if !foot.detail.is_empty() {
            ui.paragraph(
                r.x,
                y + height,
                layout.width,
                &foot.detail,
                style.with_size(12.),
                t.muted,
            );
        }
    }
}

struct FootLayout {
    text: f32,
    stack: bool,
    width: f32,
}

fn foot_layout(ui: &mut Ui, w: Words, width: f32, foot: &Foot) -> FootLayout {
    let buttons = [
        foot.accept,
        foot.later.then(|| w.t("kernels.later")),
        foot.log.as_ref().map(|_| w.t("kernels.why")),
        Some(w.t(if foot.cancel {
            "word.cancel"
        } else {
            "word.close"
        })),
    ]
    .into_iter()
    .flatten()
    .map(|s| look::button_width(ui, s) + 6.)
    .sum::<f32>();
    let stack = width - buttons < 290.;
    let width = if stack { width } else { width - buttons - 6. };
    let style = ui.style().with_size(12.5).line_height(18.);
    let mut text = ui.p.layout_wrapped(&foot.title, style, width).height;
    if !foot.detail.is_empty() {
        text +=
            ui.p.layout_wrapped(&foot.detail, style.with_size(12.), width)
                .height;
    }
    FootLayout { text, stack, width }
}

pub(super) fn height(ui: &mut Ui, w: Words, width: f32, foot: &Foot) -> f32 {
    if foot.meter.is_some() {
        return 38.;
    }
    let layout = foot_layout(ui, w, width, foot);
    layout.text.max(30.) + if layout.stack { 36. } else { 0. }
}

pub(super) fn footer(ui: &mut Ui, w: Words, width: f32, foot: Option<&Foot>) -> f32 {
    let Some(foot) = foot else { return PROMPT };
    let h = height(ui, w, width - 28., foot) + 16.;
    if foot.blocking() {
        h.max(PROMPT)
    } else {
        h + PROMPT
    }
}

#[derive(Default)]
pub(super) struct Page {
    repair_origin: Option<Id>,
    pub film: Option<scene::Card>,
    scroll: ScrollState,
}

impl Desktop {
    pub(super) fn kernel_page(&mut self, ui: &mut Ui, mut area: Rect) {
        let w = self.words;
        let data = self.session.kernel_page();
        let mut head = column(area.cut_top(TABS));
        if head.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            head.cut_right(CAPTION * 3.);
        }
        if data.auto.is_some() && !data.rows.is_empty() {
            let label = w.t(if data.current {
                "kernels.current"
            } else {
                "kernels.all"
            });
            let width = look::button_width(ui, label);
            if look::button(
                ui,
                Id::of("kernel-all"),
                head.cut_right(width).center_v(30.),
                label,
                Kind::Strong,
                data.can_update,
            ) {
                self.kernel_action(ui, Kernel::Group { version: None });
            }
            head.cut_right(8.);
        }
        if self.kernels.film.is_none()
            && let Some(film) = crate::scene::Scene::new("kernel")
        {
            self.kernels.film = Some(scene::Card::new(film, None, &self.preferences));
        }
        if let Some(card) = &mut self.kernels.film {
            card.title_button(ui, &mut head, w);
        }
        ui.caption(
            head,
            w.t("kernels.title"),
            ui.style().with_size(14.).weight(600),
            ui.theme.ink,
        );
        let mut scroll = std::mem::take(&mut self.kernels.scroll);
        scroll_view(ui, Id::of("kernel-list"), area, &mut scroll, |ui, area| {
            let mut at = column(area);
            let visible = !self.hidden && !self.quitting && self.dialog.is_none();
            at.y += scene::card(ui, at, w, &mut self.kernels.film, visible);
            if let Some(card) = &mut self.kernels.film {
                let fold = card.take_fold();
                if let Some(key) = card.take_seen() {
                    self.save(menu::Preference::Watched(key));
                }
                if let Some((key, folded)) = fold {
                    self.save(menu::Preference::Fold(key, folded));
                }
            }
            let t = ui.theme;
            let style = ui.style().with_size(12.5).line_height(18.);
            if let Some(foot) = &data.foot {
                let h = height(ui, w, at.w, foot);
                self.kernel_foot(ui, at.with_h(h), foot, None);
                at.y += h + 10.;
            } else {
                at.y += look::paragraph(
                    ui,
                    (at.x, at.y + 4.),
                    at.w,
                    w.t("kernels.about"),
                    style,
                    t.muted,
                ) + 14.;
            }
            if let Some(text) = data.notice {
                at.y += look::paragraph(ui, (at.x, at.y), at.w, text, style, t.amber) + 10.;
            }
            let action = look::button_width(ui, w.t("ai.update")).max(76.);
            let badge = ui.text(w.t("kernels.newest"), style).width.ceil().max(42.) + 8.;
            let version = data
                .rows
                .iter()
                .filter(|r| !r.distribution)
                .map(|r| ui.text(&r.version, style.weight(600)).width.ceil() + 10.)
                .fold(72., f32::max);
            for row in &data.rows {
                let mut line = at.with_h(48.);
                ui.p.fill(line.with_h(1.), t.line);
                let narrow = at.w < version + badge + action + 250.;
                let mut title = line.cut_left(if narrow {
                    version.max(badge)
                } else {
                    version + badge
                });
                let menu = line.cut_right(38.).center(30., 30.);
                let button = line.cut_right(action).center_v(28.);
                let size = line
                    .cut_right(if narrow { 67. } else { 83. })
                    .inset(0., 0., 10., 0.);
                if row.distribution {
                    let h =
                        ui.p.layout_wrapped(&row.version, style, title.w - 5.)
                            .height;
                    line.h = line.h.max(h + 12.);
                    ui.paragraph(
                        title.x,
                        title.y + (line.h - h) * 0.5,
                        title.w - 5.,
                        &row.version,
                        style,
                        t.ink,
                    );
                } else {
                    ui.caption(
                        if narrow && row.newest {
                            title.cut_top(24.)
                        } else if narrow {
                            title
                        } else {
                            title.cut_left(version)
                        },
                        &row.version,
                        style.weight(600),
                        t.ink,
                    );
                    if row.newest {
                        ui.caption(
                            title,
                            w.t("kernels.newest"),
                            style,
                            if self.dark(ui) {
                                rgb(0x71d39f)
                            } else {
                                rgb(0x147442)
                            },
                        );
                    }
                    let span = ui.text(&row.size, style).width.ceil() + 1.;
                    ui.caption(
                        size.inset((size.w - span).max(0.), 0., 0., 0.),
                        &row.size,
                        style,
                        t.muted,
                    );
                }
                let id = Id::of(("kernel", &row.version));
                if row.update
                    && look::button(
                        ui,
                        id.with("update"),
                        button,
                        w.t("ai.update"),
                        Kind::Soft,
                        true,
                    )
                {
                    self.kernel_action(
                        ui,
                        Kernel::Group {
                            version: Some(row.version.clone()),
                        },
                    );
                }
                if data.auto.is_some() && !row.distribution {
                    let delete = id.with("delete");
                    let label = w.fill("word.more_for", &[("item", &row.version)]);
                    if look::menu(
                        ui,
                        id.with("more"),
                        menu,
                        (Icon::More, &label),
                        &[Entry::new(delete, w.t("word.delete"), row.remove)],
                        self.appearance,
                        &mut self.menu,
                    ) == Some(delete)
                    {
                        self.kernel_action(
                            ui,
                            Kernel::Remove {
                                version: Some(row.version.clone()),
                            },
                        );
                    }
                }
                let mut x = line.x;
                if !row.status.is_empty() {
                    let h = ui.p.layout_wrapped(row.status, style, line.w - 4.).height;
                    line.h = line.h.max(h + 12.);
                    ui.paragraph(
                        line.x,
                        line.y + (line.h - h) * 0.5,
                        line.w - 4.,
                        row.status,
                        style,
                        t.muted,
                    );
                }
                for user in &row.users {
                    let name = if user.next {
                        format!("→ {}", user.name)
                    } else {
                        user.name.clone()
                    };
                    let width = ui.text(&name, style).width.ceil() + 24.;
                    if x > line.x && x + width > line.right() {
                        x = line.x;
                        line.y += 25.;
                    }
                    if let Some(vm) = self.session.vm(&user.id) {
                        let icon = Rect::new(x, line.y, 16., line.h).center_v(16.);
                        meter::logo(ui, icon, &Distro::of(&vm.template), self.dark(ui), 1.);
                    }
                    let rect = Rect::new(x + 22., line.y, (line.right() - x - 22.).max(1.), line.h);
                    let text = cut(ui, &name, rect.w, style);
                    ui.caption(rect, &text, style, t.ink);
                    if text != name {
                        let key = id.with(&user.id);
                        ui.p.hitbox(rect, key, CursorIcon::Default);
                        ui.tooltip(key, rect, &name);
                    }
                    x += width + 12.;
                }
                at.y = line.bottom();
            }
            if let Some(mut on) = data.auto {
                let mut line = at.with_h(50.);
                ui.p.fill(line.with_h(1.), t.line);
                let toggle = line.cut_right(36.);
                let h =
                    ui.p.layout_wrapped(w.t("kernels.auto"), style, line.w - 8.)
                        .height;
                line.h = line.h.max(h + 12.);
                ui.paragraph(
                    line.x,
                    line.y + (line.h - h) * 0.5,
                    line.w - 8.,
                    w.t("kernels.auto"),
                    style,
                    t.ink,
                );
                let id = Id::of("kernel-auto");
                ui.tooltip(id, toggle, w.t("kernels.auto"));
                if grid::switch(ui, id, toggle, &mut on, data.editable) {
                    self.kernel_action(ui, Kernel::Auto { on });
                }
                at.y += line.h;
            }
            if !data.rows.is_empty() {
                let mut line = at.with_h(46.);
                ui.p.fill(line.with_h(1.), t.line);
                ui.caption(line, &data.used, style, t.muted);
                if let Some(label) = &data.clean
                    && data.auto.is_some()
                {
                    let width = ui.text(label, style).width.ceil() + 1.;
                    let at = line.cut_right(width);
                    let id = Id::of("kernel-clean");
                    ui.caption(
                        at,
                        label,
                        style,
                        if data.editable { t.ink } else { t.muted },
                    );
                    ui.p.fill(Rect::new(at.x, at.y + 32., width, 1.), t.line);
                    if data.editable && sidebar::hit(ui, id, at, label) {
                        self.kernel_action(ui, Kernel::Remove { version: None });
                    }
                }
                at.y += 46.;
            }
            at.y - area.y + 10. + self.foot
        });
        self.kernels.scroll = scroll;
    }
}
