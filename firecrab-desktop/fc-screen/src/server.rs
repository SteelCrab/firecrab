//! Viewers and agents share one seat. Only pointer gestures must stay together.
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::mcp::error;
use crate::picture::{self, Feed, Picture, Point, scaled};
use crate::tools::{self, Input, Step};
use crate::windows::{self, Keeper};
use crate::wire::*;

const AGAIN: &str = "A person used the screen in between. Look again before you go on.";
const OTHER: &str = "Another agent used the screen. Look again before you go on.";
const HELD: &str = "A person is holding a button or key.";
const QUEUE: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Key(u32),
    Button(u32),
}

impl Press {
    fn release(self) -> Input {
        match self {
            Self::Key(k) => Input::Key(k, false),
            Self::Button(b) => Input::Button(b, false),
        }
    }
}

pub trait Screen {
    fn size(&self) -> Point;
    fn sensitive(&self) -> bool {
        true
    }
    fn capture(&mut self) -> io::Result<Picture>;
    fn damage(&mut self, on: bool) -> io::Result<Option<Picture>>;
    fn act(&mut self, input: &Input) -> io::Result<()>;
    fn type_some(&mut self, text: &str, paste: bool) -> io::Result<usize>;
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
    resume: Instant,
    settling: Option<(Instant, Instant)>,
    typed: usize,
    sensitive: bool,
    acted: bool,
}

pub struct Server<S> {
    screen: S,
    peers: HashMap<u64, Peer>,
    pending: VecDeque<(u64, Value, Instant)>,
    action: Option<Action>,
    opening: Option<u64>,
    pressed: HashMap<u64, Vec<Press>>,
    held_since: Option<Instant>,
    queue: VecDeque<(u64, Input)>,
    after_person: bool,
    last_agent: Option<u64>,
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
            pressed: HashMap::new(),
            held_since: None,
            queue: VecDeque::new(),
            after_person: false,
            last_agent: None,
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
        self.pending.retain(|(n, ..)| *n != id);
        self.release_viewer(id)?;
        if self.action.as_ref().is_some_and(|a| a.id == id) {
            if self.gesture() {
                self.screen.release()?;
            }
            if self.agent_opening() {
                self.opening = Some(id);
            }
            self.action = None;
            self.drain(now)?;
            self.state(now);
        }
        Ok(())
    }

    fn release_viewer(&mut self, id: u64) -> io::Result<()> {
        if let Some(held) = self.pressed.remove(&id) {
            for press in held.into_iter().rev() {
                if !self.pressed.values().any(|keys| keys.contains(&press)) {
                    self.screen.act(&press.release())?;
                }
            }
            if self.pressed.is_empty() {
                self.held_since = None;
            }
        }
        Ok(())
    }

    fn holder(&self) -> &'static str {
        if self.action.as_ref().is_some_and(|a| a.acted) {
            "agent"
        } else {
            "nobody"
        }
    }

    fn agent_opening(&self) -> bool {
        self.action
            .as_ref()
            .is_some_and(|a| a.name == "open" && a.settling.is_none())
    }

    fn gesture(&self) -> bool {
        self.action
            .as_ref()
            .is_some_and(|a| matches!(a.name.as_str(), "click" | "drag") && !a.steps.is_empty())
    }

    fn notice(&mut self, id: u64) -> &'static str {
        if std::mem::take(&mut self.after_person) {
            self.last_agent = None;
            AGAIN
        } else if self.last_agent.is_some_and(|old| old != id) {
            OTHER
        } else {
            ""
        }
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
        self.broadcast(
            STATE,
            json!({
                "holder":self.holder(), "title":self.title, "windows":self.windows,
                "opening":self.opening.is_some() || self.agent_opening(), "list":self.list,
            }),
        );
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

    fn viewer(&mut self, id: u64, input: Input, now: Instant) -> io::Result<()> {
        if self.gesture() {
            if matches!(input, Input::Move(_))
                && let Some((last, previous @ Input::Move(_))) = self.queue.back_mut()
                && *last == id
            {
                *previous = input;
                return Ok(());
            }
            if self.queue.len() == QUEUE {
                if let Some(i) = self
                    .queue
                    .iter()
                    .position(|(_, p)| matches!(p, Input::Move(_)))
                {
                    self.queue.remove(i);
                } else {
                    // Out of room with no disposable moves. Finish the gesture without its delays.
                    while self.gesture() {
                        if let Some(a) = &mut self.action {
                            a.resume = now;
                        }
                        self.advance(now)?;
                    }
                }
            }
            if self.gesture() {
                self.queue.push_back((id, input));
                return Ok(());
            }
        }
        self.deliver(id, input, now);
        Ok(())
    }

    fn drain(&mut self, now: Instant) -> io::Result<()> {
        while let Some((id, input)) = self.queue.pop_front() {
            self.deliver(id, input, now);
            if !self.peers.contains_key(&id) && !self.queue.iter().any(|(n, _)| *n == id) {
                self.release_viewer(id)?;
            }
        }
        Ok(())
    }

    fn deliver(&mut self, id: u64, input: Input, now: Instant) {
        if matches!(input, Input::Open(_)) && (self.opening.is_some() || self.agent_opening()) {
            self.send(id, PROBLEM, json!({"key":"screen.busy"}));
            return;
        }
        if !matches!(input, Input::Move(_)) {
            self.after_person = true;
        }
        if matches!(
            input,
            Input::Button(_, true)
                | Input::Key(_, true)
                | Input::Text(_)
                | Input::Open(_)
                | Input::Window(..)
        ) && let Some(a) = self
            .action
            .take_if(|a| a.name == "type" && !a.steps.is_empty())
        {
            let notice = self.notice(a.id);
            let message = format!(
                "{notice} Typing stopped after {} characters. Look again before continuing.",
                a.typed
            );
            self.finish(a, error(&message), now);
        }
        if self.person(id, &input, now).is_err() {
            self.send(id, PROBLEM, json!({"key":"screen.input_failed"}));
            return;
        }
        match input {
            Input::Open(_) => {
                self.opening = Some(id);
                self.state(now);
            }
            Input::Window(..) => {
                let _ = self.refresh_title();
                self.state(now);
            }
            Input::Size(_) => {
                let (w, h) = self.screen.size();
                self.broadcast(HELLO, json!({"version":VERSION,"w":w,"h":h}));
                for p in self.peers.values_mut() {
                    p.latest[0] = None;
                    p.refresh = p.feed.watching;
                }
            }
            _ => {}
        }
    }

    fn person(&mut self, id: u64, input: &Input, now: Instant) -> io::Result<()> {
        let (press, down) = match *input {
            Input::Key(n, down) => (Press::Key(n), down),
            Input::Button(n, down) => (Press::Button(n), down),
            _ => return self.act(input, "person"),
        };
        let held = self
            .pressed
            .get(&id)
            .is_some_and(|keys| keys.contains(&press));
        if held == down {
            return Ok(());
        }
        if !self
            .pressed
            .iter()
            .any(|(n, keys)| *n != id && keys.contains(&press))
        {
            self.screen.act(input)?;
        }
        if down {
            self.pressed.entry(id).or_default().push(press);
            self.held_since.get_or_insert(now);
        } else if let Some(keys) = self.pressed.get_mut(&id) {
            keys.retain(|key| *key != press);
            if keys.is_empty() {
                self.pressed.remove(&id);
            }
            if self.pressed.is_empty() {
                self.held_since = None;
            }
        }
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
                    let (w, h) = self.screen.size();
                    self.send(id, HELLO, json!({"version":VERSION,"w":w,"h":h}));
                    let _ = self.refresh_title();
                    self.state(now);
                }
                CHECK | RETIRE => {
                    self.retire = kind == RETIRE
                        && self.action.is_none()
                        && self.opening.is_none()
                        && self.pending.is_empty();
                    self.send(id,kind,json!({"holder":self.holder(),"policies":self.policies,"retired":self.retire,"version":env!("CARGO_PKG_VERSION")}));
                }
                TOOL if self.pending.len() < 64 => self.pending.push_back((id, v, now)),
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
            ACK if let Some(n) = v["id"].as_u64() => peer.feed.ack(n),
            LOOK if let Some(on) = v["on"].as_bool() => {
                peer.refresh = on;
                peer.feed.watch(on);
            }
            _ => {
                let Some(input) = control(kind, &v, self.screen.size()).filter(|input| {
                    !matches!(input, Input::Window(n, _) if !self.list.iter().any(|w| w["id"] == *n))
                }) else {
                    self.send(id, PROBLEM, json!({"key":"screen.input_invalid"}));
                    return Ok(());
                };
                self.viewer(id, input, now)?;
            }
        }
        Ok(())
    }

    fn act(&mut self, input: &Input, who: &str) -> io::Result<()> {
        if let Input::Text(s) = input {
            let text = s.replace("\r\n", "\n");
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let count = self.screen.type_some(rest, true)?;
                rest = rest
                    .get(count..)
                    .filter(|_| count > 0)
                    .ok_or(io::ErrorKind::InvalidData)?;
            }
        } else {
            self.screen.act(input)?;
        }
        if let Input::Move((x, y)) = input {
            self.broadcast(POINTER, json!({"x":x,"y":y,"who":who}));
        }
        Ok(())
    }

    fn start(&mut self, now: Instant) {
        let index = if let Some(since) = self.held_since {
            let Some(at) = self.pending.iter().position(|(_, v, queued)| {
                reading(v)
                    || now.saturating_duration_since(since.max(*queued)) >= Duration::from_secs(20)
            }) else {
                return;
            };
            at
        } else {
            0
        };
        let Some((id, v, _)) = self.pending.remove(index) else {
            return;
        };
        if self.held_since.is_some() && !reading(&v) {
            let notice = self.notice(id);
            self.send(id, TOOL, error(format!("{notice} {HELD}").trim()));
            return;
        }
        let name = v["name"].as_str().unwrap_or_default();
        match tools::parse(name, &v["arguments"], self.screen.size()) {
            Ok(steps) => {
                self.action = Some(Action {
                    id,
                    name: name.into(),
                    acted: !steps.is_empty() && name != "wait",
                    steps: steps.into(),
                    resume: now,
                    settling: None,
                    typed: 0,
                    sensitive: self.screen.sensitive(),
                });
                self.state(now);
            }
            Err(message) => {
                let notice = self.notice(id);
                self.send(id, TOOL, error(format!("{notice} {message}").trim()));
            }
        }
    }

    fn step(&mut self, a: &mut Action, now: Instant) -> io::Result<bool> {
        if now < a.resume {
            return Ok(false);
        }
        while let Some(step) = a.steps.pop_front() {
            match step {
                Step::Pause(delay) => {
                    a.resume = now + delay;
                    return Ok(false);
                }
                Step::Input(Input::Text(mut text)) if !text.is_empty() => {
                    let normalized = text.replace("\r\n", "\n");
                    let count = self.screen.type_some(&normalized, false)?;
                    if count == 0 || !normalized.is_char_boundary(count) {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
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
                Step::Input(input) => self.act(&input, "agent")?,
            }
            if !matches!(a.name.as_str(), "key" | "scroll" | "drag") || a.steps.is_empty() {
                return Ok(false);
            }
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

    fn answer(&mut self, a: &Action, notice: &str) -> io::Result<Value> {
        let windows = self.refresh_title();
        let prefix = if notice.is_empty() {
            String::new()
        } else {
            format!("{notice}\n")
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
        let step = self.step(&mut a, now);
        if matches!(step, Ok(false)) {
            let opened = opening && a.settling.is_some();
            self.action = Some(a);
            if !self.gesture() {
                self.drain(now)?;
            }
            if opened {
                let _ = self.refresh_title();
                self.state(now);
            }
            return Ok(());
        }
        if step.is_err() && matches!(a.name.as_str(), "click" | "drag" | "key") {
            self.screen.release()?;
        }
        self.drain(now)?;
        let notice = self.notice(a.id);
        let result = step
            .and_then(|_| self.answer(&a, notice))
            .unwrap_or_else(|e| error(format!("{notice} {e}").trim()));
        self.finish(a, result, now);
        Ok(())
    }

    fn finish(&mut self, a: Action, result: Value, now: Instant) {
        if a.acted {
            self.last_agent = Some(a.id);
        }
        self.send(a.id, TOOL, result);
        self.broadcast(DONE, json!({"what":a.name}));
        self.state(now);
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
        let due = now.duration_since(self.last_state) >= Duration::from_secs(5);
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

fn reading(tool: &Value) -> bool {
    match tool["name"].as_str() {
        Some("look" | "wait") => true,
        Some("windows") => {
            tool["arguments"].get("show").is_none() && tool["arguments"].get("close").is_none()
        }
        _ => false,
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
