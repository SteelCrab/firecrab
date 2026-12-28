use super::*;
use crate::tui::screen::{Button, wrap};

pub(super) struct Action {
    pub key: &'static str,
    pub run: Act,
    pub extra: Vec<(String, Act)>,
}

impl Action {
    pub fn menu_only(&self) -> bool {
        matches!(self.run, Act::Account(_, _, Account::Ready))
    }

    fn same_row(&self, other: &Self) -> bool {
        match (&self.run, &other.run) {
            (Act::Account(v, p, _), Act::Account(v2, p2, _)) => v == v2 && p == p2,
            (Act::Select(_, a), Act::Select(_, b)) => a == b,
            (Act::Rules(a), Act::Rules(b)) => a == b,
            (Act::Presets, Act::Presets) => true,
            (Act::OffList(p, _), Act::OffList(q, _)) => p == q,
            (Act::OffRow(p, a), Act::OffRow(q, b)) => p == q && a == b,
            _ => false,
        }
    }
}

struct Cell {
    x: usize,
    text: String,
    ink: Style,
    click: Option<Act>,
}

#[derive(Default)]
pub(super) struct Line {
    cells: Vec<Cell>,
    action: Option<usize>,
    question: bool,
}

impl Line {
    pub fn put(&mut self, x: usize, text: impl Into<String>, ink: Style) {
        self.cells.push(Cell {
            x,
            text: text.into(),
            ink,
            click: None,
        });
    }
    pub fn button(&mut self, x: usize, text: impl Into<String>, ink: Style, click: Act) {
        self.cells.push(Cell {
            x,
            text: text.into(),
            ink,
            click: Some(click),
        });
    }
    pub fn question(&mut self) {
        self.question = true;
    }
}

#[derive(Default)]
pub(super) struct Rows {
    lines: Vec<Line>,
    actions: Vec<Action>,
    preferred: Option<usize>,
}

impl Rows {
    pub fn next(&mut self) -> &mut Line {
        let index = self.lines.len();
        self.lines.push(Line::default());
        &mut self.lines[index]
    }
    pub fn text(&mut self, x: usize, label: impl Into<String>, ink: Style) {
        self.next().put(x, label, ink);
    }
    pub fn wrap(&mut self, x: usize, room: usize, text: &str) {
        for line in wrap(text, room) {
            self.text(x, line, DIM);
        }
    }
    pub fn row(
        &mut self,
        key: &'static str,
        run: Act,
        extra: Vec<(String, Act)>,
        preferred: bool,
    ) -> &mut Line {
        let at = self.actions.len();
        self.actions.push(Action { key, run, extra });
        if preferred && self.preferred.is_none() {
            self.preferred = Some(at);
        }
        let line = self.next();
        line.action = Some(at);
        line
    }

    pub fn show(self, app: &mut Tui, s: &mut Screen<'_>, top: usize, page: Page) {
        let w = app.words;
        let focus = app.bar.focus.is_none()
            && app.dialog.is_none()
            && app.chat.menu.is_none()
            && !app.covered;
        let state = &mut app.chat;
        let old = state.actions.get(state.page_at);
        state.page_at = old
            .and_then(|a| self.actions.iter().position(|b| a.same_row(b)))
            .or(self.preferred)
            .unwrap_or(0);
        state.actions = self.actions;
        let at = self
            .lines
            .iter()
            .position(|l| l.action == Some(state.page_at))
            .unwrap_or(0);
        let room = s.h.saturating_sub(top + 1);
        let end = self
            .lines
            .iter()
            .enumerate()
            .skip(at + 1)
            .find(|(_, l)| l.action.is_some())
            .map_or(self.lines.len(), |(i, _)| i);
        let mut start = end.saturating_sub(room).min(at);
        if page == Page::All && start > 0 {
            start += self.lines[start..at]
                .iter()
                .take_while(|line| line.action.is_none())
                .count();
        }
        let mut count = 0;
        for (i, line) in self.lines.iter().enumerate().skip(start).take(room) {
            let y = top + i - start;
            let on = i == at && line.action.is_some() && focus;
            let mut right = s.w - usize::from(!line.question);
            if let Some(j) = line.action {
                let a = &state.actions[j];
                let label = w.t(a.key);
                let wide = s.left + s.w >= 60
                    && page != Page::Scope
                    && !matches!(a.run, Act::Providers | Act::OffList(..) | Act::OffRow(..));
                let more = (wide || a.menu_only()) && !a.extra.is_empty();
                right = s.row(
                    y,
                    on,
                    if on { REVERSE } else { NORMAL },
                    Some(Hit::Chat(if matches!(a.run, Act::OffList(..)) {
                        a.run.clone()
                    } else {
                        Act::Row(j)
                    })),
                    (wide && !a.menu_only()).then(|| (label, Hit::Chat(a.run.clone()))),
                    more.then_some(Hit::Chat(Act::RowMenu(j))),
                );
                if on {
                    s.put(0, y, "▌", BOLD);
                }
            }
            if line.question {
                s.put(usize::from(s.w >= 60), y, "┃", s.colors.attention());
            }
            for cell in &line.cells {
                let ink = if !on {
                    cell.ink
                } else if page == Page::Scope && cell.ink == REVERSE {
                    REVERSE
                        .patch(BOLD)
                        .add_modifier(ratatui::style::Modifier::UNDERLINED)
                } else {
                    cell.ink.patch(REVERSE)
                };
                let last = s.fit(cell.x, y, right.saturating_sub(cell.x), &cell.text, ink);
                if let Some(click) = &cell.click {
                    s.hit(cell.x, y, last, Hit::Chat(click.clone()));
                }
            }
            if line.question && (at..end).contains(&i) && focus {
                count += 1;
            }
        }
        let answered = page == Page::All
            && count > 0
            && self.lines[at..end].iter().filter(|l| l.question).count() == count;
        app.page_question(answered);
        app.page_hints(s, page);
    }
}

impl Tui {
    fn page_hints(&self, s: &mut Screen<'_>, page: Page) {
        let w = self.words;
        let mut x = 1;
        let y = s.h - 1;
        let key = |s: &mut Screen<'_>, x: usize, btn: Button<'_>| {
            if x + btn.width() <= s.w {
                s.button(x, y, &btn) + 2
            } else {
                x
            }
        };
        if page == Page::Scope {
            x = key(s, x, Button::new("←→", w.t("word.change")));
            x = key(s, x, Button::new("f", w.t("keys.switch")));
        } else if let Some(action) = self.chat.actions.get(self.chat.page_at) {
            if !matches!(action.run, Act::OffRow(..)) {
                x = key(s, x, Button::new("Enter", w.t(action.key)));
            }
            if page == Page::All {
                if let Some(n) = self.answer_count() {
                    let range = if n == 1 {
                        "1".into()
                    } else {
                        format!("1–{}", n.min(9))
                    };
                    let label = format!("{range} {}", w.t("tui.hint.answer"));
                    if x + label.width() <= s.w {
                        x = s.put(x, y, &label, DIM) + 2;
                    }
                }
                x = key(s, x, Button::new("S", w.t("ai.all.stop")));
            } else if !action.extra.is_empty() && !action.menu_only() {
                x = key(s, x, Button::new("Space", w.t("containers.more")));
            }
        }
        if s.w >= 60 {
            x = key(s, x, Button::new("↑↓", w.t("word.choose")));
        }
        key(s, x, Button::new("Esc", w.t("word.close")));
    }
    fn answer_count(&self) -> Option<usize> {
        let g = self.chat.gate.as_ref().filter(|g| g.visible)?;
        let a = self
            .session
            .ai
            .as_ref()?
            .shown(&g.chat)?
            .asks()
            .find(|a| a.id == g.ask)?;
        let n = match &a.what {
            What::Question(q) => q.first()?.options.len(),
            _ => a.choices.len(),
        };
        (n > 0).then_some(n)
    }
}
