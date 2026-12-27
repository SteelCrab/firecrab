//! OSC sequences up to a size. A longer one never reaches the emulator, which would keep all
//! of it: one that never ends could fill the app's memory.
use std::borrow::Cow;

const ESC: u8 = 0x1b;

#[derive(Default)]
pub(super) struct Osc {
    state: State,
    held: Vec<u8>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    /// After an ESC that may begin one.
    Escape,
    Inside,
    /// In one that grew too long, until it ends.
    Dropping,
}

/// BEL, CAN and SUB end an OSC. So does ESC, which also begins what comes next.
fn ends(b: u8) -> bool {
    matches!(b, 0x07 | 0x18 | 0x1a)
}

impl Osc {
    /// The bytes for the emulator. A sequence split over reads waits for its end.
    pub fn pass<'a>(&mut self, bytes: &'a [u8], limit: usize) -> Cow<'a, [u8]> {
        if self.state == State::Ground && !bytes.contains(&ESC) {
            return Cow::Borrowed(bytes);
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut rest = bytes;
        while let Some(&first) = rest.first() {
            match self.state {
                State::Ground => {
                    let n = rest.iter().position(|&b| b == ESC).unwrap_or(rest.len());
                    out.extend_from_slice(&rest[..n]);
                    rest = &rest[n..];
                    if !rest.is_empty() {
                        self.state = State::Escape;
                        rest = &rest[1..];
                    }
                }
                State::Escape if first == b']' => {
                    self.state = State::Inside;
                    self.held.clear();
                    self.held.extend([ESC, b']']);
                    rest = &rest[1..];
                }
                State::Escape => {
                    out.push(ESC);
                    self.state = State::Ground;
                }
                State::Inside | State::Dropping => {
                    let n = rest
                        .iter()
                        .position(|&b| b == ESC || ends(b))
                        .unwrap_or(rest.len());
                    let inside = self.state == State::Inside;
                    if inside && self.held.len() + n > limit {
                        self.held = Vec::new();
                        self.state = State::Dropping;
                    } else if inside {
                        self.held.extend_from_slice(&rest[..n]);
                    }
                    rest = &rest[n..];
                    let Some(&last) = rest.first() else {
                        continue;
                    };
                    // An ESC stays for the next round: it may begin another.
                    if last != ESC {
                        rest = &rest[1..];
                    }
                    if self.state == State::Inside {
                        out.append(&mut self.held);
                        if last != ESC {
                            out.push(last);
                        }
                    }
                    self.state = State::Ground;
                }
            }
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(osc: &mut Osc, bytes: &[u8]) -> Vec<u8> {
        osc.pass(bytes, 16).into_owned()
    }

    #[test]
    fn short_sequences_pass_whole_even_over_two_reads() {
        let mut osc = Osc::default();
        assert_eq!(pass(&mut osc, b"ab\x1b[1mc"), b"ab\x1b[1mc");
        assert_eq!(pass(&mut osc, b"x\x1b]2;ti"), b"x");
        assert_eq!(pass(&mut osc, b"tle\x07y"), b"\x1b]2;title\x07y");
        assert_eq!(pass(&mut osc, b"\x1b]2;a\x1b\\z"), b"\x1b]2;a\x1b\\z");
        assert_eq!(pass(&mut osc, b"\x1b"), b"");
        assert_eq!(pass(&mut osc, b"\x1b[0m"), b"\x1b\x1b[0m");
    }

    #[test]
    fn a_long_one_never_reaches_the_emulator() {
        let mut osc = Osc::default();
        let long = [b"\x1b]8;;https://".as_slice(), &[b'a'; 40]].concat();
        assert_eq!(pass(&mut osc, &long), b"");
        assert_eq!(pass(&mut osc, &[b'a'; 1000]), b"");
        assert_eq!(pass(&mut osc, b"aa\x07after"), b"after");
        assert_eq!(pass(&mut osc, b"\x1b]2;"), b"");
        assert_eq!(pass(&mut osc, &[b'y'; 20]), b"");
        assert_eq!(pass(&mut osc, b"\x1b]2;ok\x07"), b"\x1b]2;ok\x07");
    }
}
