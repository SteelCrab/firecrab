//! The update continues when a page is closed.
pub(crate) mod bootstrap;
#[cfg(test)]
mod tests;

use super::{Host, Jobs, Msg, Session, Words};
use crate::host::UpdateCheck;
use crate::news::{self, CURRENT, Edition};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STEPS: [&str; 4] = [
    "update.fetch",
    "update.verify",
    "update.changing_service",
    "update.reopen",
];
pub const DOWNLOAD: &str = "https://github.com/SteelCrab/firecrab/releases/latest";
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn cache() -> Option<PathBuf> {
    let folder = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let root = if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|p| p.join("Library/Caches"))
    } else {
        folder("XDG_CACHE_HOME").or_else(|| folder("HOME").map(|p| p.join(".cache")))
    };
    let path = root?.join("firecrab-updates");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(&path).ok()?;
    (!path.is_symlink()).then_some(path)
}

fn load(path: &Path) -> Option<Value> {
    let mut bytes = vec![];
    File::open(path)
        .ok()?
        .take(3_200_001)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 3_200_000 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn save(path: &Path, data: &Value) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = File::options().create_new(true).write(true).open(&temp)?;
        serde_json::to_writer(&mut file, data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub(super) fn check(
    host: &dyn Host,
    folder: Option<&Path>,
    manual: bool,
    at: u64,
) -> Result<UpdateCheck, String> {
    let Some(folder) = folder else {
        return host.update_check();
    };
    let _ = fs::create_dir_all(folder);
    let _guard = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join("look.lock"))
        .ok()
        .and_then(|file| {
            file.lock().ok()?;
            Some(file)
        });
    let path = folder.join("release.json");
    if !manual
        && let Some(mut last) = load(&path)
        && last["build"] == CURRENT
        && last["at"]
            .as_u64()
            .and_then(|start| at.checked_sub(start))
            .is_some_and(|age| age < 3600)
    {
        return Ok(UpdateCheck {
            path: "firecrab".into(),
            report: last["report"].take(),
            applied: None,
        });
    }
    let check = host.update_check()?;
    if check.report["error"].is_null() && check.report["current"].is_string() {
        let _ = save(
            &path,
            &json!({"build":CURRENT,"at":at,"report":check.report}),
        );
    }
    Ok(check)
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Event {
    pub event: String,
    pub step: String,
    pub bytes: u64,
    pub total: u64,
    pub error: Option<String>,
}

#[derive(Default)]
struct Cancel {
    pipe: Option<ChildStdin>,
    requested: bool,
}

impl Cancel {
    fn send(&mut self) {
        self.requested = true;
        if let Some(mut pipe) = self.pipe.take() {
            let _ = writeln!(pipe, "cancel");
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Method {
    #[default]
    Normal,
    Bootstrap,
    ServiceOnly,
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Service,
    App,
    Window,
}

pub(super) fn for_face(report: &mut Value, window: bool) {
    if !report["versions"].is_object() {
        return;
    }
    let parts = &report["versions"];
    let Some(latest) = report["latest"].as_str().and_then(news::number) else {
        return;
    };
    let app = parts["app"].as_str();
    let in_app = !window && app.and_then(news::number).is_some_and(|v| v < latest);
    let managed = report["commandManaged"] != false;
    let current = [
        parts["service"].as_str(),
        parts["command"].as_str().filter(|_| managed),
        app.filter(|_| window),
    ]
    .into_iter()
    .flatten()
    .filter_map(|s| Some((news::number(s)?, s)))
    .min();
    let available = current.is_some_and(|(v, _)| v < latest);
    report["current"] = json!(current.map_or(CURRENT, |(_, s)| s));
    report["updateAvailable"] = json!(available);
    if !window {
        report["inApp"] = json!(in_app);
        report["appDownload"] = json!(false);
        if let Some(sizes) = report["sizes"].as_object_mut() {
            sizes.retain(|name, _| !name.starts_with("firecrab-desktop"));
            let total = sizes
                .values()
                .filter_map(Value::as_u64)
                .fold(0u64, u64::saturating_add);
            report["total"] = json!(total);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Updates {
    #[serde(skip)]
    rate: crate::download::Rate,
    #[serde(skip)]
    rate_started: std::time::Instant,
    #[serde(skip)]
    reading: crate::download::Reading,
    pub current: String,
    pub latest: Option<String>,
    pub total: u64,
    pub bytes: u64,
    pub step: Option<usize>,
    pub failure: Option<String>,
    pub waiting: bool,
    pub automatic: bool,
    pub done: bool,
    pub manual: bool,
    pub download: bool,
    pub command: bool,
    pub in_app: bool,
    pub manual_command: Option<String>,
    #[serde(skip)]
    pub(crate) window: bool,
    #[serde(skip)]
    explicit_app: bool,
    #[serde(skip)]
    pub(super) from_command: bool,
    #[serde(skip)]
    method: Method,
    #[serde(skip)]
    app_download: Option<String>,
    #[serde(skip)]
    app_current: bool,
    pub revision: u64,
    pub checked: bool,
    #[serde(skip)]
    pub editions: Vec<Edition>,
    #[serde(skip)]
    pub close: bool,
    #[serde(skip)]
    last_close: Option<(PathBuf, SystemTime)>,
    #[serde(skip)]
    pub(super) folder: Option<PathBuf>,
    #[serde(skip)]
    next: u64,
    #[serde(skip)]
    dismissed: Option<(String, u64)>,
    #[serde(skip)]
    input: Arc<Mutex<Cancel>>,
    #[serde(skip)]
    remote: Option<Vec<u8>>,
    #[serde(skip)]
    demo: Option<std::time::Instant>,
}

impl Default for Updates {
    fn default() -> Self {
        Self::new()
    }
}

impl Updates {
    pub fn new() -> Self {
        Self {
            current: CURRENT.into(),
            latest: None,
            total: 0,
            bytes: 0,
            rate: Default::default(),
            rate_started: std::time::Instant::now(),
            reading: Default::default(),
            step: None,
            failure: None,
            waiting: false,
            automatic: true,
            done: false,
            manual: false,
            download: false,
            command: false,
            window: false,
            explicit_app: false,
            from_command: false,
            method: Method::Normal,
            in_app: false,
            manual_command: None,
            app_download: None,
            app_current: false,
            checked: false,
            revision: 0,
            editions: vec![],
            close: false,
            last_close: None,
            folder: None,
            next: now() + 20,
            dismissed: None,
            input: Default::default(),
            remote: None,
            demo: None,
        }
    }

    pub(super) fn restore(&mut self, folder: Option<&Path>) {
        self.folder = folder.map(PathBuf::from);
        if let Some(dir) = folder
            && let Some(saved) = load(&dir.join("updates.json"))
        {
            self.automatic = saved["automatic"].as_bool().unwrap_or(true);
            self.dismissed = serde_json::from_value(saved["later"].clone()).ok();
        }
    }

    fn persist(&self) {
        if let Some(dir) = &self.folder {
            let _ = save(
                &dir.join("updates.json"),
                &json!({"automatic":self.automatic,"later":self.dismissed}),
            );
        }
    }

    // Releases before the desktop had only a service update form.
    pub fn has_history(&self) -> bool {
        news::number(self.latest.as_deref().unwrap_or(&self.current)) >= Some([0, 5, 0])
    }

    fn marker(path: &Path) -> Option<SystemTime> {
        let file = path.symlink_metadata().ok()?;
        if !file.is_file() || file.len() != 0 {
            return None;
        }
        file.modified().ok()
    }

    // A snapshot and the installer's event can announce the same request.
    // Leave it available for withdrawal until all windows agree to close.
    pub(crate) fn request_close(&mut self, path: &Path) {
        let request = Self::marker(path).map(|time| (path.to_owned(), time));
        if request != self.last_close {
            self.close = request.is_some();
            self.last_close = request;
        }
    }

    #[cfg(feature = "window")]
    pub(crate) fn before_quit(&self) -> impl FnOnce() -> bool + use<> {
        let pending = self.close;
        let marker = self.last_close.clone();
        move || {
            !pending
                || marker.is_some_and(|(path, time)| {
                    Self::marker(&path) == Some(time) && fs::remove_file(path).is_ok()
                })
        }
    }

    fn target(&self) -> Target {
        if self.window {
            Target::Window
        } else if self.explicit_app {
            Target::App
        } else {
            Target::Service
        }
    }

    pub(super) fn includes_app(&self) -> bool {
        self.target() != Target::Service
    }

    pub fn replacing_app(&self) -> bool {
        self.includes_app()
            && !self.app_current
            && self.method == Method::Normal
            && !self.download
            && self.app_download.is_none()
    }
    pub fn running(&self) -> bool {
        self.step.is_some() || self.waiting
    }
    pub fn cancellable(&self) -> bool {
        self.waiting || self.step.is_some_and(|n| n < 2)
    }
    pub fn card(&self, at: u64) -> bool {
        self.running()
            || self.manual
            || self.latest.as_ref().is_some_and(|v| {
                !self
                    .dismissed
                    .as_ref()
                    .is_some_and(|(version, until)| version == v && at < *until)
            })
    }
    pub fn later(&mut self, at: u64) {
        if !self.running() {
            self.manual = false;
            self.dismissed = self.latest.clone().map(|v| (v, at + 3 * 86400));
            self.persist();
        }
    }
    pub fn reload(&mut self, w: Words) {
        let through = self.latest.as_deref().unwrap_or(&self.current);
        let mut list = news::local(w.lang, CURRENT);
        if let Some(bytes) = &self.remote
            && let Some(remote) = news::read(bytes, w.lang)
            && remote.first().is_some_and(|e| e.version == through)
        {
            list = remote;
        }
        list.retain(|e| news::number(&e.version) <= news::number(through));
        if list.first().is_none_or(|v| v.version != through) {
            list.insert(
                0,
                Edition {
                    known: false,
                    version: through.into(),
                    date: String::new(),
                    features: vec![],
                    other: None,
                },
            );
        }
        self.editions = list;
        self.revision += 1;
    }
    pub(super) fn checked(
        &mut self,
        current: &str,
        latest: Option<&str>,
        report: &Value,
        w: Words,
    ) {
        if self.running() {
            return;
        }
        if latest.is_some() {
            self.done = false;
            self.manual = false;
        }
        self.checked = true;
        self.current = current.into();
        self.latest = latest.map(String::from);
        self.command = report["commandManaged"] == false;
        self.total = report["total"].as_u64().unwrap_or_default();
        self.method = if report["serviceOnly"] == true {
            Method::ServiceOnly
        } else if report["legacy"] == true {
            Method::Bootstrap
        } else {
            Method::Normal
        };
        self.manual_command =
            (self.method == Method::ServiceOnly && !self.command).then(bootstrap::hint);
        self.in_app = report["inApp"] == true;
        self.app_current = report["sizes"].as_object().is_some_and(|sizes| {
            !sizes
                .keys()
                .any(|name| name.starts_with("firecrab-desktop"))
        });
        self.app_download = report["versions"]["app"]
            .as_str()
            .filter(|_| report["appDownload"] == true && latest.is_some())
            .map(str::to_owned);
        self.download = self.app_download.is_some() && self.total == 0;
        if self.command && self.total == 0 && self.method == Method::Normal && !self.download {
            self.latest = None;
        }
        self.remote = (!report["news"].is_null())
            .then(|| serde_json::to_vec(&report["news"]).ok())
            .flatten();
        self.reload(w);
    }
    pub fn title(&self, w: Words) -> String {
        if let Some(version) = &self.latest {
            return format!("{} → {version}", self.current);
        }
        if self.checked || self.done {
            self.current.clone()
        } else {
            w.fill("update.current", &[("version", &self.current)])
        }
    }

    pub fn progress(&self) -> Option<f32> {
        let step = self.step?;
        let fraction = if step == 0 {
            (self.bytes as f32 / self.total.max(1) as f32).min(1.)
        } else {
            0.4
        };
        Some(((step as f32 + fraction) / STEPS.len() as f32).min(1.))
    }

    pub fn action(&self, w: Words) -> &'static str {
        w.t(if self.method == Method::ServiceOnly {
            "update.service"
        } else if self.download {
            "update.download"
        } else if self.failure.is_some() {
            "word.try_again"
        } else {
            "command.update.name"
        })
    }
    pub fn step_key(&self, index: usize) -> &'static str {
        if index == 3 && !self.includes_app() {
            "update.in_app"
        } else if index == 3 && !self.replacing_app() {
            "command.update.name"
        } else {
            STEPS[index]
        }
    }
    pub(crate) fn status_with_work(&self, w: Words, work: Option<&str>) -> String {
        match work {
            Some(line) if self.step.is_some() => format!("{} · {line}", self.status(w)),
            Some(line) => line.into(),
            None => self.status(w),
        }
    }

    pub fn status(&self, w: Words) -> String {
        if self.waiting {
            return w.t("update.waiting").into();
        }
        let size = || {
            w.fill(
                "update.size",
                &[("size", &self.total.div_ceil(1_000_000).to_string())],
            )
        };
        if let Some(i) = self.step {
            let text = w.t(self.step_key(i));
            return if i == 0 && self.total > 0 {
                format!(
                    "{text} {}",
                    super::imports::transfer(w, self.bytes, Some(self.total), self.reading)
                )
            } else {
                text.into()
            };
        }
        if self.latest.is_none() && (self.checked || self.done) {
            return w.t("update.newest").into();
        }
        if self.total > 0 && self.latest.is_some() {
            return size();
        }
        String::new()
    }
}

pub(crate) fn work(
    w: Words,
    (terminals, tasks, other): (u64, u64, u64),
    waiting: bool,
) -> Option<String> {
    let items = [
        ("update.terminals", terminals),
        ("update.tasks", tasks),
        ("update.other_tasks", other),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(key, n)| w.count(key, n))
    .reduce(|a, b| w.fill("update.both", &[("a", &a), ("b", &b)]))?;
    Some(w.fill(
        if waiting {
            "update.wait_for"
        } else {
            "update.ends"
        },
        &[("work", &items)],
    ))
}

impl Session {
    pub fn update_work(&self) -> Option<String> {
        let u = &self.updates;
        // Before a check, expose the process count to the browser as well.
        // Once the plan is known only an app replacement will close sessions.
        if (u.checked && !u.replacing_app()) || u.step.is_some_and(|step| step > 2) {
            return None;
        }
        let c = self.work_counts();
        if u.waiting && c.lasting > 0 {
            let pending = work(self.words, (c.terminals, c.turns, c.tasks), true);
            let ends = work(self.words, (0, 0, c.lasting), false);
            return Some(
                pending
                    .into_iter()
                    .chain(ends)
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
        }
        work(
            self.words,
            (c.terminals, c.turns, c.tasks + c.lasting),
            u.waiting,
        )
    }

    pub fn set_automatic(&mut self, auto: bool) {
        self.updates.automatic = auto;
        self.updates.persist();
        if auto {
            self.check_update(false)
        }
    }

    pub fn update_tick(&mut self, at: u64) -> bool {
        self.publish_work();
        if self.updates.waiting && !self.work_counts().waiting() {
            self.updates.waiting = false;
            self.start_update(false);
            return true;
        }
        if let Some(start) = self.updates.demo {
            let f = start.elapsed().as_secs_f32() / 1.8;
            if f >= 4. {
                self.finish_update();
                return true;
            }
            self.updates.step = Some(f as usize);
            self.updates.bytes = (f.min(1.) * self.updates.total as f32) as u64;
            return true;
        }
        if at >= self.updates.next && !self.updates.running() {
            self.updates.next = at + 21600;
            if self.updates.automatic {
                self.check_update(false);
                return true;
            }
        }
        false
    }

    // A command worker would be stopped by the very app it is replacing.
    // Check even with automatic checks off. If there is work, the Update
    // page offers the same two choices as a direct visit.
    pub(super) fn request_app_update(&mut self) {
        if !self.updates.running() {
            self.updates.explicit_app = true;
            self.updates.from_command = true;
            self.updates.latest = None;
            self.updates.failure = None;
            self.release_changed();
        }
    }

    pub fn start_update(&mut self, wait: bool) {
        let u = &mut self.updates;
        let Some(latest) = u.latest.clone() else {
            return;
        };
        if u.running() || u.download {
            return;
        }
        u.failure = None;
        u.waiting = wait;
        if wait {
            return;
        }
        u.step = Some(0);
        u.bytes = 0;
        u.rate = Default::default();
        u.rate_started = std::time::Instant::now();
        u.reading = Default::default();
        if self.sample {
            u.demo = Some(std::time::Instant::now());
            return;
        }
        let Jobs::Threads { send, .. } = &self.jobs else {
            u.step = None;
            return;
        };
        u.input = Default::default();
        let (send, host, input) = (send.clone(), self.host.clone(), u.input.clone());
        let (target, method) = (u.target(), u.method);
        std::thread::spawn(move || {
            let post = |event| send(Msg::Update(event));
            if let Err(error) = run(&*host, &latest, target, method, input, &post) {
                post(Event {
                    event: "failure".into(),
                    error: Some(error.into()),
                    ..Default::default()
                });
            }
        });
    }

    pub fn cancel_update(&mut self) {
        let u = &mut self.updates;
        if !u.cancellable() {
            return;
        }
        if u.waiting || u.demo.take().is_some() {
            u.waiting = false;
            u.step = None;
        } else if let Ok(mut cancel) = u.input.lock() {
            cancel.send();
        }
    }

    fn finish_update(&mut self) {
        let u = &mut self.updates;
        u.demo = None;
        u.done = true;
        u.explicit_app = false;
        u.step = None;
        u.manual = false;
        if let Some(app) = u.app_download.take() {
            u.current = app;
            u.download = true;
            u.total = 0;
            u.done = false;
        } else if u.method == Method::ServiceOnly && u.manual_command.is_some() {
            u.done = false;
            u.checked = false;
            u.latest = None;
        } else if let Some(v) = u.latest.take() {
            u.current = v
        }
        if let Some(dir) = &u.folder {
            let _ = fs::remove_file(dir.join("release.json"));
        }
    }

    pub(super) fn update_event(&mut self, event: Event) {
        if event.event == "end" {
            self.finish_update();
            return;
        }
        let u = &mut self.updates;
        u.step = Some(match event.step.as_str() {
            "fetch" => 0,
            "check" => 1,
            "service" => 2,
            "app" => 3,
            _ => u.step.unwrap_or(0),
        });
        u.bytes = event.bytes;
        if event.total > 0 {
            u.total = event.total
        }
        if u.step == Some(0) {
            u.reading = u
                .rate
                .sample(u.rate_started.elapsed(), u.bytes, Some(u.total));
        }
        if event.event == "closing"
            && u.window
            && !self.sample
            && let Some(dir) = cache()
        {
            u.request_close(&dir.join(format!("close-{}", std::process::id())));
        }
        if event.event == "download" && u.includes_app() {
            u.app_download = Some(CURRENT.into());
        }
        if event.event != "failure" {
            return;
        }
        u.close = false;
        if event.error.as_deref() == Some("changed") {
            if let Some(dir) = &u.folder {
                let _ = fs::remove_file(dir.join("release.json"));
            }
            u.step = None;
            u.demo = None;
            u.failure = None;
            u.latest = None;
            u.remote = None;
            u.checked = false;
            u.editions.clear();
            self.release_changed();
            return;
        }
        if u.method == Method::Bootstrap
            && !matches!(
                event.error.as_deref(),
                Some("busy" | "cancelled" | "service")
            )
        {
            u.method = Method::ServiceOnly;
            u.manual_command = Some(bootstrap::hint());
        }
        let step = u.step.take().unwrap_or(0);
        u.demo = None;
        if !u.window && event.error.as_deref() == Some("terminal") {
            u.failure = Some(format!(
                "{} · sudo firecrab update --apply",
                self.words.t("update.service_failed")
            ));
            return;
        }
        let key = match event.error.as_deref() {
            Some("cancelled") => return,
            Some("network") => "update.offline",
            Some("space") => "update.space",
            Some("busy") => "update.busy",
            Some("service") => "update.service_failed",
            Some("denied") => "update.denied",
            Some("invalid" | "missing" | "image") => "update.invalid",
            _ => "update.could_not",
        };
        u.failure = Some(format!(
            "{} · {} {}",
            self.words.t(u.step_key(step)),
            self.words.t(key),
            self.words.t(if step < 2 {
                "update.unchanged"
            } else if step == 2 {
                "update.kept"
            } else {
                "update.app_kept"
            })
        ));
    }
}

pub fn desktop_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.with_file_name(if cfg!(windows) {
        "firecrab-desktop.exe"
    } else {
        "firecrab-desktop"
    });
    path.is_file().then_some(path)
}

fn legacy_service(path: &Path) -> Command {
    #[cfg(target_os = "linux")]
    if bootstrap::managed(path) && !rustix::process::geteuid().is_root() {
        let graphical = std::env::var_os("DISPLAY")
            .or_else(|| std::env::var_os("WAYLAND_DISPLAY"))
            .is_some();
        let mut cmd = if graphical && Path::new("/usr/bin/pkexec").is_file() {
            Command::new("/usr/bin/pkexec")
        } else {
            let mut cmd = Command::new("sudo");
            cmd.args(["-n", "--"]);
            cmd
        };
        cmd.arg(path);
        return cmd;
    }
    Command::new(path)
}

fn installer(path: &Path, version: &str, target: Target) -> Command {
    let mut cmd = Command::new(path);
    cmd.args([
        "update",
        "--apply",
        "--json",
        "--from-ui",
        "--expected",
        version,
    ]);
    if target != Target::Service {
        cmd.arg("--app");
        if target == Target::Window {
            cmd.args(["--wait-for", &std::process::id().to_string()]);
        }
        if let Some(path) = desktop_path() {
            cmd.arg("--desktop-path").arg(path);
        }
    }
    cmd
}

fn run(
    host: &dyn Host,
    version: &str,
    target: Target,
    method: Method,
    input: Arc<Mutex<Cancel>>,
    send: &dyn Fn(Event),
) -> Result<(), &'static str> {
    let path = host.updater().ok_or("command")?;
    let stage = if method == Method::Bootstrap {
        if version != CURRENT {
            return Err("changed");
        }
        Some(bootstrap::prepare(&path, &input, send)?)
    } else {
        None
    };
    if input.lock().map_or(true, |c| c.requested) {
        return Err("cancelled");
    }
    let mut cmd = if method == Method::ServiceOnly {
        // Older service-only commands predate the installer's power lock.
        let guests = host.guests();
        if guests.work.counts().power {
            send(Event {
                event: "step".into(),
                step: "check".into(),
                ..Default::default()
            });
            let start = std::time::Instant::now();
            while guests.work.counts().power && start.elapsed().as_secs() < 120 {
                if input.lock().map_or(true, |c| c.requested) {
                    return Err("cancelled");
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        send(Event {
            event: "step".into(),
            step: "service".into(),
            ..Default::default()
        });
        let mut cmd = legacy_service(&path);
        cmd.args(["update", "--apply", "--json"]);
        cmd
    } else if let Some(stage) = &stage {
        let mut cmd = installer(&stage.exe, version, target);
        cmd.arg("--bootstrap");
        cmd
    } else {
        installer(&path, version, target)
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "command")?;
    {
        let mut cancel = input.lock().map_err(|_| "command")?;
        cancel.pipe = child.stdin.take();
        if cancel.requested {
            cancel.send()
        }
    }
    let mut ended = false;
    let output = child.stdout.take().ok_or("command")?;
    for line in BufReader::new(output).lines().map_while(Result::ok) {
        if method != Method::ServiceOnly
            && let Ok(event) = serde_json::from_str::<Event>(&line)
            && !event.event.is_empty()
        {
            ended |= matches!(event.event.as_str(), "end" | "failure" | "closing");
            send(event);
        }
    }
    let status = child.wait();
    input.lock().map_err(|_| "command")?.pipe.take();
    if method == Method::ServiceOnly {
        if !status.is_ok_and(|s| s.success()) {
            return Err("service");
        }
        send(Event {
            event: "end".into(),
            ..Default::default()
        });
        return Ok(());
    }
    ended.then_some(()).ok_or("command")
}
