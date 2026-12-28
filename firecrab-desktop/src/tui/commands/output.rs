use ratatui::crossterm::event::KeyCode::{self, *};

use crate::commands::Run;
use crate::tui::screen::Width;
use crate::tui::screen::{Button, DIM, NORMAL, Screen};
use crate::words::{Words, label};
use unicode_segmentation::UnicodeSegmentation;

use super::{Effect, Tui, View};

#[derive(Default)]
pub(super) struct Scroll {
    // Byte ranges for the current width. A key or a timer only redraws visible lines.
    rows: Vec<std::ops::Range<usize>>,
    text: String,
    width: usize,
    top: Option<usize>,
    last: usize,
    height: usize,
    seconds: u64,
    expanded: bool,
    pub(super) issue: Option<crate::cli::Issue>,
}

impl Scroll {
    fn scroll(&mut self, key: KeyCode) {
        let top = self.top.unwrap_or(self.last);
        let top = match key {
            Home => 0,
            End => self.last,
            Up => top.saturating_sub(1),
            Down => top + 1,
            PageUp => top.saturating_sub(self.height),
            PageDown => top + self.height,
            _ => return,
        };
        self.top = (top < self.last).then_some(top);
    }

    fn index(&mut self, output: &str, width: usize) {
        if self.width != width || !output.starts_with(&self.text) {
            self.rows.clear();
            self.text.clear();
            self.width = width;
        }
        if output.len() == self.text.len() {
            return;
        }
        // The incomplete last line can grow, even by a combining character.
        let mut start = self.text.len();
        if !self.text.ends_with('\n')
            && let Some(last) = self.rows.pop()
        {
            start = last.start;
        }
        self.text.push_str(&output[self.text.len()..]);
        for line in output[start..].split_inclusive('\n') {
            let end = start + line.len();
            let line = line.trim_end_matches('\n');
            let mut used = 0;
            let base = start;
            for (i, letter) in line.grapheme_indices(true) {
                let size = if letter == "\t" { 4 } else { letter.width() };
                if used + size > width && used > 0 {
                    self.rows.push(start..base + i);
                    start = base + i;
                    used = 0;
                }
                used += size;
            }
            self.rows.push(start..base + line.len());
            start = end;
        }
    }

    pub fn draw(&mut self, s: &mut Screen<'_>, mut y: usize, run: &Run, w: Words) {
        if run.output.removed && y + 1 < s.h - 3 {
            s.put(2, y, w.of(label::OUTPUT_REMOVED), DIM);
            y += 1;
        }
        let issue = self.issue.as_ref().filter(|_| !self.expanded);
        if let Some(reason) = issue {
            s.fit(2, y, s.w - 4, &reason.text, s.colors.error());
            let mut buttons = vec![Button::new("d", w.t("word.details"))];
            if let Some(repair) = &reason.repair {
                buttons.push(Button::new("u", repair.label(w)));
            }
            buttons.push(Button::new("Esc", w.t(label::BACK)));
            s.foot("", DIM, buttons);
            return;
        }
        self.index(&run.output.text, s.w - 4);
        self.height = (s.h - 3).saturating_sub(y);
        self.last = self.rows.len().saturating_sub(self.height);
        self.top = self.top.filter(|at| *at < self.last);
        let top = self.top.unwrap_or(self.last);
        let failed = run.end.as_ref().is_some_and(|e| !e.exit.success());
        let ink = if failed { s.colors.error() } else { NORMAL };
        for row in self.rows.iter().skip(top).take(self.height) {
            let line = &self.text[row.clone()];
            if line.contains('\t') {
                s.fit(2, y, s.w - 4, &line.replace('\t', "    "), ink);
            } else {
                s.fit(2, y, s.w - 4, line, ink);
            }
            y += 1;
        }
        if top > 0 {
            s.put(s.w - 1, y.saturating_sub(self.height), "↑", DIM);
        }
        if top < self.last {
            s.put(s.w - 1, s.h - 4, "↓", DIM);
        }
        let elapsed = run.started.elapsed();
        self.seconds = elapsed.as_secs();
        let mut status = run
            .end
            .as_ref()
            .map_or_else(|| w.running(elapsed), |end| w.ended(end));
        if failed {
            status.insert_str(0, "! ");
        }
        let mut buttons = vec![];
        if run.running() {
            buttons.push(Button::new("x", w.of(label::STOP)).strong());
        } else if run.line.kind == crate::commands::Kind::Read {
            buttons.push(Button::new("r", w.of(label::RUN_AGAIN)).strong());
        }
        buttons.extend([
            Button::new("c", w.of(label::COPY_RESULT)),
            Button::new("↑↓", w.t("word.scroll")),
            Button::new("Esc", w.of(label::BACK)),
        ]);
        s.foot(&status, ink, buttons);
    }
}

impl Tui {
    pub(in crate::tui) fn running_tick(&self) -> bool {
        self.cmd.active
            && self.cmd.view == View::Output
            && self.cmd.run(&self.session).is_some_and(|run| {
                run.running() && self.cmd.output.seconds != run.started.elapsed().as_secs()
            })
    }

    pub(super) fn output_key(&mut self, key: KeyCode) -> Option<Effect> {
        let run = self.cmd.run(&self.session)?;
        match key {
            Char('d') if self.cmd.output.issue.is_some() => {
                self.cmd.output.expanded = !self.cmd.output.expanded
            }
            Char('u') if self.cmd.output.issue.is_some() => {
                return self.repair(self.cmd.output.issue.as_ref()?.repair.clone()?);
            }
            Esc => self.cmd.view = View::Form,
            Char('r') if !run.running() && run.line.kind == crate::commands::Kind::Read => {
                return self.submit();
            }
            Char('x') if run.running() => self.session.stop(&run.line.path),
            Char('c') => return Some(Effect::CopyOutput(run.output.text.clone())),
            _ => {
                self.cmd.view = View::Output;
                self.cmd.output.scroll(key);
            }
        }
        Some(Effect::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::mock::Mock;
    use crate::session::Jobs;
    use crate::settings::Store;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::sync::Arc;

    #[test]
    fn a_tab_in_the_output_never_hides_the_end_of_its_line() {
        let mut scroll = Scroll::default();
        scroll.index("a\tbcd\n", 6);
        assert_eq!(scroll.rows.len(), 2);
    }

    #[test]
    fn new_lines_follow_the_end_until_the_reader_scrolls_up() {
        let mut app = Tui::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        app.open_commands();
        app.paste_command("service status");
        app.command_key(Enter);
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        let mut finish = |app: &mut Tui, count: usize| {
            let run = app.session.commands.runs.get_mut("service status").unwrap();
            run.output.text = (1..=count).map(|n| format!("row {n}\n")).collect();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer();
            (0..40).map(|x| buffer[(x, 8)].symbol()).collect::<String>()
        };
        assert!(finish(&mut app, 20).contains("row 20"));
        assert!(finish(&mut app, 21).contains("row 21"));
        app.command_key(Up);
        assert!(finish(&mut app, 22).contains("row 20"));
        app.command_key(End);
        assert!(finish(&mut app, 23).contains("row 23"));
    }
}
