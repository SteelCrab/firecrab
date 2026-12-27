use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

const MODIFIERS: [(u32, u32, &str); 8] = [
    (0xffe1, 1, "Shift"),
    (0xffe2, 1, "Shift"),
    (0xffe3, 4, "Control"),
    (0xffe4, 4, "Control"),
    (0xffe9, 8, "Mod1"),
    (0xffea, 8, "Mod1"),
    (0xffeb, 64, "Mod4"),
    (0xffec, 64, "Mod4"),
];

pub struct Keys {
    device: ZwpVirtualKeyboardV1,
    map: Vec<u32>,
    held: Vec<u32>,
}

fn symbol(ch: char) -> u32 {
    match ch {
        '\r' | '\n' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => ch as u32,
        _ => 0x1000000 | ch as u32,
    }
}

impl Keys {
    pub fn new(device: ZwpVirtualKeyboardV1) -> io::Result<Self> {
        let mut keys = Self {
            device,
            map: vec![],
            held: vec![],
        };
        keys.upload(
            0,
            (32..=126)
                .chain(0xff50..=0xff57)
                .chain([0xff08, 0xff09, 0xff0d, 0xff1b, 0xffff]),
        )?;
        Ok(keys)
    }

    fn upload(&mut self, now: u32, chars: impl Iterator<Item = u32>) -> io::Result<()> {
        release_non_modifiers(&mut self.held, &self.map, |code| {
            self.device.key(now, code, 0)
        });
        let mut map: Vec<_> = MODIFIERS.iter().map(|m| m.0).collect();
        for sym in chars {
            if map.len() >= 208 {
                break;
            }
            if !map.contains(&sym) {
                map.push(sym);
            }
        }
        let mut layout =
            String::from("xkb_keymap { xkb_keycodes \"fc\" { minimum=8; maximum=255;\n");
        let mut symbols = String::new();
        for (i, sym) in map.iter().enumerate() {
            let _ = writeln!(layout, "<K{i}> = {};", i + 9);
            let _ = writeln!(symbols, "key <K{i}> {{ [ 0x{sym:x} ] }};");
            if let Some((_, _, name)) = MODIFIERS.get(i) {
                let _ = writeln!(symbols, "modifier_map {name} {{ <K{i}> }};");
            }
        }
        layout.push_str("}; xkb_types \"fc\" { type \"ONE_LEVEL\" { modifiers=None; map[None]=Level1; }; }; xkb_compatibility \"fc\" {}; xkb_symbols \"fc\" {\n");
        layout.push_str(&symbols);
        layout.push_str("}; };\0");
        let mut file = File::from(memfd_create("fc-keys", MemfdFlags::CLOEXEC)?);
        file.write_all(layout.as_bytes())?;
        self.device.keymap(1, file.as_fd(), layout.len() as u32);
        self.map = map;
        self.modifiers();
        Ok(())
    }

    fn modifiers(&self) {
        let mask = MODIFIERS
            .iter()
            .filter(|(s, _, _)| self.held.contains(s))
            .fold(0, |m, item| m | item.1);
        self.device.modifiers(mask, 0, 0, 0);
    }

    fn code(&self, sym: u32) -> Option<u32> {
        self.map
            .iter()
            .position(|v| *v == sym)
            .map(|i| i as u32 + 1)
    }

    pub fn key(&mut self, now: u32, sym: u32, down: bool) -> io::Result<()> {
        if self.held.contains(&sym) == down {
            return Ok(());
        }
        if self.held.len() >= 32 && down {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.code(sym).is_none() {
            self.upload(now, std::iter::once(sym))?;
        }
        let code = self.code(sym).ok_or(io::ErrorKind::InvalidInput)?;
        self.device.key(now, code, u32::from(down));
        if down {
            self.held.push(sym);
        } else {
            self.held.retain(|s| *s != sym);
        }
        self.modifiers();
        Ok(())
    }

    pub fn release(&mut self, now: u32) -> io::Result<()> {
        while let Some(sym) = self.held.last().copied() {
            self.key(now, sym, false)?;
        }
        Ok(())
    }

    pub fn type_some(&mut self, now: u32, text: &str) -> io::Result<usize> {
        let mut count = 0;
        // Leave a chance to take over between batches, even for very long text.
        for ch in text.chars().take(12) {
            let sym = symbol(ch);
            if self.code(sym).is_none() {
                if count > 0 {
                    break;
                }
                self.upload(now, text.chars().map(symbol))?;
            }
            let code = self.code(sym).ok_or(io::ErrorKind::InvalidInput)?;
            self.device.key(now, code, 1);
            self.device.key(now, code, 0);
            count += ch.len_utf8();
        }
        Ok(count)
    }
}

fn release_non_modifiers(held: &mut Vec<u32>, map: &[u32], mut release: impl FnMut(u32)) {
    held.retain(|key| {
        if MODIFIERS.iter().any(|m| m.0 == *key) {
            return true;
        }
        if let Some(i) = map.iter().position(|sym| sym == key) {
            release(i as u32 + 1);
        }
        false
    });
}

#[cfg(test)]
#[test]
fn switching_layouts_releases_letters_with_their_original_codes_but_keeps_shift() {
    let mut held = vec![0xffe1, 97, 98];
    let mut released = vec![];
    release_non_modifiers(&mut held, &[0xffe1, 33, 34, 98, 97], |code| {
        released.push(code)
    });
    assert_eq!(held, [0xffe1]);
    assert_eq!(released, [5, 4]);
}
