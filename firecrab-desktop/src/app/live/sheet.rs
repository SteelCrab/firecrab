use super::*;
use podbag_ui::{Color, TextLayout};

const FADE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct Sheet {
    pub open: bool,
    pub target: Option<screen::WindowTarget>,
    pending: Option<u32>,
    opening: bool,
    error: Option<Text>,
    field: Option<TextInput>,
    mark: usize,
    keys: bool,
    scroll: ScrollState,
    last: Option<screen::Windows>,
    fade: Option<Instant>,
    caption: Option<(TextLayout, Point)>,
}

impl Sheet {
    pub fn reset_picture(&mut self) {
        self.last = None;
        self.fade = None;
        self.caption = None;
    }
    pub fn shown(&self, windows: &screen::Windows) -> bool {
        self.open || (windows.count == 0 && !windows.opening)
    }

    pub fn dismiss(&mut self) {
        self.open = false;
        self.target = None;
        self.pending = None;
        self.field = None;
        self.error = None;
        self.mark = 0;
        self.keys = false;
        self.scroll.to_top();
    }

    pub fn settle(&mut self, windows: &screen::Windows, error: Option<Text>) {
        if let Some(before) = self.pending
            && !windows.opening
            && (self.opening || error.is_some() || windows.count != before)
        {
            self.pending = None;
            if let Some(key) = error {
                self.error = Some(key);
                self.open = windows.count > 0;
            } else if windows.count > 0 {
                self.dismiss();
            }
        }
        self.opening = windows.opening;
    }

    // STATE can precede the pixels of a newly opened window.
    pub fn visible(&mut self, windows: screen::Windows, changed: bool) -> screen::Windows {
        if windows.count == 0 {
            self.last = Some(windows.clone());
        } else if changed {
            self.last = None;
        } else if let Some(last) = &self.last {
            return last.clone();
        }
        windows
    }

    pub fn update(&mut self, id: Id, empty: bool, now: Instant, w: Words) -> bool {
        if empty {
            if self.field.is_some() {
                return false;
            }
            self.fade = None;
            self.field = Some(inside::input(id.with("empty-url"), w.t("ai.screen.find")));
            true
        } else {
            if self.caption.is_some() && self.fade.is_none() {
                if crate::settings::reduced_motion() {
                    self.caption = None;
                } else {
                    self.fade = Some(now);
                }
            }
            false
        }
    }

    fn caption(&mut self, ui: &mut Ui, area: Rect, text: &str, style: TextStyle) {
        let layout = ui.label(area, text, style, ui.theme.ink);
        let origin = Point::new(area.x, area.y + (area.h - layout.height) / 2.);
        self.caption = Some((layout, origin));
    }

    pub fn uncover(&mut self, ui: &mut Ui, area: Rect) {
        let Some(start) = self.fade else { return };
        let elapsed = ui.now().saturating_duration_since(start);
        if elapsed >= FADE {
            self.fade = None;
            self.caption = None;
            return;
        }
        let alpha = 1. - elapsed.as_secs_f32() / FADE.as_secs_f32();
        ui.on_layer(layer::POPUP, |ui| {
            ui.p.rounded(area, 8., ui.theme.page.with_alpha(alpha));
            if let Some((layout, origin)) = &self.caption {
                let ink = ui.theme.ink.with_alpha(alpha);
                ui.p.clip(area, |p| p.draw_text(layout, origin.x, origin.y, ink));
            }
        });
        ui.repaint_at(ui.now() + FRAME);
    }
}

impl Screen {
    pub(super) fn empty(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        area: Rect,
        (windows, apps): (&screen::Windows, &[strip::App]),
        w: Words,
    ) {
        let t = ui.theme;
        ui.p.bordered(area.expand(2.), 10., t.page, 1., t.line);
        let title = ui.style().with_size(16.).weight(600);
        let inside = area.pad(16., 0.);
        let label = w.t("ai.screen.empty");
        self.sheet.caption = None;
        if windows.opening && windows.count == 0 {
            let text = if let Some(host) = windows.host.as_deref() {
                let space = w.fill("ai.screen.opening", &[("host", "")]);
                let width = (inside.w - ui.text(&space, title).width - 30.).max(24.);
                let host = cut(ui, host, width, title);
                w.fill("ai.screen.opening", &[("host", &host)])
            } else {
                w.t("ai.screen.opening_any").to_owned()
            };
            let width = ui.text(&text, title).width.ceil() + 26.;
            let mut line = inside.center(width.min(inside.w), 28.);
            work::spinner(ui, line.cut_left(22.));
            self.sheet.caption(ui, line, &text, title);
            return;
        }
        let apps = if windows.list.is_some() { apps } else { &[] };
        let button = w.t("word.open");
        let width = look::button_width(ui, button);
        let help = w.t("ai.screen.empty_help");
        let style = ui.style().with_size(13.).line_height(18.);
        let detail = ui.p.layout_wrapped(help, style, inside.w);
        let narrow = ui.bounds().w <= 500. || inside.w < 320. + width + 8.;
        let top = if windows.count == 0 {
            24. + 5. + detail.height + 16.
        } else {
            0.
        };
        let line = if narrow { 68. } else { 30. };
        let cols = (((inside.w + 4.) / 88.).floor() as usize).max(1);
        let total = top
            + line
            + if apps.is_empty() {
                44.
            } else {
                18. + apps.len().div_ceil(cols) as f32 * 78.
            };
        let start = ((inside.h - total) / 2.).max(4.);
        let mut body = inside;
        body.cut_top(start);
        if windows.count == 0 {
            centered(ui, body.cut_top(24.), label, title, t.ink);
            body.cut_top(5.);
            let at = body.cut_top(detail.height).center_h(detail.width);
            ui.p.draw_text(&detail, at.x, at.y, t.muted);
            body.cut_top(16.);
        }
        let (input, at) = if narrow {
            let field = body.cut_top(30.);
            body.cut_top(8.);
            (
                field.center_h(field.w.min(320.)),
                body.cut_top(30.).center_h(width),
            )
        } else {
            let mut line = body.cut_top(30.).center_h(320. + width + 8.);
            (line.cut_left(320.), line.cut_right(width))
        };
        let sheet = &mut self.sheet;
        let Some(field) = &mut sheet.field else {
            return;
        };
        let submit = enter(ui, field.id);
        let rtl = w.lang.rtl();
        let arrow = if ui.key_for(field.id, NamedKey::ArrowDown)
            || ui.key_for(
                field.id,
                if rtl {
                    NamedKey::ArrowLeft
                } else {
                    NamedKey::ArrowRight
                },
            ) {
            1
        } else if ui.key_for(field.id, NamedKey::ArrowUp)
            || ui.key_for(
                field.id,
                if rtl {
                    NamedKey::ArrowRight
                } else {
                    NamedKey::ArrowLeft
                },
            )
        {
            -1
        } else {
            0
        };
        let changed = text_field(ui, field, input, None, !windows.opening);
        let typed = field.content();
        let choices = screen::choices(typed, apps.iter().map(|a| (a.id, a.name)));
        let count = choices.count();
        let has_url = usize::from(choices.address.is_some());
        let frame = frame_id(&self.vm);
        if changed {
            self.problem = None;
            sheet.error = None;
            sheet.scroll.to_top();
            sheet.keys = false;
        }
        if !sheet.keys || sheet.mark >= count {
            sheet.mark = choices.first();
        }
        if arrow != 0 && count > 0 {
            sheet.mark = (sheet.mark as isize + arrow).rem_euclid(count as isize) as usize;
            sheet.keys = true;
        }
        let choose = look::button(
            ui,
            frame.with("open"),
            at,
            button,
            Kind::Strong,
            !windows.opening,
        ) || submit;
        let mut pick = (choose && count > 0).then_some(sheet.mark);
        body.cut_top(8.);
        let problem = sheet
            .error
            .or_else(|| (count == 0 && !typed.is_empty()).then_some("ai.screen.no_match"));
        if let Some(key) = problem {
            let message = w.t(key);
            let layout = ui.p.layout_wrapped(message, style, body.w - 4.);
            let line = body.cut_top(layout.height + 6.).center_h(layout.width);
            ui.p.draw_text(&layout, line.x, line.y, t.muted);
        }
        let globe = if has_url > 0 { 34. } else { 0. };
        if arrow != 0 && count > 0 {
            let (y, h) = if sheet.mark < has_url {
                (0., 34.)
            } else {
                (globe + ((sheet.mark - has_url) / cols) as f32 * 78., 78.)
            };
            sheet.scroll.offset = sheet.scroll.offset.max(y + h - body.h).min(y);
        }
        scroll_view(
            ui,
            frame.with("tiles"),
            body,
            &mut sheet.scroll,
            |ui, mut grid| {
                let start = grid.y;
                grid.h = globe + choices.apps.len().div_ceil(cols) as f32 * 78.;
                if has_url > 0 {
                    let key = frame.with("globe");
                    let tile = grid.cut_top(globe).center_h(grid.w.min(410.)).center_v(30.);
                    if option(ui, key, tile, sheet.mark == 0, sheet.keys, !windows.opening) {
                        pick = Some(0);
                    }
                    let mut r = tile.pad(8., 0.);
                    let mark = r.cut_left(24.).center(16., 16.);
                    ui.p.icon(Icon::Globe.id(), mark, t.ink);
                    let name = w.fill("ai.screen.open_url", &[("address", typed)]);
                    let name = cut(ui, &name, r.w, style);
                    ui.label(r, &name, style, t.ink);
                    ui.tooltip(key, tile, typed);
                }
                for (y, row) in choices.apps.chunks(cols).enumerate() {
                    let mut r = grid.cut_top(78.).center_h(row.len() as f32 * 88.);
                    for (x, &index) in row.iter().enumerate() {
                        let app = &apps[index];
                        let n = has_url + y * cols + x;
                        let tile = if rtl {
                            r.cut_right(88.).cut_right(84.)
                        } else {
                            r.cut_left(88.).cut_left(84.)
                        }
                        .center_v(74.);
                        let key = frame.with(("tile", app.id));
                        if option(ui, key, tile, sheet.mark == n, sheet.keys, !windows.opening) {
                            pick = Some(n);
                        }
                        crate::app::chips::paint_mark(
                            ui,
                            app.mark(),
                            tile.with_h(46.).center(28., 28.).translate(0., 4.),
                        );
                        let font = ui.style().with_size(12.);
                        let title = cut(ui, app.name, tile.w - 10., font);
                        centered(ui, tile.translate(0., 48.).with_h(18.), &title, font, t.ink);
                        ui.tooltip(key, tile, &look::isolate(app.name));
                    }
                }
                grid.y - start
            },
        );
        if let Some(index) = pick.filter(|_| !windows.opening) {
            if index < has_url {
                screens.open(&self.vm, typed);
            } else if let Some(&i) = choices.apps.get(index - has_url) {
                screens.open_app(&self.vm, apps[i].id, apps[i].name);
            }
            self.problem = None;
            sheet.error = None;
            sheet.pending = Some(windows.count);
            sheet.open = false;
            ui.focus(None);
            ui.repaint();
        }
    }
}

fn option(ui: &mut Ui, key: Id, tile: Rect, marked: bool, keys: bool, enabled: bool) -> bool {
    if marked || ui.hovered(key) {
        ui.p.rounded(tile, 9., ui.theme.hover);
    }
    if marked && keys {
        ui.p.bordered(tile, 9., podbag_ui::Color::TRANSPARENT, 1., ui.theme.ink);
    }
    if !enabled {
        return false;
    }
    ui.p.hitbox(tile, key, CursorIcon::Pointer);
    ui.focusable(key, FocusKind::Activate, tile, 9.);
    ui.clicked(key)
}

pub(super) fn centered(ui: &mut Ui, area: Rect, text: &str, style: TextStyle, ink: Color) {
    let width = (ui.text(text, style).width.ceil() + 2.).min(area.w);
    ui.label(area.center_h(width), text, style, ink);
}
