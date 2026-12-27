use super::*;
use podbag_ui::{Color, TextLayout};

const FADE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct Sheet {
    field: Option<TextInput>,
    last: Option<screen::Windows>,
    fade: Option<Instant>,
    caption: Option<(TextLayout, Point)>,
}

impl Sheet {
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
            self.field = Some(inside::input(id.with("empty-url"), w.t("ai.screen.scheme")));
            true
        } else {
            if self.field.take().is_some() {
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
        control: &Control,
        (w, dark): (Words, bool),
    ) {
        let t = ui.theme;
        ui.p.bordered(area.expand(2.), 10., t.page, 1., t.line);
        let title = ui.style().with_size(16.).weight(600);
        let inside = area.pad(16., 0.);
        let label = w.t("ai.screen.empty");
        self.sheet.caption = None;
        if !windows.opening && (control.holder == Holder::Agent || control.follows || control.other)
        {
            let width = (ui.text(label, title).width.ceil() + 2.).min(inside.w);
            self.sheet.caption(ui, inside.center_h(width), label, title);
            return;
        }
        if windows.opening {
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
        let button = w.t("word.open");
        let width = look::button_width(ui, button);
        let help = w.t("ai.screen.empty_help");
        let style = ui.style().with_size(13.).line_height(18.);
        let detail = ui.p.layout_wrapped(help, style, inside.w);
        let narrow = inside.w < 320. + width + 8.;
        let height = 24. + 5. + detail.height + 16. + if narrow { 68. } else { 30. };
        let apps = if windows.list.is_some() { apps } else { &[] };
        let tiles = if apps.is_empty() {
            0.
        } else {
            strip::tiles_height(inside.w, apps.len()).min((inside.h - height - 32.).max(0.)) + 18.
        };
        let mut body = inside.center_v(height + tiles);
        centered(ui, body.cut_top(24.), label, title, t.ink);
        body.cut_top(5.);
        let at = body.cut_top(detail.height).center_h(detail.width);
        ui.p.draw_text(&detail, at.x, at.y, t.muted);
        body.cut_top(16.);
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
        let Some(field) = &mut self.sheet.field else {
            return;
        };
        let enter = enter(ui, field.id);
        text_field(ui, field, input, None, true);
        let id = frame_id(&self.vm);
        if look::button(ui, id.with("open"), at, button, Kind::Strong, true) || enter {
            if screen::address(field.content()).is_some() {
                screens.open(&self.vm, field.content());
                self.problem = None;
                ui.focus(None);
                ui.repaint();
            } else {
                self.error(ui, "screen.input_invalid");
            }
        }
        if tiles > 18. {
            body.cut_top(18.);
            self.tiles(ui, screens, body.with_h(tiles - 18.), apps, (w, dark));
        }
    }
}

pub(super) fn centered(ui: &mut Ui, area: Rect, text: &str, style: TextStyle, ink: Color) {
    let width = (ui.text(text, style).width.ceil() + 2.).min(area.w);
    ui.label(area.center_h(width), text, style, ink);
}
