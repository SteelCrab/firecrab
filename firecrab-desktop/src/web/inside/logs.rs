use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use crate::session::inside::Pages;
use crate::web::commands::part;
use crate::words::Words;

use super::Watch;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    vm: String,
    container: String,
    from: usize,
    offset: usize,
    revision: Option<u64>,
}

#[derive(Default)]
struct Cursor {
    stream: Option<u64>,
    revision: u64,
    reset_at: u64,
    dropped: u64,
    count: usize,
    retry: Option<Instant>,
    delay: u64,
}

impl Cursor {
    fn connect(&mut self, id: u64) {
        if self.stream != Some(id) {
            *self = Cursor {
                stream: Some(id),
                retry: self.retry,
                delay: self.delay,
                ..Cursor::default()
            };
        }
    }

    fn resume(&mut self, running: bool, now: Instant) -> bool {
        if !running {
            self.retry = None;
            self.delay = 0;
            return false;
        }
        let next = self
            .retry
            .get_or_insert_with(|| now + Duration::from_secs(3));
        if now < *next {
            return false;
        }
        self.delay = (self.delay * 2).clamp(6, 30);
        self.retry = Some(now + Duration::from_secs(self.delay));
        true
    }

    fn update(&mut self, serial: &mut u64, count: usize, dropped: u64) {
        if (self.count, self.dropped) == (count, dropped) {
            return;
        }
        *serial += 1;
        if self.revision == 0 || self.dropped > dropped || self.count > count {
            self.reset_at = *serial;
        }
        self.revision = *serial;
        self.delay = 0;
        self.retry = None;
        self.count = count;
        self.dropped = dropped;
    }

    fn read(&self, read: &Read, lines: &VecDeque<String>) -> Result<Value, u16> {
        let dropped = usize::try_from(self.dropped).map_err(|_| 409_u16)?;
        let reset = read.from < dropped
            || read
                .revision
                .is_some_and(|n| n < self.reset_at || n > self.revision);
        let (from, offset) = if reset {
            (dropped, 0)
        } else {
            (read.from, read.offset)
        };
        let skip = from - dropped;
        if skip > lines.len() {
            return Err(400);
        }
        let mut text = String::new();
        for line in lines.iter().skip(skip) {
            text.push_str(line);
            text.push('\n');
        }
        let mut value = part(&text, 0, offset, self.revision, dropped > 0, reset)?;
        value["from"] = (from as u64 + value["from"].as_u64().unwrap_or_default()).into();
        value["dropped"] = dropped.into();
        Ok(value)
    }
}

#[derive(Default)]
pub(super) struct Logs {
    serial: u64,
    cursors: BTreeMap<(String, String), Cursor>,
}

impl Logs {
    pub(super) fn follow(
        &mut self,
        pages: &mut Pages,
        tabs: &BTreeMap<String, Watch>,
        now: Instant,
    ) {
        let wanted = tabs
            .values()
            .filter_map(|watch| watch.log.as_ref())
            .filter(|(vm, name)| {
                pages
                    .containers(vm)
                    .known()
                    .is_some_and(|rows| rows.iter().any(|c| c.name == *name))
            })
            .collect::<BTreeSet<_>>();
        let names = wanted
            .iter()
            .map(|(vm, name)| (vm.as_str(), name.as_str()))
            .collect::<Vec<_>>();
        pages.logs(&names);
        self.cursors.retain(|key, _| wanted.contains(key));
        for key in wanted {
            let (vm, name) = key;
            let cursor = self.cursors.entry(key.clone()).or_default();
            let running = pages.containers(vm).known().is_some_and(|rows| {
                rows.iter()
                    .any(|c| c.name == *name && c.state == crate::guest::podbag::State::Running)
            });
            if (!running || pages.log_for(vm, name).is_some_and(|log| log.ended))
                && cursor.resume(running, now)
            {
                pages.resume_log(vm, name);
            }
        }
    }

    pub(super) fn view(&mut self, pages: &Pages, words: Words) -> Value {
        let mut items = Vec::new();
        for ((vm, container), cursor) in &mut self.cursors {
            let error = if let Some(log) = pages.log_for(vm, container) {
                cursor.connect(log.id);
                cursor.update(&mut self.serial, log.lines.len(), log.dropped);
                log.error.as_deref()
            } else {
                *cursor = Cursor::default();
                Some(words.t("command.busy"))
            };
            items.push(
                json!({"vm":vm,"container":container,"revision":cursor.revision,"error":error}),
            );
        }
        Value::Array(items)
    }

    pub(super) fn read(&self, pages: &Pages, read: Read) -> Result<Value, u16> {
        let log = pages.log_for(&read.vm, &read.container).ok_or(409_u16)?;
        let key = (read.vm.clone(), read.container.clone());
        self.cursors
            .get(&key)
            .ok_or(409_u16)?
            .read(&read, &log.lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_retries_with_backoff_only_while_running() {
        let mut cursor = Cursor::default();
        let mut now = std::time::Instant::now();
        let mut serial = 0;
        for (id, seconds) in [3, 6, 12, 24, 30, 30].into_iter().enumerate() {
            cursor.connect(id as u64);
            cursor.update(&mut serial, 0, 0);
            assert!(!cursor.resume(true, now));
            now += std::time::Duration::from_secs(seconds);
            assert!(!cursor.resume(true, now - std::time::Duration::from_millis(1)));
            assert!(cursor.resume(true, now));
        }
        assert!(!cursor.resume(false, now + std::time::Duration::from_secs(60)));
        assert!(!cursor.resume(true, now));
        assert!(cursor.resume(true, now + std::time::Duration::from_secs(3)));
    }

    #[test]
    fn a_reader_at_the_end_gets_only_the_new_line_when_the_window_moves() {
        let mut cursor = Cursor::default();
        let mut serial = 0;
        cursor.update(&mut serial, 2000, 0);
        let read = Read {
            vm: "1".into(),
            container: "web".into(),
            from: 2000,
            offset: 0,
            revision: Some(cursor.revision),
        };
        cursor.update(&mut serial, 2000, 1);
        let lines = (1..2001).map(|n| n.to_string()).collect();
        let part = cursor.read(&read, &lines).unwrap();
        assert_eq!(part["reset"], false);
        assert_eq!(part["dropped"], 1);
        assert_eq!(part["from"], 2001);
        assert_eq!(part["text"], "2000\n");
        let behind = Read { from: 0, ..read };
        let reset = cursor.read(&behind, &lines).unwrap();
        assert_eq!(reset["reset"], true);
        assert!(reset["text"].as_str().unwrap().starts_with("1\n2\n"));
    }

    #[test]
    fn new_lines_in_a_second_log_do_not_reset_the_first_one() {
        let mut first = Cursor::default();
        let mut second = Cursor::default();
        let mut serial = 0;
        first.update(&mut serial, 1, 0);
        let read = Read {
            vm: "1".into(),
            container: "web".into(),
            from: 1,
            offset: 0,
            revision: Some(first.revision),
        };
        second.update(&mut serial, 2000, 1);
        first.update(&mut serial, 2, 0);
        let part = first
            .read(&read, &VecDeque::from(["start".into(), "end".into()]))
            .unwrap();
        assert_eq!(part["reset"], false);
        assert_eq!(part["text"], "end\n");
    }
}
