//! How the window looks: its colors, and the small controls that podbag-ui draws in another
//! style.
//!
//! Only two things have a color: the logo of what a sandbox runs, and what needs attention.
//! Everything else is ink on paper, so those two stand out.

pub mod grid;

use podbag_ui::ui::{Theme, Ui};
use podbag_ui::{
    Color, CursorIcon, FocusKind, Id, Image, NamedKey, Rect, TextStyle, layer, rgb, rgba,
};

use crate::icons::Icon;

/// The logo of a sandbox that is off, in the tabs.
pub fn faint(dark: bool) -> Color {
    rgb(if dark { 0x615f56 } else { 0xb7b4a9 })
}

pub fn window(dark: bool) -> Theme {
    if dark {
        Theme {
            page: rgb(0x1d1c19),
            surface: rgb(0x24231f),
            sunken: rgb(0x24231f),
            hover: rgb(0x302e28),
            gray_soft: rgb(0x302e28),
            line: rgb(0x312f29),
            ink: rgb(crate::images::ink(true)),
            ink2: rgb(0xbdbaaf),
            muted: rgb(0x98958a),
            accent: rgb(0xf1efe8),
            accent_ink: rgb(0x1d1c19),
            accent_text: rgb(0xf1efe8),
            accent_soft: rgb(0x38362f),
            amber: rgb(0xe6ab55),
            text_size: 13.,
            ..Theme::dark()
        }
    } else {
        Theme {
            page: rgb(0xffffff),
            surface: rgb(0xffffff),
            sunken: rgb(0xf5f4f0),
            hover: rgb(0xefeee9),
            gray_soft: rgb(0xefeee9),
            line: rgb(0xebeae5),
            ink: rgb(crate::images::ink(false)),
            ink2: rgb(0x5a5852),
            muted: rgb(0x6f6c62),
            accent: rgb(0x26251e),
            accent_ink: rgb(0xffffff),
            accent_text: rgb(0x26251e),
            accent_soft: rgb(0xe6e4dc),
            amber: rgb(0x935600),
            text_size: 13.,
            ..Theme::light()
        }
    }
}

/// For what lies above the window: menus, dialogs and their fields have an edge that shows.
pub fn raised(dark: bool) -> Theme {
    Theme {
        line: rgb(if dark { 0x45433b } else { 0xd3d1c8 }),
        ..window(dark)
    }
}

/// Labels on the terminal card of a sandbox that is off.
pub const OFF_LABEL: Color = rgb(0x929083);

/// For the part that looks like a terminal. It is dark in both.
pub fn screen(dark: bool) -> Theme {
    let light = |alpha| rgba(0xffffff, alpha);
    Theme {
        page: rgb(if dark { 0x11100d } else { 0x24231d }),
        hover: light(0.1),
        gray_soft: light(0.09),
        accent_soft: light(0.15),
        line: light(0.09),
        ink2: rgb(0xd9d6cb),
        muted: rgb(0xa19e92),
        accent_ink: rgb(0x24231d),
        ..window(true)
    }
}

/// How wide each tab is in `room`: as wide as it wants to be. If they do not fit, the widest
/// ones shrink to one common width, but not under `least`.
pub fn tab_widths(wanted: &[f32], room: f32, least: f32) -> Vec<f32> {
    let mut sorted = wanted.to_vec();
    sorted.sort_by(f32::total_cmp);
    let (mut rest, mut most) = (room, f32::INFINITY);
    for (done, width) in sorted.iter().enumerate() {
        let share = rest / (sorted.len() - done) as f32;
        if *width > share {
            most = share.max(least);
            break;
        }
        rest -= width;
    }
    wanted.iter().map(|width| width.min(most)).collect()
}

// ----- Texts -----

/// An RTL paragraph would be aligned to the whole wrapping area, even in a small toast.
pub(crate) fn isolate(text: &str) -> std::borrow::Cow<'_, str> {
    let arabic = |c: char| matches!(c, '\u{0600}'..='\u{06ff}' | '\u{0750}'..='\u{077f}' | '\u{08a0}'..='\u{08ff}');
    if !text.contains(arabic) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 6);
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if line.contains(arabic) && !line.starts_with('\u{2067}') {
            out.push('\u{2067}');
            if line.contains(" · ") && line.contains(|c: char| c.is_ascii_alphanumeric()) {
                for (i, part) in line.split(" · ").enumerate() {
                    if i > 0 {
                        out.push_str(" · ");
                    }
                    out.push('\u{2068}');
                    out.push_str(part);
                    out.push('\u{2069}');
                }
            } else {
                out.push_str(line);
            }
            out.push('\u{2069}');
        } else {
            out.push_str(line);
        }
    }
    out.into()
}

/// One line of text that stands on `baseline`. `Ui::label` centers each text by itself, so
/// two fonts next to each other (Hangul has its own) would stand at different heights.
pub fn line(
    ui: &mut Ui,
    (x, baseline): (f32, f32),
    width: f32,
    text: &str,
    style: TextStyle,
    color: Color,
) {
    let text = &isolate(text);
    let layout = ui.p.layout(text, style, Some(width));
    let top = baseline - layout.baseline;
    ui.label(Rect::new(x, top, width, layout.height), text, style, color);
}

/// Where `Ui::label` puts the baseline of `text` in `at`.
pub fn baseline(ui: &mut Ui, at: Rect, text: &str, style: TextStyle) -> f32 {
    let layout = ui.text(text, style);
    at.y + (at.h - layout.height) / 2. + layout.baseline
}

/// `Ui::paragraph` with line breaks only between words: Korean may break anywhere, but it
/// reads better this way. Returns the height.
pub fn paragraph(
    ui: &mut Ui,
    (x, y): (f32, f32),
    width: f32,
    text: &str,
    style: TextStyle,
    color: Color,
) -> f32 {
    let mut lines = String::with_capacity(text.len());
    let mut start = 0;
    for word in text.split(' ') {
        let before = lines.len();
        if before > start {
            lines.push(' ');
        }
        lines.push_str(word);
        if before > start && ui.text(&lines[start..], style).width > width {
            lines.replace_range(before..=before, "\n");
            start = before + 1;
        }
    }
    ui.paragraph(x, y, width, &isolate(&lines), style, color)
}

/// Keep the longest prefix that leaves room for an ellipsis.
pub fn cut_end(text: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if fits(text) {
        return text.to_owned();
    }
    let ends: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let n = ends.partition_point(|&i| fits(&format!("{}…", &text[..i])));
    if n == 0 {
        return String::new();
    }
    format!("{}…", &text[..ends[n - 1]])
}

/// As much of the end of `path` as fits: its last folders say which one it is.
pub fn path_end(path: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    let mut text = path.to_owned();
    for (cut, _) in path.match_indices(['/', '\\']).skip(1) {
        if fits(&text) {
            break;
        }
        text = format!("…{}", &path[cut..]);
    }
    text
}

// ----- Buttons -----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Soft,
    Quiet,
    /// The one thing to do next.
    Strong,
    Danger,
}

fn button_style(ui: &Ui) -> TextStyle {
    ui.style().with_size(12.5).weight(500)
}

pub fn button_width(ui: &mut Ui, label: &str) -> f32 {
    let style = button_style(ui);
    ui.text(label, style).width.ceil() + 24.
}

/// A button gives way a little while it is held.
fn held(ui: &Ui, id: Id, at: Rect) -> Rect {
    if ui.is_active(id) && ui.hovered(id) {
        at.expand(-1.)
    } else {
        at
    }
}

/// Returns true when clicked.
pub fn button(ui: &mut Ui, id: Id, at: Rect, label: &str, kind: Kind, enabled: bool) -> bool {
    let t = ui.theme;
    let pointed = enabled && ui.hovered(id);
    let (mut fill, mut ink) = match kind {
        Kind::Soft => (if pointed { t.accent_soft } else { t.gray_soft }, t.ink),
        Kind::Quiet if pointed => (t.hover, t.ink),
        Kind::Quiet => (Color::TRANSPARENT, t.muted),
        Kind::Strong => (t.accent, t.accent_ink),
        Kind::Danger => (t.danger_bg, rgb(0xffffff)),
    };
    if pointed && matches!(kind, Kind::Strong | Kind::Danger) {
        fill = fill.with_alpha(0.88);
    }
    if !enabled {
        fill = fill.with_alpha(0.45);
        ink = ink.with_alpha(0.45);
    }
    let shape = held(ui, id, at);
    ui.p.rounded(shape, 7., fill);
    let style = button_style(ui);
    let space = ((at.w - ui.text(label, style).width) / 2.).max(8.);
    ui.label(at.inset(space, 0., 0., 0.), &isolate(label), style, ink);
    if !enabled {
        return false;
    }
    ui.p.hitbox(at, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, at, 7.);
    ui.clicked(id)
}

/// A button with only an icon; `tip` says what it does. It stays lit while `open`.
pub fn icon_button(
    ui: &mut Ui,
    id: Id,
    at: Rect,
    icon: Icon,
    tip: &str,
    open: bool,
    enabled: bool,
) -> bool {
    let t = ui.theme;
    let mut ink = t.muted;
    if open || (enabled && ui.hovered(id)) {
        let shape = held(ui, id, at);
        ui.p.rounded(shape, 7., t.hover);
        ink = t.ink;
    }
    if !enabled {
        ink = ink.with_alpha(0.45);
    }
    let mut show_tip = !open;
    if icon == Icon::Menu && at.w > 48. {
        let mut line = at.pad(10., 0.);
        ui.p.icon(icon.id(), line.cut_left(15.).center_v(15.), t.ink2);
        line.cut_left(9.);
        show_tip &= ui.label(line, tip, ui.style(), t.ink2).width > line.w;
    } else {
        let size = if at.w == 36. { 18. } else { 16. };
        ui.p.icon(icon.id(), at.center(size, size), ink);
    }
    if !enabled {
        return false;
    }
    ui.p.hitbox(at, id, CursorIcon::Pointer);
    ui.focusable(id, FocusKind::Activate, at, 7.);
    if show_tip {
        ui.tooltip(id, at, &isolate(tip));
    }
    ui.clicked(id)
}

// ----- Menus -----

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub id: Id,
    pub label: &'a str,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub line_above: bool,
    pub mark: Option<Mark>,
}

/// A small picture before the label, such as an app's own icon.
#[derive(Clone, Copy)]
pub enum Mark {
    Icon(Icon),
    Image(Image),
}

impl<'a> Entry<'a> {
    pub fn new(id: Id, label: &'a str, enabled: bool) -> Self {
        Self {
            id,
            label,
            enabled,
            checked: None,
            line_above: false,
            mark: None,
        }
    }
}

/// The entry under the pointer, and the one that Enter chooses. One menu is open at a time,
/// so the window keeps one of these.
#[derive(Default)]
pub struct MenuState {
    pub(crate) pointer: Option<podbag_ui::Point>,
    pointed: Option<usize>,
    lit: Option<usize>,
    scroll: f32,
}

/// An icon button with a menu. Returns the id of the entry that was chosen.
///
/// Keys: Enter or Space opens it, the arrows move, Enter or Space chooses, Escape closes.
pub fn menu(
    ui: &mut Ui,
    id: Id,
    at: Rect,
    (icon, tip): (Icon, &str),
    entries: &[Entry],
    appearance: Option<bool>,
    state: &mut MenuState,
) -> Option<Id> {
    let open = ui.popup_open(id);
    if icon_button(ui, id, at, icon, tip, open, true) {
        *state = MenuState::default();
        ui.focus(Some(id));
        ui.open_popup((!open).then_some(id));
        return None;
    }
    popup(ui, id, at, entries, appearance, state)
}

/// The open menu of the button `id` at `at`. A long menu scrolls.
pub fn popup(
    ui: &mut Ui,
    id: Id,
    at: Rect,
    entries: &[Entry],
    appearance: Option<bool>,
    state: &mut MenuState,
) -> Option<Id> {
    const ROW: f32 = 30.;
    if !ui.popup_open(id) {
        return None;
    }
    // Its button was scrolled out of sight.
    if ui.p.current_clip().intersect(&at).h < at.h / 2. {
        ui.open_popup(None);
        return None;
    }

    let usable = |i: &usize| entries.get(*i).is_some_and(|entry| entry.enabled);
    state.lit = state.lit.filter(usable);
    if ui.key_for(id, NamedKey::Home) {
        state.lit = (0..entries.len()).find(usable);
    } else if ui.key_for(id, NamedKey::End) {
        state.lit = (0..entries.len()).rev().find(usable);
    } else if ui.key_for(id, NamedKey::ArrowDown) {
        let next = state.lit.map_or(0, |i| i + 1);
        state.lit = (next..entries.len()).find(usable).or(state.lit);
    } else if ui.key_for(id, NamedKey::ArrowUp) {
        let end = state.lit.unwrap_or(entries.len());
        state.lit = (0..end).rev().find(usable).or(state.lit);
    }
    // The pointer takes the light when it moves to another entry, not while it rests.
    let pointed = entries
        .iter()
        .position(|entry| entry.enabled && ui.hovered(entry.id));
    if pointed != state.pointed {
        state.pointed = pointed;
        state.lit = pointed;
    }
    let mut chosen = None;
    if ui.key_for(id, NamedKey::Enter) || ui.key_for(id, NamedKey::Space) {
        chosen = state.lit.map(|i| entries[i].id);
    }

    let t = raised(appearance.unwrap_or(ui.p.system_dark()));
    let style = ui.style().with_size(12.5);
    let width = entries.iter().fold(168_f32, |width, entry| {
        let check = if entry.checked.is_some() { 38. } else { 0. };
        let mark = if entry.mark.is_some() { 24. } else { 0. };
        width.max(ui.text(entry.label, style).width.ceil() + 28. + check + mark)
    });
    let lines = entries.iter().filter(|e| e.line_above).count();
    let content = ROW * entries.len() as f32 + 8. + lines as f32 * 9.;
    let bounds = ui.bounds();
    let below = bounds.bottom() - 8. - (at.bottom() + 4.);
    let above = at.y - 4. - (bounds.y + 8.);
    let (y, height) = if content <= below || below >= above {
        (at.bottom() + 4., content.min(below.max(ROW + 8.)))
    } else {
        let height = content.min(above);
        (at.y - 4. - height, height)
    };
    let width = width.min(bounds.w - 16.);
    let x = (at.right() - width).max(8.);
    let paper = if let Some(pos) = state.pointer {
        let height = content.min(bounds.h - 16.);
        Rect::new(
            pos.x.min(bounds.right() - width - 8.).max(8.),
            pos.y.min(bounds.bottom() - height - 8.).max(8.),
            width,
            height,
        )
    } else {
        Rect::new(x, y.max(8.), width, height)
    };
    let height = paper.h;
    // Keep the lit entry in sight when the arrow keys move past the edge.
    let most = (content - height).max(0.);
    state.scroll -= ui.take_scroll(id.with("menu"), ROW);
    if let Some(i) = state.lit.filter(|_| most > 0.) {
        let lines = entries[..=i].iter().filter(|e| e.line_above).count() as f32;
        let top = i as f32 * ROW + lines * 9.;
        state.scroll = state.scroll.min(top).max(top + ROW + 8. - height);
    }
    state.scroll = state.scroll.clamp(0., most);
    ui.on_layer(layer::POPUP, |ui| {
        ui.p.shadow(paper, 9., 14., t.shadow);
        ui.p.bordered(paper, 9., t.surface, 1., t.line);
        ui.p.hitbox(paper, id.with("menu"), CursorIcon::Default);
        ui.p.scroll_region(paper, id.with("menu"));
        ui.popup_hitbox(id.with("menu"));
        let mut list = paper.pad(4., 4.);
        list.y -= state.scroll;
        list.h = content;
        ui.clip(paper.pad(0., 4.), |ui| {
            for (i, entry) in entries.iter().enumerate() {
                if entry.line_above {
                    ui.p.fill(list.cut_top(9.).pad(10., 4.), t.line);
                }
                let row = list.cut_top(ROW);
                let ink = if !entry.enabled {
                    t.muted
                } else if matches!(entry.mark, Some(Mark::Icon(Icon::Trash))) {
                    t.red
                } else {
                    t.ink
                };
                if state.lit == Some(i) {
                    ui.p.rounded(row, 6., t.hover);
                }
                let mut inner = row.pad(10., 0.);
                if entry.checked == Some(true) {
                    ui.p.icon(Icon::Check.id(), inner.cut_right(14.).center_v(14.), ink);
                }
                match entry.mark {
                    Some(Mark::Image(image)) => {
                        ui.p.image(image, inner.cut_left(16.).center_v(16.))
                    }
                    Some(Mark::Icon(icon)) => {
                        ui.p.icon(icon.id(), inner.cut_left(16.).center_v(16.), t.ink2);
                    }
                    None => {}
                }
                if entry.mark.is_some() {
                    inner.cut_left(8.);
                }
                ui.p.label(inner, &isolate(entry.label), style, ink);
                if entry.enabled {
                    ui.p.hitbox(row, entry.id, CursorIcon::Pointer);
                    ui.popup_hitbox(entry.id);
                    if ui.clicked(entry.id) {
                        chosen = Some(entry.id);
                    }
                }
            }
        });
    });
    if chosen.is_some() {
        ui.open_popup(None);
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_sandbox_specs_keep_every_unit_with_its_number() {
        assert_eq!(
            isolate("Ubuntu 26.04 · معالج واحد · 512 MB"),
            "\u{2067}\u{2068}Ubuntu 26.04\u{2069} · \u{2068}معالج واحد\u{2069} · \u{2068}512 MB\u{2069}\u{2069}"
        );
    }

    #[test]
    fn arabic_is_isolated_per_line_only_for_display() {
        assert_eq!(
            isolate("dev\nمرحبا 42\n\nعربي"),
            "dev\n\u{2067}مرحبا 42\u{2069}\n\n\u{2067}عربي\u{2069}"
        );
        assert_eq!(isolate("한국어"), "한국어");
    }

    #[test]
    fn tabs_share_the_room_and_short_names_stay_whole() {
        let widths = |wanted: &[f32], room| tab_widths(wanted, room, 60.);
        assert_eq!(widths(&[100., 80.], 300.), [100., 80.]);
        assert_eq!(widths(&[200., 80., 220.], 300.), [110., 80., 110.]);
        // More tabs than fit even when small: the row scrolls.
        assert_eq!(widths(&[90., 90., 90.], 120.), [60., 60., 60.]);
        assert_eq!(widths(&[50., 90., 90.], 120.), [50., 60., 60.]);
        assert!(widths(&[], 300.).is_empty());
    }

    #[test]
    fn names_lose_only_the_end_when_they_do_not_fit() {
        let cut = |name: &str, room| cut_end(name, |text| text.chars().count() <= room);
        assert_eq!(cut("web-test", 8), "web-test");
        assert_eq!(cut("web-test", 7), "web-te…");
        assert_eq!(cut("abc", 1), "…");
        assert_eq!(cut("a", 0), "");
        assert_eq!(cut("e\u{301}bc", 2), "…");
    }

    #[test]
    fn a_long_path_loses_its_first_folders() {
        let end = |path: &str, room| path_end(path, |text| text.chars().count() <= room);
        assert_eq!(end("~/work/hello", 12), "~/work/hello");
        assert_eq!(end("~/work/hello", 11), "…/hello");
        assert_eq!(end("/srv/www/a/site", 9), "…/a/site");
        assert_eq!(end(r"C:\Users\me\site", 12), r"…\me\site");
        // The last name stays; drawing it cuts it.
        assert_eq!(end("~/work/hello", 3), "…/hello");
    }

    /// The contrast of two colors, as WCAG counts it.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = |c: Color| {
            let part = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn texts_can_be_read_on_every_background() {
        for dark in [false, true] {
            let (w, s) = (window(dark), screen(dark));
            for (what, ink, paper) in [
                ("text", w.ink2, w.page),
                ("quiet text", w.muted, w.page),
                ("other tabs", w.muted, w.sunken),
                ("attention", w.amber, w.page),
                ("button", w.ink, w.accent_soft),
                ("strong button", w.accent_ink, w.accent),
                ("terminal", s.ink, s.page),
                ("off labels", OFF_LABEL, s.page),
                ("quiet terminal text", s.muted, s.page),
                ("terminal attention", s.amber, s.page),
                ("strong terminal button", s.accent_ink, s.accent),
            ] {
                let contrast = contrast(ink, paper);
                assert!(contrast >= 4.5, "{what}, dark {dark}: {contrast}");
            }
            for image in [
                "alpine",
                "debian",
                "fedora",
                "rocky",
                "ubuntu",
                "almalinux",
                "opensuse",
                "archlinux",
                "amazonlinux",
                "oraclelinux",
                "kalilinux",
                "other",
            ] {
                let distro = crate::distro::Distro::of(image);
                // The names of the facts have the logo's color.
                let text = contrast(rgb(distro.color(true)), s.page);
                assert!(text >= 4.5, "{image} in the terminal, dark {dark}: {text}");
                let logo = contrast(rgb(distro.color(dark)), w.sunken);
                assert!(logo >= 3., "{image} in a tab, dark {dark}: {logo}");
            }
        }
    }
}
