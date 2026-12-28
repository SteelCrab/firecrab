use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

// The buffer measures one grapheme at a time, even in scripts with ligatures.
pub(crate) trait Width {
    fn width(&self) -> usize;
}
impl Width for str {
    fn width(&self) -> usize {
        self.graphemes(true)
            .filter(|s| !s.contains(char::is_control))
            .map(|s| usize::from(s.cell_width()))
            .sum()
    }
}

pub(crate) fn tail(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut left = width - 1;
    let mut start = text.len();
    for (i, c) in text.grapheme_indices(true).rev() {
        let Some(room) = left.checked_sub(c.width()) else {
            break;
        };
        left = room;
        start = i;
    }
    format!("…{}", &text[start..])
}

pub(crate) fn prefix(text: &str, mut width: usize) -> &str {
    for (i, letter) in text.grapheme_indices(true) {
        let Some(left) = width.checked_sub(letter.width()) else {
            return &text[..i];
        };
        width = left;
    }
    text
}

pub(crate) fn middle(text: &str, room: usize) -> String {
    if text.width() <= room {
        return text.into();
    }
    let left = prefix(text, room / 2);
    format!("{left}{}", tail(&text[left.len()..], room - left.width()))
}

pub(crate) fn shorten(text: &str, room: usize) -> String {
    if room == 0 {
        return String::new();
    }
    if text.width() <= room {
        return text.to_owned();
    }
    format!("{}…", prefix(text, room - 1))
}
