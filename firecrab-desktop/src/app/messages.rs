//! Routine messages expire. Errors stay until the user closes them.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, Rect, TextLayout, TextStyle, layer, rgb};

use crate::icons::Icon;
use crate::session::inside::Key;
use crate::words::{Words, label};

struct Message {
    vm: Option<String>,
    /// The failed row that also shows this error.
    key: Option<Key>,
    text: String,
    until: Option<Instant>,
}

impl Message {
    fn close(&self) -> Id {
        let id = Id::of(("close-error", self.text.as_str()));
        match &self.key {
            Some(key) => id.with(key),
            None => id,
        }
    }
}

#[derive(Default)]
pub(super) struct Messages {
    items: Vec<Message>,
    previous: Option<Id>,
}

impl Messages {
    pub fn push(&mut self, text: String, failed: bool) {
        self.add(None, None, text, failed);
    }

    /// An error of `key` shows only while its row is not on the screen.
    pub fn guest_error(&mut self, vm: String, key: Option<Key>, text: String) {
        self.add(Some(vm), key, text, true);
    }

    pub fn clear_guest(&mut self, vm: &str) {
        self.items.retain(|m| m.vm.as_deref() != Some(vm));
    }

    /// Drops the errors whose row was closed or replaced.
    pub fn keep_guest(&mut self, current: impl Fn(&Key) -> bool) {
        self.items.retain(|m| m.key.as_ref().is_none_or(&current));
    }

    fn add(&mut self, vm: Option<String>, key: Option<Key>, text: String, failed: bool) {
        if failed {
            let errors = self.items.iter().filter(|m| m.until.is_none());
            if errors
                .clone()
                .any(|m| m.text == text && m.vm == vm && m.key == key)
            {
                return;
            }
            if errors.count() >= 4
                && let Some(first) = self.items.iter().position(|m| m.until.is_none())
            {
                self.items.remove(first);
            }
        }
        self.items.push(Message {
            vm,
            key,
            text,
            until: (!failed).then(|| Instant::now() + Duration::from_secs(4)),
        });
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|m| m.until.is_none_or(|end| now < end));
        before != self.items.len()
    }

    pub fn focused(&self, ui: &Ui) -> bool {
        ui.has_focus(Id::of("service-update"))
            || self
                .items
                .iter()
                .any(|m| m.until.is_none() && ui.has_focus(m.close()))
    }

    pub fn keeps_focus(&self, ui: &Ui) -> bool {
        self.focused(ui) || self.previous.is_some_and(|id| ui.has_focus(id))
    }

    pub fn paint(&mut self, ui: &mut Ui, words: Words, dialog: bool, shown: &HashSet<Key>) -> bool {
        self.expire(ui.now());
        let hidden = |m: &Message| m.key.as_ref().is_some_and(|key| shown.contains(key));
        if self.items.iter().all(hidden) {
            if self.previous != ui.p.focused() {
                self.previous = None;
            }
            return false;
        }
        if !self.focused(ui) {
            self.previous = ui.p.focused();
        }
        if let Some(next) = self.items.iter().filter_map(|m| m.until).min() {
            ui.repaint_at(next);
        }
        let t = ui.theme;
        let bounds = ui.bounds();
        let max = 420_f32.min(bounds.w - 36.);
        let style = ui.style().with_size(13.5);
        let mut bottom = bounds.bottom() - 18.;
        let mut closed = None;
        let mut update = false;
        ui.on_layer(layer::TOP, |ui| {
            for (index, item) in self.items.iter().enumerate().rev() {
                if hidden(item) {
                    continue;
                }
                let error = item.until.is_none();
                let padding = if error { 14. + 8. + 24. + 6. } else { 28. };
                let older = error && crate::host::older_service(&item.text);
                let text = if older {
                    words.t("guest.needs_update")
                } else {
                    &item.text
                };
                let layout = three_lines(ui, text, style, max - padding);
                let action = words.t("group.update.name");
                let width = if older {
                    (ui.text(action, style).width.ceil() + 24.).min(max - 28.)
                } else {
                    0.
                };
                let w = (layout.width + padding).max(width + 28.);
                let h = layout.height + if older { 56. } else { 20. };
                let r = Rect::new(bounds.right() - 18. - w, bottom - h, w, h);
                let (bg, fg) = if error {
                    (t.danger_bg, rgb(0xffffff))
                } else {
                    (t.ink, t.page)
                };
                ui.p.shadow(r, 9., 14., t.shadow);
                ui.p.rounded(r, 9., bg);
                ui.p.draw_text(&layout, r.x + 14., r.y + 10., fg);
                if older {
                    let id = Id::of("service-update");
                    let at = Rect::new(r.x + 14., r.bottom() - 38., width, 28.);
                    ui.p.rounded(
                        at,
                        6.,
                        fg.with_alpha(
                            if ui.hovered(id) || ui.focus_visible() && ui.has_focus(id) {
                                0.25
                            } else {
                                0.15
                            },
                        ),
                    );
                    ui.label(
                        at.inset(12., 0., 0., 0.),
                        &crate::look::isolate(action),
                        style,
                        fg,
                    );
                    if activate(ui, id, at, dialog) {
                        closed = Some(index);
                        update = true;
                    }
                }
                if error && close_button(ui, item.close(), r, words, dialog) {
                    closed = Some(index);
                }
                bottom = r.y - 8.;
            }
        });
        if let Some(index) = closed {
            self.items.remove(index);
            ui.focus(self.previous);
            ui.repaint();
        }
        update
    }
}

/// A notice is short: a longer sentence ends in "…" on its third line.
fn three_lines(ui: &mut Ui, text: &str, style: TextStyle, width: f32) -> TextLayout {
    let mut layout = |text: &str| {
        ui.p.layout_wrapped(&crate::look::isolate(text), style, width)
    };
    let whole = layout(text);
    let most = layout("X").height * 3. + 1.;
    if whole.height <= most {
        return whole;
    }
    let ends: Vec<_> = text.char_indices().map(|(at, _)| at).collect();
    let shortened = |count: usize| format!("{}…", text[..ends[count]].trim_end());
    let (mut fits, mut over) = (0, ends.len() - 1);
    while over - fits > 1 {
        let middle = (fits + over) / 2;
        if layout(&shortened(middle)).height <= most {
            fits = middle;
        } else {
            over = middle;
        }
    }
    layout(&shortened(fits))
}

fn close_button(ui: &mut Ui, id: Id, card: Rect, words: Words, dialog: bool) -> bool {
    let at = Rect::new(card.right() - 30., card.y + 6., 24., 24.);
    let white = rgb(0xffffff);
    if ui.hovered(id) || ui.focus_visible() && ui.has_focus(id) {
        ui.p.rounded(at, 5., white.with_alpha(0.16));
    }
    ui.p.icon(Icon::Close.id(), at.center(12., 12.), white);
    ui.tooltip(id, at, &crate::look::isolate(words.of(label::CLOSE)));
    activate(ui, id, at, dialog)
}

fn activate(ui: &mut Ui, id: Id, at: Rect, dialog: bool) -> bool {
    ui.p.hitbox(at, id, CursorIcon::Pointer);
    // A focusable on TOP would trap Tab in the messages.
    ui.on_layer(if dialog { layer::MODAL } else { layer::BASE }, |ui| {
        ui.focusable(id, FocusKind::Activate, at, 5.);
    });
    ui.clicked(id)
}

#[test]
fn routine_messages_last_four_seconds_and_errors_have_no_deadline() {
    let mut messages = Messages::default();
    let before = Instant::now();
    messages.push("done".into(), false);
    messages.push("disk full".into(), true);
    let end = messages.items[0].until.unwrap();
    assert!(end >= before + Duration::from_secs(4));
    assert!(end <= Instant::now() + Duration::from_secs(4));
    assert!(!messages.expire(end - Duration::from_millis(1)));
    assert!(messages.expire(end));
    assert!(!messages.expire(end + Duration::from_secs(3600)));
    assert_eq!(messages.items.len(), 1);
    assert_eq!(messages.items[0].text, "disk full");
}
