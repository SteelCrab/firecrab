//! Pictures occupy the same cells as the text they replace.

mod image;
mod iterm;
mod kitty;
mod probe;
mod sixel;

use std::collections::HashMap;
use std::io::{self, Write};
use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;

use crate::settings::Pictures as Choice;
use crate::words::Text;

use super::screen::Screen;
use super::{Dialog, Tui};
pub(super) use image::Picture;
pub(super) use probe::Replies;

pub(super) const TITLE: Text = "pictures.title";
pub(super) const MODES: [Choice; 3] = [Choice::Auto, Choice::Text, Choice::Graphics];
const TIP: Text = "tip.pictures";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Kitty,
    Iterm,
    Sixel(u16, u16),
}

#[derive(Default)]
pub(super) struct Pictures {
    pub(super) light: Option<bool>,
    choice: Choice,
    protocol: Option<Protocol>,
    area: Rect,
    sent: Vec<Picture>,
    pending: Vec<Picture>,
    inline: HashMap<Picture, String>,
}

impl Pictures {
    pub fn new(choice: Choice) -> Self {
        Self {
            choice,
            ..Self::default()
        }
    }

    fn available(&self) -> bool {
        self.protocol.is_some() && self.area.width >= 64 && self.area.height >= 20
    }

    pub(super) fn graphics(&self) -> bool {
        self.available() && self.choice != Choice::Text
    }

    pub fn now(&self, words: crate::words::Words) -> String {
        let protocol = match self.protocol.filter(|_| self.graphics()) {
            Some(Protocol::Kitty) => "Kitty",
            Some(Protocol::Iterm) => "iTerm2",
            Some(Protocol::Sixel(..)) => "Sixel",
            None => return words.t("pictures.text").into(),
        };
        format!("{} ({protocol})", words.t("pictures.graphics"))
    }

    pub fn reset(&mut self) {
        self.sent.clear();
        self.pending.clear();
    }

    // Called after ratatui's automatic resize but before it writes the placeholders.
    pub fn upload(&mut self, mut output: impl Write) -> io::Result<()> {
        for picture in self.pending.drain(..) {
            kitty::send(&mut output, &picture, self.sent.len())?;
            self.sent.push(picture);
        }
        Ok(())
    }

    pub fn paint(&mut self, buf: &mut Buffer, images: Option<Vec<(Rect, Picture)>>) {
        let (Some(images), Some(protocol)) = (images, self.protocol) else {
            return;
        };
        for (area, picture) in images {
            // A long message can cover a picture, even when no dialog is open.
            if area.positions().any(|pos| buf[pos].symbol() != " ") {
                continue;
            }
            if protocol == Protocol::Kitty {
                let index = self
                    .sent
                    .iter()
                    .chain(&self.pending)
                    .position(|p| *p == picture)
                    .unwrap_or_else(|| {
                        let index = self.sent.len() + self.pending.len();
                        self.pending.push(picture.clone());
                        index
                    });
                kitty::draw(buf, area, &picture, index);
                continue;
            }

            let data = self.inline.entry(picture.clone()).or_insert_with(|| {
                let data = match protocol {
                    Protocol::Iterm => iterm::encode(picture),
                    Protocol::Sixel(w, h) => sixel::encode(picture, (w, h)),
                    Protocol::Kitty => unreachable!(),
                };
                inline(area, &data)
            });
            // Skip changes back to a normal cell when the picture goes away. Even an
            // empty cell is then written, removing the old pixels.
            for pos in area.positions() {
                buf[pos].set_diff_option(CellDiffOption::Skip);
            }
            buf[area.as_position()]
                .set_symbol(data)
                .set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::MIN));
        }
    }
}

fn inline(area: Rect, data: &str) -> String {
    let erase = format!("\x1b[{}X", area.width);
    let mut out = format!("\x1b7{erase}");
    for _ in 1..area.height {
        out.push_str("\x1b[B");
        out.push_str(&erase);
    }
    out.push_str("\x1b8\x1b7");
    out.push_str(data);
    out.push_str("\x1b8");
    out
}

impl Screen<'_> {
    pub fn picture(&mut self, x: usize, y: usize, picture: Picture) -> bool {
        let Some(images) = &mut self.pictures else {
            return false;
        };
        let (width, height) = picture.cells();
        let area = Rect::new((self.left + x) as u16, y as u16, width, height);
        if area.right() > self.buf.area.right() || area.bottom() >= self.buf.area.bottom() {
            return false;
        }
        images.push((area, picture));
        true
    }

    pub fn mark_width(&self) -> usize {
        if self.pictures.is_some() { 3 } else { 2 }
    }
}

impl Tui {
    pub(super) fn picture_area(&mut self, area: Rect) -> bool {
        if self.pictures.area != area {
            self.pictures.reset();
            self.pictures.area = area;
        }
        self.hints
            .set_last_tip(self.pictures.available().then_some(TIP));
        self.pictures.graphics() && self.dialog.is_none() && !self.failed()
    }

    pub(super) fn choose_pictures(&mut self) {
        let choice = self.pictures.choice;
        let at = MODES
            .iter()
            .position(|&mode| mode == choice)
            .unwrap_or_default();
        self.show(Dialog::Pictures(at));
    }

    pub(super) fn use_pictures(&mut self, mode: Choice) {
        self.close_dialog();
        self.pictures.choice = mode;
        self.hints.store_mut().set_pictures(mode);
        if mode == Choice::Graphics && !self.pictures.available() {
            self.no_pictures();
        } else {
            self.say(
                self.words
                    .fill("pictures.now", &[("mode", &self.pictures.now(self.words))]),
                false,
            );
        }
    }

    fn no_pictures(&mut self) {
        self.say(self.words.t("pictures.none").into(), false);
    }
}

#[cfg(test)]
mod tests;
