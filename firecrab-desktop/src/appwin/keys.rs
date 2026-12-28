mod code;

use std::collections::{BTreeMap, BTreeSet};

use fc_wire::{Host, Levels};
use podbag_ui::winit::event::KeyEvent;
use podbag_ui::winit::keyboard::{Key, ModifiersState, NamedKey};
use podbag_ui::winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

#[derive(Clone, Copy, Default, PartialEq)]
struct Mods {
    shift: bool,
    ctrl: bool,
    alt: bool,
    logo: bool,
    level3: bool,
    caps: bool,
    num: bool,
}

impl Mods {
    fn packet(self) -> Host {
        let Self {
            shift,
            ctrl,
            alt,
            logo,
            level3,
            caps,
            num,
        } = self;
        Host::Mods {
            shift,
            ctrl,
            alt,
            logo,
            level3,
            caps,
            num,
        }
    }
}

#[derive(Default)]
pub(super) struct Keys {
    mac: bool,
    infer: bool,
    terminal: bool,
    mods: Mods,
    sent: Mods,
    held: BTreeMap<u32, u32>,
    buttons: BTreeSet<u32>,
    layout: BTreeMap<u32, [Option<char>; 4]>,
    dead: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Close,
    Quit,
    Hide,
    Minimize,
    Next,
    System,
}

#[derive(Default)]
pub(super) struct Input {
    pub packets: Vec<Host>,
    pub action: Option<Action>,
    pub paste: bool,
}

fn one(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let first = chars.next()?;
    (chars.next().is_none() && !first.is_control()).then_some(first)
}

fn character(key: &Key) -> Option<char> {
    match key {
        Key::Character(s) => one(s),
        Key::Named(NamedKey::Space) => Some(' '),
        _ => None,
    }
}

#[derive(Default)]
struct Stroke<'a> {
    code: u32,
    base: Option<char>,
    logical: Option<char>,
    text: Option<&'a str>,
    dead: bool,
    graph: bool,
    named: Option<NamedKey>,
}

impl Keys {
    pub fn new(terminal: bool) -> Self {
        Self {
            mac: cfg!(target_os = "macos"),
            infer: cfg!(target_os = "linux"),
            terminal,
            ..Default::default()
        }
    }

    pub fn event(&mut self, event: &KeyEvent, preedit: bool) -> Input {
        if event.repeat {
            return Input::default();
        }
        let code = code::evdev(event.physical_key).unwrap_or_default();
        if !event.state.is_pressed() {
            return Input {
                packets: self.release(code),
                ..Default::default()
            };
        }
        if preedit || event.logical_key == Key::Named(NamedKey::Process) {
            return Input::default();
        }
        self.press(Stroke {
            code,
            base: character(&event.key_without_modifiers()),
            logical: character(&event.logical_key),
            text: event.text.as_deref(),
            dead: matches!(event.logical_key, Key::Dead(_)),
            named: match event.logical_key {
                Key::Named(n) => Some(n),
                _ => None,
            },
            graph: event.logical_key == Key::Named(NamedKey::AltGraph),
        })
    }

    pub fn modifiers(&mut self, state: ModifiersState) -> Vec<Host> {
        self.mods.shift = state.shift_key();
        self.mods.ctrl = state.control_key();
        self.mods.alt = state.alt_key();
        self.mods.logo = state.super_key();
        self.sync()
    }

    #[cfg(any(test, windows, target_os = "macos"))]
    pub fn locks(&mut self, caps: bool, num: bool) -> Vec<Host> {
        self.mods.caps = caps;
        self.mods.num = num;
        self.sync()
    }

    pub fn button(&mut self, button: u32, down: bool) -> Option<Host> {
        let changed = if down {
            self.buttons.insert(button)
        } else {
            self.buttons.remove(&button)
        };
        changed.then_some(Host::Button { button, down })
    }

    pub fn dragging(&self) -> bool {
        self.buttons.contains(&272)
    }

    fn effective(&self) -> Mods {
        let mut result = self.mods;
        if self.mac {
            result.ctrl |= result.logo;
            result.logo = false;
        }
        if result.level3 {
            result.alt = false;
            // Windows can report a synthetic Ctrl with AltGr.
            result.ctrl &= self.held.contains_key(&29) || self.held.contains_key(&97);
        }
        result
    }

    fn sync(&mut self) -> Vec<Host> {
        let mut out = Vec::new();
        self.set(self.effective(), &mut out);
        out
    }

    fn set(&mut self, mods: Mods, packets: &mut Vec<Host>) {
        if self.sent != mods {
            self.sent = mods;
            packets.push(mods.packet());
        }
    }

    fn release(&mut self, code: u32) -> Vec<Host> {
        let mut packets = Vec::new();
        if let Some(sent) = self.held.remove(&code)
            && !self.held.values().any(|other| *other == sent)
        {
            packets.push(Host::Key {
                code: sent,
                down: false,
            });
        }
        if code == 100 {
            self.mods.level3 = false;
        }
        self.set(self.effective(), &mut packets);
        packets
    }

    pub fn release_keys(&mut self) -> Vec<Host> {
        self.dead = false;
        let keys = self.held.keys().copied().collect::<Vec<_>>();
        keys.into_iter()
            .flat_map(|code| self.release(code))
            .collect()
    }

    pub fn blur(&mut self) -> Vec<Host> {
        let mut packets = self.release_keys();
        packets.extend(
            std::mem::take(&mut self.buttons)
                .into_iter()
                .map(|button| Host::Button {
                    button,
                    down: false,
                }),
        );
        self.mods = Mods {
            caps: self.mods.caps,
            num: self.mods.num,
            ..Default::default()
        };
        self.set(self.mods, &mut packets);
        packets
    }

    fn shortcut(&self, command: Option<char>, code: u32) -> Option<Action> {
        if !(self.mac && self.mods.logo) {
            return None;
        }
        Some(match (command, code) {
            (Some('q'), _) => Action::Quit,
            (Some('w'), _) => Action::Close,
            (Some('h'), _) => Action::Hide,
            (Some('m'), _) => Action::Minimize,
            (Some('`'), _) | (None, 41) => Action::Next,
            (_, 15) => Action::System,
            _ => return None,
        })
    }

    fn learn(&mut self, key: &Stroke, level: usize) -> Option<Host> {
        let code = key.code;
        let base = key.base?;
        let defaults = code::us(code)
            .map(|(a, b)| [Some(a), Some(b), None, None])
            .unwrap_or_default();
        let old = self.layout.get(&code).copied().unwrap_or(defaults);
        let mut next = old;
        if next[0] != Some(base) {
            next = [Some(base), None, None, None];
        }
        if level != 0 && key.logical.is_some() {
            next[level] = key.logical;
        }
        if old == next {
            return None;
        }
        self.layout.insert(code, next);
        let keys: Vec<Levels> = self
            .layout
            .iter()
            .map(|(&code, &[a, b, c, d])| (code, a, b, c, d))
            .collect();
        Some(Host::Layout { keys })
    }

    fn infer_locks(&mut self, key: &Stroke<'_>) {
        if matches!(key.code, 71..=73 | 75..=77 | 79..=83) {
            self.mods.num = key
                .logical
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
        }
        if let (Some(base), Some(ch)) = (key.base, key.logical)
            && !self.mods.alt
            && !self.mods.level3
            && (ch.is_lowercase() || ch.is_uppercase())
            && base.to_lowercase().eq(ch.to_lowercase())
        {
            self.mods.caps = ch.is_uppercase() != self.mods.shift;
        }
    }

    fn press(&mut self, mut key: Stroke<'_>) -> Input {
        let mut input = Input::default();
        let physical = key.code;
        if let Some(named) = key.named
            && named != NamedKey::Space
            && (code::us(physical).is_some() || matches!(physical, 86 | 89 | 124))
        {
            let Some(mapped) = code::named(named) else {
                return input;
            };
            key.code = mapped;
            key.base = None;
            key.text = None;
        }
        if self.infer {
            self.infer_locks(&key);
        }
        let code = key.code;
        let letter = key
            .base
            .filter(char::is_ascii)
            .or_else(|| code::us(code).map(|(plain, _)| plain))
            .map(|ch| ch.to_ascii_lowercase());
        if let Some(action) = self.shortcut(letter, code) {
            input.action = Some(action);
            return input;
        }
        if key.dead {
            self.dead = true;
            return input;
        }
        if self.held.contains_key(&physical) {
            input.packets.extend(self.release(physical));
        }
        if code == 100 && key.graph {
            self.mods.level3 = true;
        }
        let mut mods = self.effective();
        if mods.alt
            && !mods.ctrl
            && !mods.logo
            && key.logical != key.base
            && key.logical.is_some_and(|ch| {
                if self.mac {
                    ch.is_ascii_punctuation()
                        && !self
                            .layout
                            .values()
                            .any(|levels| levels[..2].contains(&Some(ch)))
                } else {
                    self.held.contains_key(&100)
                }
            })
        {
            mods.alt = false;
            mods.level3 = true;
        }
        if self.mac && self.terminal && self.mods.logo && matches!(letter, Some('c' | 'v')) {
            mods.shift = true;
        }
        input.paste = !mods.alt
            && !mods.logo
            && !mods.level3
            && ((mods.ctrl && letter == Some('v')) || (!mods.ctrl && mods.shift && code == 110));
        let packets = &mut input.packets;
        let level = usize::from(mods.shift) + 2 * usize::from(mods.level3);
        let composing = self.dead && key.text.is_some();
        if composing || matches!(code, 1 | 14) {
            self.dead = false;
        }
        if !mods.ctrl && !mods.logo && !mods.alt && !mods.caps {
            if !composing
                && code != 0
                && let Some(packet) = self.learn(&key, level)
            {
                packets.push(packet);
            }
            let expected = self
                .layout
                .get(&code)
                .and_then(|symbols| symbols[level])
                .or_else(|| code::us(code).map(|(a, b)| if mods.shift { b } else { a }));
            if let Some(text) = key
                .text
                .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
                && (code == 0
                    || ((key.base.is_some() || composing)
                        && (one(text).is_none() || one(text) != expected)))
            {
                packets.push(Host::Commit { text: text.into() });
                return input;
            }
        }
        if code == 0 {
            return input;
        }
        let sent = match (self.mac, code) {
            (true, 125) => 29,
            (true, 126) => 97,
            _ => code,
        };
        self.set(mods, packets);
        if !self.held.values().any(|v| *v == sent) {
            packets.push(Host::Key {
                code: sent,
                down: true,
            });
        }
        self.held.insert(physical, sent);
        input
    }
}

#[cfg(test)]
mod tests;
