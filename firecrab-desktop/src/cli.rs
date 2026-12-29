//! The `firecrab` command. Arguments go to it as a list, never through a shell.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde::de::DeserializeOwned;

mod around;
mod catalog;
mod distro;
mod images;
mod issue;
mod kernels;
pub use issue::Issue;
pub(crate) use issue::{Repair, explain};

use crate::commands::{self, At, Catalog, End, Line, Output as Transcript, Stop, Table};
use crate::host::{
    Abilities, Action, Choices, Folder, Host, ImageRow, Keep, Network, NewSandbox, Purpose,
    SandboxImage, Snapshot, Trouble, Vm, VmState, valid_name,
};
use crate::terminal;
use crate::words::Words;

/// Reads are quick or something is wrong. Changes have no limit here: the command has
/// its own, and ending it halfway would leave the result unknown.
const READ_LIMIT: Duration = Duration::from_secs(20);
const IMPORT_POLL: Duration = Duration::from_secs(2);
/// The network for new sandboxes.
const NETWORK: (&str, &str) = ("sandbox", "172.31.240.0/24");

/// Which command the abilities were read from: its path and its time of change.
type Identity = (PathBuf, Option<SystemTime>);

#[derive(Default)]
pub struct Cli {
    guests: std::sync::OnceLock<std::sync::Arc<crate::session::inside::Guests>>,
    words: Mutex<Words>,
    /// The command to use instead of searching (tests).
    fixed: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    update: Mutex<Option<terminal::Receipt>>,
    help: Mutex<Option<Arc<Help>>>,
    ubuntu_pin: std::sync::OnceLock<Option<String>>,
    old_service: Arc<AtomicBool>,
    catalog: Mutex<Option<(Identity, Catalog)>>,
    names: Mutex<std::collections::HashMap<String, String>>,
}

struct Help {
    wait: std::sync::OnceLock<bool>,
    identity: Identity,
    shell: Result<String, String>,
    abilities: Abilities,
}

struct Output {
    ok: bool,
    code: Option<i32>,
    out: String,
    err: String,
}

fn service_error(raw: &str) -> Option<(u16, serde_json::Value)> {
    let (status, body) = raw
        .trim()
        .strip_prefix("error: ")
        .unwrap_or(raw.trim())
        .strip_prefix("HTTP ")?
        .split_once(':')?;
    let mut answer: serde_json::Value = serde_json::from_str(body).ok()?;
    Some((status.parse().ok()?, answer.get_mut("error")?.take()))
}

impl Output {
    fn service_result(self, pkexec: bool, words: Words) -> Result<(), String> {
        // Closing the password prompt cancels the request. The next snapshot offers it again.
        if self.ok || (pkexec && self.code == Some(126)) {
            return Ok(());
        }
        if pkexec && self.code == Some(127) && self.err.contains("No authentication agent found") {
            return Err(words.fill(
                "service.password",
                &[("command", "sudo firecrab service start")],
            ));
        }
        Err(self.failure(words))
    }

    /// What to show for a failure: what the command said.
    fn failure(&self, words: Words) -> String {
        let said = [&self.err, &self.out]
            .into_iter()
            .map(|text| text.trim())
            .find(|text| !text.is_empty());
        said.unwrap_or(words.t("cli.no_message")).to_owned()
    }
}

pub(crate) fn version(path: &Path, words: Words) -> Option<String> {
    let output = run(words, path, &["--version"], Some(READ_LIMIT)).ok()?;
    let version = output.out.trim().strip_prefix("firecrab ")?;
    (output.ok
        && version.len() <= 64
        && version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c)))
    .then(|| version.into())
}

impl Cli {
    pub fn new(words: Words) -> Self {
        Self {
            words: Mutex::new(words),
            ..Self::default()
        }
    }

    fn words(&self) -> Words {
        *self.words.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn at(path: PathBuf) -> Self {
        Self {
            fixed: Some(path),
            ..Self::default()
        }
    }

    /// Apps opened from the Dock or a menu get a short `PATH`, so the places the
    /// installers use are searched too.
    fn find(&self) -> Option<PathBuf> {
        if let Some(path) = &self.fixed {
            return Some(path.clone());
        }
        if let Some(path) = std::env::var_os("FIRECRAB_CLI") {
            return Some(PathBuf::from(path));
        }
        let name = if cfg!(windows) {
            "firecrab.exe"
        } else {
            "firecrab"
        };
        let mut places: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        places.extend(crate::first::folder());
        #[cfg(not(windows))]
        places.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"].map(PathBuf::from));
        #[cfg(target_os = "linux")]
        let service = crate::first::service_command();
        #[cfg(not(target_os = "linux"))]
        let service = None;
        Self::search(places, name, service)
    }

    fn search(places: Vec<PathBuf>, name: &str, service: Option<PathBuf>) -> Option<PathBuf> {
        service
            .into_iter()
            .chain(
                places
                    .into_iter()
                    .filter(|place| place.is_absolute())
                    .map(|place| place.join(name)),
            )
            .find(|path| path.is_file())
    }

    fn path(&self) -> Result<PathBuf, String> {
        self.find()
            .ok_or_else(|| self.words().t("cli.missing").to_owned())
    }

    fn change<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<String, String> {
        let output = run(self.words(), &self.path()?, args, None)?;
        if output.ok {
            Ok(output.out)
        } else {
            Err(output.failure(self.words()))
        }
    }

    fn read<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T, String> {
        self.read_for(args, READ_LIMIT)
    }

    fn read_for<T: DeserializeOwned>(&self, args: &[&str], limit: Duration) -> Result<T, String> {
        let output = run(self.words(), &self.path()?, args, Some(limit))?;
        if !output.ok {
            return Err(output.failure(self.words()));
        }
        serde_json::from_str(&output.out).map_err(|error| {
            self.words().fill(
                "cli.unknown_answer",
                &[("command", args[0]), ("reason", &error.to_string())],
            )
        })
    }

    /// Asked once for each installed command: an update may add abilities.
    fn help(&self, path: &Path) -> Arc<Help> {
        let changed = path.metadata().and_then(|data| data.modified()).ok();
        let identity = (path.to_path_buf(), changed);
        let mut known = self.help.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(help) = &*known
            && help.identity == identity
        {
            return help.clone();
        }
        let words = self.words();
        let shell = run(words, path, &["shell", "--help"], Some(READ_LIMIT)).and_then(|output| {
            if output.ok {
                Ok(output.out)
            } else {
                Err(output.failure(words))
            }
        });
        let text = shell.as_deref().unwrap_or_default();
        let abilities = Abilities {
            shell: shell.is_ok(),
            no_folder: text
                .lines()
                .any(|line| line.split_whitespace().next() == Some("--no-folder")),
            distros: distro::choices(text),
            folder: run(words, path, &["folder", "--help"], Some(READ_LIMIT))
                .is_ok_and(|output| output.ok),
            orderly_stop: shell.is_ok()
                || !run(self.words(), path, &["--version"], Some(READ_LIMIT))
                    .is_ok_and(|output| output.ok && old_version(&output.out) == Some(true)),
        };
        let help = Arc::new(Help {
            wait: Default::default(),
            identity,
            shell,
            abilities,
        });
        *known = Some(help.clone());
        help
    }

    fn effective(&self, command: Abilities) -> Abilities {
        // The managed service can lag behind a separately installed command.
        if self.old_service.load(Ordering::Relaxed) {
            Abilities {
                orderly_stop: false,
                folder: command.folder,
                ..Abilities::default()
            }
        } else {
            command
        }
    }

    fn create(
        &self,
        new: &NewSandbox,
        downloaded: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<(), String> {
        if !valid_name(&new.name) {
            return Err(self.words().fill("cli.not_a_name", &[("name", &new.name)]));
        }
        let cpu = new.cpu.to_string();
        let ram = new.ram_mib.to_string();
        let image = new
            .image
            .as_ref()
            .ok_or_else(|| self.words().t("command.from_list"))?;
        if let SandboxImage::Download(_, reference) = image
            && new.network.is_none()
        {
            let abilities = self.effective(self.help(&self.path()?).abilities);
            if let Some(distro) = abilities.shell_distro(reference) {
                if self.wait_supported()? {
                    let source = self.shell_reference(reference)?;
                    self.import_image(&source, downloaded)?;
                    downloaded(None);
                }
                let disk = new.disk_gb.to_string();
                let mut args = vec!["shell", &new.name, "--distro", distro, "--yes"];
                if abilities.no_folder {
                    args.push("--no-folder");
                }
                args.extend([
                    "--cpu",
                    &cpu,
                    "--ram",
                    &ram,
                    "--disk-gb",
                    &disk,
                    "--",
                    "true",
                ]);
                return self.change(&args).map(drop);
            }
        }
        let (alias, disk) = match image {
            SandboxImage::Installed(alias) => (alias.clone(), new.disk_gb),
            SandboxImage::Download(_, reference) => {
                let alias = self.import_image(reference, downloaded)?;
                downloaded(None);
                let images: Vec<ImageRow> = self.read(&["image", "list", "--json"])?;
                let minimum = images
                    .iter()
                    .find(|row| row.alias == alias)
                    .map_or(0, |row| row.min_disk_gb);
                (alias, new.disk_gb.max(minimum))
            }
        };
        let network = match &new.network {
            Some(id) => id.clone(),
            None => self.any_network()?,
        };
        // Not `vm run`: 0.4.3 does not have it.
        let made = self.change(&[
            "vm",
            "create",
            "--name",
            &new.name,
            "--template",
            &alias,
            "--cpu",
            &cpu,
            "--ram",
            &ram,
            "--disk-gb",
            &disk.to_string(),
            "--network",
            &network,
            "--json",
        ])?;
        let vm: Vm = serde_json::from_str(&made).map_err(|error| {
            self.words().fill(
                "cli.unknown_answer",
                &[("command", "vm"), ("reason", &error.to_string())],
            )
        })?;
        self.start(&vm.id, true)
    }

    fn power(&self, id: &str, on: bool) -> Result<(), String> {
        let verb = if on { "start" } else { "stop" };
        let Err(raw) = self.change(&["vm", verb, id, "--json"]) else {
            return Ok(());
        };
        let Some((409, error)) = service_error(&raw) else {
            return Err(raw);
        };
        if error["code"] != "invalid_state" {
            return Err(raw);
        }
        let state = serde_json::from_value::<VmState>(error["fields"]["state"].clone()).ok();
        let state = match state {
            Some(state) => state,
            None => {
                self.read::<Vec<Vm>>(&["vm", "list", "--json"])?
                    .into_iter()
                    .find(|vm| vm.id == id)
                    .ok_or_else(|| raw.clone())?
                    .state
            }
        };
        if !state.heading_to(on) {
            return Err(raw);
        }
        // A stop accepted by another client can still be in progress.
        if state == VmState::Stopping {
            loop {
                let vms: Vec<Vm> = self.read(&["vm", "list", "--json"])?;
                match vms.into_iter().find(|vm| vm.id == id).map(|vm| vm.state) {
                    Some(VmState::Stopping) => thread::sleep(Duration::from_secs(1)),
                    Some(VmState::Stopped | VmState::Created) => break,
                    _ => return Err(raw),
                }
            }
        }
        Ok(())
    }

    fn start(&self, id: &str, created: bool) -> Result<(), String> {
        self.power(id, true)?;
        let mut failed = false;
        loop {
            let next = Instant::now() + Duration::from_secs(1);
            // A missed snapshot says nothing about a start accepted by the service.
            match self.read::<Vec<Vm>>(&["vm", "list", "--json"]) {
                Ok(vms) => {
                    failed = false;
                    let Some(vm) = vms.into_iter().find(|vm| vm.id == id) else {
                        return Err(self.words().t("guest.unknown").into());
                    };
                    match vm.state {
                        VmState::Running => return Ok(()),
                        VmState::Starting | VmState::Resuming => {}
                        _ => {
                            let issue = self.words().startup_failure(
                                &vm.name,
                                created,
                                vm.startup_error.as_deref(),
                            );
                            return Err(issue.into_error());
                        }
                    }
                }
                Err(error) if failed => return Err(error),
                Err(_) => failed = true,
            }
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    fn any_network(&self) -> Result<String, String> {
        let networks: Vec<Network> = self.read(&["network", "list", "--json"])?;
        let first = networks.into_iter().min_by_key(Network::order);
        if let Some(network) = &first
            && network.name == NETWORK.0
        {
            return Ok(network.id.clone());
        }
        self.create_network()
            .or_else(|error| first.map(|network| network.id).ok_or(error))
    }

    fn create_network(&self) -> Result<String, String> {
        let made = self.change(&[
            "network",
            "create",
            "--name",
            NETWORK.0,
            "--subnet-cidr",
            NETWORK.1,
            "--json",
        ])?;
        serde_json::from_str::<Network>(&made)
            .map(|network| network.id)
            .map_err(|error| {
                self.words().fill(
                    "cli.unknown_answer",
                    &[("command", "network"), ("reason", &error.to_string())],
                )
            })
    }

    fn import(&self, reference: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Job {
            alias: String,
            status: String,
            #[serde(default)]
            log: String,
        }
        let status = |alias: &str| self.read::<Job>(&["image", "import-status", alias, "--json"]);
        let mut job: Job = match self.change(&["image", "import", reference, "--json"]) {
            Ok(started) => serde_json::from_str(&started).map_err(|error| {
                self.words().fill(
                    "cli.unknown_answer",
                    &[("command", "image"), ("reason", &error.to_string())],
                )
            })?,
            Err(error)
                if error.contains("import_in_progress")
                    || error.contains("an import is already running for this image") =>
            {
                let current = status(&reference.replace([':', '/'], "-"))?;
                if current.status == "idle" {
                    return Err(error);
                }
                current
            }
            Err(error) => return Err(error),
        };
        loop {
            match job.status.as_str() {
                "succeeded" => return Ok(job.alias),
                "running" => thread::sleep(IMPORT_POLL),
                "idle" if job.log.trim().is_empty() => {
                    return Err(self.words().t("sandbox.download_stopped").into());
                }
                _ => {
                    let last = job.log.trim().lines().last().unwrap_or(&job.status);
                    return Err(last.to_owned());
                }
            }
            job = status(&job.alias)?;
        }
    }

    fn start_service(&self, pkexec: Option<&Path>, words: Words) -> Result<(), String> {
        let path = self.path()?;
        // A password prompt on the controlling terminal would stop this background group.
        let output = if let Some(pkexec) = pkexec {
            let args = [
                "--disable-internal-agent".as_ref(),
                path.as_os_str(),
                "service".as_ref(),
                "start".as_ref(),
            ];
            run(self.words(), pkexec, &args, None)?
        } else {
            run(self.words(), &path, &["service", "start"], None)?
        };
        output.service_result(pkexec.is_some(), words)
    }

    /// The command that gives a shell in `vm`.
    fn shell_line(
        &self,
        vm: &str,
        folder: Option<&Path>,
    ) -> Result<(PathBuf, Vec<OsString>), String> {
        let path = self.path()?;
        let abilities = self.effective(self.help(&path).abilities);
        if !abilities.shell {
            return Ok((path, vec!["vm".into(), "console".into(), vm.into()]));
        }
        let mut args = vec![
            "--wait-shell".into(),
            self.words().lang.tag().into(),
            path.into_os_string(),
            vm.into(),
        ];
        if folder.is_none() && abilities.no_folder {
            args.push("--no-folder".into());
        }
        Ok((terminal::helper()?, args))
    }
}

fn old_version(text: &str) -> Option<bool> {
    let text = text.trim();
    let version = text.strip_prefix("firecrab ").unwrap_or(text);
    let version = version.strip_prefix('v').unwrap_or(version);
    let mut parts = version.split(['-', '+']).next()?.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    parts.next()?.parse::<u32>().ok()?;
    parts.next().is_none().then_some((major, minor) < (0, 5))
}

impl Host for Cli {
    fn ssh_available(&self) -> bool {
        true
    }

    fn ssh_key(&self, args: &[String], input: Option<&str>) -> Option<serde_json::Value> {
        let path = self.path().ok()?;
        let output = run_input(
            self.words(),
            &path,
            args,
            Some(Duration::from_secs(930)),
            input,
        )
        .ok()?;
        serde_json::from_str(&output.out).ok()
    }

    fn for_browser(self: Arc<Self>, words: Words) -> Arc<dyn Host> {
        Arc::new(Self {
            fixed: self.fixed.clone(),
            old_service: self.old_service.clone(),
            guests: std::sync::OnceLock::from(self.guests()),
            ..Self::new(words)
        })
    }

    fn details(&self, path: &str, at: &At) -> crate::plans::Around {
        self.inputs(path, at)
    }

    fn guests(&self) -> std::sync::Arc<crate::session::inside::Guests> {
        self.guests
            .get_or_init(crate::session::inside::Guests::local)
            .clone()
    }

    fn can_save_files(&self) -> bool {
        true
    }

    fn save_files(&self, vm: &Vm, time: Duration) -> Result<(), crate::guest::Lack> {
        use crate::guest::shell::{Lack, Limit, Shell};
        let access = self.guests().access().ok_or(Lack::Elsewhere)?;
        let output = access.run(
            &vm.into(),
            "sync",
            &[],
            Limit {
                time,
                bytes: 4096,
                ..Limit::READ
            },
        )?;
        if output.code == 0 {
            Ok(())
        } else {
            Err(Lack::Invalid)
        }
    }

    fn set_words(&self, words: Words) {
        *self.words.lock().unwrap_or_else(|e| e.into_inner()) = words;
    }
    fn version(&self) -> Option<String> {
        version(&self.path().ok()?, self.words())
    }

    fn networks(&self) -> Result<Vec<crate::session::networks::Network>, String> {
        self.read(&["network", "list", "--json"])
    }

    fn create_network(&self, name: &str) -> Result<crate::session::networks::Network, String> {
        self.read(&["network", "create", name, "--json"])
    }

    fn update_vm(
        &self,
        id: &str,
        change: &crate::session::edit::Change,
    ) -> Result<Vec<String>, String> {
        #[derive(Deserialize)]
        struct Updated {
            #[serde(default)]
            warnings: Vec<String>,
        }
        let mut args = change.args(id);
        args.push("--json".into());
        let answer = self.change(&args)?;
        serde_json::from_str::<Updated>(&answer)
            .map(|vm| vm.warnings)
            .map_err(|error| {
                self.words().fill(
                    "cli.unknown_answer",
                    &[("command", "vm update"), ("reason", &error.to_string())],
                )
            })
    }

    fn resources(&self) -> Option<serde_json::Value> {
        if cfg!(target_os = "linux") {
            return None;
        }
        self.read(&["service", "resorce", "--json"]).ok()
    }

    fn cached_abilities(&self) -> Option<Abilities> {
        let command = self.help.try_lock().ok()?.as_ref()?.abilities;
        Some(self.effective(command))
    }

    fn updater(&self) -> Option<PathBuf> {
        self.path().ok()
    }
    fn update_check(&self) -> Result<crate::host::UpdateCheck, String> {
        use crate::session::updates::bootstrap;
        let words = self.words();
        let path = self.path()?;
        let mut args = vec![OsString::from("update"), "--check".into(), "--json".into()];
        if let Some(exe) = crate::session::updates::desktop_path() {
            args.push("--app".into());
            args.push("--desktop-path".into());
            args.push(exe.into_os_string());
        }
        let mut output = run(words, &path, &args, Some(Duration::from_secs(50)))?;
        let legacy = !output.ok && output.err.contains("--app");
        let mut parsed = serde_json::from_str::<serde_json::Value>(&output.out);
        let no_app = args.len() == 3
            && bootstrap::managed(&path)
            && !parsed.as_ref().is_ok_and(|r| r["versions"].is_object());
        if (legacy || no_app)
            && let Some(report) = version(&path, words).and_then(|v| bootstrap::report(&path, &v))
        {
            return Ok(crate::host::UpdateCheck {
                path,
                report,
                applied: None,
            });
        }
        if legacy {
            output = run(
                words,
                &path,
                &["update", "--check", "--json"],
                Some(READ_LIMIT),
            )?;
            parsed = serde_json::from_str(&output.out);
        }
        // A failed network check still writes a report before exiting with status 1.
        match parsed {
            Ok(mut report) => {
                if legacy && report.is_object() {
                    report["commandManaged"] = false.into();
                    report["serviceOnly"] = true.into();
                }
                if let Some(old) = report["versions"]["service"]
                    .as_str()
                    .or_else(|| report["current"].as_str())
                    .and_then(old_version)
                {
                    self.old_service.store(old, Ordering::Relaxed);
                }
                Ok(crate::host::UpdateCheck {
                    path,
                    report,
                    #[cfg(target_os = "linux")]
                    applied: self
                        .update
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .and_then(terminal::Receipt::applied),
                    #[cfg(not(target_os = "linux"))]
                    applied: None,
                })
            }
            Err(_) if !output.ok => Err(output.failure(words)),
            Err(error) => Err(words.fill(
                "cli.unknown_answer",
                &[("command", "update"), ("reason", &error.to_string())],
            )),
        }
    }

    fn catalog(&self) -> Result<Catalog, String> {
        let path = self.path()?;
        let mut catalog = self.pages(&path)?;
        // The current host can change without an update of the program.
        let hosts = if catalog.command("host list").is_some() {
            Some(self.table("host list", &At::default())?)
        } else {
            Some(Table::default())
        };
        let api = std::env::var("FIRECRAB_API").ok();
        self.guests().destination(api.as_deref(), hosts.as_ref());
        catalog.destinations(api, &hosts.unwrap_or_default());
        catalog.configure(
            self.effective(self.help(&path).abilities),
            self.can_save_files(),
        );
        Ok(catalog)
    }

    fn table(&self, path: &str, at: &At) -> Result<Table, String> {
        self.list(path, at)
    }

    fn run(&self, line: &Line, stop: &Stop, send: &mut dyn FnMut(Transcript)) -> End {
        commands::run(self.command(line), stop, send)
    }

    fn command(&self, line: &Line) -> Result<Command, String> {
        let path = self.path()?;
        let mut command = if line.sudo {
            let full = std::path::absolute(path).map_err(|e| e.to_string())?;
            let mut sudo = Command::new("sudo");
            sudo.arg(full);
            sudo
        } else {
            Command::new(path)
        };
        command.args(&line.args);
        Ok(command)
    }

    fn open_command(&self, line: &Line) -> Result<(), String> {
        let command = self.command(line)?;
        let args: Vec<_> = command.get_args().map(OsString::from).collect();
        #[cfg(target_os = "linux")]
        if line.applies_update() {
            let receipt = terminal::open_linux(
                Path::new(command.get_program()),
                &args,
                None,
                &line.shown(),
                true,
                self.words(),
                self.version(),
            )?;
            *self.update.lock().unwrap_or_else(|e| e.into_inner()) = receipt;
            return Ok(());
        }
        terminal::open(
            Path::new(command.get_program()),
            &args,
            None,
            &line.shown(),
            true,
            self.words(),
        )
    }

    fn usage(&self) -> Option<firecrab_api_types::UsageResponse> {
        if self
            .pages(&self.path().ok()?)
            .ok()?
            .command("vm stats")
            .is_some()
        {
            return self.read(&["vm", "stats", "--json"]).ok();
        }
        Some(firecrab_api_types::UsageResponse {
            host: Default::default(),
            vms: self.read(&["vm", "list", "--json"]).ok()?,
        })
    }

    fn snapshot(&self) -> Result<Snapshot, Trouble> {
        let Some(path) = self.find() else {
            return Err(crate::first::Plan::check(None, self.words()));
        };
        if self.fixed.is_none() && std::env::var_os("FIRECRAB_CLI").is_some() && !path.is_file() {
            return Err(Trouble::Other(
                self.words()
                    .fill("setup.path", &[("path", &path.to_string_lossy())]),
            ));
        }
        let api = std::env::var("FIRECRAB_API")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let saved = api.is_none()
            && self
                .pages(&path)
                .is_ok_and(|catalog| catalog.command("host list").is_some());
        let hosts = || {
            self.table("host list", &At::default())
                .map_err(Trouble::Other)
        };
        let before = if saved { hosts()? } else { Table::default() };
        let mut vms: Vec<Vm> = self.read(&["vm", "list", "--json"]).map_err(|error| {
            if error.contains("unreachable: error sending request") {
                if self.fixed.is_none()
                    && api.is_none()
                    && before.current_url() == "http://127.0.0.1:5523"
                {
                    crate::first::Plan::check(Some(&path), self.words())
                } else {
                    Trouble::ServiceOff
                }
            } else {
                Trouble::Other(error)
            }
        })?;
        if saved && hosts()?.current_url() != before.current_url() {
            return Err(Trouble::Other(self.words().t("host.changed").into()));
        }
        self.guests().destination(api.as_deref(), Some(&before));
        vms.retain(|vm| vm.purpose == Purpose::Instance);
        vms.sort_by(|one, other| (&one.name, &one.id).cmp(&(&other.name, &other.id)));
        let names = vms
            .iter()
            .map(|vm| (vm.id.clone(), vm.name.clone()))
            .collect();
        let changed = {
            let mut cache = self.names.lock().unwrap_or_else(|e| e.into_inner());
            let changed = *cache != names;
            *cache = names;
            changed
        };
        if changed {
            self.guests().repair_launchers(&vms);
        }
        let abilities = self.effective(self.help(&path).abilities);
        let (mut folders, mut folder_error) = (Vec::new(), None);
        if abilities.folder {
            #[derive(Deserialize)]
            struct Document {
                folders: Vec<Folder>,
            }
            match self.read::<Document>(&["folder", "list", "--json"]) {
                Ok(document) => folders = document.folders,
                Err(error) => folder_error = Some(error),
            }
        }
        Ok(Snapshot {
            abilities,
            vms,
            folders,
            folder_error,
        })
    }

    fn choices(&self) -> Result<Choices, String> {
        let mut choices = Choices {
            old_service: !self
                .effective(self.help(&self.path()?).abilities)
                .orderly_stop,
            images: self.read(&["image", "list", "--json"])?,
            networks: self.read(&["network", "list", "--json"])?,
        };
        choices.images.retain(|image| image.installed);
        Ok(choices.ordered())
    }

    fn kernels(&self) -> Result<crate::session::kernels::List, String> {
        self.read_kernels()
    }
    fn change_kernel(
        &self,
        change: &crate::session::kernels::Change,
        stop: &Stop,
        send: &mut dyn FnMut(crate::session::kernels::Event),
    ) -> Result<(), String> {
        self.run_kernel(change, stop, send)
    }
    fn image_library(&self) -> Result<crate::session::imports::Library, String> {
        let mut images: Vec<ImageRow> = self.read(&["image", "list", "--json"])?;
        for image in &mut images {
            image.pinned_ubuntu = image.installed && self.pinned_ubuntu(&image.alias);
        }
        Ok(crate::session::imports::Library { images })
    }

    fn image_imports(&self) -> Result<Vec<crate::session::imports::Job>, String> {
        if self.wait_supported()? {
            let mut jobs: Vec<crate::session::imports::Job> =
                self.read(&["image", "import", "--list", "--json"])?;
            for job in &mut jobs {
                job.pinned_ubuntu = self.pinned_ubuntu(&job.alias);
            }
            Ok(jobs)
        } else {
            Ok(vec![])
        }
    }

    fn import_image(
        &self,
        reference: &str,
        progress: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<String, String> {
        if self.wait_supported()? {
            self.wait_for_image(reference, progress)
        } else {
            self.import(reference)
        }
    }

    fn delete_image(&self, alias: &str) -> Result<(), String> {
        self.change(&["image", "delete", alias, "--json"]).map(drop)
    }

    fn act_with_progress(
        &self,
        action: &Action,
        downloaded: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<(), String> {
        match action {
            Action::StartService => {
                let pkexec = cfg!(target_os = "linux").then(|| Path::new("pkexec"));
                self.start_service(pkexec, self.words())
            }
            Action::Start(vm) => self.start(vm, false),
            Action::Stop(vm) => self.power(vm, false),
            Action::Delete(vm) => self.change(&["vm", "delete", vm, "--json"]).map(drop),
            Action::Create(new) => self.create(new, downloaded),
            Action::Terminal { vm, folder } => {
                let (path, args) = self.shell_line(vm, folder.as_deref())?;
                let name = self
                    .names
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(vm)
                    .cloned()
                    .unwrap_or_else(|| vm.clone());
                terminal::open(&path, &args, folder.as_deref(), &name, false, self.words())
            }
            // `--yes`: the window asked, with the same warning as the command.
            Action::Connect { vm, folder } => self
                .change(&[
                    "folder".as_ref(),
                    "add".as_ref(),
                    folder.as_os_str(),
                    "--sandbox".as_ref(),
                    vm.as_ref(),
                    "--yes".as_ref(),
                ])
                .map(drop),
            Action::Disconnect { vm, folder } => self
                .change(&[
                    "folder".as_ref(),
                    "remove".as_ref(),
                    folder.as_os_str(),
                    "--sandbox".as_ref(),
                    vm.as_ref(),
                ])
                .map(drop),
            Action::Resolve { vm, file, keep } => {
                let keep = match keep {
                    Keep::Computer => "mac",
                    Keep::Sandbox => "sandbox",
                };
                self.change(&[
                    "folder".as_ref(),
                    "resolve".as_ref(),
                    file.as_os_str(),
                    "--sandbox".as_ref(),
                    vm.as_ref(),
                    "--keep".as_ref(),
                    keep.as_ref(),
                ])
                .map(drop)
            }
        }
    }

    fn shell(&self, vm: &str, folder: Option<&Path>) -> Result<Command, String> {
        let (path, args) = self.shell_line(vm, folder)?;
        let mut command = Command::new(path);
        command.args(args);
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        Ok(command)
    }

    #[cfg(feature = "window")]
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    /// Only the window has this dialog: see `folders`.
    #[cfg(not(feature = "window"))]
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
}

/// Runs a command without a console window. Its output is read while it runs, so a long
/// answer cannot block it.
fn run<S: AsRef<OsStr>>(
    words: Words,
    path: &Path,
    args: &[S],
    limit: Option<Duration>,
) -> Result<Output, String> {
    run_input(words, path, args, limit, None)
}

fn run_input<S: AsRef<OsStr>>(
    words: Words,
    path: &Path,
    args: &[S],
    limit: Option<Duration>,
    input: Option<&str>,
) -> Result<Output, String> {
    let mut command = piped(path, args);
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    let mut child = command.spawn().map_err(failed)?;
    let out = child.stdout.take().map(drain);
    let err = child.stderr.take().map(drain);
    if let Some(input) = input {
        use std::io::Write;
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.as_bytes());
        }
    }
    let status = match limit {
        None => child.wait().map_err(failed)?,
        Some(limit) => {
            let end = Instant::now() + limit;
            loop {
                if let Some(status) = child.try_wait().map_err(failed)? {
                    break status;
                }
                if Instant::now() >= end {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(words.count("cli.no_answer", limit.as_secs()));
                }
                thread::sleep(Duration::from_millis(15));
            }
        }
    };
    let text = |reader: Option<thread::JoinHandle<Vec<u8>>>| {
        let bytes = reader.and_then(|reader| reader.join().ok());
        String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
    };
    Ok(Output {
        ok: status.success(),
        code: status.code(),
        out: text(out),
        err: text(err),
    })
}

fn piped<S: AsRef<OsStr>>(path: &Path, args: &[S]) -> Command {
    let mut command = Command::new(path);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // The foreground shell owns Ctrl+C and Ctrl+Z.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn drain(mut from: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = from.read_to_end(&mut bytes);
        bytes
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_browser_language_leaves_the_other_session_in_english() {
        use crate::session::{Jobs, Session, inside::Guests};

        let cli = Arc::new(Cli::new(Words::EN));
        cli.guests.get_or_init(Guests::sample);
        let first = Session::new(cli.clone(), Jobs::Inline, Words::EN);
        let browser = cli.clone().for_browser(first.words);
        assert!(Arc::ptr_eq(&cli.guests(), &browser.guests()));
        let mut second = Session::new(browser, Jobs::Inline, Words::EN);
        second.set_words(Words::KO);
        assert_eq!(second.words, Words::KO);
        assert_eq!(cli.words(), Words::EN);
    }

    #[cfg(unix)]
    #[test]
    fn a_running_status_probe_cannot_keep_the_terminal_waiting_past_the_limit() {
        let result = run(
            Words::EN,
            Path::new("/bin/sh"),
            &["-c", "exec sleep 30"],
            Some(Duration::ZERO),
        );
        assert!(matches!(result, Err(text) if text == Words::EN.count("cli.no_answer", 0)));
    }

    #[cfg(unix)]
    #[test]
    fn without_a_password_prompt_the_service_can_be_started_in_a_terminal() {
        use std::fs;
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        let path = std::env::temp_dir().join(format!("pkexec-{}", std::process::id()));
        let script = r#"#!/bin/sh
test "$#" = 4 && test "$1" = --disable-internal-agent && test "$3 $4" = 'service start' || exit 2
case "$2" in
  '/path to/firecrab') echo 'Error executing command as another user: No authentication agent found.' >&2; exit 127 ;;
  denied) echo 'Error executing command as another user: Not authorized' >&2; exit 127 ;;
  other) echo 'No authentication agent found.' >&2; exit 1 ;;
  cancel) echo 'Request dismissed' >&2; exit 126 ;;
  *) echo 'No such file' >&2; exit 127 ;;
esac
"#;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        for korean in [true, false] {
            let words = if korean { Words::KO } else { Words::EN };
            let start = |program: &str| Cli::at(program.into()).start_service(Some(&path), words);
            let expected = if words == Words::KO {
                "암호를 물을 수 없습니다. 터미널에서 이 명령을 실행하세요: sudo firecrab service start"
            } else {
                "The app cannot ask for the password here. Run this in a terminal: sudo firecrab service start"
            };
            assert_eq!(start("/path to/firecrab"), Err(expected.into()));
            assert_eq!(start("cancel"), Ok(()));
            assert_eq!(
                start("denied"),
                Err("Error executing command as another user: Not authorized".into())
            );
            assert_eq!(start("other"), Err("No authentication agent found.".into()));
            assert_eq!(start("missing"), Err("No such file".into()));
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn cancelling_the_password_prompt_is_silent() {
        let failed = |code| Output {
            ok: false,
            code: Some(code),
            err: "not authorized".into(),
            out: String::new(),
        };
        let words = Words::EN;
        assert_eq!(failed(126).service_result(true, words), Ok(()));
        for error in [
            failed(126).service_result(false, words),
            failed(127).service_result(true, words),
        ] {
            assert_eq!(error, Err("not authorized".into()));
        }
    }
}

#[test]
fn the_installed_service_command_wins_over_a_local_copy_on_path() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join(".local/bin");
    let service = dir.path().join("prefix/bin/firecrab");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::create_dir_all(service.parent().unwrap()).unwrap();
    std::fs::write(local.join("firecrab"), b"").unwrap();
    let found = || Cli::search(vec![local.clone()], "firecrab", Some(service.clone()));
    assert_eq!(found(), Some(local.join("firecrab")));
    std::fs::write(&service, b"").unwrap();
    assert_eq!(found().as_ref(), Some(&service));
}
