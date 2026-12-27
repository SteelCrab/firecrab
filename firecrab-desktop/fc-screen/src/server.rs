//! One owner of input, captures and the right to return a picture.
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::hold::{BUSY, Hold, Holder};
use crate::mcp::error;
use crate::picture::{self, Feed, Picture, Point, scaled};
use crate::tools::{self, Input, Step};
use crate::windows::{self, Keeper};
use crate::wire::*;

pub trait Screen {
    fn size(&self) -> Point;
    fn sensitive(&self) -> bool {
        true
    }
    fn capture(&mut self) -> io::Result<Picture>;
    fn damage(&mut self, on: bool) -> io::Result<Option<Picture>>;
    fn act(&mut self, input: &Input) -> io::Result<()>;
    fn type_some(&mut self, text: &str) -> io::Result<usize>;
    fn release(&mut self) -> io::Result<()>;
    fn opened(&mut self) -> io::Result<bool> {
        Ok(true)
    }
    fn windows(&mut self) -> io::Result<Value>;
}

struct Peer {
    reply: SyncSender<Packet>,
    stream: bool,
    feed: Feed,
    refresh: bool,
    failed: bool,
    latest: [Option<Packet>; 3],
}

impl Peer {
    fn send(&mut self, p: Packet) {
        match p.0 {
            POINTER => self.latest[0] = Some(p),
            STATE => self.latest[1] = Some(p),
            DONE => self.latest[2] = Some(p),
            _ => self.failed |= self.reply.try_send(p).is_err(),
        }
    }

    fn flush(&mut self) {
        for slot in &mut self.latest {
            if let Some(p) = slot.take() {
                match self.reply.try_send(p) {
                    Ok(()) => {}
                    Err(TrySendError::Full(p)) => *slot = Some(p),
                    Err(TrySendError::Disconnected(_)) => self.failed = true,
                }
            }
        }
    }
}

struct Action {
    id: u64,
    name: String,
    steps: VecDeque<Step>,
    notice: &'static str,
    resume: Instant,
    settling: Option<(Instant, Instant)>,
    typed: usize,
    sensitive: bool,
    acted: bool,
}

pub struct Server<S> {
    screen: S,
    peers: HashMap<u64, Peer>,
    pending: VecDeque<(u64, Value)>,
    action: Option<Action>,
    opening: Option<u64>,
    hold: Hold,
    last_state: Instant,
    title: String,
    windows: usize,
    list: Vec<Value>,
    keeper: Keeper,
    last_check: Instant,
    pub retire: bool,
    pub policies: bool,
}

impl<S: Screen> Server<S> {
    pub fn new(screen: S, now: Instant) -> Self {
        Self {
            screen,
            peers: HashMap::new(),
            pending: VecDeque::new(),
            action: None,
            opening: None,
            hold: Hold::default(),
            last_state: now,
            title: String::new(),
            windows: 0,
            list: vec![],
            keeper: Keeper::default(),
            last_check: now,
            retire: false,
            policies: false,
        }
    }

    pub fn add(&mut self, id: u64, reply: SyncSender<Packet>) {
        self.peers.insert(
            id,
            Peer {
                reply,
                stream: false,
                feed: Feed::default(),
                refresh: false,
                failed: false,
                latest: [None, None, None],
            },
        );
    }

    pub fn remove(&mut self, id: u64, now: Instant) -> io::Result<()> {
        self.peers.remove(&id);
        self.pending.retain(|(n, _)| *n != id);
        if self.hold.who == Holder::Person(id) {
            self.screen.release()?;
            self.hold.lost(id, now);
        }
        if self.hold.finish(id, true) {
            self.action = None;
            self.screen.release()?;
            self.state(now);
        }
        Ok(())
    }

    fn send(&mut self, id: u64, kind: u8, body: Value) {
        if let Some(peer) = self.peers.get_mut(&id) {
            peer.send(Packet::json(kind, body));
        }
    }

    fn broadcast(&mut self, kind: u8, body: Value) {
        for peer in self.peers.values_mut().filter(|p| p.stream) {
            peer.send(Packet::json(kind, body.clone()));
        }
    }

    fn state(&mut self, now: Instant) {
        self.last_state = now;
        let opening = self.opening.is_some()
            || self
                .action
                .as_ref()
                .is_some_and(|a| a.name == "open" && a.settling.is_none());
        for (&id, peer) in &mut self.peers {
            if peer.stream {
                peer.send(Packet::json(
                    STATE,
                    json!({
                        "holder": self.hold.who.name(),
                        "mine": self.hold.who == Holder::Person(id),
                        "title": self.title,
                        "windows": self.windows,
                        "opening": opening,
                        "list": self.list,
                    }),
                ));
            }
        }
    }

    fn refresh_title(&mut self) -> io::Result<Value> {
        let windows = self.screen.windows()?;
        self.windows = windows.as_array().map_or(0, Vec::len);
        self.list = windows::rows(windows.as_array().map_or(&[], Vec::as_slice));
        self.title = windows
            .as_array()
            .and_then(|all| all.iter().find(|w| w["focused"] == true))
            .and_then(|w| w["title"].as_str())
            .unwrap_or_default()
            .chars()
            .take(512)
            .collect();
        Ok(windows)
    }

    fn take(&mut self, id: u64, now: Instant) -> io::Result<()> {
        self.hold.take(id);
        self.screen.release()?;
        if let Some(a) = self.action.take() {
            let message = if a.name == "type" {
                format!(
                    "A person is using the screen and will give it back ({} characters typed).",
                    a.typed
                )
            } else {
                BUSY.into()
            };
            self.send(a.id, TOOL, error(&message));
        }
        while let Some((agent, _)) = self.pending.pop_front() {
            self.send(agent, TOOL, error(BUSY));
        }
        self.state(now);
        Ok(())
    }

    pub fn receive(&mut self, id: u64, packet: Packet, now: Instant) -> io::Result<()> {
        let Some(peer) = self.peers.get_mut(&id) else {
            return Ok(());
        };
        let Ok(v) = serde_json::from_slice::<Value>(&packet.1) else {
            return self.remove(id, now);
        };
        let kind = packet.0;
        if !peer.stream {
            match kind {
                HELLO if v["version"] == VERSION => {
                    peer.stream = true;
                    self.hold.connected(id, now);
                    let (w, h) = self.screen.size();
                    self.send(id, HELLO, json!({"version":VERSION,"w":w,"h":h}));
                    let _ = self.refresh_title();
                    self.state(now);
                }
                CHECK | RETIRE => {
                    self.retire = kind == RETIRE
                        && self.hold.who == Holder::Nobody
                        && self.pending.is_empty();
                    self.send(id,kind,json!({"holder":self.hold.who.name(),"policies":self.policies,"retired":self.retire,"version":env!("CARGO_PKG_VERSION")}));
                }
                TOOL if matches!(self.hold.who, Holder::Person(_)) => {
                    self.send(id, TOOL, error(BUSY))
                }
                TOOL if self.pending.len() < 64 => self.pending.push_back((id, v)),
                TOOL => self.send(id, TOOL, error("The screen is busy. Try again.")),
                _ => self.remove(id, now)?,
            }
            return Ok(());
        }
        match kind {
            ACK if !v["id"].is_u64() => {
                self.send(id, PROBLEM, json!({"key":"screen.input_invalid"}))
            }
            LOOK if !v["on"].is_boolean() => {
                self.send(id, PROBLEM, json!({"key":"screen.input_invalid"}))
            }
            HOLD if !v["person"].is_boolean() => {
                self.send(id, PROBLEM, json!({"key":"screen.input_invalid"}))
            }
            ACK if let Some(n) = v["id"].as_u64() => peer.feed.ack(n),
            LOOK if let Some(on) = v["on"].as_bool() => {
                peer.refresh = on;
                peer.feed.watch(on);
            }
            HOLD if v["person"] == true => self.take(id, now)?,
            HOLD => {
                if self.hold.who == Holder::Person(id) {
                    self.screen.release()?;
                    self.hold.give(id);
                    self.state(now);
                }
            }
            _ if self.hold.who == Holder::Person(id)
                || (matches!(kind, OPEN | SIZE | WINDOW) && self.hold.who == Holder::Nobody) =>
            {
                let Some(input) = control(kind, &v, self.screen.size()).filter(|input| {
                    !matches!(input, Input::Window(n, _) if !self.list.iter().any(|w| w["id"] == *n))
                }) else {
                    self.send(id, PROBLEM, json!({"key":"screen.input_invalid"}));
                    return Ok(());
                };
                if self.act(&input).is_err() {
                    self.send(id, PROBLEM, json!({"key":"screen.input_failed"}));
                } else if kind == OPEN {
                    self.opening = Some(id);
                    self.state(now);
                } else if kind == WINDOW {
                    let _ = self.refresh_title();
                    self.state(now);
                }
                if kind == SIZE {
                    let (w, h) = self.screen.size();
                    self.broadcast(HELLO, json!({"version":VERSION,"w":w,"h":h}));
                    for p in self.peers.values_mut() {
                        p.latest[0] = None;
                        p.refresh = p.feed.watching;
                    }
                }
            }
            _ => self.send(id, PROBLEM, json!({"key":"screen.busy"})),
        }
        Ok(())
    }

    fn act(&mut self, input: &Input) -> io::Result<()> {
        if let Input::Text(s) = input {
            let text = s.replace("\r\n", "\n");
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let count = self.screen.type_some(rest)?;
                rest = &rest[count..];
            }
        } else {
            self.screen.act(input)?;
        }
        if let Input::Move((x, y)) = input {
            self.broadcast(POINTER, json!({"x":x,"y":y,"who":self.hold.who.name()}));
        }
        Ok(())
    }

    fn start(&mut self, now: Instant) {
        let Some((id, v)) = self.pending.pop_front() else {
            return;
        };
        let Ok(notice) = self.hold.begin(id) else {
            self.send(id, TOOL, error(BUSY));
            return;
        };
        let name = v["name"].as_str().unwrap_or_default();
        match tools::parse(name, &v["arguments"], self.screen.size()) {
            Ok(steps) => {
                self.action = Some(Action {
                    id,
                    name: name.into(),
                    acted: !steps.is_empty() && name != "wait",
                    steps: steps.into(),
                    notice,
                    resume: now,
                    settling: None,
                    typed: 0,
                    sensitive: self.screen.sensitive(),
                });
                self.state(now);
            }
            Err(message) => {
                self.hold.finish(id, false);
                self.send(id, TOOL, error(format!("{notice} {message}").trim()));
            }
        }
    }

    fn step(&mut self, a: &mut Action, now: Instant) -> io::Result<bool> {
        if now < a.resume {
            return Ok(false);
        }
        if let Some(step) = a.steps.pop_front() {
            match step {
                Step::Pause(delay) => a.resume = now + delay,
                Step::Input(Input::Text(mut text)) if !text.is_empty() => {
                    let normalized = text.replace("\r\n", "\n");
                    let count = self.screen.type_some(&normalized)?;
                    let mut n = 0;
                    for ch in normalized[..count].chars() {
                        n += if text[n..].starts_with("\r\n") {
                            2
                        } else {
                            ch.len_utf8()
                        };
                    }
                    a.sensitive |= self.screen.sensitive();
                    a.typed += text[..n].chars().count();
                    if n < text.len() {
                        text.drain(..n);
                        a.steps.push_front(Step::Input(Input::Text(text)));
                        a.resume = now + Duration::from_millis(2);
                    }
                }
                Step::Input(input) => self.act(&input)?,
            }
            return Ok(false);
        }
        if a.name == "open" && !self.screen.opened()? {
            return Ok(false);
        }
        if !a.acted {
            return Ok(true);
        }
        let (start, change) = *a.settling.get_or_insert((now, now));
        Ok(now.duration_since(change) >= Duration::from_millis(150)
            || now.duration_since(start) >= Duration::from_millis(1500))
    }

    fn answer(&mut self, a: &Action) -> io::Result<Value> {
        let windows = self.refresh_title();
        let prefix = if a.notice.is_empty() {
            String::new()
        } else {
            format!("{}\n", a.notice)
        };
        if a.name == "windows" {
            let windows = windows?;
            return Ok(json!({"content":[{"type":"text","text":format!("{prefix}{windows}")}]}));
        }
        let picture = self.screen.capture()?;
        let (w, h) = scaled(picture.size);
        let title = self.title.replace(['\n', '\r'], " ");
        Ok(
            json!({"structuredContent":{"title":title,"sensitive":a.sensitive},"content":[{"type":"text","text":format!("{prefix}{w} × {h}  {title}")},{"type":"image","mimeType":"image/png","data":picture.png()?}]}),
        )
    }

    fn advance(&mut self, now: Instant) -> io::Result<()> {
        if let Some(id) = self.opening {
            match self.screen.opened() {
                Ok(false) => return Ok(()),
                Err(_) => self.send(id, PROBLEM, json!({"key":"screen.input_failed"})),
                Ok(true) => {}
            }
            self.opening = None;
            let _ = self.refresh_title();
            self.state(now);
        }
        if self.action.is_none() {
            self.start(now);
        }
        let Some(mut a) = self.action.take() else {
            return Ok(());
        };
        let opening = a.name == "open" && a.settling.is_none();
        let result = match self.step(&mut a, now) {
            Ok(false) => {
                let opened = opening && a.settling.is_some();
                self.action = Some(a);
                if opened {
                    let _ = self.refresh_title();
                    self.state(now);
                }
                return Ok(());
            }
            Ok(true) => self
                .answer(&a)
                .unwrap_or_else(|e| error(format!("{} {e}", a.notice).trim())),
            Err(e) => {
                self.screen.release()?;
                error(format!("{} {e}", a.notice).trim())
            }
        };
        if self.hold.finish(a.id, a.acted) {
            self.send(a.id, TOOL, result);
            self.broadcast(DONE, json!({"what":a.name}));
            self.state(now);
        }
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) -> io::Result<()> {
        for id in self
            .peers
            .iter()
            .filter(|(_, p)| p.failed)
            .map(|(&id, _)| id)
            .collect::<Vec<_>>()
        {
            self.remove(id, now)?;
        }
        let before = self.hold.who;
        self.hold.tick(now);
        let due = before != self.hold.who
            || now.duration_since(self.last_state) >= Duration::from_secs(5);
        if due
            || (now.duration_since(self.last_check) >= Duration::from_millis(250)
                && (self.action.is_some() || self.peers.values().any(|p| p.stream)))
        {
            self.last_check = now;
            let (count, list) = (self.windows, self.list.clone());
            if let Ok(all) = self.refresh_title()
                && let Some(id) = self
                    .keeper
                    .check(all.as_array().map_or(&[], Vec::as_slice), now)
            {
                let _ = self.screen.act(&Input::Window(id, false));
            }
            if due || count != self.windows || list != self.list {
                self.state(now);
            }
        }
        let active = self.action.as_ref().is_some_and(|a| a.settling.is_some());
        let ready = self.peers.values().any(|p| p.feed.ready(now));
        let mut changed = self.screen.damage(active || ready)?;
        if changed.is_some() {
            if let Some((_, last)) = self.action.as_mut().and_then(|a| a.settling.as_mut()) {
                *last = now;
            }
            for p in self.peers.values_mut().filter(|p| p.feed.watching) {
                p.refresh = true;
            }
        }
        if ready && self.peers.values().any(|p| p.refresh && p.feed.ready(now)) {
            if changed.is_none() {
                changed = self.screen.capture().ok();
            }
            if let Some(image) = changed {
                for p in self
                    .peers
                    .values_mut()
                    .filter(|p| p.refresh && p.feed.ready(now))
                {
                    p.refresh = false;
                    if let Some(packets) = p.feed.send(now, image.clone()) {
                        for packet in packets {
                            p.send(packet);
                        }
                    }
                }
            }
        }
        self.advance(now)?;
        for p in self.peers.values_mut() {
            p.flush();
        }
        Ok(())
    }

    pub fn delay(&self) -> Duration {
        if self.action.is_some() || !self.pending.is_empty() {
            Duration::from_millis(2)
        } else if self.peers.values().any(|p| p.feed.watching) {
            Duration::from_millis(8)
        } else {
            Duration::from_millis(100)
        }
    }
}

fn control(kind: u8, v: &Value, size: Point) -> Option<Input> {
    let word = |k: &str| u16::try_from(v[k].as_u64()?).ok();
    let delta = |k: &str| {
        i32::try_from(v[k].as_i64()?)
            .ok()
            .filter(|d| (-100..=100).contains(d))
    };
    match kind {
        MOVE => {
            let edge =
                |k: &str, limit: u16| Some(v[k].as_i64()?.clamp(0, i64::from(limit) - 1) as u16);
            Some(Input::Move((edge("x", size.0)?, edge("y", size.1)?)))
        }
        BUTTON => Some(Input::Button(
            tools::button(v["button"].as_str()?).ok()?,
            v["down"].as_bool()?,
        )),
        SCROLL => Some(Input::Scroll(delta("dx")?, delta("dy")?)),
        KEY => Some(Input::Key(
            u32::try_from(v["keysym"].as_u64()?)
                .ok()
                .filter(|n| (1..=0x11fffff).contains(n))?,
            v["down"].as_bool()?,
        )),
        TEXT => {
            let text = v["text"].as_str()?;
            tools::text(text).ok()?;
            Some(Input::Text(text.into()))
        }
        OPEN => {
            let what = v["what"].as_str()?;
            tools::program(what).then(|| Input::Open(what.into()))
        }
        SIZE => {
            let size = (word("w")?, word("h")?);
            picture::size(size).then_some(Input::Size(size))
        }
        WINDOW => Some(Input::Window(
            v["id"].as_u64().filter(|n| *n > 0)?,
            v["close"].as_bool()?,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
