//! Columns shared by lists. Empty cells keep their space.

use podbag_ui::{Color, CursorIcon, FocusKind, Id, Rect, TextLayout, TextStyle, rgb, ui::Ui};

pub const ROW: f32 = 44.;
pub const HEAD: f32 = 32.;
pub const HEAD_GAP: f32 = 18.;
pub const PICTURE_ROW: f32 = 52.;
pub const PICTURE: f32 = 28.;
pub const FIRST: f32 = 44.;
pub const LAST: f32 = 40.;
pub const INSET: f32 = 24.;

#[derive(Clone, Copy)]
pub struct Row {
    pub icon: Rect,
    pub name: Rect,
    pub detail: Rect,
    pub state: Rect,
    pub button: Rect,
    pub end: Rect,
}

impl Row {
    /// Measure the widest action once for the entire list.
    pub fn new(mut line: Rect, action: f32) -> Self {
        let compact = line.w <= 560.;
        let state = (line.w * 0.2).clamp(110., 170.);
        let icon = line.cut_left(FIRST).with_w(PICTURE).center_v(PICTURE);
        let end = line
            .cut_right(LAST)
            .inset(LAST - PICTURE, 0., 0., 0.)
            .center_v(PICTURE);
        let button = line.cut_right(action.clamp(72., 104.)).center_v(30.);
        let state = line.cut_right(state.min((line.w - 90.).max(0.)));
        let detail = line.cut_right(if compact { 0. } else { (line.w * 0.4).floor() });
        Self {
            icon,
            name: line,
            detail,
            state,
            button,
            end,
        }
    }

    /// The address or program is essential. Stack it under the name if
    /// there is no room for a separate column.
    pub fn with_detail(mut self) -> Self {
        if self.detail.w == 0. {
            self.detail = self.name;
            self.name = self.detail.cut_top(self.name.h / 2.);
        }
        self
    }

    pub fn title(self) -> Rect {
        self.name.with_w(self.state.x - self.name.x)
    }
}

/// Single-line captions follow the left edge of the icon column. Arabic text
/// keeps its own reading direction inside the measured span.
pub trait Caption {
    fn caption(&mut self, at: Rect, text: &str, style: TextStyle, color: Color) -> TextLayout;
}

impl Caption for Ui<'_, '_> {
    fn caption(&mut self, at: Rect, text: &str, style: TextStyle, color: Color) -> TextLayout {
        let text = &super::isolate(text);
        let width = (self.text(text, style).width.ceil() + 1.).min(at.w);
        self.label(at.with_w(width), text, style, color)
    }
}

/// Keep the full area clickable around the smaller track.
pub fn switch(ui: &mut Ui, id: Id, area: Rect, on: &mut bool, enabled: bool) -> bool {
    switch_track(ui, area, *on, enabled, false);
    if !enabled {
        return false;
    }
    ui.p.hitbox(area, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, area.center(28., 16.), 8.);
    if ui.clicked(id) {
        *on = !*on;
        return true;
    }
    false
}

pub(crate) fn switch_track(ui: &mut Ui, area: Rect, on: bool, enabled: bool, moving: bool) {
    let track = area.center(28., 16.);
    let ink = if on || moving {
        rgb(0x2f9e5b)
    } else {
        ui.theme.muted.with_alpha(0.4)
    };
    ui.p.rounded(track, 8., if enabled { ink } else { ink.with_alpha(0.35) });
    let offset = if moving {
        8.
    } else if on {
        14.
    } else {
        2.
    };
    ui.p.rounded(
        track.inset(offset, 2., 0., 2.).with_w(12.),
        6.,
        rgb(0xffffff),
    );
}
