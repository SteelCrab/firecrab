//! Vector icons: SVG path data in a 24 x 24 box, rasterized with zeno at the size drawn
//! and cached in glyphon's atlas as custom glyphs.

use std::sync::OnceLock;

use glyphon::{ContentType, RasterizeCustomGlyphRequest, RasterizedCustomGlyph};
use zeno::{Cap, Format, Join, Mask, Stroke, Transform};

/// Draw a multicolour glyph at the requested physical size in straight sRGB RGBA.
pub type Gradient = Box<dyn Fn(u32, u32) -> Option<Vec<u8>> + Send + Sync>;

pub struct IconDef {
    /// Stroked path data (24 x 24 box).
    pub stroke: &'static str,
    /// Filled path data, drawn too.
    pub fill: &'static str,
    pub width: f32,
    /// A plain mask uses the caller's ink.
    pub gradient: Option<Gradient>,
}

struct Icons {
    defs: Vec<IconDef>,
    gradients: Vec<u16>,
}

static ICONS: OnceLock<Icons> = OnceLock::new();

/// Icons the widgets use themselves, at fixed ids.
pub const CHECK: u16 = 0xF000;
pub const CHEVRON_DOWN: u16 = 0xF001;
pub const CHEVRON_RIGHT: u16 = 0xF002;

const BUILTIN: [IconDef; 3] = [
    IconDef {
        stroke: "M5 12.5 9.5 17 19 7.5",
        fill: "",
        width: 2.6,
        gradient: None,
    },
    IconDef {
        stroke: "M6 9l6 6 6-6",
        fill: "",
        width: 1.8,
        gradient: None,
    },
    IconDef {
        stroke: "M9 5l7 7-7 7",
        fill: "",
        width: 1.8,
        gradient: None,
    },
];

/// Register the app's icons once; an icon's id is its index.
pub fn register(defs: Vec<IconDef>) {
    let defs: Vec<_> = defs
        .into_iter()
        .map(|d| IconDef {
            stroke: normalize(d.stroke),
            fill: normalize(d.fill),
            ..d
        })
        .collect();
    let gradients: Vec<_> = defs
        .iter()
        .enumerate()
        .filter_map(|(i, d)| d.gradient.as_ref().map(|_| i as u16))
        .collect();
    assert!(defs.len() + FADED * gradients.len() <= usize::from(CHECK));
    let _ = ICONS.set(Icons { defs, gradients });
}

// The sixteenth level uses the ordinary opaque glyph.
const FADED: usize = 15;
fn fade(alpha: u8) -> usize {
    (usize::from(alpha) + 8) / 17
}

#[test]
fn a_gradient_fade_uses_sixteen_opacities_including_both_endpoints() {
    let levels = (0..=255)
        .map(fade)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(levels.len(), 16);
    assert_eq!((fade(0), fade(255)), (0, 15));
    assert_eq!((fade(8), fade(9), fade(246), fade(247)), (0, 1, 14, 15));
}

// Glyphon ignores the ink of colour glyphs and caches by id and size.
// Reserve a block of ids per gradient so two rows can have different opacity.
pub(crate) fn glyph_id(icon: u16, alpha: u8) -> u16 {
    if fade(alpha) < FADED
        && let Some(icons) = ICONS.get()
        && let Some(i) = icons.gradients.iter().position(|&id| id == icon)
    {
        return (icons.defs.len() + FADED * i + fade(alpha)) as u16;
    }
    icon
}

/// Spell out implicitly repeated commands ("a1 1 0 0 0 1 1 2 2 0 0 0 3 3"), which
/// zeno's parser rejects for arcs. Numbers like ".3" and "1.5.5" are split too.
fn normalize(d: &'static str) -> &'static str {
    if d.is_empty() {
        return d;
    }
    let mut out = String::with_capacity(d.len() + 16);
    let mut cmd = ' ';
    let mut args = 0;
    let mut chars = d.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if c.is_ascii_alphabetic() {
            cmd = c;
            args = 0;
            out.push(c);
            chars.next();
            continue;
        }
        if c == ',' || c.is_whitespace() {
            chars.next();
            continue;
        }
        // Each arc flag is one digit, even without a separator before the next value.
        let flag = matches!(cmd, 'a' | 'A') && matches!(args, 3 | 4);
        let start = i;
        let mut end = i;
        let mut dot = false;
        let mut first = true;
        while let Some(&(j, ch)) = chars.peek() {
            let ok =
                ch.is_ascii_digit() || (ch == '.' && !dot) || ((ch == '-' || ch == '+') && first);
            if !ok {
                break;
            }
            dot |= ch == '.';
            first = false;
            end = j + ch.len_utf8();
            chars.next();
            if flag {
                break;
            }
        }
        if end == start {
            chars.next();
            continue;
        }
        let n = match cmd.to_ascii_lowercase() {
            'm' | 'l' | 't' => 2,
            'h' | 'v' => 1,
            'c' => 6,
            's' | 'q' => 4,
            'a' => 7,
            _ => 0,
        };
        if n > 0 && args > 0 && args % n == 0 {
            // A repeat: name the command again (M repeats as L).
            let again = match cmd {
                'M' => 'L',
                'm' => 'l',
                c => c,
            };
            out.push(again);
            cmd = again;
            args = 0;
        } else if args > 0 {
            out.push(' ');
        }
        out.push_str(&d[start..end]);
        args += 1;
    }
    Box::leak(out.into_boxed_str())
}

pub(crate) fn rasterize(req: RasterizeCustomGlyphRequest) -> Option<RasterizedCustomGlyph> {
    let (def, alpha) = if req.id >= CHECK {
        (BUILTIN.get((req.id - CHECK) as usize)?, 255)
    } else {
        let icons = ICONS.get()?;
        let id = usize::from(req.id);
        if let Some(def) = icons.defs.get(id) {
            (def, 255)
        } else {
            let key = id - icons.defs.len();
            let icon = *icons.gradients.get(key / FADED)?;
            (&icons.defs[usize::from(icon)], ((key % FADED) * 17) as u8)
        }
    };
    let (w, h) = (req.width as u32, req.height as u32);
    if w == 0 || h == 0 {
        return None;
    }
    if let Some(draw) = &def.gradient {
        let mut data = draw(w, h)?;
        if data.len() != (w * h) as usize * 4 {
            return None;
        }
        if alpha < 255 {
            for a in data.iter_mut().skip(3).step_by(4) {
                *a = ((u16::from(*a) * u16::from(alpha) + 127) / 255) as u8;
            }
        }
        return Some(RasterizedCustomGlyph {
            data,
            content_type: ContentType::Color,
        });
    }
    let scale = w as f32 / 24.;
    let mut data = vec![0u8; (w * h) as usize];
    let transform = Some(Transform::scale(scale, scale));
    if !def.stroke.is_empty() {
        let mut stroke = Stroke::new(def.width);
        stroke.cap(Cap::Round).join(Join::Round);
        let mut buf = vec![0u8; (w * h) as usize];
        Mask::new(def.stroke)
            .style(stroke)
            .transform(transform)
            .format(Format::Alpha)
            .size(w, h)
            .render_into(&mut buf, None);
        merge(&mut data, &buf);
    }
    if !def.fill.is_empty() {
        let mut buf = vec![0u8; (w * h) as usize];
        Mask::new(def.fill)
            .transform(transform)
            .format(Format::Alpha)
            .size(w, h)
            .render_into(&mut buf, None);
        merge(&mut data, &buf);
    }
    Some(RasterizedCustomGlyph {
        data,
        content_type: ContentType::Mask,
    })
}

fn merge(into: &mut [u8], from: &[u8]) {
    for (a, b) in into.iter_mut().zip(from) {
        *a = (*a).max(*b);
    }
}

#[test]
fn arc_flags_need_no_spaces_even_when_the_command_repeats() {
    assert_eq!(
        normalize("M0 0a1 1 0 00-.8 0 2 2 0 01-4.45 2A3 3 0 013.5 2 1 1 0 101 0"),
        normalize("M0 0a1 1 0 0 0 -.8 0a2 2 0 0 1 -4.45 2A3 3 0 0 1 3.5 2A1 1 0 1 0 1 0")
    );
}
