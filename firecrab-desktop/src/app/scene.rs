mod colour;
#[cfg(any(target_os = "macos", windows))]
pub(super) mod focus;
pub(crate) mod marks;
mod paint;
mod side;
mod visibility;

use crate::scene::{Player, Scene};
use crate::settings::Settings;
use crate::words::Words;
use colour::ink;
use paint::{Stage, fitted};
use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, Rect, TextStyle};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    List,
    Above,
    Side,
}

impl Layout {
    fn at(self, width: f32) -> Self {
        if width < 500. || self == Self::List && width < 520. {
            Self::List
        } else if width >= 880. || self == Self::Side && width >= 860. {
            Self::Side
        } else {
            Self::Above
        }
    }
}

pub struct Card {
    pub player: Player,
    other: Option<Scene>,
    pub reduced: bool,
    pub folded: bool,
    seen: bool,
    layout: Layout,
    fold_changed: bool,
}

impl Card {
    pub fn new(scene: Scene, other: Option<Scene>, settings: &Settings) -> Self {
        let key = scene.seen_key();
        let seen = settings.seen_films.contains(&key);
        let folded = settings.folded(&key);
        Self {
            player: Player::new(scene),
            other,
            folded,
            seen,
            layout: Layout::List,
            fold_changed: false,
            reduced: crate::settings::reduced_motion(),
        }
    }
    pub fn take_seen(&mut self) -> Option<String> {
        if !self.seen && self.player.watched() {
            self.seen = true;
            return Some(self.player.scene.seen_key());
        }
        None
    }
    pub fn leave(&mut self, settings: &Settings) {
        self.pause();
        if self.seen {
            self.folded = settings.folded(&self.player.scene.seen_key());
        }
    }
    pub fn pause(&mut self) {
        self.player.pause()
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        words: Words,
        dark: bool,
        visible: bool,
    ) -> f32 {
        let ai = self.player.scene.key.contains('/');
        let background = ink("sunken", dark, ai);
        self.layout = self.layout.at(area.w);
        if self.folded {
            self.pause();
            return 0.;
        }
        let inner = area.pad(12., 10.);
        let mut controls = inner.with_h(38.);
        let mut line = controls.inset(8., 0., 0., 0.);
        let mut list = Vec::new();
        let (stage, total) = match self.layout {
            Layout::List => {
                let mut height = 0.;
                for (i, (_, key)) in self.player.scene.steps.iter().enumerate() {
                    let text = format!("{}. {}", i + 1, words.t(key));
                    let layout = ui.p.layout_wrapped(
                        &text,
                        TextStyle::new(13.).line_height(19.),
                        inner.w.max(1.),
                    );
                    height += layout.height;
                    list.push(layout);
                }
                controls.y += height + 4.;
                (inner.with_h(height), height + 64.)
            }
            Layout::Above => {
                let split = inner.w <= 520. && self.other.is_some();
                if !split {
                    line.w -= 96. + self.tabs_width(ui, words);
                }
                line.w = line.w.max(1.);
                for (_, label) in &self.player.scene.steps {
                    let layout = ui.p.layout_wrapped(words.t(label), caption_style(), line.w);
                    line.h = line.h.max(layout.height + 8.);
                }
                let footer = 46. + line.h + if split { 38. } else { 0. };
                let height = (inner.w.min(600.) * 290. / 600.).min((374. - footer).max(0.));
                line.y += height + 4.;
                controls.y = line.y + if split { line.h } else { (line.h - 38.) * 0.5 };
                (
                    inner.center_h(height * 600. / 290.).with_h(height),
                    height + footer,
                )
            }
            Layout::Side => {
                controls.y += 275.5 - 33.;
                (inner.with_w(570.).with_h(275.5), 295.5)
            }
        };
        let clip = ui.p.current_clip().intersect(&stage);
        let shown = clip.w > 0. && clip.h > 0.;
        let now = ui.now();
        let compact = self.layout == Layout::List;
        if self
            .player
            .frame(now, shown && visible, self.reduced, compact)
        {
            ui.repaint_at(now + Duration::from_millis(16))
        }
        ui.p.rounded(area.with_h(total), 11., background);
        if compact {
            let mut y = inner.y;
            for layout in list {
                ui.p.draw_text(&layout, inner.x, y, ui.theme.ink);
                y += layout.height
            }
        } else if shown {
            let shapes = self.player.scene.at(self.player.time);
            Stage {
                area: stage,
                words,
                dark,
                ai,
            }
            .draw(ui, &shapes)
        }
        match self.layout {
            Layout::Side => {
                let column = inner.with_h(stage.h).inset(590., 0., 0., 0.);
                let mut top = column
                    .with_w(self.tabs_width(ui, words))
                    .with_h(38.)
                    .translate(0., -5.);
                self.tabs(ui, &mut top, words);
                self.side_steps(ui, column, words, dark);
                self.controls(ui, &mut controls, words);
            }
            Layout::Above => {
                self.caption(ui, line, words);
                self.controls(ui, &mut controls, words);
                self.tabs(ui, &mut controls, words);
                let row = Rect::new(inner.x + 8., area.y + total - 26., inner.w - 16., 14.);
                self.steps(ui, row, words, dark);
            }
            Layout::List => {
                self.controls(ui, &mut controls, words);
                self.tabs(ui, &mut controls, words);
            }
        }
        total
    }

    fn toggle_fold(&mut self, ui: &mut Ui) {
        self.folded = !self.folded;
        self.fold_changed = true;
        self.pause();
        ui.repaint();
    }

    /// A collapsed guide leaves only its play control in the page title.
    pub fn title_button(&mut self, ui: &mut Ui, head: &mut Rect, words: Words) {
        if !self.folded {
            return;
        }
        let label = if self.other.is_some() {
            "scene.card.both"
        } else {
            "scene.card.structure"
        };
        if crate::look::icon_button(
            ui,
            Id::of(("film-open", self.player.scene.key)),
            head.cut_right(36.).center(28., 28.),
            crate::icons::Icon::Play,
            words.t(label),
            false,
            true,
        ) {
            self.toggle_fold(ui);
        }
    }

    pub fn take_fold(&mut self) -> Option<(String, bool)> {
        std::mem::take(&mut self.fold_changed).then(|| (self.player.scene.seen_key(), self.folded))
    }

    fn controls(&mut self, ui: &mut Ui, controls: &mut Rect, words: Words) {
        let podbag = self.player.scene.key == "podbag";
        if control(ui, controls, podbag, "×", words.t("scene.card.fold"), false) {
            self.toggle_fold(ui);
        }
        if self.layout == Layout::List {
            return;
        }
        if control(
            ui,
            controls,
            podbag,
            "↻",
            words.t("scene.card.again"),
            false,
        ) {
            self.player.seek(0);
            ui.repaint();
        }
        if !self.reduced && !self.player.finished() {
            let held = self.player.held();
            let (symbol, key) = if held {
                ("▶", "scene.card.play")
            } else {
                ("Ⅱ", "scene.card.pause")
            };
            if control(ui, controls, podbag, symbol, words.t(key), false) {
                self.player.hold(!held);
                ui.repaint();
            }
        }
    }

    fn tabs_width(&self, ui: &mut Ui, words: Words) -> f32 {
        if self.other.is_none() {
            return 0.;
        }
        tab_width(ui, words.t("scene.card.structure"))
            + tab_width(ui, words.t("scene.card.usage"))
            + 8.
    }

    fn tabs(&mut self, ui: &mut Ui, controls: &mut Rect, words: Words) {
        if self.other.is_none() {
            return;
        }
        for (label, usage) in [("scene.card.usage", true), ("scene.card.structure", false)] {
            let title = words.t(label);
            let selected = self.player.scene.key.starts_with("use/") == usage;
            if control(ui, controls, false, title, title, selected)
                && !selected
                && let Some(next) = self.other.take()
            {
                let before = std::mem::replace(&mut self.player, Player::new(next));
                self.other = Some(before.scene);
                ui.repaint();
            }
        }
    }

    fn caption(&self, ui: &mut Ui, line: Rect, words: Words) {
        let scene = &self.player.scene;
        let caption = words.t(scene.steps[scene.step(self.player.time)].1);
        let title = ui.p.layout_wrapped(caption, caption_style(), line.w);
        ui.p.draw_text(
            &title,
            line.x,
            line.y + (line.h - title.height) / 2.,
            ui.theme.ink,
        );
        let id = Id::of(("film-caption", scene.key));
        ui.p.hitbox(line, id, CursorIcon::Default);
        ui.tooltip(id, line, caption);
    }

    fn steps(&mut self, ui: &mut Ui, row: Rect, words: Words, dark: bool) {
        let count = self.player.scene.steps.len();
        let stride = (row.w + 4.) / count as f32;
        let ai = self.player.scene.key.contains('/');
        for i in 0..count {
            let r = row.with_w(stride - 4.).translate(i as f32 * stride, 0.);
            let bar = r.pad(0., 5.5);
            let part = self.player.progress(i) as f32;
            ui.p.rounded(bar, 1.5, ink("edge", dark, ai));
            if part > 0. {
                ui.p.rounded(bar.with_w(bar.w * part), 1.5, ink("ink", dark, ai))
            }
            let id = Id::of(("film-step", self.player.scene.key, i));
            let name = words.fill("scene.card.step", &[("count", &(i + 1).to_string())]);
            let title = format!("{name} · {}", words.t(self.player.scene.steps[i].1));
            if button(ui, id, r, &title) {
                self.player.seek(i);
                ui.repaint()
            }
        }
    }
}

fn button(ui: &mut Ui, id: Id, r: Rect, title: &str) -> bool {
    ui.p.hitbox(r, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, r, 5.);
    ui.tooltip(id, r, title);
    ui.clicked(id)
}

fn caption_style() -> TextStyle {
    TextStyle::new(13.5).weight(500).line_height(19.)
}

fn tab_width(ui: &mut Ui, label: &str) -> f32 {
    ui.text(label, TextStyle::new(13.).weight(600)).width + 16.
}

fn control(
    ui: &mut Ui,
    line: &mut Rect,
    podbag: bool,
    label: &str,
    title: &str,
    active: bool,
) -> bool {
    let icon = label != title;
    let style = if icon {
        TextStyle::new(18.)
    } else {
        TextStyle::new(13.).weight(if active { 600 } else { 400 })
    };
    let width = if icon { 28. } else { tab_width(ui, label) };
    let r = line.cut_right(width).pad(0., 5.);
    line.cut_right(4.);
    let id = Id::of((
        if podbag {
            "podbag-control"
        } else {
            "film-control"
        },
        title,
    ));
    if active || ui.hovered(id) {
        ui.p.rounded(
            r,
            7.,
            if active {
                ui.theme.page
            } else {
                ui.theme.hover
            },
        )
    }
    let text = fitted(ui, label, style, r.w);
    ui.p.draw_text(
        &text,
        r.x + (r.w - text.width) / 2.,
        r.y + (r.h - text.height) / 2.,
        ui.theme.ink,
    );
    button(ui, id, r, title)
}

pub(super) fn title(
    ui: &mut Ui,
    head: &mut Rect,
    key: &str,
    words: Words,
    settings: &Settings,
    state: &mut Option<Card>,
) {
    if state.as_ref().is_none_or(|s| s.player.scene.key != key) {
        *state = Scene::ready(key).map(|scene| Card::new(scene, None, settings));
    }
    if let Some(card) = state {
        card.title_button(ui, head, words);
    }
}

pub(super) fn card(
    ui: &mut Ui,
    area: Rect,
    words: Words,
    state: &mut Option<Card>,
    visible: bool,
) -> f32 {
    let Some(film) = state else { return 0. };
    let dark = ui.theme.page == ink("page", true, false);
    let height = film.draw(ui, area, words, dark, visible);
    if height > 0. { height + 8. } else { 0. }
}

pub(super) fn news_frame(ui: &mut Ui, area: Rect, film: &crate::news::Film, time: f64, dark: bool) {
    Stage {
        area,
        words: film,
        dark,
        ai: false,
    }
    .draw(ui, &film.scene.at(time))
}

pub(crate) fn install() {
    paint::install()
}
