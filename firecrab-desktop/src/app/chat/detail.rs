use super::*;
use crate::ai::{Step, What};
use crate::guest::podbag::{Container, State};
use podbag_ui::widgets::logs::{LogView, log_height, log_view};

pub(super) struct Containers<'a> {
    pub vm: &'a str,
    pub rows: &'a [Container],
    pub icons: &'a crate::identity::Icons,
}

#[derive(Default)]
pub(super) struct Detail {
    files: ScrollState,
    output: LogView,
}

impl Detail {
    fn lines(step: &Step, w: Words, mono: Option<String>) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(mono) = mono {
            lines.extend(mono.split('\n').map(str::to_owned));
        }
        if let What::Container { name, .. } = &step.what {
            lines.push(view::detail(name));
        }
        if step.output.cut > 0 {
            lines.push(w.t("ai.cut").into());
        }
        lines.extend(step.output.text.lines().map(view::detail));
        lines
    }

    fn wraps(lines: &[String]) -> bool {
        lines.iter().all(|line| line.len() < 4096)
    }

    pub(super) fn height(ui: &mut Ui, width: f32, step: &Step, w: Words) -> f32 {
        match &step.what {
            What::Container { .. } => 120.,
            What::Files(files) => (files
                .iter()
                .map(|change| 32. + change.diff.text.lines().count() as f32 * 21.)
                .sum::<f32>()
                + 44.)
                .clamp(90., 260.),
            _ => {
                if step.output.text.lines().nth(11).is_some() {
                    return 260.;
                }
                let header =
                    if matches!(step.what, What::Command { .. }) || !step.output.text.is_empty() {
                        33.
                    } else {
                        0.
                    };
                let lines = Self::lines(step, w, view::line(step, w).mono);
                let height = log_height(ui, width - 12., &lines, Self::wraps(&lines));
                (header + 10. + height).clamp(100., 260.)
            }
        }
    }
    pub(super) fn paint(
        &mut self,
        ui: &mut Ui,
        mut area: Rect,
        step: &Step,
        containers: &Containers<'_>,
        w: Words,
        dark: bool,
    ) {
        let t = look::screen(dark);
        let edge = if step.state.active() {
            chat::coral(dark)
        } else {
            t.line
        };
        ui.p.bordered(area, 10., t.page, 1.6, edge);
        let line = view::line(step, w);
        if matches!(step.what, What::Command { .. }) || !step.output.text.is_empty() {
            let mut top = area.cut_top(32.).pad(8., 0.);
            let button = top.cut_right(26.).center_v(26.);
            if look::icon_button(
                ui,
                Id::of(("step-copy", &step.id)),
                button,
                Icon::Copy,
                w.t("word.copy"),
                false,
                true,
            ) {
                let mut text = match &step.what {
                    What::Command { line, .. } => line.clone(),
                    _ => String::new(),
                };
                if !text.is_empty() && !step.output.text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&step.output.text);
                ui.p.clipboard().write(text);
            }
            if let What::Command { folder, .. } = &step.what {
                let style = ui.style().mono().with_size(11.5);
                ui.label(top, &view::detail(folder), style, t.muted);
            } else {
                ui.label(top, &line.label, ui.style(), t.muted);
            }
            ui.p.fill(area.cut_top(1.), t.line);
        }
        let old = std::mem::replace(&mut ui.theme, t);
        ui.theme.surface = t.page;
        ui.theme.line = t.page;
        if let What::Container {
            kind: ai::ContainerKind::Container,
            name,
            ..
        } = &step.what
            && let Some(c) = containers
                .rows
                .iter()
                .find(|c| c.name == *name || c.id == *name)
        {
            let mut tile = area
                .pad(13., 6.)
                .center((area.w - 26.).min(350.), (area.h - 12.).min(92.));
            ui.p.bordered(tile, 8., t.sunken, 1., t.line);
            tile = tile.pad(10., 0.);
            let target = crate::identity::Target::container(containers.vm, &c.name, &c.image);
            containers.icons.get(&target).paint(
                ui,
                tile.cut_left(42.).center(30., 30.),
                t.sunken,
                c.state == State::Running,
            );
            tile.cut_left(6.);
            let mut first = tile.cut_top(tile.h * 0.5);
            let state = w.t(containers::state_key(c));
            let width = ui.text(state, ui.style()).width + 16.;
            let mut status = first.cut_right(width);
            let ink = if c.state == State::Running {
                t.green
            } else {
                t.muted
            };
            ui.p.rounded(status.cut_left(14.).center(6., 6.), 3., ink);
            ui.label(status, state, ui.style(), ink);
            ui.label(first, name, ui.style().weight(600), t.ink);
            if let Some(p) = c.ports.iter().flatten().next() {
                let port = format!(":{} → :{}", p.outside, p.inside);
                let style = ui.style().mono().with_size(11.5);
                let width = ui.text(&port, style).width + 3.;
                if tile.w - width > 104. {
                    ui.label(tile.cut_right(width), &port, style, t.muted);
                }
            }
            ui.label(tile, &c.image, ui.style().with_size(12.), t.muted);
        } else if let What::Files(files) = &step.what {
            scroll_view(
                ui,
                Id::of(("work-files", &step.id)),
                area,
                &mut self.files,
                |ui, mut r| {
                    let start = r.y;
                    let style = ui.style().mono().with_size(12.);
                    for change in files {
                        let file = view::file(change);
                        ui.label(
                            r.with_h(32.).pad(12., 0.),
                            &file.name,
                            style.weight(600),
                            t.ink,
                        );
                        r.y += 32.;
                        for (i, l) in file.lines.iter().enumerate() {
                            let mut row = r.with_h(21.).pad(3., 0.);
                            r.y += 21.;
                            if row.bottom() < area.y || row.y > area.bottom() {
                                continue;
                            }
                            let ink = match l.kind {
                                view::DiffKind::Added => t.green,
                                view::DiffKind::Removed => t.red,
                                _ => t.ink,
                            };
                            if ink != t.ink {
                                ui.p.fill(row, ink.with_alpha(0.12));
                            }
                            let number = l.new.or(l.old).map(|n| n.to_string()).unwrap_or_default();
                            ui.label(row.cut_left(46.).pad(9., 0.), &number, style, t.muted);
                            selectable_line(
                                ui,
                                Id::of((&step.id, &file.name, i)),
                                row,
                                &l.text,
                                style,
                                ink,
                            );
                        }
                        if file.cut {
                            ui.label(r.with_h(24.), w.t("ai.cut"), style, t.muted);
                            r.y += 24.;
                        }
                    }
                    r.y - start + 6.
                },
            );
        } else {
            let lines = Self::lines(step, w, line.mono);
            self.output.wrap = Self::wraps(&lines);
            self.output.update_output(lines, step.state.active());
            log_view(
                ui,
                Id::of(("work-log", &step.id)),
                area.pad(6., 5.),
                &mut self.output,
                "",
            );
        }
        ui.theme = old;
    }
}
