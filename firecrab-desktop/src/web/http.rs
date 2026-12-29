//! One request per connection. Keep partial requests, long polls and slow readers
//! off the workers. tiny_http's built-in listener has no limit on header size.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tiny_http::{HTTPVersion, Header, Method, Response, StatusCode};

use super::actions::Ask;
use super::{Access, State, Words, lock, page};

const CLIENTS: usize = 96;
const HEAD_TIME: Duration = Duration::from_secs(1);
const HEAD: usize = 16 * 1024;
const BODY: usize = 64 * 1024;
/// A paste of a megabyte, with room for its escapes.
const TERMINAL_BODY: usize = 2 * super::terminal::PASTE + 64 * 1024;
/// Reads of a request in one turn. With one for each turn, the turns of a large paste took
/// longer than `TIMEOUT` on a slow computer.
const READS: usize = 128;
const TIMEOUT: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(20);

const HEADERS: [&str; 6] = [
    "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    "X-Content-Type-Options: nosniff",
    "Referrer-Policy: no-referrer",
    "Cache-Control: no-store",
    "Cross-Origin-Resource-Policy: same-origin",
    "Cross-Origin-Opener-Policy: same-origin",
];

type Bytes = Arc<[u8]>;

fn response(status: u16, kind: &str, body: &[u8]) -> Bytes {
    let mut policy = HEADERS;
    if kind == "image/svg+xml" {
        policy[0] =
            "Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'";
    }
    let mut headers: Vec<Header> = policy.iter().filter_map(|h| h.parse().ok()).collect();
    if let Ok(header) = Header::from_bytes("Content-Type", kind) {
        headers.push(header);
    }
    let reply = Response::new(StatusCode(status), headers, body, Some(body.len()), None);
    let mut bytes = Vec::with_capacity(body.len() + 640);
    let _ = reply.raw_print(&mut bytes, HTTPVersion(1, 0), &[], false, None);
    bytes.into()
}

fn json(value: &Value) -> Bytes {
    response(200, "application/json", value.to_string().as_bytes())
}

fn error(status: u16) -> Bytes {
    response(status, "text/plain", b"")
}

type Work = Box<dyn FnOnce() + Send>;

fn worker() -> SyncSender<Work> {
    queue(None)
}

fn queue(started: Option<Arc<Mutex<Option<Instant>>>>) -> SyncSender<Work> {
    let (send, requests) = mpsc::sync_channel::<Work>(16);
    thread::spawn(move || {
        for request in requests {
            if let Some(time) = &started {
                *lock(time) = Some(Instant::now());
            }
            request();
            if let Some(time) = &started {
                *lock(time) = None;
            }
        }
    });
    send
}

struct FolderReader {
    send: SyncSender<Work>,
    started: Arc<Mutex<Option<Instant>>>,
}

#[derive(Default)]
struct Folders(Mutex<Vec<FolderReader>>);

impl Folders {
    fn queue(&self, now: Instant) -> Result<SyncSender<Work>, u16> {
        // A disconnected share can leave a system call asleep indefinitely.
        let mut readers = lock(&self.0);
        for reader in readers.iter() {
            if lock(&reader.started).is_none_or(|start| now < start + TIMEOUT * 2) {
                return Ok(reader.send.clone());
            }
        }
        if readers.len() == 4 {
            return Err(503);
        }
        let started = Arc::default();
        let send = queue(Some(Arc::clone(&started)));
        readers.push(FolderReader {
            send: send.clone(),
            started,
        });
        Ok(send)
    }
}

fn submit(
    queue: &SyncSender<Work>,
    until: Instant,
    run: impl FnOnce() -> Result<Value, u16> + Send + 'static,
) -> Result<Stage, u16> {
    submit_bytes(queue, until, move || run().map(|value| json(&value)))
}

fn submit_bytes(
    queue: &SyncSender<Work>,
    until: Instant,
    run: impl FnOnce() -> Result<Bytes, u16> + Send + 'static,
) -> Result<Stage, u16> {
    let (reply, result) = mpsc::channel();
    queue
        .try_send(Box::new(move || {
            if Instant::now() >= until {
                return;
            }
            let answer = run();
            if Instant::now() < until {
                let _ = reply.send(answer);
            }
        }))
        .map_err(|_| 503_u16)?;
    Ok(Stage::Working(result))
}

pub(super) struct App {
    port: u16,
    access: Arc<Mutex<Access>>,
    state: Arc<Mutex<State>>,
    work: SyncSender<Work>,
    reads: SyncSender<Work>,
    forms: SyncSender<Work>,
    runs: SyncSender<Work>,
    /// Keys stay in order and never wait for a slow action.
    keys: SyncSender<Work>,
    folders: Folders,
    #[cfg(target_os = "linux")]
    opening: SyncSender<Work>,
    files: Vec<(&'static str, Bytes)>,
    version: u64,
    latest: Bytes,
}

impl App {
    pub fn new(
        port: u16,
        words: Words,
        access: Arc<Mutex<Access>>,
        state: Arc<Mutex<State>>,
    ) -> Self {
        macro_rules! file {
            ($name:literal, $mime:literal) => {
                (
                    concat!("/", $name),
                    response(
                        200,
                        $mime,
                        include_bytes!(concat!("../../assets/web/", $name)),
                    ),
                )
            };
        }
        let files = vec![
            (
                "/",
                response(
                    200,
                    "text/html; charset=utf-8",
                    page::index(words).as_bytes(),
                ),
            ),
            file!("ai-pages.js", "text/javascript; charset=utf-8"),
            file!("ai-pages.css", "text/css; charset=utf-8"),
            file!("ai-accounts.js", "text/javascript; charset=utf-8"),
            file!("ai-accounts.css", "text/css; charset=utf-8"),
            file!("ai.js", "text/javascript; charset=utf-8"),
            file!("chat.js", "text/javascript; charset=utf-8"),
            file!("chat-prose.js", "text/javascript; charset=utf-8"),
            file!("work.js", "text/javascript; charset=utf-8"),
            file!("ai.css", "text/css; charset=utf-8"),
            file!("chat.css", "text/css; charset=utf-8"),
            file!("work.css", "text/css; charset=utf-8"),
            file!("screen.js", "text/javascript; charset=utf-8"),
            file!("screen.css", "text/css; charset=utf-8"),
            file!("terminal.js", "text/javascript; charset=utf-8"),
            file!("terminal.css", "text/css; charset=utf-8"),
            file!("networks.js", "text/javascript; charset=utf-8"),
            file!("ports.js", "text/javascript; charset=utf-8"),
            file!("resources.js", "text/javascript; charset=utf-8"),
            file!("amount.js", "text/javascript; charset=utf-8"),
            file!("numbers.js", "text/javascript; charset=utf-8"),
            file!("numbers.css", "text/css; charset=utf-8"),
            file!("edit.js", "text/javascript; charset=utf-8"),
            file!("edit.css", "text/css; charset=utf-8"),
            file!("app.js", "text/javascript; charset=utf-8"),
            file!("controls.js", "text/javascript; charset=utf-8"),
            file!("controls.css", "text/css; charset=utf-8"),
            file!("updater.css", "text/css; charset=utf-8"),
            file!("updater.js", "text/javascript; charset=utf-8"),
            file!("commands.js", "text/javascript; charset=utf-8"),
            file!("sandbox-images.js", "text/javascript; charset=utf-8"),
            file!("sandbox-images.css", "text/css; charset=utf-8"),
            file!("kernel-page.js", "text/javascript; charset=utf-8"),
            file!("kernels.js", "text/javascript; charset=utf-8"),
            file!("kernels.css", "text/css; charset=utf-8"),
            file!("usage.js", "text/javascript; charset=utf-8"),
            file!("usage.css", "text/css; charset=utf-8"),
            file!("meter.js", "text/javascript; charset=utf-8"),
            file!("ssh.js", "text/javascript; charset=utf-8"),
            file!("ssh.css", "text/css; charset=utf-8"),
            file!("sidebar.js", "text/javascript; charset=utf-8"),
            file!("edge.js", "text/javascript; charset=utf-8"),
            file!("icons.css", "text/css; charset=utf-8"),
            file!("icons.js", "text/javascript; charset=utf-8"),
            file!("inside.js", "text/javascript; charset=utf-8"),
            file!("guest-actions.js", "text/javascript; charset=utf-8"),
            file!("guest-apps.js", "text/javascript; charset=utf-8"),
            file!("guest-containers.js", "text/javascript; charset=utf-8"),
            file!("guest-draft.js", "text/javascript; charset=utf-8"),
            file!("film.js", "text/javascript; charset=utf-8"),
            file!("plan.js", "text/javascript; charset=utf-8"),
            file!("scene.js", "text/javascript; charset=utf-8"),
            file!("scenes.js", "text/javascript; charset=utf-8"),
            file!("sandbox.js", "text/javascript; charset=utf-8"),
            file!("app.css", "text/css; charset=utf-8"),
            file!("sidebar.css", "text/css; charset=utf-8"),
            file!("film.css", "text/css; charset=utf-8"),
            file!("inside.css", "text/css; charset=utf-8"),
            file!("scene.css", "text/css; charset=utf-8"),
            file!("scene.svg", "image/svg+xml; charset=utf-8"),
            (
                "/icon.png",
                response(200, "image/png", include_bytes!("../../assets/icon.png")),
            ),
        ];
        Self {
            port,
            access,
            state,
            work: worker(),
            reads: worker(),
            forms: worker(),
            runs: worker(),
            keys: worker(),
            folders: Folders::default(),
            #[cfg(target_os = "linux")]
            opening: worker(),
            files,
            version: 0,
            latest: Arc::default(),
        }
    }

    fn read_state(&mut self) {
        let Ok(mut state) = self.state.try_lock() else {
            return;
        };
        state.expire(Instant::now());
        if self.version != state.version {
            self.version = state.version;
            self.latest = json(&json!({"version": state.version, "state": state.view}));
        }
    }

    fn action(&self, action: Ask, until: Instant) -> Result<Stage, u16> {
        let queue = if action.reads_folders() {
            &self.folders.queue(Instant::now())?
        } else {
            &self.work
        };
        let state = self.state.clone();
        submit(queue, until, move || action.run(&state, until))
    }

    fn check(&self, head: &Head) -> Result<(), u16> {
        let path = head.path();
        if path.starts_with("/api/") && path != "/api/open" {
            let secret = head
                .single("X-Firecrab")
                .map_err(|_| 401_u16)?
                .unwrap_or_default();
            if !lock(&self.access).accepts(secret) {
                return Err(401);
            }
        }
        let method = match path {
            "/api/screen" if matches!(head.method, Method::Get | Method::Post) => {
                head.method.clone()
            }
            "/api/screen" => return Err(405),
            "/api/terminal" if matches!(head.method, Method::Get | Method::Post) => {
                head.method.clone()
            }
            "/api/terminal" => return Err(405),
            "/api/open" | "/api/action" | "/api/table" | "/api/choices" | "/api/form"
            | "/api/run" | "/api/stop" | "/api/output" | "/api/find" | "/api/film"
            | "/api/suggest" | "/api/nav" | "/api/chat" | "/api/look" | "/api/draft"
            | "/api/log" | "/api/icon" => Method::Post,
            _ if path.starts_with("/icon/") => Method::Get,
            "/api/catalog" | "/api/words" | "/api/films" => Method::Get,
            "/api/state" | "/api/ping" | "/api/picture" => Method::Get,
            _ if self.files.iter().any(|(name, _)| *name == path) => Method::Get,
            _ => return Err(404),
        };
        if head.method != method {
            return Err(405);
        }
        if method == Method::Get && head.length != 0 {
            return Err(400);
        }
        if method == Method::Post {
            if head.single("Content-Length")?.is_none() {
                return Err(400);
            }
            let kind = head.single("Content-Type")?.unwrap_or_default();
            let mime = kind.split(';').next().unwrap_or_default().trim();
            if path == "/api/icon" && head.png()? {
                return Ok(());
            }
            if !mime.eq_ignore_ascii_case("application/json") {
                return Err(415);
            }
        }
        Ok(())
    }

    fn route(
        &self,
        head: &Head,
        body: &[u8],
        stream: &TcpStream,
        until: Instant,
    ) -> Result<Stage, u16> {
        let (path, query) = head.url.split_once('?').unwrap_or((&head.url, ""));
        let bytes = match path {
            "/api/open" => {
                let value = serde_json::from_slice::<Value>(body).unwrap_or_default();
                let key = value["key"].as_str().unwrap_or_default();
                #[cfg(target_os = "linux")]
                {
                    let peer = stream.peer_addr().map_err(|_| 401_u16)?;
                    let port = self.port;
                    let access = self.access.clone();
                    let key = key.to_owned();
                    return submit(&self.opening, until, move || {
                        let allowed = super::access::allowed(peer, port);
                        let mut access = lock(&access);
                        let now = Instant::now();
                        if now >= until {
                            return Err(503);
                        }
                        let secret = access.open(&key, allowed, now)?;
                        Ok(json!({"secret": secret}))
                    });
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = stream;
                    let mut access = lock(&self.access);
                    let secret = access.open(key, true, Instant::now())?;
                    json(&json!({"secret": secret}))
                }
            }
            _ if path.starts_with("/icon/") => {
                let destination = head.single("Sec-Fetch-Dest")?;
                if destination.is_some_and(|kind| kind != "image") {
                    return Err(403);
                }
                let path = path.to_owned();
                let state = self.state.clone();
                return submit_bytes(&self.forms, until, move || {
                    let state = lock(&state);
                    let (kind, bytes) = state.inside.icon(&path).ok_or(404_u16)?;
                    Ok(response(200, kind, bytes))
                });
            }
            "/api/look" | "/api/log" | "/api/draft" => {
                let tab = head.tab()?.to_owned();
                let state = self.state.clone();
                let path = path.to_owned();
                let body = body.to_vec();
                return submit(&self.work, until, move || {
                    super::inside::request(&state, &path, &body, &tab, until)
                });
            }
            "/api/icon" => {
                head.tab()?;
                let state = self.state.clone();
                let png = head.png()?;
                let body = body.to_vec();
                let query = query.to_owned();
                return submit(&self.work, until, move || {
                    super::icon::change(&state, &query, &body, png, until)
                });
            }
            "/api/picture" => {
                let state = self.state.clone();
                let hash = query.to_owned();
                return submit(&self.forms, until, move || {
                    super::icon::picture(&state, &hash)
                });
            }
            "/api/screen" => {
                let tab = head.tab()?;
                if head.method == Method::Get {
                    let watcher = lock(&self.state).screen(query, tab, &HEADERS)?;
                    return Ok(Stage::Screen(Box::new(watcher)));
                }
                if !query.is_empty() {
                    return Err(400);
                }
                let state = self.state.clone();
                let tab = tab.to_owned();
                let body = body.to_vec();
                return submit(&self.work, until, move || {
                    super::screen::request(&state, &tab, &body, until)
                });
            }
            "/api/terminal" => {
                let tab = head.tab()?;
                if head.method == Method::Get {
                    let stream = lock(&self.state).terminal_stream(query, tab, &HEADERS)?;
                    return Ok(Stage::Terminal(Box::new(stream)));
                }
                if !query.is_empty() {
                    return Err(400);
                }
                let state = self.state.clone();
                let tab = tab.to_owned();
                let body = body.to_vec();
                return submit(&self.keys, until, move || {
                    super::terminal::request(&state, &tab, &body, until)
                });
            }
            "/api/chat" => {
                head.tab()?;
                let state = self.state.clone();
                let body = body.to_vec();
                return submit(&self.forms, until, move || {
                    super::chat::request(&state, &body, until)
                });
            }
            "/api/nav" => {
                let to = serde_json::from_slice(body).map_err(|_| 400_u16)?;
                let tab = head.tab()?.to_owned();
                let state = self.state.clone();
                return submit(&self.work, until, move || lock(&state).navigate(tab, to));
            }
            "/api/action" => {
                let mut action: Ask = serde_json::from_slice(body).map_err(|_| 400_u16)?;
                if let Ask::Guest { tab, .. } = &mut action {
                    *tab = head.tab()?.to_owned();
                }
                return self.action(action, until);
            }
            "/api/catalog" | "/api/table" | "/api/choices" | "/api/form" | "/api/run"
            | "/api/stop" | "/api/output" | "/api/find" | "/api/film" | "/api/suggest" => {
                let queue = match path {
                    "/api/table" | "/api/choices" => &self.reads,
                    "/api/run" => &self.runs,
                    "/api/stop" | "/api/film" => &self.work,
                    _ => &self.forms,
                };
                let state = self.state.clone();
                let path = path.to_owned();
                let body = body.to_vec();
                return submit_bytes(queue, until, move || {
                    use super::commands::Refusal;
                    match super::commands::request(&state, &path, &body, until) {
                        Ok(value) => Ok(json(&value)),
                        Err(Refusal::Status(status)) => Err(status),
                        Err(Refusal::Busy(text)) => {
                            Ok(response(409, "text/plain; charset=utf-8", text.as_bytes()))
                        }
                    }
                });
            }
            "/api/films" => {
                let state = self.state.clone();
                return submit(&self.forms, until, move || {
                    let (words, films) = {
                        let state = lock(&state);
                        (state.session.words, state.films())
                    };
                    Ok(super::scene::data(words, Some(films)))
                });
            }
            "/api/words" => {
                let state = self.state.clone();
                return submit(&self.forms, until, move || {
                    let words = lock(&state).session.words;
                    Ok(page::words(words))
                });
            }
            "/api/state" => {
                let seen = if query.is_empty() {
                    0
                } else {
                    query
                        .strip_prefix("seen=")
                        .and_then(|s| s.parse().ok())
                        .ok_or(400_u16)?
                };
                // The page uses the poll itself to notice a lost server within five seconds.
                let wait = match head.single("Prefer")? {
                    Some("wait=4") => Duration::from_secs(4),
                    _ => WAIT,
                };
                let tab = head.tab()?;
                if let Ok(mut state) = self.state.try_lock() {
                    let now = Instant::now();
                    state.inside.touch(tab, now);
                    state.tabs.touch(tab, now);
                }
                return Ok(Stage::Waiting(seen, wait));
            }
            "/api/ping" => response(204, "text/plain", b""),
            _ => self
                .files
                .iter()
                .find(|(name, _)| *name == path)
                .ok_or(404_u16)?
                .1
                .clone(),
        };
        Ok(Stage::Sending(bytes, 0))
    }
}

struct Head {
    method: Method,
    url: String,
    headers: Vec<Header>,
    length: usize,
}

impl Head {
    fn png(&self) -> Result<bool, u16> {
        Ok(self
            .single("Content-Type")?
            .is_some_and(|value| value.eq_ignore_ascii_case("image/png")))
    }

    fn tab(&self) -> Result<&str, u16> {
        let tab = self.single("X-Firecrab-Tab")?.unwrap_or_default();
        if tab.len() > 64 {
            return Err(400);
        }
        Ok(tab)
    }

    fn path(&self) -> &str {
        self.url.split_once('?').map_or(&self.url, |(path, _)| path)
    }

    fn single(&self, name: &'static str) -> Result<Option<&str>, u16> {
        let mut matching = self.headers.iter().filter(|h| h.field.equiv(name));
        let value = matching.next().map(|h| h.value.as_str());
        if matching.next().is_some() {
            Err(400)
        } else {
            Ok(value)
        }
    }

    fn parse(bytes: &[u8], port: u16) -> Result<Self, u16> {
        let text = std::str::from_utf8(bytes).map_err(|_| 400_u16)?;
        let mut lines = text.split("\r\n");
        let mut line = lines.next().unwrap_or_default().split(' ');
        let method = line.next().and_then(|s| s.parse().ok()).ok_or(400_u16)?;
        let url = line.next().ok_or(400_u16)?.to_owned();
        if !matches!(line.next(), Some("HTTP/1.0" | "HTTP/1.1")) || line.next().is_some() {
            return Err(400);
        }
        let headers = lines
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| 400_u16)?;
        let mut head = Self {
            method,
            url,
            headers,
            length: 0,
        };
        let host = head.single("Host").map_err(|_| 403_u16)?.ok_or(403_u16)?;
        let local = ["127.0.0.1", "localhost"]
            .into_iter()
            .find(|name| host == format!("{name}:{port}") || (port == 80 && host == *name))
            .ok_or(403_u16)?;
        if let Some(origin) = head.single("Origin").map_err(|_| 403_u16)?
            && origin != format!("http://{local}:{port}")
            && !(port == 80 && origin == format!("http://{local}"))
        {
            return Err(403);
        }
        // The page always sends a known length. Never accept ambiguous framing.
        if head.single("Transfer-Encoding")?.is_some() || head.single("Expect")?.is_some() {
            return Err(400);
        }
        if let Some(length) = head.single("Content-Length")? {
            if !length.bytes().all(|b| b.is_ascii_digit()) {
                return Err(400);
            }
            head.length = length.parse().map_err(|_| 400_u16)?;
            // `check` refuses a page without the secret before its body is read.
            let most = if head.path() == "/api/terminal" {
                TERMINAL_BODY
            } else if head.path() == "/api/icon" && head.png()? {
                crate::identity::MAX_BYTES
            } else {
                BODY
            };
            if head.length > most {
                return Err(413);
            }
        }
        Ok(head)
    }
}

#[derive(Default)]
struct Incoming {
    bytes: Vec<u8>,
    head: Option<Head>,
}

impl Drop for Incoming {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.bytes.zeroize();
    }
}

impl Incoming {
    fn push(
        &mut self,
        bytes: &[u8],
        app: &App,
        stream: &TcpStream,
        until: Instant,
    ) -> Result<Option<Stage>, u16> {
        let from = self.bytes.len().saturating_sub(3);
        self.bytes.extend_from_slice(bytes);
        if self.head.is_none() {
            let end = self.bytes[from..]
                .windows(4)
                .position(|part| part == b"\r\n\r\n");
            let Some(end) = end.map(|i| from + i) else {
                return if self.bytes.len() > HEAD {
                    Err(431)
                } else {
                    Ok(None)
                };
            };
            if end > HEAD {
                return Err(431);
            }
            let head = Head::parse(&self.bytes[..end], app.port)?;
            app.check(&head)?;
            self.head = Some(head);
            self.bytes.drain(..end + 4);
        }
        if let Some(head) = &self.head
            && self.bytes.len() >= head.length
        {
            return app
                .route(head, &self.bytes[..head.length], stream, until)
                .map(Some);
        }
        Ok(None)
    }
}

enum Stage {
    Screen(Box<super::screen::Stream>),
    Terminal(Box<super::terminal::Stream>),
    Reading(Incoming),
    Waiting(u64, Duration),
    Working(Receiver<Result<Bytes, u16>>),
    Sending(Bytes, usize),
}

struct Client {
    stream: TcpStream,
    stage: Stage,
    until: Instant,
}

impl Client {
    fn replaceable(&self) -> bool {
        matches!(&self.stage, Stage::Reading(input) if input.head.as_ref().is_none_or(|head| head.path() == "/api/open"))
    }

    fn advance(&mut self, app: &App, now: Instant) -> io::Result<bool> {
        let bytes = match &mut self.stage {
            Stage::Screen(stream) => return stream.advance(&self.stream, now),
            Stage::Terminal(stream) => return stream.advance(&self.stream, now),
            Stage::Reading(input) => {
                let mut buf = [0; 8192];
                let n = self.stream.read(&mut buf)?;
                if n == 0 {
                    return Ok(false);
                }
                let needs_head = input.head.is_none();
                match input.push(&buf[..n], app, &self.stream, now + TIMEOUT) {
                    Ok(None) => {
                        if needs_head && !self.replaceable() {
                            self.until = now + TIMEOUT;
                        }
                        return Ok(true);
                    }
                    Ok(Some(stage)) => {
                        self.until = now
                            + match stage {
                                Stage::Waiting(_, wait) => wait,
                                _ => TIMEOUT,
                            };
                        self.stage = stage;
                        return Ok(true);
                    }
                    Err(status) => error(status),
                }
            }
            Stage::Waiting(seen, _) => {
                if *seen == app.version && now < self.until {
                    // A tab that went into the background cancels its poll.
                    return self.stream.peek(&mut [0]).map(|n| n != 0);
                }
                app.latest.clone()
            }
            Stage::Working(answer) => match answer.try_recv() {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(status)) => error(status),
                Err(TryRecvError::Disconnected) => error(503),
                Err(TryRecvError::Empty) if now >= self.until => error(503),
                Err(TryRecvError::Empty) => return Ok(true),
            },
            Stage::Sending(bytes, at) => {
                let n = self.stream.write(&bytes[*at..])?;
                *at += n;
                if *at == bytes.len() {
                    // A close with unread input can reset the socket before the browser sees
                    // the rejection. Send the end first and discard only what is ready now.
                    self.stream.shutdown(Shutdown::Write)?;
                    let _ = io::copy(
                        &mut (&self.stream).take((HEAD + BODY) as u64),
                        &mut io::sink(),
                    );
                }
                return Ok(n > 0 && *at < bytes.len());
            }
        };
        self.stage = Stage::Sending(bytes, 0);
        self.until = now + TIMEOUT;
        Ok(true)
    }

    fn keep(&mut self, app: &App, now: Instant) -> bool {
        if now >= self.until && matches!(self.stage, Stage::Reading(_) | Stage::Sending(..)) {
            return false;
        }
        for _ in 0..READS {
            match self.advance(app, now) {
                Ok(true) if matches!(self.stage, Stage::Reading(_)) => {}
                Ok(more) => return more,
                Err(e) => {
                    return matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    );
                }
            }
        }
        true
    }
}

pub(super) fn serve(listener: TcpListener, mut app: App, stop: Arc<AtomicBool>) {
    let mut clients: Vec<Client> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        app.read_state();
        clients.retain_mut(|client| client.keep(&app, now));
        for _ in 0..CLIENTS {
            let oldest = if clients.len() == CLIENTS {
                let Some(index) = clients.iter().position(Client::replaceable) else {
                    break;
                };
                Some(index)
            } else {
                None
            };
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            if stream.set_nonblocking(true).is_ok() {
                if let Some(index) = oldest {
                    clients.remove(index);
                }
                let mut client = Client {
                    stream,
                    stage: Stage::Reading(Incoming::default()),
                    until: now + HEAD_TIME,
                };
                if client.keep(&app, now) {
                    clients.push(client);
                }
            }
        }
        thread::park_timeout(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;
    use crate::session::Jobs;
    use crate::settings::Store;

    fn sample() -> (App, Arc<Mock>) {
        let words = Words::EN;
        let host = Arc::new(Mock::sample());
        let access = Arc::new(Mutex::new(Access::new(words).unwrap()));
        let state = State::new(host.clone(), Jobs::Inline, Store::sample(), words);
        (
            App::new(0, words, access, Arc::new(Mutex::new(state))),
            host,
        )
    }

    #[test]
    fn an_icon_from_linux_has_only_its_own_sandbox_policy() {
        let response = response(200, "image/svg+xml", b"<svg/>");
        let reply = std::str::from_utf8(&response).unwrap();
        assert_eq!(reply.matches("Content-Security-Policy:").count(), 1);
        assert!(reply.contains(
            "Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'"
        ));
        assert!(reply.contains("X-Content-Type-Options: nosniff"));
        assert!(reply.contains("Content-Type: image/svg+xml"));
    }

    #[test]
    fn a_browser_can_leave_out_the_default_port() {
        for name in ["localhost", "127.0.0.1"] {
            for host in [name.into(), format!("{name}:80")] {
                let head = format!("GET / HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{name}");
                assert!(Head::parse(head.as_bytes(), 80).is_ok());
                assert!(Head::parse(head.as_bytes(), 81).is_err());
            }
        }
    }

    #[test]
    fn a_connection_waiting_for_a_key_can_give_up_its_slot() {
        let (app, _) = sample();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut browser = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let now = Instant::now();
        let mut client = Client {
            stream,
            stage: Stage::Reading(Incoming::default()),
            until: now + HEAD_TIME,
        };
        write!(browser, "POST /api/open HTTP/1.1\r\nHost: localhost:0\r\nContent-Type: application/json\r\nContent-Length: 90\r\n\r\n{{").unwrap();
        client.stream.peek(&mut [0]).unwrap();
        client.stream.set_nonblocking(true).unwrap();
        assert!(client.keep(&app, now));
        assert!(client.replaceable());
        assert!(!client.keep(&app, now + HEAD_TIME));
    }

    #[test]
    fn one_turn_takes_all_of_a_body_that_has_arrived() {
        let (app, _) = sample();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut browser = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let body = "x".repeat(40_000);
        let head = "POST /api/open HTTP/1.1\r\nHost: localhost:0\r\nContent-Type: application/json\r\nContent-Length: 60000\r\n\r\n";
        write!(browser, "{head}{body}").unwrap();
        let mut seen = vec![0; head.len() + body.len()];
        while stream.peek(&mut seen).unwrap() < seen.len() {
            thread::yield_now();
        }
        stream.set_nonblocking(true).unwrap();
        let now = Instant::now();
        let mut client = Client {
            stream,
            stage: Stage::Reading(Incoming::default()),
            until: now + HEAD_TIME,
        };
        assert!(client.keep(&app, now));
        assert!(matches!(&client.stage, Stage::Reading(input) if input.bytes.len() == body.len()));
    }

    #[test]
    fn a_stuck_directory_leaves_room_for_another_read_but_never_a_fifth_worker() {
        let pool = Folders::default();
        let (hold, release) = mpsc::channel::<()>();
        let release = Arc::new(Mutex::new(release));
        let now = Instant::now();
        for _ in 0..4 {
            let wait = release.clone();
            let (began, started) = mpsc::channel();
            let queue = pool.queue(now + TIMEOUT * 3).unwrap();
            queue
                .try_send(Box::new(move || {
                    began.send(()).unwrap();
                    let _ = lock(&wait).recv();
                }))
                .unwrap();
            started.recv_timeout(TIMEOUT).unwrap();
        }
        assert!(matches!(pool.queue(now + TIMEOUT * 3), Err(503)));
        drop(hold);
    }

    #[test]
    fn a_sandbox_can_stop_while_a_folder_is_slow() {
        let (app, host) = sample();
        // Keep both disk requests waiting until after the answer.
        let (send, disk) = mpsc::sync_channel(2);
        lock(&app.folders.0).push(FolderReader {
            send,
            started: Arc::default(),
        });
        let until = Instant::now() + TIMEOUT;
        let _listing = app
            .action(
                Ask::Folders {
                    keys: false,
                    path: "~/".into(),
                },
                until,
            )
            .unwrap();
        let _checking = app
            .action(
                Ask::Connect {
                    vm: "1".into(),
                    path: "~/".into(),
                },
                until,
            )
            .unwrap();
        let stop = Ask::Stop {
            vm: "1".into(),
            confirmed: false,
        };
        let Stage::Working(answer) = app.action(stop, until).unwrap() else {
            panic!("expected an action");
        };
        answer.recv_timeout(TIMEOUT).unwrap().unwrap();
        assert_eq!(host.asked(), [crate::host::Action::Stop("1".into())]);
        assert_eq!(disk.try_iter().count(), 2);
    }

    #[test]
    fn an_action_that_times_out_gets_an_answer_and_is_never_run() {
        let (mut app, host) = sample();
        let (send, requests) = mpsc::sync_channel(1);
        app.work = send;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut browser = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        let until = Instant::now();
        let stop = Ask::Stop {
            vm: "1".into(),
            confirmed: false,
        };
        let stage = app.action(stop, until).unwrap();
        let mut client = Client {
            stream,
            stage,
            until,
        };
        assert!(client.keep(&app, until));
        assert!(!client.keep(&app, until));
        let mut response = String::new();
        browser.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.0 503"));
        requests.recv().unwrap()();
        assert!(host.asked().is_empty());
    }
}
