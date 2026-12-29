use super::*;
use crate::app::numbers::Fields;
use crate::service::{Allocation, Network, mode};
use crate::session::Session;
use podbag_ui::widgets::select::{Item, select};

pub(super) struct Editor {
    numbers: Fields,
    network: Network,
}

pub(super) enum Action {
    Retry,
    Run(Line),
}

fn row(ui: &mut Ui, at: &mut Rect, title: &str, height: f32) -> Rect {
    let mut line = at.with_h(height);
    at.y += height;
    ui.p.fill(line.with_h(1.), ui.theme.line);
    let width = if line.w < 540. { 92. } else { 120. };
    ui.label(
        line.cut_left(width).with_w(width - 10.),
        title,
        ui.style().with_size(13.),
        ui.theme.muted,
    );
    line
}

fn networking(
    ui: &mut Ui,
    at: &mut Rect,
    w: Words,
    data: &Allocation,
    net: &mut Network,
    enabled: bool,
) {
    if !data.modes.is_empty() {
        let mut line =
            row(ui, at, w.t("option.service resorce:--network.label"), 50.).center_v(30.);
        for key in &data.modes {
            let label = mode(key, w);
            let width = look::button_width(ui, label);
            let selected = key == &net.mode;
            if look::button(
                ui,
                Id::of(("resource-mode", key)),
                line.cut_left(width),
                label,
                if selected { Kind::Soft } else { Kind::Quiet },
                enabled,
            ) {
                net.mode.clone_from(key);
                if key == "bridged" && !data.devices.contains(&net.device) {
                    net.device = data.devices.first().cloned().unwrap_or_default();
                }
            }
        }
    }
    if net.mode == "bridged" && !data.devices.is_empty() {
        let line = row(ui, at, w.t("option.--interface.label"), 50.).center_v(32.);
        let items = data
            .devices
            .iter()
            .map(|v| Item::Option(v))
            .collect::<Vec<_>>();
        let i = data
            .devices
            .iter()
            .position(|v| v == &net.device)
            .unwrap_or(0);
        if let Some(j) = select(
            ui,
            Id::of("resource-device"),
            line.with_w(line.w.min(240.)),
            &items,
            i,
            enabled,
        ) {
            net.device.clone_from(&data.devices[j]);
        }
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    at: &mut Rect,
    session: &Session,
    form: &Form,
    slot: &mut Option<Editor>,
    show: &mut bool,
) -> Option<Action> {
    let w = session.words;
    let t = ui.theme;
    let path = &form.command.path;
    let style = ui.style().with_size(12.5);
    let Some(result) = &session.around().service else {
        for height in [62., 50., 50., 50.] {
            let line = row(ui, at, "", height);
            ui.p.rounded(
                line.with_w(if height > 60. { line.w.min(390.) } else { 120. })
                    .center_v(32.),
                8.,
                t.sunken,
            );
        }
        at.y += 54.;
        return None;
    };
    let Ok(data) = result else {
        let mut line = at.with_h(32.);
        at.y += 40.;
        let label = w.t("word.try_again");
        let width = look::button_width(ui, label);
        let retry = look::button(
            ui,
            Id::of("resources-retry"),
            line.cut_right(width),
            label,
            Kind::Soft,
            true,
        );
        line.cut_right(10.);
        ui.label(line, w.t("sizes.failed"), style, t.red);
        return retry.then_some(Action::Retry);
    };
    let busy = !session.commands.can_run(path) || data.applying;
    let editor = slot.get_or_insert_with(|| Editor {
        numbers: Fields::new(
            ["service-cpu", "service-ram", "service-disk"],
            data.values,
            data.rules,
            w,
        ),
        network: data.network.clone(),
    });
    let line = row(ui, at, w.t("sandbox.size"), 62.);
    editor
        .numbers
        .size(ui, Id::of("service-size"), line, data.rules, w, !busy);
    for (i, key) in crate::sizes::LABELS.iter().enumerate() {
        let r = row(ui, at, w.t(key), 50.);
        editor.numbers.0[i].show(ui, r, data.rules[i], w, None, !busy);
    }
    if data.shared {
        at.y += ui.paragraph(at.x, at.y, at.w, w.t("sizes.shared"), style, t.muted) + 8.;
    }
    networking(ui, at, w, data, &mut editor.network, !busy);
    let values = editor.numbers.values(data.rules, w);
    let save = data.line(form, values, &editor.network, false);
    let apply = data.line(form, values, &editor.network, true);
    let dirty = save.is_some();
    let count = session.running_count();
    let mut action = None;
    let mut bar = at.with_h(56.);
    ui.p.fill(bar.with_h(1.), t.line);
    at.y += 56.;
    let primary = Id::of("resources-apply");
    if busy {
        let progress = if data.applying {
            w.t("sizes.applying")
        } else {
            w.t("edit.saving")
        };
        ui.label(bar, progress, style, t.muted);
        ui.repaint_at(ui.now() + std::time::Duration::from_millis(800));
    } else {
        let first = w.t("sizes.save");
        let second = w.t(if data.pending && !dirty {
            "containers.restart"
        } else {
            "sizes.apply"
        });
        let aw = look::button_width(ui, first);
        let bw = look::button_width(ui, second);
        let note = data.note(w, dirty, count);
        let ink = if dirty && count > 0 { t.amber } else { t.muted };
        if save.is_some() && editor.numbers.enter(ui) {
            action = save.clone().map(Action::Run);
        }
        if bar.w - aw - bw < 290. {
            let mut info = bar.with_h(36.);
            info.y += 4.;
            if !note.is_empty() {
                ui.paragraph(info.x, info.y, info.w, &note, style, ink);
            }
            bar.y += 36.;
            at.y += 36.;
        } else {
            let left = bar.with_w(bar.w - aw - bw - 24.);
            if !note.is_empty() {
                let layout = ui.p.layout_wrapped(&note, style, left.w);
                ui.p.draw_text(&layout, left.x, left.center_v(layout.height).y, ink);
            }
        }
        for (id, label, width, line) in [
            (primary, second, bw, &apply),
            (Id::of("resources-save"), first, aw, &save),
        ] {
            let rect = bar.cut_right(width).center_v(30.);
            bar.cut_right(8.);
            if line.is_none() {
                ui.tooltip(
                    id,
                    rect,
                    w.t(if values.contains(&None) {
                        "sizes.invalid"
                    } else {
                        "sizes.unchanged"
                    }),
                );
            }
            if look::button(
                ui,
                id,
                rect,
                label,
                if id == primary {
                    Kind::Strong
                } else {
                    Kind::Soft
                },
                line.is_some(),
            ) {
                action = line.clone().map(Action::Run);
            }
        }
        if let Some(message) = data
            .error
            .clone()
            .or_else(|| session.resource_failure(path))
        {
            at.y += ui.paragraph(at.x, at.y, at.w, &message, style, t.red) + 8.;
        }
    }
    let title = w.t(if *show {
        "command.hide_line"
    } else {
        "command.show_line"
    });
    let width = look::button_width(ui, title);
    if look::button(
        ui,
        Id::of("command-line"),
        at.with_h(30.).with_w(width).translate(-12., 0.),
        title,
        Kind::Quiet,
        true,
    ) {
        *show = !*show;
    }
    at.y += 36.;
    if *show {
        let line = if busy {
            session.commands.run(path).map(|run| run.line.clone())
        } else if ui.hovered(primary) || ui.has_focus(primary) {
            apply
        } else {
            save.or(apply)
        };
        let text = line.unwrap_or_else(|| form.line()).shown();
        at.y += ui.paragraph(at.x, at.y, at.w, &text, style.mono(), t.ink2) + 10.;
    }
    action
}
