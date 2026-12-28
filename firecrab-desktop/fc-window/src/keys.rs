use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::AsFd;

use fc_wire::Levels;
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_server::protocol::wl_keyboard::{KeymapFormat, WlKeyboard};

const SPECIAL: &[(u32, &str)] = &[
    (1, "Escape"),
    (14, "BackSpace"),
    (15, "Tab"),
    (28, "Return"),
    (29, "Control_L"),
    (42, "Shift_L"),
    (54, "Shift_R"),
    (55, "KP_Multiply"),
    (56, "Alt_L"),
    (58, "Caps_Lock"),
    (69, "Num_Lock"),
    (70, "Scroll_Lock"),
    (71, "KP_Home, KP_7"),
    (72, "KP_Up, KP_8"),
    (73, "KP_Prior, KP_9"),
    (74, "KP_Subtract"),
    (75, "KP_Left, KP_4"),
    (76, "KP_Begin, KP_5"),
    (77, "KP_Right, KP_6"),
    (78, "KP_Add"),
    (79, "KP_End, KP_1"),
    (80, "KP_Down, KP_2"),
    (81, "KP_Next, KP_3"),
    (82, "KP_Insert, KP_0"),
    (83, "KP_Delete, KP_Decimal"),
    (85, "Zenkaku_Hankaku"),
    (89, "backslash, underscore"),
    (90, "Katakana"),
    (91, "Hiragana"),
    (92, "Henkan"),
    (93, "Hiragana_Katakana"),
    (94, "Muhenkan"),
    (95, "KP_Separator"),
    (96, "KP_Enter"),
    (97, "Control_R"),
    (98, "KP_Divide"),
    (99, "Print"),
    (100, "ISO_Level3_Shift"),
    (102, "Home"),
    (103, "Up"),
    (104, "Prior"),
    (105, "Left"),
    (106, "Right"),
    (107, "End"),
    (108, "Down"),
    (109, "Next"),
    (110, "Insert"),
    (111, "Delete"),
    (113, "XF86AudioMute"),
    (114, "XF86AudioLowerVolume"),
    (115, "XF86AudioRaiseVolume"),
    (117, "KP_Equal"),
    (119, "Pause"),
    (121, "KP_Separator"),
    (122, "Hangul"),
    (123, "Hangul_Hanja"),
    (124, "yen, bar"),
    (125, "Super_L"),
    (126, "Super_R"),
    (127, "Menu"),
    (139, "Menu"),
    (163, "XF86AudioNext"),
    (164, "XF86AudioPlay"),
    (165, "XF86AudioPrev"),
    (166, "XF86AudioStop"),
];

fn symbol(c: char) -> String {
    match c {
        '\n' | '\r' => "Return".into(),
        '\t' => "Tab".into(),
        ' '..='~' | '\u{a0}'..='\u{ff}' => format!("0x{:x}", c as u32),
        _ => format!("0x{:x}", 0x01000000 | c as u32),
    }
}

fn us(code: u32) -> Option<[char; 2]> {
    for (start, plain, shift) in [
        (2, "1234567890-=", "!@#$%^&*()_+"),
        (16, "qwertyuiop[]", "QWERTYUIOP{}"),
        (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
        (57, " ", " "),
        (86, "<", ">"),
    ] {
        if let Some(i) = code.checked_sub(start)
            && let Some(c) = plain.chars().nth(i as usize)
        {
            return Some([c, shift.chars().nth(i as usize)?]);
        }
    }
    None
}

#[derive(Default)]
pub(crate) struct Keys {
    layout: BTreeMap<u32, [Option<char>; 4]>,
    spare: Vec<char>,
    next: usize,
}

impl Keys {
    pub fn layout(&mut self, keys: Vec<Levels>) {
        self.layout.clear();
        for (code, a, b, c, d) in keys {
            // Learning a digit here would replace its Num Lock navigation level.
            if (1..200).contains(&code)
                && !SPECIAL
                    .iter()
                    .any(|(n, name)| *n == code && name.starts_with("KP_"))
            {
                self.layout.insert(code, [a, b, c, d]);
            }
        }
    }

    pub fn codes(&mut self, chars: impl Iterator<Item = char>) -> (Vec<u32>, bool) {
        let mut changed = false;
        let mut codes = vec![];
        for c in chars.take(24) {
            // Do not evict a symbol the client has yet to receive.
            while codes.contains(&(200 + self.next as u32)) {
                self.next = (self.next + 1) % 48;
            }
            let (code, new) = self.spare(c);
            changed |= new;
            codes.push(code);
        }
        (codes, changed)
    }

    fn spare(&mut self, c: char) -> (u32, bool) {
        if let Some(i) = self.spare.iter().position(|&s| s == c) {
            return (200 + i as u32, false);
        }
        let i = self.next;
        if i < self.spare.len() {
            self.spare[i] = c;
        } else {
            self.spare.push(c);
        }
        self.next = (i + 1) % 48;
        (200 + i as u32, true)
    }

    fn levels(&self, code: u32) -> Option<(String, String, &'static str)> {
        if code >= 200 {
            let sym = symbol(*self.spare.get(code as usize - 200)?);
            return Some((sym.clone(), sym, "ONE_LEVEL"));
        }
        let [l1, l2, l3, l4] = self.layout.get(&code).copied().unwrap_or_default();
        if let Some([a, b]) = us(code).or_else(|| l1.map(|a| [a, l2.unwrap_or(a)])) {
            let first = l1.unwrap_or(a);
            let upper = l2.unwrap_or_else(|| {
                if first == a {
                    b
                } else {
                    first.to_uppercase().next().unwrap_or(first)
                }
            });
            let kind = if first.is_alphabetic() {
                "ALPHABETIC"
            } else {
                "FOUR_LEVEL"
            };
            let keys = [first, upper, l3.unwrap_or(first), l4.unwrap_or(upper)]
                .map(symbol)
                .join(", ");
            return Some((keys, [a, b, a, b].map(symbol).join(", "), kind));
        }
        let name = match code {
            59..=68 => format!("F{}", code - 58),
            87..=88 => format!("F{}", code - 76),
            183..=194 => format!("F{}", code - 170),
            15 => "Tab, ISO_Left_Tab".into(),
            _ => SPECIAL.iter().find(|(n, _)| *n == code)?.1.to_owned(),
        };
        let kind = if !name.contains(',') {
            "ONE_LEVEL"
        } else if (71..=83).contains(&code) {
            "KEYPAD"
        } else {
            "TWO_LEVEL"
        };
        Some((name.clone(), name, kind))
    }

    fn map(&self) -> String {
        let mut text = String::from("xkb_keymap { xkb_keycodes \"fc\" { minimum=8; maximum=255;\n");
        let mut symbols = String::new();
        for n in 1..248 {
            let Some((first, second, kind)) = self.levels(n) else {
                continue;
            };
            let _ = writeln!(text, "<K{n}> = {};", n + 8);
            let _ = writeln!(
                symbols,
                "key <K{n}> {{ type=\"{kind}\", [ {first} ], [ {second} ] }};"
            );
        }
        text.push_str(r#"};
xkb_types "fc" {
 type "ONE_LEVEL" { modifiers=None; map[None]=Level1; };
 type "TWO_LEVEL" { modifiers=Shift; map[Shift]=Level2; };
 type "KEYPAD" { modifiers=Shift+Mod2; map[Mod2]=Level2; };
 type "FOUR_LEVEL" { modifiers=Shift+Mod5; map[Shift]=Level2; map[Mod5]=Level3; map[Shift+Mod5]=Level4; };
 type "ALPHABETIC" { modifiers=Shift+Lock+Mod5;
 map[Shift]=Level2; map[Lock]=Level2; map[Shift+Lock]=Level1;
 map[Mod5]=Level3; map[Shift+Mod5]=Level4; map[Lock+Mod5]=Level4; map[Shift+Lock+Mod5]=Level3; };
};
xkb_compatibility "fc" {};
xkb_symbols "fc" {
 name[Group1]="Local"; name[Group2]="US";
 modifier_map Shift { <K42>, <K54> };
 modifier_map Lock { <K58> };
 modifier_map Control { <K29>, <K97> };
 modifier_map Mod1 { <K56> };
 modifier_map Mod2 { <K69> };
 modifier_map Mod4 { <K125>, <K126> };
 modifier_map Mod5 { <K100> };
"#);
        text.push_str(&symbols);
        text.push_str("}; };\0");
        text
    }

    pub fn send(&self, keyboard: &WlKeyboard) -> io::Result<()> {
        let text = self.map();
        let mut file = File::from(memfd_create("fc-keys", MemfdFlags::CLOEXEC)?);
        file.write_all(text.as_bytes())?;
        keyboard.keymap(KeymapFormat::XkbV1, file.as_fd(), text.len() as u32);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
