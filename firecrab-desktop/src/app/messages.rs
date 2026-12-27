//! Routine messages expire. Errors stay until the user closes them.

use std::time::{Duration, Instant};

use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, Rect, layer, rgb};

use crate::icons::Icon;
use crate::words::{Words, label};

struct Message {
    vm: Option<String>,
    text: String,
    until: Option<Instant>,
}

impl Message {
    fn close(&self) -> Id {
        Id::of(("close-error", self.text.as_str()))
    }
}

#[derive(Default)]
pub(super) struct Messages {
    items: Vec<Message>,
    previous: Option<Id>,
}

impl Messages {
    pub fn push(&mut self, text: String, failed: bool) {
        self.add(None, text, failed);
    }

    pub fn guest_error(&mut self, vm: String, text: String) {
        self.add(Some(vm), text, true);
    }

    pub fn clear_guest(&mut self, vm: &str) {
        self.items.retain(|m| m.vm.as_deref() != Some(vm));
    }

    fn add(&mut self, vm: Option<String>, text: String, failed: bool) {
        if failed {
            let errors = self.items.iter().filter(|m| m.until.is_none());
            if errors.clone().any(|m| m.text == text && m.vm == vm) {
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

    pub fn paint(&mut self, ui: &mut Ui, words: Words, dialog: bool) -> bool {
        self.expire(ui.now());
        if self.items.is_empty() {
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
                let error = item.until.is_none();
                let padding = if error { 14. + 8. + 24. + 6. } else { 28. };
                let older = error && crate::host::older_service(&item.text);
                let text = if older {
                    words.t("guest.needs_update")
                } else {
                    &item.text
                };
                let layout =
                    ui.p.layout_wrapped(&crate::look::isolate(text), style, max - padding);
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
