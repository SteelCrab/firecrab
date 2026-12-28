use std::collections::HashMap;
use std::io::{self, ErrorKind};

use crate::{Guest, Host, Size, VERSION, What};

pub const MAX_PACKET: usize = 1024 * 1024;
pub const MAX_CONTROL: usize = 64 * 1024;
pub const MAX_DATA: usize = MAX_PACKET - 6;
pub const MAX_PASTE: usize = 64 * 1024 * 1024;
pub const MAX_WINDOWS: usize = 32;
pub const MAX_POPUPS: usize = 64;
pub const MAX_SIDE: u16 = 8192;
pub const MAX_TILE: u16 = 256;
pub const MAX_PIXELS: usize = 33_000_000;
pub const MAX_TOTAL_PIXELS: usize = 128_000_000;
pub const MAX_POSITION: i32 = 32768;

pub(crate) fn broken() -> io::Error {
    ErrorKind::InvalidData.into()
}

pub(crate) fn limit(ok: bool) -> io::Result<()> {
    if !ok {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(())
}

fn valid(ok: bool) -> io::Result<()> {
    if !ok {
        return Err(broken());
    }
    Ok(())
}

pub fn pixels(w: u16, h: u16) -> io::Result<usize> {
    valid(w > 0 && h > 0)?;
    let count = usize::from(w) * usize::from(h);
    limit(w <= MAX_SIDE && h <= MAX_SIDE && count <= MAX_PIXELS)?;
    Ok(count)
}

pub(crate) fn tile(w: u16, h: u16) -> io::Result<usize> {
    limit(w <= MAX_TILE && h <= MAX_TILE)?;
    Ok(pixels(w, h)? * 4)
}

fn position(x: i32, y: i32) -> io::Result<()> {
    let range = -MAX_POSITION..=MAX_POSITION;
    limit(range.contains(&x) && range.contains(&y))
}

fn size(s: &Size) -> bool {
    s.w > 0 && s.h > 0
}

impl Guest {
    pub(super) fn validate(&self) -> io::Result<()> {
        match self {
            Self::Hello { version } => valid(*version == VERSION),
            Self::Window { id, parent, .. } => valid(Some(id) != parent.as_ref()),
            Self::Popup {
                id,
                parent,
                x,
                y,
                w,
                h,
            } => {
                position(*x, *y)?;
                valid(id != parent && *w > 0 && *h > 0)
            }
            Self::Rect {
                x, y, w, h, bgra, ..
            } => {
                valid(tile(*w, *h)? == bgra.len())?;
                limit(*x <= MAX_SIDE - w && *y <= MAX_SIDE - h)
            }
            Self::Show { pw, ph, w, h, .. } => {
                pixels(*pw, *ph)?;
                valid(*w > 0 && *h > 0)
            }
            Self::CursorPicture {
                w,
                h,
                hot_x,
                hot_y,
                scale,
                bgra,
            } => valid(tile(*w, *h)? == bgra.len() && *scale > 0 && hot_x < w && hot_y < h),
            Self::Ask { what, edge, .. } => valid((*what == What::Resize) == edge.is_some()),
            Self::Field { rect, .. } => position(rect.x, rect.y),
            Self::Ended { lines, .. } => {
                limit(lines.len() <= 20 && lines.iter().all(|s| s.chars().count() <= 800))
            }
            Self::Data {
                bytes,
                last,
                aborted,
                ..
            } => {
                valid(!aborted || (*last && bytes.is_empty()))?;
                limit(bytes.len() <= MAX_DATA)
            }
            _ => Ok(()),
        }
    }
}

impl Host {
    pub(super) fn validate(&self) -> io::Result<()> {
        match self {
            Self::Start { version, .. } => valid(*version == VERSION),
            Self::Screen { size: s, scale } => valid(*scale > 0 && size(s)),
            Self::State {
                size: s,
                scale,
                room,
                ..
            } => {
                position(room.x, room.y)?;
                valid(*scale > 0 && s.as_ref().is_none_or(size))
            }
            Self::Move { x, y, .. } | Self::Scroll { x, y, .. } => {
                limit(x.abs() <= MAX_POSITION as f32 && y.abs() <= MAX_POSITION as f32)
            }
            Self::Preedit { text, cursor } => {
                valid(*cursor == -1 || text.is_char_boundary(*cursor as usize))
            }
            Self::Data { bytes, .. } => limit(bytes.len() <= MAX_DATA),
            _ => Ok(()),
        }
    }
}

#[derive(Default)]
struct Picture {
    popup_of: Option<u32>,
    shown: usize,
    right: u16,
    bottom: u16,
    received: usize,
}

impl Picture {
    fn count(&self) -> usize {
        self.shown
            .max(usize::from(self.right) * usize::from(self.bottom))
    }
}

/// Tracks a single connection, including rectangles received before the size
/// of the next picture is known. Discard the connection on any error.
#[derive(Default)]
pub struct Limits {
    pictures: HashMap<u32, Picture>,
    paste: Option<(u32, usize)>,
    total: usize,
}

impl Limits {
    pub fn check(&mut self, packet: &Guest) -> io::Result<()> {
        packet.validate()?;
        match *packet {
            Guest::Window { id, .. } => self.open(id, None),
            Guest::Popup { id, parent, .. } => {
                valid(self.pictures.contains_key(&parent))?;
                self.open(id, Some(parent))
            }
            Guest::Gone { id } => {
                valid(!self.pictures.values().any(|p| p.popup_of == Some(id)))?;
                self.total -= self.pictures.remove(&id).ok_or_else(broken)?.count();
                Ok(())
            }
            Guest::Rect { id, x, y, w, h, .. } => {
                let p = self.pictures.get_mut(&id).ok_or_else(broken)?;
                self.total -= p.count();
                p.right = p.right.max(x + w);
                p.bottom = p.bottom.max(y + h);
                p.received += usize::from(w) * usize::from(h);
                self.total += p.count();
                limit(
                    p.count() <= MAX_PIXELS
                        && p.received <= MAX_PIXELS
                        && self.total <= MAX_TOTAL_PIXELS,
                )
            }
            Guest::Show { id, pw, ph, .. } => {
                let p = self.pictures.get_mut(&id).ok_or_else(broken)?;
                valid(p.right <= pw && p.bottom <= ph)?;
                self.total -= p.count();
                p.shown = pixels(pw, ph)?;
                p.right = 0;
                p.bottom = 0;
                p.received = 0;
                self.total += p.count();
                limit(self.total <= MAX_TOTAL_PIXELS)
            }
            Guest::Data {
                serial,
                last,
                ref bytes,
                ..
            } => {
                let (current, len) = self.paste.get_or_insert((serial, 0));
                valid(*current == serial)?;
                *len += bytes.len();
                limit(*len <= MAX_PASTE)?;
                if last {
                    self.paste = None;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn open(&mut self, id: u32, parent: Option<u32>) -> io::Result<()> {
        if let Some(existing) = self.pictures.get(&id) {
            return valid(existing.popup_of == parent);
        }
        let count = self
            .pictures
            .values()
            .filter(|p| p.popup_of.is_some() == parent.is_some())
            .count();
        limit(
            count
                < if parent.is_some() {
                    MAX_POPUPS
                } else {
                    MAX_WINDOWS
                },
        )?;
        self.pictures.insert(
            id,
            Picture {
                popup_of: parent,
                ..Picture::default()
            },
        );
        Ok(())
    }
}
