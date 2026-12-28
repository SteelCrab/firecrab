//! One pinned release for the service, command and desktop.
mod cleanup;
mod command;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) use command::finish_previous;
mod fetch;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "linux", test))]
mod packages;
mod restart;
#[cfg(test)]
mod tests;

use crate::micromanager::release;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::Digest;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Failure = &'static str;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(clap::Args, Default)]
pub struct Desktop {
    #[arg(long, hide = true)]
    desktop_path: Option<PathBuf>,
    #[arg(long, hide = true, requires = "apply")]
    bootstrap: bool,
    #[arg(long, hide = true, requires = "apply")]
    from_ui: bool,
    #[arg(long, hide = true, requires = "apply")]
    wait_for: Option<u32>,
    #[arg(long, hide = true, requires = "apply")]
    expected: Option<String>,
    #[cfg(target_os = "linux")]
    #[arg(long,hide=true,requires_all=["apply","digest"])]
    pub staged_bundle: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    #[arg(long, hide = true, requires = "staged_bundle")]
    pub digest: Option<String>,
}

impl Desktop {
    pub fn includes_app(&self, app: bool) -> bool {
        app || self.desktop_path.is_some()
    }
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut fields = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let field = fields.next()?;
        *n = field.parse().ok()?;
        if n.to_string() != field {
            return None;
        }
    }
    fields.next().is_none().then_some(numbers)
}

fn older(current: Option<&str>, next: &str) -> bool {
    current
        .and_then(version)
        .zip(version(next))
        .is_some_and(|(a, b)| a < b)
}

#[derive(Serialize)]
struct Versions {
    service: Option<String>,
    command: String,
    app: Option<String>,
}

impl Versions {
    fn app_download(&self, supported: bool, latest: &str) -> bool {
        !supported && older(self.app.as_deref(), latest)
    }

    fn current(&self, owned: bool) -> Option<&str> {
        [
            self.service.as_deref(),
            owned.then_some(self.command.as_str()),
            self.app.as_deref(),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|s| version(s))
    }
}

fn absolute(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn cache() -> Result<PathBuf, Failure> {
    let root = if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|p| p.join("Library/Caches"))
    } else {
        absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|p| p.join(".cache")))
    };
    let root = root.ok_or("folder")?.join("firecrab-updates");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(&root)
        .map_err(|_| "folder")?;
    if root.is_symlink() {
        return Err("folder");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(|_| "folder")?;
    }
    Ok(root)
}

pub(crate) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // A concurrent child may still hold a duplicate between fork and exec.
        let _ = self.0.unlock();
    }
}

pub(crate) fn lock(dir: &Path) -> Result<Lock, Failure> {
    let path = dir.join("lock");
    if path.is_symlink() {
        return Err("folder");
    }
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "folder")?;
    file.try_lock().map_err(|_| "busy")?;
    file.set_len(0)
        .and_then(|_| writeln!(file, "{}", std::process::id()))
        .map_err(|_| "space")?;
    Ok(Lock(file))
}

fn app_path(given: Option<&Path>) -> Option<PathBuf> {
    let path = if let Some(p) = given {
        p.to_owned()
    } else if cfg!(windows) {
        absolute("ProgramFiles")?.join("Firecrab Desktop/firecrab-desktop.exe")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/Firecrab.app/Contents/MacOS/firecrab-desktop")
    } else {
        PathBuf::from("/usr/bin/firecrab-desktop")
    };
    (path.is_absolute()
        && path.is_file()
        && !path.is_symlink()
        && path.file_name()?.to_str()?
            == if cfg!(windows) {
                "firecrab-desktop.exe"
            } else {
                "firecrab-desktop"
            })
    .then_some(path)
}

fn app_version(exe: &Path) -> Option<String> {
    let out = Command::new(exe)
        .args(["--mock", "--version"])
        .output()
        .ok()?;
    let text = std::str::from_utf8(&out.stdout)
        .ok()?
        .trim()
        .strip_prefix("firecrab-desktop ")?;
    version(text)?;
    out.status.success().then(|| text.to_owned())
}

#[cfg(not(target_os = "linux"))]
fn service_version() -> Option<String> {
    #[cfg(windows)]
    if !crate::micromanager::guest_running() {
        return None;
    }
    let mut cmd =
        crate::micromanager::guest_process(&["/usr/local/bin/firecrab".into(), "--version".into()])
            .ok()?;
    read_service_version(&mut cmd)
}

fn read_service_version(cmd: &mut Command) -> Option<String> {
    let out = cmd.stdin(Stdio::null()).output().ok()?;
    let text = std::str::from_utf8(&out.stdout)
        .ok()?
        .trim()
        .strip_prefix("firecrab ")?;
    version(text)?;
    out.status.success().then(|| text.to_owned())
}

#[cfg(target_os = "linux")]
fn service_version() -> Option<String> {
    let installed = command::installed()?;
    if installed.is_symlink() {
        return None;
    }
    if std::env::current_exe()
        .ok()
        .is_some_and(|path| command::owned(&path))
    {
        return Some(CURRENT.into());
    }
    read_service_version(Command::new(installed).arg("--version"))
}

#[derive(Default)]
struct Plan {
    files: Vec<(String, u64)>,
    host: Option<String>,
    cli: Option<String>,
    app: Option<String>,
}

impl Plan {
    fn add(&mut self, meta: &release::Payload, name: String) -> Result<(), Failure> {
        let mut entries = meta.assets.iter().filter(|asset| asset.name == name);
        let size = entries.next().ok_or("missing")?.size;
        if entries.next().is_some() || !(1..=4_000_000_000).contains(&size) {
            return Err("invalid");
        }
        self.files.push((name, size));
        Ok(())
    }

    fn total(&self) -> u64 {
        self.files.iter().map(|(_, n)| n).sum()
    }

    fn report(&self) -> Value {
        Value::Object(
            self.files
                .iter()
                .map(|(n, s)| (n.clone(), json!(s)))
                .collect(),
        )
    }

    fn select(
        meta: &release::Payload,
        parts: &Versions,
        owned: bool,
        include_app: bool,
    ) -> Result<Self, Failure> {
        let mut plan = Self::default();
        let latest = &meta.tag_name;
        let arch = std::env::consts::ARCH;
        if older(parts.service.as_deref(), latest) {
            #[cfg(not(target_os = "linux"))]
            let host = {
                plan.add(meta, "install.sh".into())?;
                format!("firecrab-host-{arch}-gnu.tar.gz")
            };
            #[cfg(target_os = "linux")]
            let host = crate::update::bundle::host_tarball(
                arch,
                crate::update::bundle::host_libc(None).map_err(|_| "invalid")?,
            );
            plan.add(meta, host.clone())?;
            plan.host = Some(host);
        }
        if !cfg!(target_os = "linux") && owned && older(Some(&parts.command), latest) {
            let name = if cfg!(windows) {
                format!("firecrab-cli-{arch}-windows.zip")
            } else {
                "firecrab-cli-aarch64-macos.tar.gz".into()
            };
            plan.add(meta, name.clone())?;
            plan.cli = Some(name);
        }
        if include_app && older(parts.app.as_deref(), latest) {
            #[cfg(target_os = "linux")]
            let name = packages::filename(latest.trim_start_matches('v'), arch)?;
            #[cfg(windows)]
            let name = String::from("firecrab-desktop-x86_64-windows.msi");
            #[cfg(target_os = "macos")]
            let name = String::from("firecrab-desktop-aarch64-macos.dmg");
            plan.add(meta, name.clone())?;
            plan.app = Some(name);
        }
        Ok(plan)
    }
}

struct Events {
    json: bool,
    step: &'static str,
    total: u64,
    bytes: u64,
}

impl Events {
    fn event(&self, event: &str, reason: Option<Failure>) {
        if self.json {
            let _ = writeln!(
                io::stdout().lock(),
                "{}",
                json!({"event":event,"step":self.step,"bytes":self.bytes,"total":self.total,"error":reason})
            );
        } else if let Some(reason) = reason {
            eprintln!("{} failed ({reason})", self.step)
        } else if event != "progress" {
            println!("{} {event}", self.step)
        }
    }
    fn start(&mut self, step: &'static str) {
        self.step = step;
        self.event("step", None);
    }
}

#[cfg(any(not(target_os = "linux"), test))]
fn service(mut process: Command) -> Result<(), Failure> {
    if process
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err("service")
    }
}

#[cfg(not(target_os = "linux"))]
fn install_service(dir: &Path, host: &str, tag: &str, sums: &str) -> Result<(), Failure> {
    let installer = dir.join("install.sh");
    let mut input = tempfile::tempfile_in(dir).map_err(|_| "space")?;
    for source in [&installer, &dir.join(host)] {
        io::copy(&mut File::open(source).map_err(|_| "folder")?, &mut input)
            .map_err(|_| "space")?;
    }
    io::Seek::rewind(&mut input).map_err(|_| "folder")?;
    let mut cmd = crate::micromanager::guest_process(&[
        "bash".into(),
        "-c".into(),
        include_str!("../../scripts/micromanager/update-guest.sh").replace('\r', ""),
        "--".into(),
        tag.into(),
        release::digest(sums, "install.sh").map_err(|_| "invalid")?,
        installer
            .metadata()
            .map_err(|_| "folder")?
            .len()
            .to_string(),
        release::digest(sums, host).map_err(|_| "invalid")?,
    ])
    .map_err(|_| "service")?;
    cmd.stdin(input);
    service(cmd)
}

// A shared lock lasts for each face's in-flight power actions. Stay in
// Checking until they finish, the user cancels, or the deadline expires.
fn wait_for_power(
    cache: &Path,
    limit: std::time::Duration,
    mut proceed: impl FnMut() -> Result<(), Failure>,
) -> Result<(), Failure> {
    use std::time::{Duration, Instant};
    let path = cache.join("power.lock");
    if path.is_symlink() {
        return Err("folder");
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "folder")?;
    let start = Instant::now();
    loop {
        proceed()?;
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::WouldBlock) => (),
            Err(_) => return Err("folder"),
        }
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

fn execute(
    plan: &Plan,
    base: &str,
    tag: &str,
    events: &mut Events,
    desktop: &Desktop,
    path: Option<&Path>,
    parts: &Versions,
    #[cfg(target_os = "linux")] desktop_app: bool,
) -> Result<(), Failure> {
    let cache = cache()?;
    let cancelled = restart::listen(desktop.from_ui || desktop.wait_for.is_some());
    let proceed = || {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            Err("cancelled")
        } else {
            Ok(())
        }
    };
    let dir = cache.join(tag);
    fs::create_dir_all(&dir).map_err(|_| "folder")?;
    if dir.is_symlink() {
        return Err("folder");
    }
    let _attempt = lock(&dir)?;
    events.total = plan.total();
    events.start("fetch");
    let sums = fetch::sums(base)?;
    plan.fetch(base, &dir, &sums, |n| {
        events.bytes = n;
        events.event("progress", None);
        proceed()
    })?;
    events.start("check");
    plan.check(&dir, &sums)?;
    let stage = tempfile::tempdir_in(&dir).map_err(|_| "space")?;
    let names: &[&str] = if cfg!(windows) {
        &["firecrab.exe"]
    } else {
        &["firecrab", "firecrab-micromanager-macos"]
    };
    if let Some(name) = &plan.cli {
        command::prepare(
            &dir.join(name),
            stage.path(),
            names,
            tag.trim_start_matches('v'),
        )?;
    }
    let latest = tag.trim_start_matches('v');
    #[cfg(target_os = "macos")]
    let change = if let Some(asset) = &plan.app {
        let exe = path.ok_or("download")?;
        let current = parts.app.as_deref().ok_or("download")?;
        if app_version(exe).as_deref() != Some(current) {
            return Err("changed");
        }
        Some(macos::prepare(&dir.join(asset), exe, current, latest)?)
    } else {
        None
    };
    if plan.app.is_some() && path.and_then(app_version) != parts.app {
        return Err("changed");
    }
    proceed()?;
    if plan.host.is_some() {
        wait_for_power(&cache, std::time::Duration::from_secs(120), proceed)?;
        events.start("service");
    }
    #[cfg(not(target_os = "linux"))]
    if let Some(host) = &plan.host {
        install_service(&dir, host, tag, &sums)?;
    }
    #[cfg(target_os = "linux")]
    {
        if plan.app.is_some() {
            restart::closing(events, desktop)?
        }
        if !desktop_app && (!desktop.from_ui || nix::unistd::Uid::effective().is_root()) {
            if let Some(host) = &plan.host {
                let hash = release::digest(&sums, host).map_err(|_| "invalid")?;
                let updates = crate::update::datadir().join("updates");
                fs::create_dir_all(&updates).map_err(|_| "folder")?;
                let target = tempfile::tempdir_in(updates).map_err(|_| "folder")?;
                let file = target.path().join(host);
                fs::copy(dir.join(host), &file).map_err(|_| "space")?;
                crate::update::staged(&file, &hash).map_err(|_| "service")?;
            }
        } else if let Err(e) = packages::linux(plan, &dir, &sums) {
            if e == "package" {
                events.start("app")
            }
            if plan.app.is_some() {
                return restart::restore(path.ok_or("download")?, e);
            }
            return Err(e);
        }
    }
    events.start("app");
    if plan.cli.is_some() {
        let path = command::installed().ok_or("folder")?;
        command::replace(path.parent().ok_or("folder")?, stage.path(), names)?;
    }
    #[cfg(target_os = "macos")]
    if let Some(mut change) = change {
        let exe = path.ok_or("download")?;
        restart::closing(events, desktop)?;
        if let Err(e) = change.swap() {
            return restart::restore(exe, e);
        }
        if let Err(e) = restart::open(exe, latest) {
            return match change.rollback() {
                Ok(()) => restart::restore(exe, e),
                Err(original) => restart::restore(&original, "restore"),
            };
        }
        change.confirm();
    }
    #[cfg(windows)]
    if let Some(asset) = &plan.app {
        let exe = path.ok_or("download")?;
        restart::closing(events, desktop)?;
        if let Err(e) = packages::msi(Path::new("msiexec.exe"), &dir.join(asset)) {
            return restart::restore(exe, e);
        }
    }
    #[cfg(not(target_os = "macos"))]
    if plan.app.is_some() {
        let exe = path.ok_or("download")?;
        match restart::open(exe, latest) {
            Ok(()) => (),
            Err("timeout") => return Err("timeout"),
            Err(e) => return restart::restore(exe, e),
        }
    }
    drop(stage);
    drop(_attempt);
    cleanup::finished(&dir);
    Ok(())
}

fn verified_news(bytes: &[u8], sums: &str) -> Option<Value> {
    if bytes.len() > 3_000_000
        || release::digest(sums, "whats-new.json").ok()? != hex::encode(sha2::Sha256::digest(bytes))
    {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

fn news(meta: &release::Payload, base: &str) -> Option<Value> {
    let file = meta
        .assets
        .iter()
        .find(|file| file.name == "whats-new.json" && (1..=3_000_000).contains(&file.size))?;
    let sums = fetch::sums(base).ok()?;
    let bytes = release::get(&format!("{base}/whats-new.json"), file.size).ok()?;
    if bytes.len() as u64 != file.size {
        return None;
    }
    verified_news(&bytes, &sums)
}

fn notes(body: Option<&str>) -> Option<String> {
    let body = body?;
    let section = body
        .split_once("## Changelog")
        .map_or(body, |(_, part)| {
            part.split("\n## ").next().unwrap_or_default()
        })
        .trim();
    (!section.is_empty()).then(|| section.chars().take(16_000).collect())
}

pub fn run(app: bool, apply: bool, json: bool, desktop: Desktop) -> i32 {
    let app = desktop.includes_app(app);
    let source = std::env::current_exe().ok();
    #[cfg(target_os = "macos")]
    let source = if apply && app {
        match restart::copied() {
            Ok(original) => original,
            Err(reason) => {
                Events {
                    json,
                    step: "fetch",
                    total: 0,
                    bytes: 0,
                }
                .event("failure", Some(reason));
                return 1;
            }
        }
    } else {
        source
    };
    let mut events = Events {
        json,
        step: "fetch",
        total: 0,
        bytes: 0,
    };
    let _guard = if apply {
        match cache().and_then(|dir| lock(&dir)) {
            Ok(guard) => Some(guard),
            Err(error) => {
                events.event("failure", Some(error));
                return 1;
            }
        }
    } else {
        None
    };
    let path = app
        .then(|| app_path(desktop.desktop_path.as_deref()))
        .flatten();
    #[cfg(target_os = "linux")]
    if nix::unistd::Uid::effective().is_root()
        && desktop.desktop_path.is_some()
        && app_path(None) != path
    {
        return 1;
    }
    // The verified release command is running from a private staging directory.
    // Only the normal installation path is eligible for replacement.
    let installed = command::installed().filter(|exe| command::owned(exe));
    let owned = if desktop.bootstrap {
        installed.is_some()
    } else {
        source.as_deref().is_some_and(command::owned)
    };
    let command = if desktop.bootstrap {
        let Some(old) =
            installed.and_then(|p| read_service_version(Command::new(p).arg("--version")))
        else {
            events.event("failure", Some("command"));
            return 1;
        };
        old
    } else {
        CURRENT.into()
    };
    let parts = Versions {
        command,
        app: path.as_deref().and_then(app_version),
        service: service_version(),
    };
    let current = parts.current(owned);
    let mut report = json!({"current":current.unwrap_or(CURRENT),"versions":parts,"commandManaged":owned,"updateAvailable":false,
        "latest":null,"error":null,"notes":null,"releaseUrl":null,"sizes":{},"total":0});
    #[cfg(target_os = "macos")]
    let supported = path.as_deref().is_some_and(macos::supported);
    #[cfg(windows)]
    let supported = path
        .as_ref()
        .and_then(|exe| exe.canonicalize().ok())
        .is_some_and(|a| {
            app_path(None)
                .and_then(|exe| exe.canonicalize().ok())
                .as_ref()
                == Some(&a)
        });
    #[cfg(target_os = "linux")]
    let supported = path.as_deref() == Some(Path::new("/usr/bin/firecrab-desktop"))
        && packages::package().is_some();
    report["appManaged"] = json!(supported);
    let result = (|| {
        let (meta, root) = if desktop.bootstrap {
            release::lookup_tag(CURRENT)
        } else {
            release::lookup()
        }
        .map_err(|_| "network")?;
        let tag = &meta.tag_name;
        version(tag).ok_or("invalid")?;
        let latest = tag.trim_start_matches('v');
        if desktop.expected.as_deref().is_some_and(|v| v != latest) {
            return Err("changed");
        }
        let base = format!("{root}/download/{tag}");
        if apply {
            cleanup::attempts(&cache()?, tag);
            #[cfg(target_os = "macos")]
            if let Some(exe) = path.as_deref().filter(|_| supported) {
                macos::cleanup(exe);
            }
        }
        let plan = Plan::select(&meta, &parts, owned, supported)?;
        let download = parts.app_download(supported, latest);
        report["appDownload"] = json!(download);
        report["latest"] = json!(latest);
        report["notes"] = json!(notes(meta.body.as_deref()));
        report["releaseUrl"] = json!(
            meta.html_url
                .as_deref()
                .filter(|s| s.starts_with("https://"))
        );
        report["updateAvailable"] = json!(older(current, latest));
        report["sizes"] = plan.report();
        report["total"] = json!(plan.total());
        if app && !apply && report["updateAvailable"] == true {
            report["news"] = json!(news(&meta, &base))
        }
        if apply {
            if !plan.files.is_empty() {
                execute(
                    &plan,
                    &base,
                    tag,
                    &mut events,
                    &desktop,
                    path.as_deref(),
                    &parts,
                    #[cfg(target_os = "linux")]
                    app,
                )?;
            }
            if download {
                events.start("app");
                events.event("download", None);
            }
        }
        Ok(())
    })();
    if apply {
        match result {
            Ok(()) => events.event("end", None),
            Err(e) => events.event("failure", Some(e)),
        }
    } else {
        if let Err(e) = result {
            report["error"] = json!(e)
        }
        if json {
            println!("{report}")
        } else if let Err(reason) = result {
            eprintln!("Update check failed ({reason})")
        } else {
            println!(
                "firecrab {}\n  latest: {}",
                current.unwrap_or(CURRENT),
                report["latest"].as_str().unwrap_or_default()
            )
        }
    }
    i32::from(result.is_err())
}
