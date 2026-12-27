//! The open windows above the picture, and the installed apps the screen can open.
use super::*;
use crate::app::chips::{self, Chip, Picked, paint_mark};
use crate::look::{Mark, MenuState};
use podbag_ui::Image;

const TILE: (f32, f32) = (84., 74.);

fn across(width: f32) -> usize {
    (((width + 4.) / (TILE.0 + 4.)).floor() as usize).max(1)
}

/// The room that the tiles of `count` apps want in a sheet `width` wide.
pub(super) fn tiles_height(width: f32, count: usize) -> f32 {
    let rows = count.min(8).div_ceil(across(width));
    rows as f32 * (TILE.1 + 4.) - 4. + if count > 8 { 40. } else { 0. }
}

/// An installed app with the icon that the window already decoded.
pub(in crate::app) struct App<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub icon: Option<Image>,
}

impl App<'_> {
    /// Sway names a window by its app id, which is usually the desktop file's name.
    fn owns(&self, window: &screen::WindowRow) -> bool {
        let app = window.app.as_str();
        !app.is_empty()
            && (self.id.eq_ignore_ascii_case(app)
                || self
                    .id
                    .rsplit('.')
                    .next()
                    .is_some_and(|last| last.eq_ignore_ascii_case(app)))
    }

    fn mark(&self) -> Mark {
        self.icon.map_or(Mark::Icon(Icon::Win), Mark::Image)
    }
}

impl Screen {
    /// One chip per window. Only a person who may use the screen can switch or close.
    pub(super) fn strip(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        (row, list): (Rect, &[screen::WindowRow]),
        apps: &[App],
        free: bool,
        w: Words,
    ) {
        let chips: Vec<_> = list
            .iter()
            .map(|window| {
                let app = apps.iter().find(|a| a.owns(window));
                let name = match app {
                    _ if !window.title.is_empty() => window.title.as_str(),
                    Some(app) => app.name,
                    None => window.app.as_str(),
                };
                Chip {
                    key: window.id,
                    name,
                    mark: app.map_or(Mark::Icon(Icon::Win), App::mark),
                    chosen: window.focused,
                    close: w.fill("ai.screen.close_window", &[("name", name)]),
                }
            })
            .collect();
        let id = frame_id(&self.vm).with("windows");
        match chips::chips(ui, (id, row), &chips, &mut self.strip, free).0 {
            Some(Picked::Show(window)) => screens.show_window(&self.vm, window),
            Some(Picked::Close(window)) => screens.close_window(&self.vm, window),
            None => (),
        }
    }

    /// The installed apps in the menu of `id`, which the button at `at` opens.
    pub(super) fn app_menu(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        (id, at): (Id, Rect),
        apps: &[App],
        dark: bool,
    ) {
        let entries: Vec<_> = apps
            .iter()
            .map(|app| Entry {
                mark: Some(app.mark()),
                ..Entry::new(id.with(app.id), app.name, true)
            })
            .collect();
        if let Some(chosen) = look::popup(ui, id, at, &entries, Some(dark), &mut self.menu)
            && let Some(app) = apps.iter().find(|app| id.with(app.id) == chosen)
        {
            self.problem = None;
            screens.open_app(&self.vm, app.id, app.name);
            ui.repaint();
        }
    }

    /// A button that opens the app menu below it.
    pub(super) fn apps_button(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        (id, at): (Id, Rect),
        (apps, enabled): (&[App], bool),
        (w, dark): (Words, bool),
    ) {
        if look::button(ui, id, at, w.t("ai.screen.open_app"), Kind::Soft, enabled) {
            let open = ui.popup_open(id);
            self.menu = MenuState::default();
            ui.open_popup((!open).then_some(id));
        }
        self.app_menu(ui, screens, (id, at), apps, dark);
    }

    /// Up to eight apps in centred rows, the rest behind a button. Returns the height used.
    pub(super) fn tiles(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        area: Rect,
        apps: &[App],
        (w, dark): (Words, bool),
    ) -> f32 {
        let t = ui.theme;
        let id = frame_id(&self.vm);
        let label = w.t("ai.screen.open_app");
        let more = look::button_width(ui, label);
        let across = across(area.w);
        let rows = ((area.h + 4.) / (TILE.1 + 4.)).floor() as usize;
        let mut shown = apps.len().min(8).min(across * rows);
        // The button for the rest needs its own line.
        if shown < apps.len() && area.h < (shown.div_ceil(across) as f32) * (TILE.1 + 4.) + 34. {
            shown = shown.saturating_sub(across);
        }
        let style = ui.style().with_size(12.);
        let mut y = area.y;
        for line in apps[..shown].chunks(across) {
            let width = line.len() as f32 * (TILE.0 + 4.) - 4.;
            let mut x = area.x + (area.w - width) / 2.;
            for app in line {
                let tile = Rect::new(x, y, TILE.0, TILE.1);
                x += TILE.0 + 4.;
                let key = id.with(("tile", app.id));
                if ui.hovered(key) {
                    ui.p.rounded(tile, 9., t.hover);
                }
                paint_mark(
                    ui,
                    app.mark(),
                    tile.with_h(46.).center(28., 28.).translate(0., 4.),
                );
                let name = cut(ui, app.name, TILE.0 - 10., style);
                let at = Rect::new(tile.x, tile.y + 48., tile.w, 18.);
                sheet::centered(ui, at, &name, style, t.ink);
                ui.p.hitbox(tile, key, CursorIcon::Pointer);
                ui.focusable(key, FocusKind::Activate, tile, 9.);
                ui.tooltip(key, tile, &look::isolate(app.name));
                if ui.clicked(key) {
                    self.problem = None;
                    screens.open_app(&self.vm, app.id, app.name);
                    ui.focus(None);
                    ui.repaint();
                }
            }
            y += TILE.1 + 4.;
        }
        if shown < apps.len() {
            let at = Rect::new(area.x + (area.w - more) / 2., y + 6., more, 28.);
            self.apps_button(
                ui,
                screens,
                (id.with("more-apps"), at),
                (apps, true),
                (w, dark),
            );
            y += 34.;
        }
        y - area.y
    }
}
