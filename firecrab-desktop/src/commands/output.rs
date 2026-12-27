//! A bounded transcript. Keep the current line separate until the next newline.

use std::collections::VecDeque;

const LINES: usize = 5000;
const BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub text: String,
    pub removed: bool,
}

#[derive(Default)]
pub(super) struct Buffer {
    lines: VecDeque<String>,
    bytes: usize,
    current: String,
    removed: bool,
    pending: Vec<u8>,
    carriage: bool,
    escape: Escape,
}

#[derive(Default)]
enum Escape {
    #[default]
    None,
    Start,
    Sequence,
    String,
    End,
}

impl Buffer {
    pub fn push(&mut self, bytes: &[u8]) {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    self.write(text);
                    break;
                }
                Err(error) => {
                    let (valid, tail) = rest.split_at(error.valid_up_to());
                    self.write(std::str::from_utf8(valid).unwrap_or_default());
                    let Some(length) = error.error_len() else {
                        self.pending.extend_from_slice(tail);
                        break;
                    };
                    self.write("�");
                    rest = &tail[length..];
                }
            }
        }
        self.trim();
    }

    pub fn finish(&mut self) -> bool {
        if !self.pending.is_empty() {
            self.write("�");
            self.pending.clear();
            self.trim();
            return true;
        }
        false
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            match self.escape {
                Escape::None => {}
                Escape::Start => {
                    self.escape = match c {
                        '[' => Escape::Sequence,
                        ']' | 'P' | '^' | '_' | 'X' => Escape::String,
                        ' '..='/' => Escape::Start,
                        _ => Escape::None,
                    };
                    continue;
                }
                Escape::Sequence => {
                    if ('@'..='~').contains(&c) {
                        self.escape = Escape::None;
                    }
                    continue;
                }
                Escape::String | Escape::End => {
                    self.escape = match c {
                        '\x07' | '\u{9c}' => Escape::None,
                        '\\' if matches!(self.escape, Escape::End) => Escape::None,
                        '\x1b' => Escape::End,
                        _ => Escape::String,
                    };
                    continue;
                }
            }
            match c {
                '\x1b' => self.escape = Escape::Start,
                '\u{9b}' => self.escape = Escape::Sequence,
                '\u{9d}' => self.escape = Escape::String,
                '\r' => self.carriage = true,
                '\n' => {
                    self.carriage = false;
                    self.current.push('\n');
                    self.trim();
                    self.bytes += self.current.len();
                    self.lines.push_back(std::mem::take(&mut self.current));
                }
                _ if !c.is_control() || c == '\t' => {
                    if self.carriage {
                        self.current.clear();
                        self.carriage = false;
                    }
                    self.current.push(c);
                }
                _ => {}
            }
        }
    }

    fn trim(&mut self) {
        while self.lines.len() + usize::from(!self.current.is_empty()) > LINES
            || self.bytes + self.current.len() > BYTES
        {
            self.removed = true;
            if let Some(first) = self.lines.pop_front() {
                self.bytes -= first.len();
            } else {
                let at = self.current.ceil_char_boundary(self.current.len() - BYTES);
                self.current.drain(..at);
                break;
            }
        }
    }

    pub fn output(&self) -> Output {
        let mut text = String::with_capacity(self.bytes + self.current.len());
        for line in &self.lines {
            text.push_str(line);
        }
        text.push_str(&self.current);
        Output {
            text,
            removed: self.removed,
        }
    }
}
