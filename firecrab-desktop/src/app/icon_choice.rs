use super::*;
use crate::identity::{Art, Icons, Target};
use crate::settings::Store;

const TILE: f32 = 36.;
const GAP: f32 = 13.;
const COLUMNS: usize = 8;

#[derive(Default)]
pub(super) struct Picker(Option<Choice>);

struct Choice {
    id: Id,
    at: Option<Rect>,
    below_facts: Option<f32>,
    target: Target,
    tiles: Vec<Art>,
    line: usize,
    cursor: usize,
    scroll: f32,
    reveal: bool,
    error: Option<Text>,
}

impl Picker {
    pub(super) fn open(&mut self, ui: &mut Ui, icons: &Icons, id: Id, at: Rect, target: Target) {
        let (tiles, line) = target.tiles();
        let now = icons.get(&target);
        let cursor = tiles
            .iter()
            .position(|tile| *tile == now)
            .unwrap_or(tiles.len());
        self.0 = Some(Choice {
            id,
            at: Some(at),
            below_facts: None,
            target,
            tiles,
            line,
            cursor,
            scroll: 0.,
            reveal: true,
            error: None,
        });
        ui.open_popup(Some(id));
        ui.focus(Some(id));
    }

    pub(super) fn anchor(&mut self, id: Id, at: Rect) {
        if let Some(choice) = self.0.as_mut().filter(|c| c.id == id) {
            choice.at = Some(at);
        }
    }

    pub(super) fn clear_facts(&mut self, anchor: Id, facts: Rect) {
        if let Some(choice) = self.0.as_mut().filter(|c| c.id == anchor) {
            choice.below_facts = Some(facts.bottom());
        }
    }

    pub(super) fn button(
        &mut self,
        ui: &mut Ui,
        icons: &Icons,
        w: Words,
        anchor: (Id, Rect),
        target: Target,
        on: bool,
    ) {
        let (id, at) = anchor;
        let big = at.w > 40.;
        let hover = ui.hovered(id)
            || ui.has_focus(id)
            || ui.popup_open(id)
            || self.0.as_ref().is_some_and(|choice| choice.id == id);
        let t = ui.theme;
        if !big && hover {
            ui.p.rounded(at, 7., t.gray_soft);
        }
        let size = if target.default == Art::Line("globe") {
            22.
        } else {
            at.w
        };
        icons.get(&target).paint(
            ui,
            at.center(size, size),
            if !big && hover { t.gray_soft } else { t.page },
            on,
        );
        if big && hover {
            let pen = Rect::new(at.right() - 24., at.bottom() - 24., 26., 26.);
            ui.p.bordered(pen, 13., t.hover, 1., t.line);
            ui.p.icon(Icon::Pencil.id(), pen.center(15., 15.), t.ink);
        }
        if sidebar::hit(ui, id, at, w.t("icon.change")) {
            if ui.popup_open(id) {
                ui.open_popup(None);
            } else {
                self.open(ui, icons, id, at, target);
            }
        } else if let Some(choice) = self.0.as_mut().filter(|choice| choice.id == id)
            && ui.p.current_clip().intersect(&at).h >= at.h * 0.5
        {
            choice.at = Some(at);
        }
    }

    pub(super) fn paint(&mut self, ui: &mut Ui, w: Words, store: &mut Store) {
        let Some(choice) = self.0.as_mut() else {
            return;
        };
        let id = choice.id;
        if !ui.popup_open(id) {
            if ui.p.focused().is_none() || ui.has_focus(id) {
                ui.focus_visibly(id);
            }
            self.0 = None;
            return;
        }
        let Some(at) = choice.at.take() else {
            ui.open_popup(None);
            self.0 = None;
            return;
        };
        let now = store.icons().get(&choice.target);
        let Some(index) = choice.paint(ui, w, at, &now) else {
            return;
        };
        let art = if let Some(art) = choice.tiles.get(index) {
            art.clone()
        } else {
            let Some(path) = rfd::FileDialog::new()
                .set_title(w.t("icon.png"))
                .add_filter("PNG", &["png"])
                .pick_file()
            else {
                return;
            };
            match Art::file(&path) {
                Ok(art) => art,
                Err(error) => {
                    choice.error = Some(error);
                    ui.repaint();
                    return;
                }
            }
        };
        if store.set_icon(&choice.target, Some(art)).is_err() {
            choice.error = Some("settings.save_failed");
            ui.repaint();
            return;
        }
        ui.open_popup(None);
        ui.focus_visibly(id);
        self.0 = None;
    }
}

impl Choice {
    fn position(&self, index: usize) -> (usize, usize) {
        let pos = if index < self.line {
            index
        } else {
            COLUMNS + index - self.line
        };
        (pos % COLUMNS, pos / COLUMNS)
    }

    fn navigate(&mut self, ui: &mut Ui) {
        let (col, row) = self.position(self.cursor);
        let last = self.tiles.len();
        let next = if ui.key_for(self.id, NamedKey::ArrowRight) {
            self.cursor + 1
        } else if ui.key_for(self.id, NamedKey::ArrowLeft) {
            self.cursor.saturating_sub(1)
        } else if ui.key_for(self.id, NamedKey::ArrowDown) {
            if row == 0 {
                self.line + col
            } else {
                self.cursor + COLUMNS
            }
        } else if ui.key_for(self.id, NamedKey::ArrowUp) {
            match row {
                0 => self.cursor,
                1 => col.min(self.line - 1),
                _ => self.cursor - COLUMNS,
            }
        } else {
            return;
        };
        self.cursor = next.min(last);
        self.reveal = true;
    }

    fn paint(&mut self, ui: &mut Ui, w: Words, at: Rect, now: &Art) -> Option<usize> {
        self.navigate(ui);
        let t = ui.theme;
        let bounds = ui.bounds().pad(10., 10.);
        let tile = TILE.min((bounds.w - 16.) / COLUMNS as f32).max(1.);
        let content = (self.position(self.tiles.len()).1 + 1) as f32 * tile + GAP;
        let extra = if self.error.is_some() { 24. } else { 0. };
        let width = tile * COLUMNS as f32 + 16.;
        let height = (tile * 6. + GAP).min(content) + 16. + extra;
        let height = height.min(bounds.h);
        let x = at.x.clamp(bounds.x, (bounds.right() - width).max(bounds.x));
        // The sandbox facts extend beyond the centered logo. Keep their
        // last line clear whenever the full palette fits below them.
        let below = at.bottom() + 6.;
        let clear = self.below_facts.take().map_or(below, |edge| edge + 6.);
        let y = if clear + height <= bounds.bottom() {
            clear
        } else if below + height <= bounds.bottom() {
            below
        } else {
            (at.y - height - 6.).max(bounds.y)
        };
        let paper = Rect::new(x, y, width, height);
        let mut body = paper.pad(8., 8.);
        let error = body.cut_bottom(extra);
        let pane = self.id.with("icons");
        self.scroll -= ui.take_scroll(pane, tile);
        if self.reveal {
            let row = self.position(self.cursor).1;
            let top = tile * row as f32 + if row > 0 { GAP } else { 0. };
            self.scroll = self.scroll.min(top).max(top + tile - body.h);
            self.reveal = false;
        }
        self.scroll = self.scroll.clamp(0., (content - body.h).max(0.));
        let mut clicked = None;
        if ui.key_for(self.id, NamedKey::Enter) || ui.key_for(self.id, NamedKey::Space) {
            clicked = Some(self.cursor);
        }
        ui.on_layer(layer::POPUP, |ui| {
            ui.p.shadow(paper, 10., 14., t.shadow);
            ui.p.bordered(paper, 10., t.surface, 1., t.line);
            ui.p.hitbox(paper, pane, CursorIcon::Default);
            ui.p.scroll_region(body, pane);
            ui.popup_hitbox(pane);
            if let Some(key) = self.error {
                ui.label(error, w.t(key), ui.style().with_size(12.), t.red);
            }
            ui.clip(body, |ui| {
                let y = body.y - self.scroll;
                ui.p.fill(Rect::new(body.x, y + tile + 6., body.w, 1.), t.line);
                for i in 0..=self.tiles.len() {
                    let (col, row) = self.position(i);
                    let r = Rect::new(
                        body.x + col as f32 * tile,
                        y + row as f32 * tile + if row == 0 { 0. } else { GAP },
                        tile,
                        tile,
                    );
                    if r.intersect(&body).h <= 0. {
                        continue;
                    }
                    let id = self.id.with(("tile", i));
                    let art = self.tiles.get(i);
                    let selected = art.map_or(matches!(now, Art::Png(_)), |art| art == now);
                    let hot = ui.hovered(id) || i == self.cursor && ui.focus_visible();
                    let ground = if hot { t.hover } else { t.surface };
                    ui.p.bordered(r, 8., ground, if selected { 2. } else { 0. }, t.ink);
                    let name = if let Some(art) = art {
                        art.paint(ui, r.center(22., 22.), ground, true);
                        if i == 0 {
                            w.t("icon.default").to_owned()
                        } else {
                            art.name(w)
                        }
                    } else {
                        ui.p.icon(Icon::Plus.id(), r.center(16., 16.), t.ink2);
                        w.t("icon.png").to_owned()
                    };
                    ui.p.hitbox(r, id, CursorIcon::Pointer);
                    ui.popup_hitbox(id);
                    ui.tooltip(id, r, &name);
                    if ui.clicked(id) {
                        clicked = Some(i);
                    }
                }
            });
        });
        clicked
    }
}

impl Desktop {
    pub(super) fn sandbox_logo(&self, ui: &mut Ui, at: Rect, vm: &Vm) {
        self.hints
            .icons()
            .get(&Target::sandbox(vm))
            .paint(ui, at, ui.theme.page, lit(vm));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podbag_ui::KeyPress;
    use podbag_ui::testing::Harness;
    use podbag_ui::ui::UiView;

    struct Corner {
        store: Store,
        picker: Picker,
        words: Words,
        right: bool,
    }
    impl UiApp for Corner {
        type Message = ();
        fn theme(&self, dark: bool) -> Theme {
            look::window(dark)
        }
        fn message(&mut self, _: (), _: &mut Cx) {}
        fn ui(&mut self, ui: &mut Ui) {
            let bounds = ui.bounds();
            ui.p.fill(bounds, ui.theme.page);
            let x = if self.right {
                bounds.right() - 52.
            } else {
                24.
            };
            let y = bounds.bottom() - 74.;
            let at = Rect::new(x, y, 28., 28.);
            self.picker.button(
                ui,
                self.store.icons(),
                self.words,
                (Id::of("test-network"), at),
                Target::network("test"),
                true,
            );
            self.picker.paint(ui, self.words, &mut self.store);
        }
    }

    #[test]
    fn the_picker_fits_above_the_bottom_row_at_either_edge() {
        use crate::lang::Lang;
        for width in [1000, 735, 500] {
            for right in [false, true] {
                for dark in [false, true] {
                    for words in [Words::EN, Words::KO, Words { lang: Lang::Ar }] {
                        let app = Corner {
                            store: Store::sample(),
                            picker: Picker::default(),
                            words,
                            right,
                        };
                        let mut h = Harness::new(UiView::new(app), width as f32, 490.);
                        h.set_dark(dark);
                        let anchor = Id::of("test-network");
                        h.click_id(anchor);
                        let pane = h.hitbox(anchor.with("icons")).unwrap();
                        assert!(pane.x >= 10. && pane.right() <= width as f32 - 10.);
                        assert!(pane.y >= 10. && pane.bottom() <= h.hitbox(anchor).unwrap().y - 6.);
                        h.press_key(KeyPress::named(NamedKey::ArrowDown));
                        h.press_key(KeyPress::named(NamedKey::Enter));
                        assert!(h.view().app.store.icons().chosen("net:test").is_some());
                    }
                }
            }
        }
    }
}
