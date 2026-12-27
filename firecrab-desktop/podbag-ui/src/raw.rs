//! Ordered input for hitboxes that handle their own controls.

use crate::{Id, KeyPress, Point};
use std::collections::{HashMap, HashSet};
use winit::event::Ime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawButton {
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    Move(Point),
    Button {
        button: RawButton,
        down: bool,
        pos: Point,
    },
    Key {
        key: KeyPress,
        down: bool,
    },
    Ime(Ime),
    /// The keyboard or the window went away. Everything still pressed is up.
    Blur,
}

// A key press stays in the ordinary key list until the app has had a chance
// to use it as a shortcut. The index preserves its position among other events.
enum Pending {
    Press(usize),
    Event(Raw),
}

#[derive(Default)]
struct Field {
    painted: bool,
    blurred: bool,
    composing: bool,
    buttons: Vec<RawButton>,
    held: Vec<KeyPress>,
    pending: Vec<Pending>,
}

// Some layouts send the first composition stroke before the first preedit.
fn composition_key(key: &KeyPress) -> bool {
    use winit::keyboard::{Key, NamedKey};
    matches!(
        key.logical_key,
        Key::Named(NamedKey::Process) | Key::Dead(_)
    )
}

fn same_key(a: &KeyPress, b: &KeyPress) -> bool {
    match (a.physical_key, b.physical_key) {
        (Some(x), Some(y)) => x == y,
        _ => a.logical_key == b.logical_key,
    }
}

impl Field {
    fn push(&mut self, event: Raw) {
        self.pending.push(Pending::Event(event));
    }

    fn blur(&mut self) {
        if !self.blurred {
            self.blurred = true;
            self.composing = false;
            self.buttons.clear();
            self.push(Raw::Blur);
        }
    }

    fn read(&mut self, keys: &mut [(KeyPress, bool)]) -> Vec<Raw> {
        self.painted = true;
        let mut out = Vec::with_capacity(self.pending.len());
        for event in self.pending.drain(..) {
            match event {
                Pending::Press(i) => {
                    let Some((key, used)) = keys.get_mut(i) else {
                        continue;
                    };
                    if *used {
                        continue;
                    }
                    *used = true;
                    if !self.held.iter().any(|k| same_key(k, key)) {
                        self.held.push(key.clone());
                    }
                    out.push(Raw::Key {
                        key: key.clone(),
                        down: true,
                    });
                }
                Pending::Event(Raw::Key { key, down: false }) => {
                    if let Some(i) = self.held.iter().position(|k| same_key(k, &key)) {
                        self.held.swap_remove(i);
                        out.push(Raw::Key { key, down: false });
                    }
                }
                Pending::Event(Raw::Blur) => {
                    self.held.clear();
                    out.push(Raw::Blur);
                }
                Pending::Event(event) => out.push(event),
            }
        }
        out
    }
}

#[derive(Default)]
pub(crate) struct Router {
    fields: HashMap<Id, Field>,
    missing: HashSet<Id>,
    reserved: Vec<usize>,
    inactive: bool,
}

impl Router {
    pub fn read(&mut self, id: Id, keys: &mut [(KeyPress, bool)]) -> Vec<Raw> {
        let field = self.fields.entry(id).or_default();
        if self.missing.remove(&id) {
            field.blur();
        }
        field.read(keys)
    }

    pub fn finish(&mut self, focus: &mut Option<Id>) {
        self.reserved.clear();
        self.fields.retain(|&id, f| {
            if std::mem::take(&mut f.painted) {
                return true;
            }
            if *focus == Some(id) {
                *focus = None;
            }
            if !f.blurred || !f.pending.is_empty() {
                self.missing.insert(id);
            }
            false
        });
    }

    pub fn registered(&self, id: Option<Id>) -> bool {
        id.is_some_and(|id| self.fields.contains_key(&id))
    }

    pub fn active(&self) -> bool {
        !self.inactive
    }

    pub fn focus(&mut self, old: Option<Id>, new: Option<Id>) -> bool {
        if old == new {
            return false;
        }
        if let Some(f) = new.and_then(|id| self.fields.get_mut(&id)) {
            f.blurred = false;
        }
        if let Some(f) = old.and_then(|id| self.fields.get_mut(&id)) {
            f.blur();
            return true;
        }
        false
    }

    pub fn window_focus(&mut self, focused: bool, focus: Option<Id>) -> bool {
        self.inactive = !focused;
        let mut changed = false;
        for (&id, f) in &mut self.fields {
            if focused && Some(id) == focus {
                f.blurred = false;
            } else if !focused && (Some(id) == focus || !f.buttons.is_empty()) {
                f.blur();
                changed = true;
            }
        }
        changed || self.registered(focus)
    }

    pub fn motion(&mut self, pos: Point, hit: Option<Id>) -> bool {
        if self.inactive {
            return false;
        }
        let mut moved = false;
        for (&id, f) in &mut self.fields {
            if hit == Some(id) || !f.buttons.is_empty() {
                f.push(Raw::Move(pos));
                moved = true;
            }
        }
        moved
    }

    pub fn button(&mut self, button: RawButton, down: bool, pos: Point, hit: Option<Id>) -> bool {
        if self.inactive {
            return false;
        }
        if down {
            let Some(f) = hit.and_then(|id| self.fields.get_mut(&id)) else {
                return false;
            };
            f.blurred = false;
            f.buttons.push(button);
            f.push(Raw::Button { button, down, pos });
            return true;
        }
        for f in self.fields.values_mut() {
            if let Some(i) = f.buttons.iter().position(|b| *b == button) {
                f.buttons.swap_remove(i);
                f.push(Raw::Button { button, down, pos });
                return true;
            }
        }
        false
    }

    pub fn reserved(&self, i: usize) -> bool {
        self.reserved.binary_search(&i).is_ok()
    }

    pub fn press(&mut self, focus: Option<Id>, key: &KeyPress, index: usize) -> bool {
        if let Some(f) = focus.and_then(|id| self.fields.get_mut(&id)) {
            if self.inactive || f.composing || composition_key(key) {
                return false;
            }
            self.reserved.push(index);
            f.pending.push(Pending::Press(index));
        }
        true
    }

    pub fn release(&mut self, focus: Option<Id>, key: KeyPress) -> bool {
        let Some(f) = focus.and_then(|id| self.fields.get_mut(&id)) else {
            return false;
        };
        if self.inactive || composition_key(&key) {
            return false;
        }
        f.push(Raw::Key { key, down: false });
        true
    }

    pub fn ime(&mut self, focus: Option<Id>, ime: &Ime) -> bool {
        let Some(f) = focus.and_then(|id| self.fields.get_mut(&id)) else {
            return false;
        };
        if !self.inactive {
            f.composing = matches!(ime, Ime::Preedit(s, _) if !s.is_empty());
            f.push(Raw::Ime(ime.clone()));
        }
        true
    }
}
