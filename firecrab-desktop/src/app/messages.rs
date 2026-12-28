//! Routine messages expire. Errors stay until the user closes them.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, Rect, TextLayout, TextStyle, layer, rgb};

use crate::cli::{Issue, Repair};
use crate::icons::Icon;
use crate::session::inside::Key;
use crate::words::{Words, label};

struct Message {
    serial: usize,
    vm: Option<String>,
    /// The failed row that also shows this error.
    key: Option<Key>,
    text: String,
    issue: Option<Issue>,
    until: Option<Instant>,
}

impl Message {
    fn close(&self) -> Id {
        Id::of(("close-error", self.serial))
    }

    fn repair(&self) -> Id {
        Id::of(("error-repair", self.serial))
    }

    fn details(&self) -> Id {
        Id::of(("error-details", self.serial))
    }
}

#[derive(Default)]
pub(super) struct Messages {
    items: Vec<Message>,
    next_serial: usize,
    previous: Option<Id>,
    pub(super) question_top: Option<f32>,
    pub(super) tip_height: f32,
}

impl Messages {
    pub fn push(&mut self, text: String, failed: bool) {
        self.add(None, None, text, failed, None);
    }

    /// An error of `key` shows only while its row is not on the screen.
    pub fn guest_error(&mut self, vm: String, key: Option<Key>, text: String) {
        self.add(Some(vm), key, text, true, None);
    }

    pub fn clear_guest(&mut self, vm: &str) {
        self.items.retain(|m| m.vm.as_deref() != Some(vm));
    }

    /// Drops the errors whose row was closed or replaced.
    pub fn keep_guest(&mut self, current: impl Fn(&Key) -> bool) {
        self.items.retain(|m| m.key.as_ref().is_none_or(&current));
    }

    pub fn issue(&mut self, issue: Issue) {
        self.add(None, None, issue.text.clone(), true, Some(issue));
    }

    fn add(
        &mut self,
        vm: Option<String>,
        key: Option<Key>,
        text: String,
        failed: bool,
        issue: Option<Issue>,
    ) {
        if failed {
            let errors = self.items.iter().filter(|m| m.until.is_none());
            if errors.clone().any(|m| {
                m.text == text
                    && m.vm == vm
                    && m.key == key
                    && m.issue.as_ref().and_then(|i| i.title.as_ref())
                        == issue.as_ref().and_then(|i| i.title.as_ref())
            }) {
                return;
            }
            if errors.count() >= 4
                && let Some(first) = self.items.iter().position(|m| m.until.is_none())
            {
                self.items.remove(first);
            }
        }
        self.items.push(Message {
            serial: self.next_serial,
            vm,
            key,
            text,
            issue,
            until: (!failed).then(|| Instant::now() + Duration::from_secs(4)),
        });
        self.next_serial += 1;
    }

    pub fn resolved(
        &mut self,
        session: &crate::session::Session,
        snapshot: &crate::host::Snapshot,
    ) {
        for item in &mut self.items {
            if let Some(issue) = &mut item.issue {
                issue.refresh(session);
            }
        }
        self.items.retain(|item| {
            !item
                .issue
                .as_ref()
                .is_some_and(|issue| issue.resolved(snapshot))
        });
    }
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|m| m.until.is_none_or(|end| now < end));
        before != self.items.len()
    }

    pub fn focused(&self, ui: &Ui) -> bool {
        self.items.iter().any(|m| {
            m.until.is_none()
                && [m.close(), m.details(), m.repair()]
                    .into_iter()
                    .any(|id| ui.has_focus(id))
        })
    }

    pub fn keeps_focus(&self, ui: &Ui) -> bool {
        self.focused(ui) || self.previous.is_some_and(|id| ui.has_focus(id))
    }

    pub fn paint(
        &mut self,
        ui: &mut Ui,
        words: Words,
        dialog: bool,
        shown: &HashSet<Key>,
        marks: impl Fn(&str) -> Option<(crate::identity::Art, bool)>,
    ) -> Option<Response> {
        let question = self.question_top.take();
        let tip_height = std::mem::take(&mut self.tip_height);
        self.expire(ui.now());
        let hidden = |m: &Message| m.key.as_ref().is_some_and(|key| shown.contains(key));
        if self.items.iter().all(hidden) {
            if self.previous != ui.p.focused() {
                self.previous = None;
            }
            return None;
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
        let mut bottom = question.map_or(bounds.bottom() - 18. - tip_height, |y| y - 8.);
        let mut closed = None;
        let mut response = None;
        ui.on_layer(layer::TOP, |ui| {
            for (index, item) in self.items.iter().enumerate().rev() {
                if hidden(item) {
                    continue;
                }
                let error = item.until.is_none();
                let badge = item.vm.as_deref().and_then(&marks);
                let icon_width = if badge.is_some() { 24. } else { 0. };
                let padding = icon_width + if error { 14. + 8. + 24. + 6. } else { 28. };
                let fallback;
                let issue = if let Some(known) = &item.issue {
                    Some(known)
                } else if error {
                    fallback = crate::cli::explain(&item.text, words, None);
                    Some(&fallback)
                } else {
                    None
                };
                let text = issue.map_or(item.text.as_str(), |i| i.text.as_str());
                let layout = three_lines(ui, text, style, max - padding);
                let mut actions = Vec::new();
                if let Some(repair) = issue.and_then(|i| i.repair.as_ref()) {
                    actions.push((item.repair(), repair.label(words)));
                }
                let details = item.details();
                if issue.is_some_and(|i| i.details.is_some()) {
                    actions.push((details, words.t("word.details")));
                }
                let width = actions
                    .iter()
                    .map(|(_, label)| ui.text(label, style).width.ceil() + 30.)
                    .sum::<f32>()
                    .min(max - 28.);
                let heading = issue
                    .and_then(|i| i.title.as_deref())
                    .map(|title| three_lines(ui, title, style.weight(650), max - padding));
                let extra = heading.as_ref().map_or(0., |h| h.height + 3.);
                let w = (layout.width.max(heading.as_ref().map_or(0., |h| h.width)) + padding)
                    .max(width + 28.);
                let h = extra + layout.height + if actions.is_empty() { 20. } else { 56. };
                let r = Rect::new(bounds.right() - 18. - w, bottom - h, w, h);
                let (bg, fg) = if error {
                    (t.danger_bg, rgb(0xffffff))
                } else {
                    (t.ink, t.page)
                };
                ui.p.shadow(r, 9., 14., t.shadow);
                ui.p.rounded(r, 9., bg);
                if let Some((art, on)) = badge {
                    art.paint(ui, Rect::new(r.x + 14., r.y + 11., 16., 16.), bg, on);
                }
                if let Some(heading) = heading {
                    ui.p.draw_text(&heading, r.x + 14. + icon_width, r.y + 10., fg);
                }
                ui.p.draw_text(&layout, r.x + 14. + icon_width, r.y + 10. + extra, fg);
                let mut x = r.x + 14.;
                for (id, label) in actions {
                    let width = (ui.text(label, style).width.ceil() + 24.).min(r.right() - x - 8.);
                    let at = Rect::new(x, r.bottom() - 38., width, 28.);
                    ui.p.rounded(
                        at,
                        6.,
                        fg.with_alpha(if ui.hovered(id) || ui.has_focus(id) {
                            0.25
                        } else {
                            0.15
                        }),
                    );
                    ui.label(
                        at.inset(12., 0., 0., 0.),
                        &crate::look::isolate(label),
                        style,
                        fg,
                    );
                    if activate(ui, id, at, dialog)
                        && !dialog
                        && let Some(problem) = issue
                    {
                        if id == details {
                            response = problem.details.clone().map(Response::Details);
                        } else {
                            closed = Some(index);
                            response = problem.repair.clone().map(Response::Repair);
                        }
                    }
                    x += width + 6.;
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
        response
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

pub(super) enum Response {
    Details(String),
    Repair(Repair),
}

impl super::Desktop {
    pub(super) fn respond(&mut self, ui: &mut Ui, action: Response) {
        match action {
            Response::Details(raw) => {
                self.dialog = Some(super::Dialog::Details(raw, Default::default()))
            }
            Response::Repair(Repair::Boot(id)) => self.open_boot_log(ui, &id),
            Response::Repair(Repair::Service) => self.act(crate::host::Action::StartService),
            Response::Repair(Repair::Update) => self.open_group("update"),
            Response::Repair(Repair::Stop(vm)) if self.can_stop(&vm) => {
                if self.session.stop_question(&vm).is_some() {
                    self.ask_to_stop(vm)
                } else {
                    self.act(crate::host::Action::Stop(vm))
                }
            }
            _ => {}
        }
    }

    pub(super) fn details_dialog(
        &mut self,
        ui: &mut Ui,
        raw: String,
        mut scroll: super::ScrollState,
    ) -> Option<super::Dialog> {
        let mut close = false;
        let width = (ui.bounds().w - 36.).min(580.);
        let escape = super::dialog(ui, Id::of("error-dialog"), width, |ui, r| {
            let mut y = r.y + super::title(ui, r, self.words.t("word.details"));
            let at = Rect::new(r.x, y, r.w, (ui.bounds().h * 0.45).min(310.));
            super::scroll_view(ui, Id::of("error-scroll"), at, &mut scroll, |ui, area| {
                super::selectable_text(
                    ui,
                    Id::of("error-text"),
                    super::Point::new(area.x, area.y),
                    area.w,
                    &raw,
                    ui.style().mono().with_size(12.),
                    ui.theme.ink,
                )
            });
            y = at.bottom() + 14.;
            let mut tools = super::Tools {
                right: r.right(),
                middle: y + 14.,
            };
            close = tools.button(
                ui,
                Id::of("close-details"),
                self.words.t(label::CLOSE),
                super::Kind::Soft,
                true,
            );
            if tools.button(
                ui,
                Id::of("copy-details"),
                self.words.t(label::COPY),
                super::Kind::Strong,
                true,
            ) {
                ui.p.clipboard().write(raw.clone());
                self.messages.push(self.words.copied(None), false);
            }
            y - r.y + 28.
        });
        (!close && !escape).then_some(super::Dialog::Details(raw, scroll))
    }
}

pub(super) fn controls(ui: &mut Ui, at: Rect, words: Words, issue: &Issue) -> Option<Response> {
    controls_with_id(ui, at, words, issue, Id::of("show-details"))
}

pub(super) fn controls_with_id(
    ui: &mut Ui,
    at: Rect,
    words: Words,
    issue: &Issue,
    details: Id,
) -> Option<Response> {
    let mut tools = super::Tools {
        right: at.right(),
        middle: at.y + 14.,
    };
    if let Some(raw) = &issue.details
        && tools.button(
            ui,
            details,
            words.t("word.details"),
            super::Kind::Soft,
            true,
        )
    {
        return Some(Response::Details(raw.clone()));
    }
    if let Some(repair) = &issue.repair
        && tools.button(
            ui,
            Id::of("repair"),
            repair.label(words),
            super::Kind::Soft,
            true,
        )
    {
        return Some(Response::Repair(repair.clone()));
    }
    None
}

#[test]
fn errors_with_the_same_text_have_separate_controls() {
    let mut messages = Messages::default();
    for name in ["dev", "web"] {
        messages.issue(Issue {
            title: Some(name.into()),
            text: "missing".into(),
            ..Issue::default()
        });
    }
    assert_ne!(messages.items[0].close(), messages.items[1].close());
}
