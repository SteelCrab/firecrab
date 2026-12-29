use super::form::Edit;
use super::input::Hit;
use super::screen::{BOLD, DIM, NORMAL, REVERSE, Screen};
use crate::sizes::{self, Rule, Rules};
use crate::words::Words;
use ratatui::crossterm::event::KeyCode;
use unicode_width::UnicodeWidthStr;

impl Screen<'_> {
    pub(super) fn number_targets(&mut self, x: usize, y: usize, index: usize) {
        self.hit(x, y, x + 2, Hit::Number(index, Some(KeyCode::Down)));
        self.hit(x + 2, y, x + 10, Hit::Number(index, None));
        self.hit(x + 10, y, x + 13, Hit::Number(index, Some(KeyCode::Up)));
    }
}

#[derive(Default)]
pub(super) struct Number {
    pub edit: Edit,
    pub exact: Option<u32>,
}

impl Number {
    pub fn new(n: u32, rule: Rule, w: Words) -> Self {
        Self {
            edit: Edit::new(rule.display(n, w.lang)),
            exact: Some(n),
        }
    }
    pub fn from_argument(value: &str, rule: Rule, w: Words) -> Self {
        value
            .parse()
            .map(|n| Self::new(n, rule, w))
            .unwrap_or_default()
    }
    pub fn value(&self, rule: Rule, w: Words) -> Option<u32> {
        rule.read(&self.edit.text, w.lang, self.exact)
    }
    pub fn blur(&mut self, rule: Rule, w: Words) {
        if let Some(n) = self.value(rule, w) {
            *self = Self::new(n, rule, w);
        }
    }
    pub fn key(&mut self, key: KeyCode, rule: Rule, w: Words) {
        if matches!(key, KeyCode::Up | KeyCode::Down) {
            if let Some(n) = self
                .value(rule, w)
                .and_then(|n| rule.step(n, key == KeyCode::Up))
            {
                *self = Self::new(n, rule, w);
            }
        } else {
            self.edit.key(key);
        }
    }

    pub fn line(&self, rule: Rule, w: Words) -> String {
        format!(
            "− {:^8} + {}  {}",
            self.edit.text,
            rule.unit(w),
            rule.hint(&self.edit.text, self.value(rule, w), w)
        )
    }

    pub fn show(
        &self,
        s: &mut Screen<'_>,
        at: (usize, usize),
        rule: Rule,
        w: Words,
        focus: bool,
        error: Option<&str>,
    ) {
        let (x, y) = at;
        let n = self.value(rule, w);
        let ink = if rule.invalid(&self.edit.text, n) || error.is_some() {
            s.colors.error()
        } else if n.is_some_and(|v| rule.warning(v)) {
            s.colors.attention()
        } else {
            DIM
        };
        let before = &self.edit.text[..self.edit.cursor];
        let mut width = 0;
        let mut start = before.len();
        for (i, ch) in before.char_indices().rev() {
            width += unicode_width::UnicodeWidthChar::width(ch).unwrap_or_default();
            if width > 7 {
                break;
            }
            start = i;
        }
        s.put(x, y, "− ", NORMAL);
        s.fit(
            x + 2,
            y,
            8,
            &self.edit.text[start..],
            if focus { REVERSE } else { NORMAL },
        );
        let next = s.put(x + 10, y, &format!(" + {}  ", rule.unit(w)), NORMAL);
        s.fit(
            next,
            y,
            s.w.saturating_sub(next + 1),
            error.unwrap_or(&rule.hint(&self.edit.text, n, w)),
            ink,
        );
        if focus {
            s.cursor = Some(((x + 2 + before[start..].width()) as u16, y as u16));
        }
    }
}

pub(super) struct Fields(pub [Number; 3]);

impl Fields {
    pub fn new(values: [u32; 3], rules: Rules, w: Words) -> Self {
        Self(std::array::from_fn(|i| Number::new(values[i], rules[i], w)))
    }
    pub fn values(&self, rules: Rules, w: Words) -> [Option<u32>; 3] {
        std::array::from_fn(|i| self.0[i].value(rules[i], w))
    }
    pub fn selected(&self, rules: Rules, w: Words) -> Option<usize> {
        let [cpu, ram, _] = self.values(rules, w);
        sizes::selected(cpu?, ram?, rules[0].service)
    }
    pub fn choose(&mut self, i: usize, rules: Rules, w: Words) {
        if i >= 4 || !sizes::fits(i, &rules) {
            return;
        }
        let (cpu, ram) = sizes::preset(i, rules[0].service);
        self.0[0] = Number::new(cpu, rules[0], w);
        self.0[1] = Number::new(ram, rules[1], w);
    }
    pub fn cycle(&mut self, back: bool, rules: Rules, w: Words) {
        let from = self.selected(rules, w).unwrap_or(if back { 0 } else { 3 });
        for j in 1..=4 {
            let i = (from + if back { 4 - j } else { j }) % 4;
            if sizes::fits(i, &rules) {
                self.choose(i, rules, w);
                break;
            }
        }
    }
    pub fn sizes(
        &self,
        s: &mut Screen<'_>,
        at: (usize, usize),
        rules: Rules,
        w: Words,
        focus: bool,
    ) {
        let (x, y) = at;
        let width = s.w.saturating_sub(x + 1) / 4;
        let current = self.selected(rules, w);
        for (i, key) in sizes::NAMES.iter().enumerate() {
            let ink = if !sizes::fits(i, &rules) {
                DIM
            } else if current == Some(i) {
                if focus { REVERSE } else { BOLD }
            } else {
                NORMAL
            };
            let (cpu, ram) = sizes::preset(i, rules[0].service);
            let left = x + i * width;
            if sizes::fits(i, &rules) {
                for line in [y, y + 1] {
                    s.hit(left, line, left + width, Hit::Size(i));
                }
            }
            s.fit(left, y, width, &format!("[{}]", w.t(key)), ink);
            s.fit(
                left,
                y + 1,
                width,
                &format!("{} {} · {}", cpu, w.t("field.cpu"), w.gb(ram / 1024)),
                DIM,
            );
        }
    }
}
