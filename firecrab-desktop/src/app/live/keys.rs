use podbag_ui::winit::keyboard::{Key, KeyCode, PhysicalKey};
use podbag_ui::{KeyPress, NamedKey};

const CTRL: u32 = 0xffe3;

fn symbol(key: &KeyPress) -> Option<u32> {
    if let Some(PhysicalKey::Code(code)) = key.physical_key {
        match code {
            KeyCode::ShiftRight => return Some(0xffe2),
            KeyCode::ControlRight => return Some(0xffe4),
            KeyCode::AltRight => return Some(0xffea),
            KeyCode::SuperRight => return Some(0xffec),
            _ => (),
        }
    }
    use NamedKey::*;
    Some(match &key.logical_key {
        Key::Character(s) => {
            let mut chars = s.chars();
            let c = chars.next()? as u32;
            if chars.next().is_some() || c == 0 {
                return None;
            }
            if c < 256 { c } else { c | 0x0100_0000 }
        }
        Key::Named(name) => match name {
            Space => 32,
            Backspace => 0xff08,
            Tab => 0xff09,
            Enter => 0xff0d,
            Escape => 0xff1b,
            Delete => 0xffff,
            Home => 0xff50,
            ArrowLeft => 0xff51,
            ArrowUp => 0xff52,
            ArrowRight => 0xff53,
            ArrowDown => 0xff54,
            PageUp => 0xff55,
            PageDown => 0xff56,
            End => 0xff57,
            Insert => 0xff63,
            CapsLock => 0xffe5,
            Shift => 0xffe1,
            Control => CTRL,
            Alt => 0xffe9,
            AltGraph => 0xffea,
            Super | Meta => 0xffeb,
            _ => {
                let index = [
                    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17,
                    F18, F19, F20, F21, F22, F23, F24,
                ]
                .iter()
                .position(|n| n == name)?;
                0xffbe + index as u32
            }
        },
        _ => return None,
    })
}

struct Held {
    physical: Option<PhysicalKey>,
    sym: u32,
    shortcut: bool,
}

#[derive(Default)]
pub(super) struct Keyboard {
    held: Vec<Held>,
    alt_gr: bool,
}

impl Keyboard {
    pub fn composed<'a>(&self, key: &'a KeyPress) -> Option<&'a str> {
        if (!key.mods.alt_key() && !self.alt_gr)
            || key.mods.super_key()
            || (key.mods.control_key() && !self.alt_gr)
        {
            return None;
        }
        let text = key.text.as_deref()?;
        if text.is_empty() || text.chars().any(char::is_control) || key.is(NamedKey::Space) {
            return None;
        }
        if let Some(letter) = key.letter {
            if text.eq_ignore_ascii_case(&letter.to_string()) {
                return None;
            }
        } else if text.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        Some(text)
    }

    pub fn release_modifiers(&mut self, mut send: impl FnMut(u32, bool)) {
        self.held.retain(|key| {
            if key.shortcut {
                send(key.sym, false);
                send(CTRL, false);
            } else if matches!(key.sym, 0xffe1..=0xffe4 | 0xffe7..=0xffec) {
                send(key.sym, false);
            } else {
                return true;
            }
            false
        });
    }

    pub fn stroke(
        &mut self,
        key: &KeyPress,
        down: bool,
        mac: bool,
        mut send: impl FnMut(u32, bool),
    ) {
        let code = symbol(key);
        // Sending text releases the guest modifier before the physical key comes up.
        if code == Some(0xffea) {
            self.alt_gr = down;
        }
        let same = |held: &Held| match (held.physical, key.physical_key) {
            (Some(a), Some(b)) => a == b,
            _ => Some(held.sym) == code,
        };
        let command = mac && key.mods.super_key();
        let meta = key.is(NamedKey::Super) || key.is(NamedKey::Meta);
        // macOS can omit a letter release while Command stays down.
        self.held.retain(|held| {
            if (!down && same(held)) || (held.shortcut && (down || !command || meta)) {
                send(held.sym, false);
                if held.shortcut {
                    send(CTRL, false);
                }
                return false;
            }
            true
        });
        if !down || (mac && meta) || self.held.iter().any(same) {
            return;
        }
        let Some(mut sym) = code else { return };
        if command {
            let Some(letter) = key.letter.filter(|c| "cvxazltwfr".contains(*c)) else {
                return;
            };
            sym = letter as u32;
        }
        let shortcut = command && !self.held.iter().any(|k| k.sym == CTRL);
        if shortcut {
            send(CTRL, true);
        }
        send(sym, true);
        self.held.push(Held {
            physical: key.physical_key,
            sym,
            shortcut,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podbag_ui::ModifiersState;

    #[test]
    fn releasing_command_also_releases_the_letter_and_control_when_keyup_is_missing() {
        let mut keys = Keyboard::default();
        let mut sent = Vec::new();
        let mut send = |k, down| sent.push((k, down));
        for c in "cvxazltwfr".chars() {
            keys.stroke(
                &KeyPress::char(&c.to_string()).with_mods(ModifiersState::SUPER),
                true,
                true,
                &mut send,
            );
        }
        keys.stroke(&KeyPress::named(NamedKey::Super), false, true, &mut send);
        keys.stroke(
            &KeyPress::char("b").with_mods(ModifiersState::SUPER),
            true,
            true,
            &mut send,
        );
        assert_eq!(sent.len(), 40);
        for (&events, c) in sent.as_chunks::<4>().0.iter().zip("cvxazltwfr".chars()) {
            assert_eq!(
                events,
                [
                    (CTRL, true),
                    (c as u32, true),
                    (c as u32, false),
                    (CTRL, false)
                ]
            );
        }
    }

    #[test]
    fn physical_releases_survive_a_layout_change_and_modifiers_keep_their_side() {
        let mut keys = Keyboard::default();
        let mut sent = Vec::new();
        let mut send = |k, down| sent.push((k, down));
        let mut letter = KeyPress::char("a");
        letter.physical_key = Some(PhysicalKey::Code(KeyCode::KeyA));
        keys.stroke(&letter, true, false, &mut send);
        letter.logical_key = Key::Character("A".into());
        keys.stroke(&letter, false, false, &mut send);
        let mut shift = KeyPress::named(NamedKey::Shift);
        shift.physical_key = Some(PhysicalKey::Code(KeyCode::ShiftRight));
        keys.stroke(&shift, true, false, &mut send);
        keys.stroke(&shift, false, false, &mut send);
        assert_eq!(
            sent,
            [(97, true), (97, false), (0xffe2, true), (0xffe2, false)]
        );
        assert_eq!(symbol(&KeyPress::char("한")), Some(0x0100_d55c));
        assert_eq!(symbol(&KeyPress::named(NamedKey::F24)), Some(0xffd5));
    }
}
