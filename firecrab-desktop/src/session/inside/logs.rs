use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::guest::Lack;
use crate::guest::shell::{End, Stop};
use crate::nav::Tab;

use super::{Message, Pages, What, send, try_job};

const LINES: usize = 2000;

#[derive(Default)]
struct Buffer {
    lines: VecDeque<String>,
    sent: bool,
    dropped: u64,
}

impl Buffer {
    fn push(&mut self, line: String) -> bool {
        if self.lines.len() == LINES {
            self.lines.pop_front();
            self.dropped += 1;
        }
        self.lines.push_back(line);
        !std::mem::replace(&mut self.sent, true)
    }
}

pub struct Log {
    pub vm: String,
    name: String,
    pub(crate) id: u64,
    stop: Stop,
    buffer: Arc<Mutex<Buffer>>,
    pub lines: VecDeque<String>,
    pub error: Option<String>,
    pub ended: bool,
    pub dropped: u64,
}

impl Drop for Log {
    fn drop(&mut self) {
        self.stop.ask();
    }
}

impl Pages {
    pub fn choose(&mut self, vm: &str, name: Option<&str>) {
        match name {
            Some(name) => self.follow(vm, name),
            None => self.unfollow(),
        }
    }

    pub fn chosen(&self, vm: &str) -> Option<&str> {
        self.logs
            .iter()
            .rev()
            .find(|l| l.vm == vm)
            .map(|l| l.name.as_str())
    }

    pub fn follow(&mut self, vm: &str, name: &str) {
        self.resume_log(vm, name);
        self.logs(&[(vm, name)]);
    }

    pub(crate) fn resume_log(&mut self, vm: &str, name: &str) {
        if self.log_for(vm, name).is_some_and(|log| log.ended) {
            self.start_log(vm, name);
        }
    }

    pub fn log_for(&self, vm: &str, name: &str) -> Option<&Log> {
        self.logs.iter().find(|l| l.vm == vm && l.name == name)
    }

    /// A repeated reader shares the same tail and line numbers.
    pub fn logs(&mut self, names: &[(&str, &str)]) {
        self.requested_logs
            .retain(|(vm, name)| names.contains(&(vm.as_str(), name.as_str())));
        for &(vm, name) in names {
            if self.row(vm).is_some_and(|r| {
                r.blocked.is_none() && r.watches.contains_key(&What::Podbag(Tab::Containers))
            }) && !self
                .requested_logs
                .iter()
                .any(|(id, n)| id == vm && n == name)
            {
                self.requested_logs.push((vm.into(), name.into()));
            }
        }
        let first = self.requested_logs.len().saturating_sub(4);
        self.logs.retain(|log| {
            self.requested_logs[first..]
                .iter()
                .any(|(id, n)| id == &log.vm && n == &log.name)
        });
        for i in first..self.requested_logs.len() {
            let (vm, name) = &self.requested_logs[i];
            if self.log_for(vm, name).is_none() {
                let (vm, name) = (vm.clone(), name.clone());
                self.start_log(&vm, &name);
            }
        }
    }

    fn start_log(&mut self, vm: &str, name: &str) {
        if !self
            .row(vm)
            .is_some_and(|r| r.watches.contains_key(&What::Podbag(Tab::Containers)))
        {
            return;
        }
        let Some(row) = self.row(vm).filter(|r| r.blocked.is_none()) else {
            return;
        };
        let link = row.link.clone();
        let id = self.number();
        let name = name.to_owned();
        let stop = Stop::default();
        let buffer = Arc::new(Mutex::new(Buffer::default()));
        // A new reader sends the last 200 lines again.
        self.logs.retain(|l| l.vm != vm || l.name != name);
        self.logs.push_back(Log {
            dropped: 0,
            ended: false,
            vm: vm.into(),
            name: name.clone(),
            id,
            stop: stop.clone(),
            buffer: buffer.clone(),
            lines: VecDeque::new(),
            error: None,
        });
        let tx = self.send.clone();
        let run = move || {
            let result = try_job(|| {
                let reader = match link.reader() {
                    Ok(reader) => reader,
                    Err(lack) => return End::Failed(lack),
                };
                reader.logs(&link.vm, &name, &stop, &mut |line| {
                    if buffer.lock().is_ok_and(|mut b| b.push(line))
                        && let Some(tx) = &tx
                    {
                        send(tx, Message::Lines(id));
                    }
                })
            });
            result.unwrap_or_else(|e| End::Failed(Lack::NoAnswer(e)))
        };
        if let Some(tx) = self.send.clone() {
            std::thread::spawn(move || send(&tx, Message::Log(id, run())));
        } else {
            self.end_log(id, run());
        }
    }

    pub fn unfollow(&mut self) {
        self.logs.clear();
        self.requested_logs.clear();
    }

    pub fn log(&self) -> impl Iterator<Item = &str> {
        self.logs
            .back()
            .into_iter()
            .flat_map(|log| log.lines.iter().map(String::as_str))
    }

    pub fn log_error(&self) -> Option<&str> {
        self.logs.back()?.error.as_deref()
    }

    pub(super) fn lines(&mut self, id: u64) {
        if let Some(log) = self.logs.iter_mut().find(|l| l.id == id)
            && let Ok(mut buffer) = log.buffer.lock()
        {
            buffer.sent = false;
            log.lines.append(&mut buffer.lines);
            let extra = log.lines.len().saturating_sub(LINES);
            log.dropped += std::mem::take(&mut buffer.dropped) + extra as u64;
            log.lines.drain(..extra);
        }
    }

    pub(super) fn end_log(&mut self, id: u64, end: End) {
        self.lines(id);
        if let Some(log) = self.logs.iter_mut().find(|l| l.id == id) {
            log.ended = true;
            log.error = match end {
                End::Failed(lack) => Some(lack.message(self.words)),
                End::Code(0) | End::Stopped => None,
                End::Code(_) => Some(self.words.t("guest.failed").into()),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_burst_of_lines_needs_one_message_and_keeps_only_the_last_two_thousand() {
        let mut log = Buffer::default();
        for n in 0..4001 {
            assert_eq!(log.push(n.to_string()), n == 0);
        }
        assert_eq!(log.dropped, 2001);
        assert_eq!(log.lines.len(), LINES);
        assert_eq!(log.lines[0], "2001");
        assert_eq!(log.lines[LINES - 1], "4000");
    }
}
