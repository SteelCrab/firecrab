use std::time::Duration;

use super::{End, Exit};
use crate::words::{Words, label};

impl Words {
    pub fn more_options(self, count: usize) -> String {
        self.fill("command.more_options", &[("count", &count.to_string())])
    }

    pub fn seconds(self, seconds: u32) -> String {
        if seconds.is_multiple_of(60) {
            self.count("unit.minutes", (seconds / 60).into())
        } else {
            self.count("unit.seconds", seconds.into())
        }
    }

    pub fn running(self, elapsed: Duration) -> String {
        let time = self.count("unit.seconds", elapsed.as_secs());
        self.fill("command.running", &[("time", &time)])
    }

    pub fn ended(self, end: &End) -> String {
        match &end.exit {
            Exit::Code(0) => {
                let seconds = format!("{:.1}", end.elapsed.as_secs_f64())
                    .replace('.', self.t("number.decimal"));
                let time = self.amount("unit.seconds", &seconds);
                self.fill("command.done", &[("time", &time)])
            }
            Exit::Code(code) => self.fill("command.failed", &[("code", &code.to_string())]),
            Exit::Signal(signal) => self.fill("command.signal", &[("signal", &signal.to_string())]),
            Exit::Stopped => self.of(label::STOPPED).into(),
            Exit::NotStarted(reason) => self.fill("terminal.failed", &[("reason", reason)]),
            Exit::Failed(error) => error.clone(),
        }
    }

    pub fn command_done(self, name: &str, end: &End) -> String {
        match &end.exit {
            Exit::Code(0) => self.fill("command.name_done", &[("name", name)]),
            Exit::Code(code) => self.fill(
                "command.name_failed",
                &[("name", name), ("code", &code.to_string())],
            ),
            Exit::Signal(signal) => self.fill(
                "command.name_signal",
                &[("name", name), ("signal", &signal.to_string())],
            ),
            Exit::Stopped => self.fill("command.name_stopped", &[("name", name)]),
            Exit::NotStarted(_) => format!("{name}: {}", self.ended(end)),
            Exit::Failed(error) => format!("{name}: {error}"),
        }
    }

    pub fn elsewhere(self, name: &str, url: &str) -> String {
        self.fill("command.elsewhere", &[("host", name), ("url", url)])
    }

    pub fn unfinished(self, name: &str) -> String {
        self.fill("quit.command", &[("name", name)])
    }

    pub fn terminal_end(self, code: impl std::fmt::Display, success: bool) -> String {
        if success {
            self.t("terminal.close_done").into()
        } else {
            self.fill("terminal.close_failed", &[("code", &code.to_string())])
        }
    }
}
