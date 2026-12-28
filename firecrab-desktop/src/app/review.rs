use super::*;
use crate::session::inside::{Key, Plan};
use podbag_ui::widgets::checkbox::checkbox;

pub(super) struct Review {
    pub key: Key,
    plan: Plan,
    scroll: ScrollState,
    removed: ScrollState,
    expanded: bool,
}

impl Review {
    pub(super) fn new(key: Key, plan: Plan) -> Self {
        Self {
            key,
            plan,
            scroll: ScrollState::default(),
            removed: ScrollState::default(),
            expanded: false,
        }
    }

    fn lines(&self, w: Words) -> Vec<String> {
        let mut lines = Vec::new();
        match &self.plan {
            Plan::Podbag(p) => {
                if !p.comes.is_empty() {
                    lines.push(w.t("containers.comes").into());
                    lines.extend(p.comes.iter().cloned());
                }
                if !p.kept.is_empty() {
                    let names = p
                        .kept
                        .iter()
                        .map(|v| v.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    lines.push(w.fill("guest.podbag_kept", &[("names", &names)]));
                    let rebuilt = p
                        .kept
                        .iter()
                        .filter_map(|v| v.rebuild.as_deref())
                        .collect::<Vec<_>>();
                    if !rebuilt.is_empty() {
                        lines.push(
                            w.fill("guest.podbag_rebuild", &[("names", &rebuilt.join(", "))]),
                        );
                    }
                }
                for row in &p.goes {
                    let name = if row.name.is_empty() {
                        &row.id
                    } else {
                        &row.name
                    };
                    let label = format!("{} {name}", row.kind.singular(w));
                    lines.push(match row.bytes {
                        Some(n) => format!("{label}    {}", inside::size(w, n)),
                        None => label,
                    });
                }
                if let Some(bytes) = p.bytes.filter(|n| *n > 0) {
                    lines.push(w.fill("containers.freed", &[("size", &inside::size(w, bytes))]));
                }
                if !p.goes.is_empty() {
                    lines.push(
                        w.t(if p.data {
                            "guest.loses_data"
                        } else {
                            "containers.keeps_data"
                        })
                        .into(),
                    );
                }
            }
            Plan::Apps(p) => {
                let c = &p.changes;
                for (label, rows) in [("apps.added", &c.packages), ("apps.removed", &c.goes)] {
                    if rows.is_empty() {
                        continue;
                    }
                    lines.push(w.t(label).into());
                    for package in rows {
                        let kind = if label == "apps.removed" {
                            p.removed_kind(w, package)
                        } else {
                            w.t("guest.package")
                        };
                        lines.push(format!("{kind} {}  {}", package.name, package.version));
                    }
                }
                if let Some(n) = c.download {
                    lines.push(w.fill("containers.download", &[("size", &inside::size(w, n))]));
                }
                if let Some(n) = c.disk.filter(|n| *n != 0) {
                    let key = if n < 0 {
                        "containers.freed"
                    } else {
                        "apps.space"
                    };
                    lines.push(w.fill(key, &[("size", &inside::size(w, n.unsigned_abs()))]));
                }
            }
        }
        lines
    }
}

impl Desktop {
    pub(super) fn review_dialog(&mut self, ui: &mut Ui, mut review: Box<Review>) -> Option<Dialog> {
        let question = self.session.inside.question(&review.key)?.clone();
        let w = self.words;
        let t = ui.theme;
        let mut data = None;
        let mut yes = false;
        let mut cancel = false;
        let key = &review.key;
        let caption = question.button(w, &review.plan);
        let install = question.install.as_ref();
        let blocked = install.is_some_and(|i| i.short.is_some());
        let mut lines = if install.is_some() {
            vec![]
        } else {
            review.lines(w)
        };
        if install.is_none()
            && !question.deleting()
            && !key.target().starts_with('@')
            && !lines.iter().any(|line| line == key.target())
        {
            lines.insert(0, key.target().into());
        }
        let vm = self.session.vm(&key.vm)?;
        let heading = question.heading(w);
        let id = Id::of(("review", key));
        let escape = dialog(ui, id, 486., |ui, r| {
            let mut head = r;
            let engine = matches!(&review.plan,Plan::Podbag(p) if p.setup.is_some());
            if engine
                && ui
                    .text(&heading, ui.style().with_size(15.).weight(600))
                    .width
                    + 38.
                    <= r.w
            {
                crate::icons::podbag(ui.p, head.cut_left(28.).with_h(28.), 1.);
                head.cut_left(10.);
            }
            let mut y = r.y + title(ui, head, &heading);
            if question.changed {
                let label = if matches!(review.plan, Plan::Apps(_)) {
                    "apps_changed"
                } else {
                    "guest.podbag_changed"
                };
                y += ui.paragraph(r.x, y, r.w, w.t(label), ui.style(), t.amber) + 8.;
            }
            if let Some(view) = install {
                let ink = if blocked { t.red } else { t.ink2 };
                for line in view.summary.lines() {
                    y += ui.paragraph(r.x, y, r.w, line, ui.style(), ink) + 8.;
                }
                if let Some(short) = &view.short {
                    y += ui.paragraph(r.x, y, r.w, short, ui.style(), ink) + 8.;
                }
                if !view.gone.is_empty() {
                    let items = std::iter::once(&view.removed).chain(&view.gone);
                    let space = ui.bounds().h - 230. - (y - r.y);
                    let limit = if review.expanded {
                        space / 2.
                    } else {
                        space - 38.
                    };
                    y = review_list(
                        ui,
                        id.with("removed"),
                        Rect::new(r.x, y, r.w, limit),
                        items,
                        &mut review.removed,
                        t.amber,
                    );
                }
                if !view.extra.is_empty() {
                    let arrow = if review.expanded { "▾" } else { "▸" };
                    let row = Rect::new(r.x, y, r.w, 30.);
                    let more = Id::of("install-extra");
                    ui.p.hitbox(row, more, CursorIcon::Pointer);
                    ui.focusable(more, FocusKind::Activate, row, 6.);
                    if ui.hovered(more) || ui.has_focus(more) {
                        ui.p.rounded(row, 6., t.hover);
                    }
                    ui.label(row, &format!("{arrow} {}", view.more), ui.style(), t.ink2);
                    if ui.clicked(more) {
                        review.expanded = !review.expanded;
                        review.scroll = ScrollState::default();
                        ui.repaint();
                    }
                    y += 38.;
                }
                if review.expanded {
                    lines.extend_from_slice(&view.extra);
                }
            } else if !matches!(&review.plan, Plan::Podbag(p) if p.setup.is_some()) {
                y += ui.paragraph(r.x, y, r.w, &vm.name, ui.style(), t.muted) + 8.;
            }
            if let Some(text) = question.message(w) {
                y += ui.paragraph(r.x, y, r.w, &text, ui.style(), t.ink2) + 8.;
            }
            if !lines.is_empty() {
                let limit = ui.bounds().h - 230. - (y - r.y);
                y = review_list(
                    ui,
                    id.with("items"),
                    Rect::new(r.x, y, r.w, limit),
                    &lines,
                    &mut review.scroll,
                    t.ink,
                );
            }
            if let Some(mut checked) = question.data {
                if checkbox(
                    ui,
                    id.with("data"),
                    Rect::new(r.x, y, r.w, 30.),
                    Some(&mut checked),
                    w.t("containers.also_data"),
                    true,
                ) {
                    data = Some(checked);
                }
                y += 36.;
            }
            let no = w.of(label::CANCEL);
            let widths = [&caption, no].map(|label| look::button_width(ui, label));
            let buttons = buttons_row(r.x, y + 6., r.w, &widths);
            let removing = matches!(&review.plan,Plan::Podbag(p) if !p.goes.is_empty())
                || matches!(&review.plan,Plan::Apps(p) if !p.changes.goes.is_empty());
            yes = look::button(
                ui,
                id.with("apply"),
                buttons[0],
                &caption,
                if removing { Kind::Danger } else { Kind::Strong },
                data.is_none() && !blocked,
            );
            cancel = look::button(ui, id.with("cancel"), buttons[1], no, Kind::Soft, true);
            if ui.p.focused().is_none() {
                ui.focus(Some(id.with("cancel")));
            }
            y + 38. - r.y
        });
        if escape || cancel {
            self.session.inside.stop(key);
        } else if let Some(checked) = data {
            self.session.inside.data(key, checked);
        } else if yes {
            if self.session.inside.go(key)
                && let Plan::Podbag(plan) = &review.plan
            {
                let names: Vec<_> = plan
                    .goes
                    .iter()
                    .filter(|row| row.kind == crate::guest::podbag::What::Containers)
                    .map(|row| row.name.clone())
                    .collect();
                if !names.is_empty() {
                    self.guest.deleting.insert(key.clone(), names);
                }
            }
        } else {
            return Some(Dialog::Review(review));
        }
        ui.focus(None);
        ui.repaint();
        None
    }
}

fn review_list<'a>(
    ui: &mut Ui,
    id: Id,
    at: Rect,
    lines: impl IntoIterator<Item = &'a String>,
    scroll: &mut ScrollState,
    ink: podbag_ui::Color,
) -> f32 {
    let layouts: Vec<_> = lines
        .into_iter()
        .map(|line| {
            ui.p.layout_wrapped(line, ui.style().line_height(19.), at.w - 28.)
        })
        .collect();
    let h = layouts.iter().map(|l| l.height + 5.).sum::<f32>() + 16.;
    let body = at.with_h(h.min(at.h.max(72.)));
    ui.p.rounded(body, 8., ui.theme.sunken);
    scroll_view(ui, id, body, scroll, |ui, at| {
        let mut top = at.y + 8.;
        for line in &layouts {
            ui.p.draw_text(line, at.x + 12., top, ink);
            top += line.height + 5.;
        }
        h
    });
    body.bottom() + 8.
}
