//! Each page of a terminal has one frame in flight and the newest change waiting behind it.
//! One thread builds the frames, so a slow page never holds a reader or another page.
use super::super::lock;
use crate::terminals::{Cells, Color, Cursor, Frame, Key, Link, Modes, Size, Terminals};
use serde_json::{Value, json};
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_nanos(16_666_667);
/// The selection a page can copy.
const COPY: usize = 1024 * 1024;

/// Rings when a terminal changed or a page took its frame.
#[derive(Default)]
pub(super) struct Bell {
    count: Mutex<(u64, bool)>,
    rung: Condvar,
}

impl Bell {
    pub(super) fn ring(&self) {
        lock(&self.count).0 += 1;
        self.rung.notify_all();
    }

    fn close(&self) {
        lock(&self.count).1 = true;
        self.rung.notify_all();
    }

    fn count(&self) -> Option<u64> {
        let count = lock(&self.count);
        (!count.1).then_some(count.0)
    }

    fn wait(&self, seen: u64, time: Duration) {
        let count = lock(&self.count);
        let _ = self
            .rung
            .wait_timeout_while(count, time, |c| c.0 == seen && !c.1);
    }
}

/// What a page has of one terminal.
#[derive(Default)]
struct Seen {
    generation: u64,
    rows: Vec<Cells>,
    size: Option<Size>,
    cursor: Option<Option<Cursor>>,
    modes: Option<Modes>,
    scrolled: Option<usize>,
    links: Option<Vec<Link>>,
    copy: Option<Option<String>>,
    /// The next frame, until the page's stream takes it.
    ready: Option<Vec<u8>>,
    next: Option<Instant>,
    ring: Option<u64>,
    end: bool,
}

pub(in crate::web) struct Sink {
    terminals: Terminals,
    key: Key,
    seen: Mutex<Seen>,
}

impl Sink {
    /// Builds the next frame if the page is ready for it. Some: when it may, if it is not now.
    fn paint(&self, ring: u64, now: Instant) -> Option<Instant> {
        let mut seen = lock(&self.seen);
        if seen.end || seen.ready.is_some() || seen.ring == Some(ring) {
            return None;
        }
        if let Some(next) = seen.next.filter(|next| now < *next) {
            return Some(next);
        }
        seen.ring = Some(ring);
        let frame = self.terminals.frame(self.key, seen.generation)?;
        let copy = self.terminals.copy(self.key).map(|text| cut(text, COPY));
        let data = encode(&mut seen, &frame, copy);
        seen.ready = Some(packet(1, data.to_string().as_bytes()));
        seen.next = Some(now + FRAME);
        None
    }

    pub(super) fn end(&self) {
        lock(&self.seen).end = true;
    }
}

fn cut(mut text: String, most: usize) -> String {
    if text.len() > most {
        let mut end = most;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// The frame builder of all pages. It ends with the state of the server.
pub(super) struct Painter {
    sinks: Arc<Mutex<Vec<Weak<Sink>>>>,
    bell: Arc<Bell>,
}

impl Default for Painter {
    fn default() -> Self {
        let sinks: Arc<Mutex<Vec<Weak<Sink>>>> = Arc::default();
        let bell = Arc::new(Bell::default());
        let (list, ringing) = (Arc::downgrade(&sinks), bell.clone());
        std::thread::spawn(move || paint(&list, &ringing));
        Self { sinks, bell }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        for sink in lock(&self.sinks).iter().filter_map(Weak::upgrade) {
            sink.end();
        }
        self.bell.close();
    }
}

impl Painter {
    pub(super) fn watch(&self, terminals: &Terminals, key: Key) -> Arc<Sink> {
        let bell = Arc::downgrade(&self.bell);
        let wake = Arc::new(move || {
            if let Some(bell) = bell.upgrade() {
                bell.ring();
            }
        });
        let sink = Arc::new(Sink {
            terminals: terminals.share(wake),
            key,
            seen: Mutex::default(),
        });
        let mut sinks = lock(&self.sinks);
        sinks.retain(|s| s.strong_count() > 0);
        sinks.push(Arc::downgrade(&sink));
        drop(sinks);
        self.bell.ring();
        sink
    }

    pub(super) fn count(&self) -> usize {
        lock(&self.sinks)
            .iter()
            .filter(|s| s.strong_count() > 0)
            .count()
    }

    pub(super) fn bell(&self) -> Arc<Bell> {
        self.bell.clone()
    }

    /// Pages of terminals that are gone end their streams.
    pub(super) fn keep(&self, alive: impl Fn(Key) -> bool) {
        for sink in lock(&self.sinks).iter().filter_map(Weak::upgrade) {
            if !alive(sink.key) {
                sink.end();
            }
        }
    }
}

fn paint(sinks: &Weak<Mutex<Vec<Weak<Sink>>>>, bell: &Bell) {
    while let Some(ring) = bell.count() {
        let Some(list) = sinks.upgrade() else {
            return;
        };
        let all: Vec<Arc<Sink>> = lock(&list).iter().filter_map(Weak::upgrade).collect();
        drop(list);
        let now = Instant::now();
        let soonest = all.iter().filter_map(|sink| sink.paint(ring, now)).min();
        drop(all);
        let time = soonest.map_or(Duration::from_secs(5), |at| {
            at.saturating_duration_since(Instant::now())
        });
        // A page that waits for its next frame has not seen this ring yet.
        bell.wait(ring, time);
    }
}

fn color(color: Color) -> i64 {
    match color {
        Color::Ink => -1,
        Color::Ground => -2,
        Color::Rgb(r, g, b) => i64::from(u32::from_be_bytes([0, r, g, b])),
    }
}

/// The parts of `frame` that the page does not have yet.
fn encode(seen: &mut Seen, frame: &Frame, copy: Option<String>) -> Value {
    let resized = seen.size != Some(frame.size);
    let mut styles: Vec<(i64, i64, u8)> = Vec::new();
    let mut rows = Vec::new();
    for (i, row) in frame.rows.iter().enumerate() {
        if !resized && seen.rows.get(i) == Some(row) {
            continue;
        }
        let spans: Vec<Value> = row
            .spans
            .iter()
            .map(|span| {
                let s = span.style;
                let flags = u8::from(s.bold)
                    | u8::from(s.italic) << 1
                    | u8::from(s.dim) << 2
                    | u8::from(s.underline) << 3
                    | u8::from(s.strike) << 4
                    | u8::from(s.selected) << 5;
                let style = (color(s.fg), color(s.bg), flags);
                let index = styles.iter().position(|x| *x == style).unwrap_or_else(|| {
                    styles.push(style);
                    styles.len() - 1
                });
                json!([span.col, span.cells, span.text, index, u8::from(span.wide)])
            })
            .collect();
        rows.push(json!([i, spans]));
    }
    let mut data = json!({
        "generation": frame.generation,
        "rows": rows,
        "styles": styles.iter().map(|(fg, bg, flags)| json!([fg, bg, flags])).collect::<Vec<_>>(),
    });
    if resized {
        data["size"] = json!([frame.size.rows, frame.size.cols]);
    }
    if seen.cursor != Some(frame.cursor) {
        data["cursor"] = json!(frame.cursor.map(|c| json!([c.row, c.col, c.wide, c.shown])));
    }
    if seen.modes != Some(frame.modes) {
        let m = frame.modes;
        data["modes"] = json!({"mouse":m.mouse,"alternate":m.alternate});
    }
    if seen.scrolled != Some(frame.scrolled) {
        data["scrolled"] = frame.scrolled.into();
    }
    if seen.links.as_ref() != Some(&frame.links) {
        data["links"] = frame
            .links
            .iter()
            .map(|l| json!([l.row, l.cols.start, l.cols.end, l.url]))
            .collect();
    }
    if seen.copy.as_ref() != Some(&copy) {
        data["copy"] = json!(copy);
    }
    seen.generation = frame.generation;
    seen.rows.clone_from(&frame.rows);
    seen.size = Some(frame.size);
    seen.cursor = Some(frame.cursor);
    seen.modes = Some(frame.modes);
    seen.scrolled = Some(frame.scrolled);
    seen.links = Some(frame.links.clone());
    seen.copy = Some(copy);
    data
}

// Length includes the kind byte. All integers are little endian, as on the live screen.
fn packet(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 5);
    out.extend_from_slice(&((data.len() + 1) as u32).to_le_bytes());
    out.push(kind);
    out.extend_from_slice(data);
    out
}

pub(in crate::web) struct Stream {
    sink: Arc<Sink>,
    bell: Arc<Bell>,
    out: Vec<u8>,
    at: usize,
    last: Instant,
}

impl Stream {
    pub(super) fn new(sink: Arc<Sink>, bell: Arc<Bell>, headers: &[&str]) -> Self {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n{}\r\n\r\n",
            headers.join("\r\n")
        );
        Self {
            sink,
            bell,
            out: header.into_bytes(),
            at: 0,
            last: Instant::now(),
        }
    }

    pub(in crate::web) fn advance(&mut self, socket: &TcpStream, now: Instant) -> io::Result<bool> {
        let mut socket = socket;
        if now.duration_since(self.last) > Duration::from_secs(15) {
            return Ok(false);
        }
        if self.at == self.out.len() {
            match socket.peek(&mut [0]) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
                Ok(_) => return Ok(false),
            }
            let mut seen = lock(&self.sink.seen);
            if seen.end {
                return Ok(false);
            }
            let next = seen.ready.take();
            drop(seen);
            self.out = match next {
                Some(frame) => {
                    self.bell.ring();
                    frame
                }
                None if now.duration_since(self.last) >= Duration::from_secs(2) => packet(2, b""),
                None => return Ok(true),
            };
            self.at = 0;
        }
        while self.at < self.out.len() {
            let n = socket.write(&self.out[self.at..])?;
            if n == 0 {
                return Ok(false);
            }
            self.at += n;
            self.last = now;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminals::{Span, Style};

    fn frame(generation: u64, rows: &[&str]) -> Frame {
        Frame {
            generation,
            size: Size {
                rows: rows.len() as u16,
                cols: 10,
            },
            rows: rows
                .iter()
                .map(|text| Cells {
                    spans: vec![Span {
                        col: 0,
                        cells: text.chars().count() as u16,
                        wide: false,
                        text: (*text).into(),
                        style: Style {
                            bg: Color::Ground,
                            ..Style::default()
                        },
                    }],
                    wrapped: false,
                })
                .collect(),
            cursor: None,
            modes: Modes::default(),
            history: 0,
            scrolled: 0,
            links: Vec::new(),
        }
    }

    #[test]
    fn a_page_gets_every_row_first_and_then_only_the_rows_that_changed() {
        let mut seen = Seen::default();
        let first = encode(&mut seen, &frame(1, &["a", "b", "c"]), None);
        assert_eq!(first["rows"].as_array().unwrap().len(), 3);
        assert_eq!(first["size"], json!([3, 10]));
        assert_eq!(first["copy"], Value::Null);
        let next = encode(&mut seen, &frame(2, &["a", "x", "c"]), Some("x".into()));
        assert_eq!(next["rows"], json!([[1, [[0, 1, "x", 0, 0]]]]));
        assert_eq!(next["styles"], json!([[-1, -2, 0]]));
        assert!(next.get("size").is_none() && next.get("cursor").is_none());
        assert_eq!(next["copy"], "x");
        let same = encode(&mut seen, &frame(3, &["a", "x", "c"]), Some("x".into()));
        assert_eq!(same["rows"], json!([]));
        assert!(same.get("copy").is_none());
    }

    #[test]
    fn a_long_selection_is_cut_on_a_character() {
        assert_eq!(cut("가나다".into(), 4), "가");
        assert_eq!(cut("abc".into(), 4), "abc");
    }
}
