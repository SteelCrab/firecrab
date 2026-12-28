use std::io;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{Answers, Terminal};

/// Crossterm consumes complete device attributes on Unix, but splits an APC into
/// Alt+_, ordinary keys, and Alt+\. Windows can deliver each character separately.
#[derive(Default)]
pub(in crate::tui) struct Replies {
    waiting: Option<(Terminal, Answers)>,
    escape: bool,
    marker: Option<char>,
    next: Option<Event>,
}

impl Replies {
    pub(super) fn waiting(terminal: Terminal, answers: Answers) -> Self {
        Self {
            waiting: Some((terminal, answers)),
            ..Self::default()
        }
    }

    pub(in crate::tui) fn read(&mut self, wait: Duration) -> io::Result<Option<Event>> {
        let mut wait = wait;
        loop {
            let event = if let Some(event) = self.next.take() {
                event
            } else if event::poll(wait)? {
                event::read()?
            } else {
                return Ok(None);
            };
            if let Some(event) = self.filter(event) {
                return Ok(Some(event));
            }
            // A filtered release or probe reply need not end a paste.
            wait = Duration::ZERO;
        }
    }

    fn filter(&mut self, event: Event) -> Option<Event> {
        let Some((terminal, answers)) = self.waiting.as_mut() else {
            return Some(event);
        };
        if terminal.answered(answers) {
            self.waiting = None;
            return Some(event);
        }
        let Event::Key(KeyEvent {
            code,
            kind,
            modifiers,
            ..
        }) = event
        else {
            return Some(event);
        };
        if kind == KeyEventKind::Release {
            return None;
        }
        if crate::tui::input::ctrl_c(code, modifiers) {
            return Some(event);
        }
        if let Some(marker) = self.marker.take() {
            if !matches!(
                (marker, code),
                ('[', KeyCode::Char('?' | '6'))
                    | ('_', KeyCode::Char('G'))
                    | (']', KeyCode::Char('1'))
            ) {
                self.next = Some(event);
                return Some(Event::Key(KeyCode::Char(marker).into()));
            }
            answers.push(27);
            answers.push(marker as u8);
        }
        if code == KeyCode::Esc {
            // A lone Esc and the first byte of a late reply are indistinguishable.
            // Wait for the next key, however long the gap between packets is.
            let previous = self.escape;
            self.escape = answers.bytes.is_empty() || previous;
            answers.push(27);
            return previous.then_some(event);
        }
        if let KeyCode::Char(c) = code
            && c.is_ascii()
        {
            if modifiers.contains(KeyModifiers::ALT) && matches!(c, '_' | ']' | '\\') {
                answers.push(27);
            } else if cfg!(windows) && answers.bytes.is_empty() && matches!(c, '[' | '_' | ']') {
                // A console event with no virtual key may have lost the leading ESC.
                self.marker = Some(c);
                return None;
            }
            let byte = if c == 'g'
                && modifiers.contains(KeyModifiers::CONTROL)
                && answers.bytes.starts_with(b"\x1b]")
            {
                7
            } else {
                c as u8
            };
            if answers.push(byte) {
                self.escape = false;
                return None;
            }
        }
        if std::mem::take(&mut self.escape) {
            answers.bytes.clear();
            self.next = Some(event);
            return Some(Event::Key(KeyCode::Esc.into()));
        }
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> Event {
        let key = if byte == 27 {
            KeyCode::Esc
        } else {
            KeyCode::Char(char::from(byte))
        };
        Event::Key(key.into())
    }

    #[test]
    fn no_fragment_of_a_late_reply_is_a_key_even_in_a_delete_dialog() {
        let kitty = b"\x1b_Gi=31;ERROR: ysq\x1b\\\x1b[?62;4c";
        let foot = b"\x1b[6;20;10t\x1b[?62;4c";
        let colour = b"\x1b]11;rgb:ffff/eeee/aaaa\x1b\\\x1b[?62;4c";
        for (terminal, reply) in [
            (Terminal::Kitty, kitty.as_slice()),
            (Terminal::Foot, foot.as_slice()),
            (Terminal::Iterm, colour.as_slice()),
        ] {
            for at in 0..=reply.len() {
                let mut answers = Answers::default();
                for &byte in &reply[..at] {
                    answers.push(byte);
                }
                let mut replies = Replies::waiting(terminal, answers);
                for &byte in &reply[at..] {
                    assert_eq!(replies.filter(key(byte)), None, "split {at}: {byte}");
                }
                assert_eq!(replies.filter(key(27)), Some(key(27)));
                assert_eq!(replies.filter(key(b'q')), Some(key(b'q')));
            }
        }
    }

    #[test]
    fn the_cell_size_after_device_attributes_does_not_close_a_dialog() {
        let mut answers = Answers::default();
        for &byte in b"\x1b[?62;4c" {
            answers.push(byte);
        }
        assert!(!Terminal::Foot.answered(&answers));
        let mut replies = Replies::waiting(Terminal::Foot, answers);
        for &byte in b"\x1b[6;20;10t" {
            assert_eq!(replies.filter(key(byte)), None);
        }
        assert_eq!(replies.filter(key(27)), Some(key(27)));
    }

    #[test]
    fn an_apc_may_start_and_end_with_alt_keys() {
        let mut replies = Replies::waiting(Terminal::Kitty, Answers::default());
        let alt = |ch| Event::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::ALT));
        assert_eq!(replies.filter(alt('_')), None);
        for byte in b"Gi=31;error y".iter().copied() {
            assert_eq!(replies.filter(key(byte)), None);
        }
        assert_eq!(replies.filter(alt('\\')), None);
        assert_eq!(replies.filter(key(b'd')), Some(key(b'd')));
    }
}
