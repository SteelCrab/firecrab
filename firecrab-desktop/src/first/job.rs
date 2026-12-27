use super::*;
use crate::ai::mask;
use crate::commands::{self, Exit};
use std::io::Write;

const SH: &[u8] = include_bytes!("../../assets/install/install-cli.sh");
const PS: &[u8] = include_bytes!("../../assets/install/install-cli.ps1");

impl Issue {
    pub(super) fn new(row: usize, text: &str) -> Self {
        let clean = mask(text);
        let tail: Vec<_> = clean
            .lines()
            .rev()
            .take(16)
            .map(|s| s.chars().take(512).collect::<String>())
            .collect();
        Self {
            row,
            message: clean
                .lines()
                .rev()
                .map(str::trim)
                .find(|s| {
                    !s.is_empty()
                        && !s.starts_with("+ ")
                        && !s.starts_with("At ")
                        && !s.bytes().all(|c| c == b'~')
                })
                .unwrap_or_default()
                .chars()
                .take(512)
                .collect(),
            details: tail.into_iter().rev().collect::<Vec<_>>().join("\n"),
            fix: None,
        }
    }
}

pub(super) fn diagnosis(text: &str, w: Words) -> Result<(), Issue> {
    let report = serde_json::from_str::<serde_json::Value>(text.trim()).ok();
    if let Some(report) = report {
        if report["ready"] == true && report["checks"].is_array() {
            return Ok(());
        }
        if let Some(fail) = report["checks"]
            .as_array()
            .and_then(|all| all.iter().find(|c| c["status"] == "fail"))
        {
            let mut issue = Issue::new(0, text);
            let fix = fail["fix"].as_str().unwrap_or_default();
            issue.message =
                mask(format!("{} {fix}", fail["detail"].as_str().unwrap_or_default()).trim());
            if fail["id"] == "wsl_version" {
                issue.fix = [WSL_INSTALL, WSL_UPDATE]
                    .into_iter()
                    .find(|cmd| fix.contains(cmd));
            }
            return Err(issue);
        }
    }
    let mut issue = Issue::new(1, text);
    issue.message = w.t("setup.old").into();
    Err(issue)
}

pub(super) struct Guard(fs::File);

impl Drop for Guard {
    fn drop(&mut self) {
        // A child starting on another thread can still have the descriptor until exec.
        let _ = self.0.unlock();
    }
}

pub(super) fn lock(dir: &Path, w: Words) -> Result<Guard, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("setup.lock"))
        .map_err(|e| e.to_string())?;
    file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => w.t("setup.busy").to_owned(),
        fs::TryLockError::Error(e) => e.to_string(),
    })?;
    Ok(Guard(file))
}

fn shown(cmd: &Command) -> String {
    let mut line = String::new();
    for arg in std::iter::once(cmd.get_program()).chain(cmd.get_args()) {
        let s = arg.to_string_lossy();
        let plain = s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:".contains(c));
        if !line.is_empty() {
            line.push(' ')
        } else if cfg!(windows) && !plain {
            line.push_str("& ")
        }
        if plain {
            line.push_str(&s)
        } else {
            line.push('\'');
            line.push_str(&s.replace('\'', if cfg!(windows) { "''" } else { r"'\''" }));
            line.push('\'');
        }
    }
    line
}

impl Plan {
    fn script(&self) -> PathBuf {
        self.dir.join(if cfg!(windows) {
            "install-cli.ps1"
        } else {
            "install-cli.sh"
        })
    }

    fn installer(&self) -> Command {
        let mut cmd = if cfg!(windows) {
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(self.script())
            .arg("-InstallDir");
            cmd
        } else {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg(self.script()).arg("--install-dir");
            cmd
        };
        cmd.arg(self.cli.parent().unwrap_or(Path::new("")));
        cmd
    }

    fn service(&self) -> Command {
        let mut cmd = Command::new(&self.cli);
        cmd.args(["service", "install"]);
        if !cfg!(target_os = "linux") {
            cmd.arg("--yes");
        }
        cmd
    }

    pub(super) fn helper(&self) -> Result<Command, String> {
        let mut cmd = Command::new(crate::terminal::helper()?);
        cmd.arg("--setup-service").arg(&self.cli);
        Ok(cmd)
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.version.is_none() {
            lines.push(shown(&self.installer()));
        }
        if !self.installed {
            lines.push(shown(&self.service()));
        }
        lines
    }
}

pub(super) struct Job<F> {
    pub(super) plan: Plan,
    words: Words,
    stop: Stop,
    send: F,
}

impl<F: Fn(Event)> Job<F> {
    pub(super) fn new(plan: Plan, words: Words, stop: Stop, send: F) -> Self {
        Self {
            plan,
            words,
            stop,
            send,
        }
    }

    fn collect(&self, cmd: Command, row: usize) -> (Exit, String) {
        let mut out = String::new();
        let mut last = String::new();
        let end = commands::run(Ok(cmd), &self.stop, &mut |output| {
            out = output.text;
            if row == 2
                && let Some(line) = out.lines().next_back()
            {
                let next = step(self.words, line);
                if !next.is_empty() && last != next {
                    last.clone_from(&next);
                    (self.send)(Event::Step(row, next));
                }
            }
        });
        (end.exit, out)
    }

    pub(super) fn command(&self, cmd: Command, row: usize) -> Result<(), Issue> {
        let (exit, out) = self.collect(cmd, row);
        if exit.success() {
            return Ok(());
        }
        let reason = match &exit {
            Exit::Failed(why) => why,
            _ if out.trim().is_empty() => self.words.t("cli.no_message"),
            _ => &out,
        };
        let mut issue = Issue::new(row, reason);
        if row == 1 && reason.contains("UnauthorizedAccess") {
            issue.message = self.words.t("setup.policy").into();
        }
        Err(issue)
    }

    pub(super) fn doctor(&self) -> Result<(), Issue> {
        let mut cmd = Command::new(&self.plan.cli);
        cmd.args(["service", "doctor", "--json"]);
        let (exit, out) = self.collect(cmd, 0);
        if let Exit::Failed(why) = exit {
            return Err(Issue::new(1, &why));
        }
        diagnosis(&out, self.words)?;
        if !exit.success() {
            return Err(Issue::new(0, self.words.t("setup.old")));
        }
        Ok(())
    }

    fn install(&self) -> Result<(), Issue> {
        let script = self.plan.script();
        let mut options = fs::File::options();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        options
            .open(script)
            .and_then(|mut f| f.write_all(if cfg!(windows) { PS } else { SH }))
            .map_err(|e| Issue::new(1, &e.to_string()))?;
        self.command(self.plan.installer(), 1)
    }

    pub(super) fn run(&self, fix: Option<&str>, here: bool) -> Result<bool, Issue> {
        let p = &self.plan;
        let w = self.words;
        let row = if p.version.is_none() { 1 } else { 2 };
        let guard = lock(&p.dir, w).map_err(|e| Issue::new(row, &e))?;
        if let Some(fix) = fix {
            let args: Vec<_> = fix.split_whitespace().skip(1).map(Into::into).collect();
            crate::terminal::open(Path::new("wsl.exe"), &args, None, fix, true, w)
                .map_err(|e| Issue::new(0, &e))?;
            return Ok(false);
        }
        if p.version.is_none() {
            if !p.cli.is_file() {
                self.install()?;
            }
            if self.stop.asked() {
                return Ok(false);
            }
            (self.send)(Event::Installed(
                crate::cli::version(&p.cli, w).unwrap_or_else(|| "firecrab".into()),
            ));
        }
        if check::installed() || self.stop.asked() {
            return Ok(false);
        }
        if cfg!(target_os = "linux") {
            drop(guard);
            if !here {
                let cmd = p.helper().map_err(|e| Issue::new(2, &e))?;
                let args: Vec<_> = cmd.get_args().map(Into::into).collect();
                crate::terminal::open(
                    Path::new(cmd.get_program()),
                    &args,
                    None,
                    &shown(&p.service()),
                    true,
                    w,
                )
                .map_err(|e| Issue::new(2, &e))?;
            }
            return Ok(true);
        }
        self.install_service()?;
        Ok(false)
    }

    pub(super) fn install_service(&self) -> Result<(), Issue> {
        (self.send)(Event::Step(0, self.words.t("setup.check").into()));
        self.doctor()?;
        (self.send)(Event::Step(2, self.words.t("setup.install").into()));
        self.command(self.plan.service(), 2)
    }
}

fn step(w: Words, line: &str) -> String {
    let clean = mask(line);
    let line = clean.trim();
    for (prefix, key) in [
        ("[DOWNLOAD] ", "setup.downloading"),
        ("[PREPARE] ", "setup.prepare"),
    ] {
        if let Some(name) = line.strip_prefix(prefix) {
            return w.fill(key, &[("name", name)]);
        }
    }
    if let Some(name) = line
        .strip_prefix("[PASS] ")
        .and_then(|s| s.strip_suffix(": verified"))
    {
        return w.fill("setup.verify", &[("name", name)]);
    }
    line.chars().take(240).collect()
}
