use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::super::account::{Account, Root, account};
use super::super::shell::{Limit, nonce, quote};
use super::desktop::{self, Entry};
use super::display::{Display, Ended, Window, WindowHost};
use super::{Apps, Problem, server, valid_id};
use fc_wire::{Host, VERSION};

const FILE_LIMIT: usize = 16 * 1024 * 1024;

pub struct Document {
    vm: String,
    app: String,
    dir: String,
    path: String,
    before: [u8; 32],
}

impl Document {
    pub fn changed(&self, bytes: &[u8]) -> bool {
        self.before != <[u8; 32]>::from(Sha256::digest(bytes))
    }
}

fn file_url(path: &str) -> String {
    use std::fmt::Write;
    let mut url = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

fn arguments(entry: &Entry, file: Option<&str>) -> Result<Vec<String>, Problem> {
    let mut words = vec![];
    let mut word = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in entry.exec.replace("\\\\", "\\").chars() {
        if escaped {
            word.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ if c.is_control() => return Err(Problem::Invalid),
            _ => word.push(c),
        }
    }
    if quoted || escaped {
        return Err(Problem::Invalid);
    }
    if !word.is_empty() {
        words.push(word);
    }
    let mut argv = vec![];
    let mut accepts_file = false;
    for arg in words {
        match arg.as_str() {
            "%c" => argv.push(entry.app.name.clone()),
            "%k" => argv.push(entry.path.clone()),
            "%i" => {
                if let Some(icon) = &entry.icon {
                    argv.extend(["--icon".into(), icon.clone()]);
                }
            }
            "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => {
                let mut expanded = String::new();
                let mut chars = arg.chars();
                while let Some(ch) = chars.next() {
                    if ch != '%' {
                        expanded.push(ch);
                        continue;
                    }
                    match chars.next() {
                        Some('%') => expanded.push('%'),
                        Some(code @ ('f' | 'u' | 'F' | 'U')) => {
                            if accepts_file || (code.is_ascii_uppercase() && arg.len() != 2) {
                                return Err(Problem::Invalid);
                            }
                            accepts_file = true;
                            if let Some(path) = file {
                                if matches!(code, 'u' | 'U') {
                                    expanded.push_str(&file_url(path));
                                } else {
                                    expanded.push_str(path);
                                }
                            }
                        }
                        _ => return Err(Problem::Invalid),
                    }
                }
                if !expanded.is_empty() {
                    argv.push(expanded);
                }
            }
        }
    }
    if file.is_some() && !accepts_file {
        return Err(Problem::NoFile);
    }
    if argv
        .first()
        .is_none_or(|cmd| cmd.is_empty() || cmd.starts_with('-') || cmd.contains('='))
    {
        return Err(Problem::Invalid);
    }
    Ok(argv)
}

impl Apps<'_> {
    pub fn stage(&self, id: &str, name: &str, bytes: &[u8]) -> Result<Document, Problem> {
        if name.len() > 255
            || matches!(name, "" | "." | "..")
            || name.contains('/')
            || name.chars().any(char::is_control)
            || bytes.len() > FILE_LIMIT
        {
            return Err(Problem::Invalid);
        }
        let files = self.ask(&[("files", desktop::FILES)], &[])?;
        let entry = files.entry(id, "en")?;
        let dir = format!("/run/firecrab/files/{}", nonce()?);
        let path = format!("{dir}/{name}");
        arguments(&entry, Some(&path))?;
        let script = format!(
            "umask 077\nmkdir -p /run/firecrab/files && mkdir \"$1\" || exit 1\nbase64 -d > \"$2\" <<'DATA'\n{}\nDATA\n",
            STANDARD.encode(bytes)
        );
        let out = self
            .shell
            .run(&self.vm, &script, &[&dir, &path], Limit::READ)?;
        if out.code != 0 {
            return Err(Problem::Invalid);
        }
        Ok(Document {
            vm: self.vm.id.clone(),
            app: id.into(),
            dir,
            path,
            before: Sha256::digest(bytes).into(),
        })
    }

    /// No host path is retained. Only a confirmed request can return edited bytes.
    pub fn copy_back(&self, doc: &Document, confirmed: bool) -> Result<Vec<u8>, Problem> {
        if !confirmed || doc.vm != self.vm.id {
            return Err(Problem::Invalid);
        }
        let out = self.shell.run(
            &self.vm,
            COPY_BACK,
            &[&doc.dir, &doc.path],
            Limit {
                bytes: FILE_LIMIT,
                ..Limit::READ
            },
        )?;
        if out.code != 0 {
            return Err(Problem::Missing);
        }
        Ok(out.out)
    }

    pub fn discard(&self, doc: impl std::borrow::Borrow<Document>) -> Result<(), Problem> {
        let doc = doc.borrow();
        let Some(tag) = doc.dir.strip_prefix("/run/firecrab/files/fc") else {
            return Err(Problem::Invalid);
        };
        if doc.vm != self.vm.id || tag.len() != 32 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Problem::Invalid);
        }
        let out = self.shell.run(
            &self.vm,
            r#"[ ! -L /run/firecrab/files ] && [ ! -L "$1" ] && rm -rf -- "$1""#,
            &[&doc.dir],
            Limit::READ,
        )?;
        if out.code != 0 {
            return Err(Problem::Invalid);
        }
        Ok(())
    }

    /// The host can forward only the two ids in a registered launcher.
    pub fn open_registered(
        &self,
        host: &dyn WindowHost,
        display: &Display,
        id: &str,
        lang: &str,
    ) -> Result<Window, Problem> {
        self.registered(id)?;
        self.launch(host, display, id, lang, None)
    }

    pub fn launch(
        &self,
        host: &dyn WindowHost,
        display: &Display,
        id: &str,
        lang: &str,
        file: Option<&Document>,
    ) -> Result<Window, Problem> {
        self.launch_with(host, display, id, lang, file, &mut || {})
    }

    pub(crate) fn launch_with(
        &self,
        host: &dyn WindowHost,
        display: &Display,
        id: &str,
        lang: &str,
        file: Option<&Document>,
        making: &mut dyn FnMut(),
    ) -> Result<Window, Problem> {
        if file.is_some_and(|doc| doc.app != id || doc.vm != self.vm.id) || !valid_id(lang) {
            return Err(Problem::Invalid);
        }
        let program = host.program()?;
        let files = self.ask(&[("files", desktop::FILES), ("server", server::CHECK)], &[])?;
        let entry = files.entry(id, lang)?;
        let argv = arguments(&entry, file.map(|d| d.path.as_str()))?;
        self.install_window(files.get("server").map_err(|_| Problem::WindowInstall)?)?;
        let icon = entry
            .icon
            .as_deref()
            .and_then(|name| self.launch_icon(name));
        let launcher = self
            .launchers
            .as_ref()
            .and_then(|store| store.list().ok())
            .and_then(|items| {
                items
                    .into_iter()
                    .find(|pin| pin.id == id && pin.belongs_to(&self.vm))
            });
        let args = display.args(
            &self.vm,
            &entry.app,
            lang,
            icon.as_deref(),
            launcher.as_ref(),
        );
        let (user, attempt) = self.first_account(id, making)?;
        let account = user
            .as_deref()
            .map(|user| run_as(user, file))
            .unwrap_or_default();
        let start = Host::Start {
            version: VERSION,
            dir: format!("/run/firecrab/apps/{}", nonce()?),
            script: script(id, lang, entry.directory.as_deref(), &argv, &account),
            user,
        };
        let mut window = display.bridge(host, &self.vm, program, &args, start)?;
        window.attempt = attempt;
        Ok(window)
    }

    fn first_account(
        &self,
        id: &str,
        making: &mut dyn FnMut(),
    ) -> Result<(Option<String>, Attempt), Problem> {
        if self
            .needs_root
            .lock()
            .map_err(|_| Problem::Busy)?
            .contains(id)
        {
            return Ok((None, Attempt::Remembered));
        }
        match account(self.shell, &self.vm, making)? {
            Account::Root(root) => Ok((None, Attempt::NoAccount(root))),
            Account::User(user) => Ok((
                Some(user),
                Attempt::User(id.into(), self.needs_root.clone()),
            )),
        }
    }
}

// The sandbox worker owns Apps. Only this per-boot set crosses over to
// the watcher, so it need not take the worker while the app draws.
pub(super) enum Attempt {
    NoAccount(Root),
    Remembered,
    User(String, Arc<Mutex<BTreeSet<String>>>),
}

impl Attempt {
    pub(super) fn notice(&self) -> Option<(&'static str, String)> {
        match self {
            Self::NoAccount(root) => Some((root.reason, root.detail.clone())),
            Self::Remembered => None,
            Self::User(..) => Some(("apps_started", String::new())),
        }
    }

    fn retry(&self, result: Result<(), Problem>) -> Result<bool, Problem> {
        match (self, result) {
            (Self::NoAccount(root), Err(Problem::Ended(mut lines))) => {
                let refused = refuses_root(&lines);
                if !root.detail.is_empty() {
                    lines.push(root.detail.clone());
                }
                Err(if refused {
                    Problem::Root(lines)
                } else {
                    Problem::Ended(lines)
                })
            }
            (Self::User(id, remembered), Err(Problem::Ended(lines))) if needs_root(&lines) => {
                remembered
                    .lock()
                    .map_err(|_| Problem::Busy)?
                    .insert(id.clone());
                Ok(true)
            }
            (_, other) => other.map(|_| false),
        }
    }
}

impl Window {
    /// Only an early application exit can request a second launch.
    pub(crate) fn first_picture(&mut self, cancelled: impl Fn() -> bool) -> Result<bool, Problem> {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.shown && Instant::now() < until {
            if cancelled() {
                return Err(super::super::shell::Lack::Stopped.into());
            }
            if let Some(ended) = self.started(Duration::from_millis(100))? {
                return self.attempt.retry(ending(ended));
            }
        }
        Ok(false)
    }
}

/// An app that ran as another account owns its folder, so the copy reads as that account:
/// a link the app put there reaches nothing more than the app could read.
const COPY_BACK: &str = r#"
[ -d "$1" ] && [ ! -L "$1" ] && [ -f "$2" ] && [ ! -L "$2" ] || exit 1
owner=$(ls -nd "$1" | awk '{print $3 ":" $4}')
case $owner in
    "$(id -u):"*) exec cat "$2";;
    *[!0-9:]*|:*|*:) exit 1;;
esac
exec setpriv --reuid="${owner%:*}" --regid="${owner#*:}" --clear-groups cat "$2"
"#;

/// Words that apps use when they refuse to run as root. A path such as `/root/.cache`
/// is no refusal: a failing app prints it for other reasons too.
fn refuses_root(lines: &[String]) -> bool {
    lines.iter().any(|line| {
        let line = line.to_ascii_lowercase();
        let bytes = line.as_bytes();
        let joined = |b: Option<&u8>, more: &[u8]| {
            b.is_some_and(|b| b.is_ascii_alphanumeric() || more.contains(b))
        };
        let before = |at: usize| at.checked_sub(1).and_then(|i| bytes.get(i));
        line.match_indices("root")
            .any(|(at, _)| !joined(before(at), b"/_-=.~") && !joined(bytes.get(at + 4), b"/_-="))
            || [
                "superuser",
                "super user",
                "--no-sandbox",
                "elevated privileges",
                "with sudo",
            ]
            .iter()
            .any(|s| line.contains(s))
    })
}

/// Words that apps such as GParted and Synaptic print when they need root, often through
/// `pkexec`. Chromium's "chrome-sandbox is owned by root" is about a file, not the account.
fn needs_root(lines: &[String]) -> bool {
    lines.iter().any(|line| {
        let line = line.to_ascii_lowercase();
        [
            "authentication agent",
            "error getting authority",
            "run as root",
            "run it as root",
            "be root",
            "requires root",
            "require root",
            "needs root",
            "root privileges",
            "root access",
            "superuser",
            "super user",
            "pkexec",
        ]
        .iter()
        .any(|s| line.contains(s))
    })
}

/// Code 0: the person closed the app, or a copy that was already open took over.
fn ending(ended: Ended) -> Result<(), Problem> {
    match ended.code {
        Some(0) => Ok(()),
        _ => Err(early_exit(ended.lines)),
    }
}

fn early_exit(lines: Vec<String>) -> Problem {
    if lines.is_empty() {
        return Problem::WindowClosed;
    }
    if lines.iter().any(|l| {
        let line = l.to_ascii_lowercase();
        [
            "cannot open display",
            "can't open display",
            "could not open display",
            "cannot open x display",
            "could not connect to display",
        ]
        .iter()
        .any(|s| line.contains(s))
    }) {
        return Problem::X11;
    }
    Problem::Ended(lines)
}

/// Prepare the staged file before switching to the account.
fn run_as(user: &str, file: Option<&Document>) -> String {
    let staged = file
        .map(|doc| {
            format!(
                "chmod 711 /run/firecrab/files && chown -R \"$uid:$gid\" {} || exit 1",
                quote(&doc.dir)
            )
        })
        .unwrap_or_default();
    format!(
        r#"entry=$(getent passwd {user}) || exit 1
IFS=: read -r name _ uid gid _ home login <<EOF
$entry
EOF
case $uid:$gid in *[!0-9:]*|0:*|:*|*:) exit 1;; esac
case $home in /*) ;; *) exit 1;; esac
chmod go+x /run/firecrab || exit 1
{staged}
cd -- "$home" || exit 1
set -- setpriv --reuid="$uid" --regid="$gid" --init-groups env HOME="$home" USER="$name" LOGNAME="$name" SHELL="${{login:-/bin/sh}}"
"#,
        user = quote(user)
    )
}

fn script(id: &str, lang: &str, directory: Option<&str>, argv: &[String], account: &str) -> String {
    let args = argv.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let observer = quote(&[include_str!("life.sh"), include_str!("frame.sh")].concat());
    let locale = include_str!("locale.sh").replace("@language@", &lang.replace('-', "_"));
    let cd = directory
        .map(|path| format!("cd -- {} || exit 1", quote(path)))
        .unwrap_or_default();
    format!(
        r#"umask 077
{locale}
{account}
{cd}
exec "$@" dbus-run-session -- sh -c {observer} sh '{id}' {args}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::account::{CREATE_ACCOUNT, valid_account};
    use crate::guest::apps::App;
    use crate::guest::shell::{End, Lack, Line, Output, Place, Shell, Stop};
    fn example(exec: &str) -> Entry {
        Entry {
            app: App::default(),
            exec: exec.into(),
            icon: None,
            path: "/a.desktop".into(),
            directory: None,
        }
    }

    #[test]
    fn file_codes_accept_one_path_and_no_code_refuses_the_file() {
        for code in ["%f", "%F", "%u", "%U"] {
            let args = arguments(&example(&format!("draw \"a b\" {code}")), Some("/doc")).unwrap();
            assert_eq!(args[1], "a b");
            assert_eq!(
                args[2],
                if code.eq_ignore_ascii_case("%u") {
                    "file:///doc"
                } else {
                    "/doc"
                }
            );
        }
        assert_eq!(
            arguments(&example("draw"), Some("/doc")),
            Err(Problem::NoFile)
        );
    }

    #[test]
    fn the_mark_belongs_to_the_program_and_shell_words_are_quoted() {
        let script = script("draw", "ko", None, &["draw".into(), "a'$(date)".into()], "");
        assert!(script.contains("dbus-run-session --"));
        assert!(script.contains("'a'\\''$(date)'"));
        assert!(script.find("FIRECRAB_APP").unwrap() > script.find("dbus-run-session").unwrap());
    }

    #[test]
    fn code_zero_is_not_a_failure_and_code_three_is() {
        let end = |code, lines: &[&str]| {
            ending(Ended {
                code,
                lines: lines.iter().map(|&l| l.into()).collect(),
            })
        };
        let warnings = ["Gtk-WARNING **: theme parsing error"; 20];
        let lines = warnings.map(String::from).to_vec();
        assert_eq!(end(Some(0), &warnings), Ok(()));
        assert_eq!(end(Some(0), &[]), Ok(()));
        assert_eq!(end(Some(3), &warnings), Err(Problem::Ended(lines.clone())));
        assert_eq!(end(None, &warnings), Err(Problem::Ended(lines)));
        assert_eq!(end(Some(3), &[]), Err(Problem::WindowClosed));
        assert_eq!(
            end(Some(1), &["Error: cannot open display: :0"]),
            Err(Problem::X11)
        );
    }

    /// Answers the account script with `answers`, and the family check with apt.
    struct Guest {
        answers: Mutex<Vec<Result<(&'static str, i32), Lack>>>,
        asked: Mutex<Vec<(String, Duration)>>,
    }

    impl Shell for Guest {
        fn run(
            &self,
            _: &Place,
            script: &str,
            args: &[&str],
            limit: Limit,
        ) -> Result<Output, Lack> {
            if script.contains("Prepares the account that `firecrab shell` logs in to.") {
                assert!(!script.starts_with("command -v setpriv"));
                self.asked
                    .lock()
                    .unwrap()
                    .push((args.join(" "), limit.time));
                let (out, code) = self.answers.lock().unwrap().remove(0)?;
                return Ok(Output {
                    code,
                    out: out.into(),
                    err: vec![],
                });
            }
            if script.contains("fc-window") && script.contains("mktemp")
                || args.last() == Some(&"ask")
            {
                return Ok(Output {
                    code: 0,
                    out: vec![],
                    err: vec![],
                });
            }
            let word = script.split_once("printf '").unwrap().1;
            let word = word.split_whitespace().next().unwrap();
            if script.contains(" BEGIN files") {
                let data = STANDARD.encode(
                    "[Desktop Entry]\nType=Application\nName=Draw\nExec=draw\nIcon=paint\n",
                );
                let files = format!("/usr/share/applications/draw.desktop\t{data}");
                let mut out = format!("{word} BEGIN files\n{files}\n{word} END files 0\n");
                if script.contains(" BEGIN server") {
                    out.push_str(&format!(
                        "{word} BEGIN server\naarch64\n{word} END server 0\n"
                    ));
                }
                for name in ["owners", "details", "ledger", "running"] {
                    if !script.contains(&format!(" BEGIN {name}")) {
                        continue;
                    }
                    out.push_str(&format!("{word} BEGIN {name}\n\n{word} END {name} 0\n"));
                }
                return Ok(Output {
                    code: 0,
                    out: out.into_bytes(),
                    err: vec![],
                });
            }
            if script.contains(" BEGIN icons") {
                self.asked
                    .lock()
                    .unwrap()
                    .push((args.join(" "), limit.time));
                let data = STANDARD.encode(b"<svg><path d='M1 1'/></svg>");
                return Ok(Output {
                    code: 0,
                    out: format!("{word} BEGIN icons\npaint\t{data}\n{word} END icons 0\n")
                        .into_bytes(),
                    err: vec![],
                });
            }
            Ok(Output {
                code: 0,
                out: format!("{word} BEGIN family\napt\n{word} END family 0\n").into_bytes(),
                err: vec![],
            })
        }

        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            End::Code(0)
        }
    }

    fn guest(answers: &[(&'static str, i32)]) -> Guest {
        Guest {
            answers: Mutex::new(answers.iter().copied().map(Ok).collect()),
            asked: Mutex::default(),
        }
    }

    fn apps(shell: &Guest) -> Apps<'_> {
        let vm = Place {
            on: true,
            ..Place::default()
        };
        Apps::connect(shell, vm).unwrap()
    }

    fn as_account(
        apps: &Apps<'_>,
        mut open: impl FnMut(Option<&str>) -> Result<(), Problem>,
    ) -> Result<(), Problem> {
        let (user, attempt) = apps.first_account("org.gnome.Nautilus", &mut || {})?;
        if attempt.retry(open(user.as_deref()))? {
            let (user, retry) = apps.first_account("org.gnome.Nautilus", &mut || {})?;
            assert!(!retry.retry(open(user.as_deref()))?);
        }
        Ok(())
    }

    /// Opens with `lines` as the output of every run, and returns the accounts it ran as.
    fn open(apps: &Apps<'_>, lines: &[&str]) -> (Result<(), Problem>, Vec<Option<String>>) {
        let mut runs = vec![];
        let result = as_account(apps, |user| {
            runs.push(user.map(str::to_owned));
            Err(Problem::Ended(lines.iter().map(|&l| l.into()).collect()))
        });
        (result, runs)
    }

    #[cfg(all(unix, fc_screen))]
    #[test]
    fn a_slow_picture_does_not_delay_close_another_start_or_refresh() {
        use std::process::Command;
        struct Local;
        impl WindowHost for Local {
            fn open(&self, _: &Place, _: &str) -> Result<Command, Lack> {
                let mut command = Command::new("sh");
                command.args(["-c", "exec cat >/dev/null"]);
                Ok(command)
            }
            fn program(&self) -> Result<Command, Problem> {
                let mut command = Command::new("sh");
                command.args([
                    "-c",
                    r#"echo 'fc: {"event":"shown"}' >&2; exec cat >/dev/null"#,
                ]);
                Ok(command)
            }
        }
        let shell = guest(&[("ready pista\n", 0), ("ready pista\n", 0)]);
        let apps = apps(&shell);
        let root = tempfile::tempdir().unwrap();
        let display = Display::new(root.path().into()).unwrap();
        let first = apps.launch(&Local, &display, "draw", "en", None).unwrap();
        apps.close("draw", &mut |_| false).unwrap();
        let second = apps.launch(&Local, &display, "draw", "en", None).unwrap();
        assert_eq!(apps.installed("en").unwrap()[0].id, "draw");
        for mut window in [first, second] {
            assert!(!window.shown);
            assert!(!window.first_picture(|| false).unwrap());
            assert!(window.shown);
        }
    }

    #[test]
    fn opening_a_listed_app_does_not_fetch_its_icon_twice() {
        let shell = guest(&[]);
        let apps = apps(&shell);
        let rows = apps.installed("en").unwrap();
        let icon = apps.launch_icon("paint").unwrap();
        assert_eq!(rows[0].icon.as_ref(), Some(&icon.hash));
        assert_eq!(shell.asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_app_opens_as_the_account_from_its_first_launch() {
        let shell = guest(&[("ready pista\n", 0)]);
        let apps = apps(&shell);
        let mut runs = vec![];
        let result = as_account(&apps, |user| {
            runs.push(user.map(str::to_owned));
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(runs, [Some("pista".into())]);
        assert_eq!(shell.asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn without_an_account_the_app_opens_once_as_root_and_a_refusal_says_root() {
        let refusals = [
            "Running as root without --no-sandbox is not supported. See https://crbug.com/638180.",
            "VLC is not supposed to be run as root. Sorry.",
            "You are trying to start Visual Studio Code as a super user which isn't recommended.",
            "This program must not be run as the SUPERUSER",
            "Please do not run this program with sudo.",
            "Refusing to start with elevated privileges.",
            "Nautilus: ROOT is not allowed",
            "Error: running as user (root) is not allowed",
            "/usr/bin/files: --no-sandbox is required",
        ];
        let others = [
            "chroot failed",
            "rootless mode",
            "/rootfs missing",
            "broken",
        ];
        for answers in [
            &[("unsupported\n", 0)][..],
            &[("outdated\n", 0)],
            &[("no-setpriv\n", 0)],
            &[("ready root\n", 0)],
            &[("ready -oProxyCommand=x\n", 0)],
            &[("ready pista\n", 1)],
            &[("missing\n", 0), ("no-packages\n", 0)],
        ] {
            for sentence in refusals.iter().chain(&others) {
                let shell = guest(answers);
                let (result, runs) = open(&apps(&shell), &[sentence]);
                assert_eq!(runs, [None], "{answers:?} {sentence}");
                let lines = vec![sentence.to_string()];
                if refusals.contains(sentence) {
                    assert_eq!(result, Err(Problem::Root(lines)));
                } else {
                    assert_eq!(result, Err(Problem::Ended(lines)));
                }
            }
        }
    }

    #[test]
    fn an_app_that_needs_root_opens_once_more_as_root_and_then_always_does() {
        for sentence in [
            "Error executing command as another user: No authentication agent found.",
            // GParted in a sandbox: pkexec finds no system bus.
            "Error getting authority: Error initializing authority: Could not connect: No such file or directory",
            "gparted: must be run as root",
            "Synaptic needs root privileges to run.",
            "You must run it as root.",
            "This tool requires root access",
            "Superuser rights are needed",
            "pkexec: not authorized",
        ] {
            let shell = guest(&[("ready pista\n", 0)]);
            let apps = apps(&shell);
            let (result, runs) = open(&apps, &[sentence]);
            assert_eq!(runs, [Some("pista".into()), None], "{sentence}");
            assert_eq!(result, Err(Problem::Ended(vec![sentence.into()])));
            // Remembered: the next launch goes straight to root without asking for the account.
            let (result, runs) = open(&apps, &[sentence]);
            assert_eq!(runs, [None], "{sentence}");
            assert_eq!(result, Err(Problem::Ended(vec![sentence.into()])));
            assert_eq!(shell.asked.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn other_failures_of_the_account_open_only_once() {
        for sentence in [
            "broken",
            "cannot load /root/.cache/app",
            "[1:FATAL:setuid_sandbox_host.cc(163)] The SUID sandbox helper binary was found, but \
             is not configured correctly. Rather than run without sandboxing I'm aborting now. \
             You need to make sure that /opt/app/chrome-sandbox is owned by root and has mode 4755.",
        ] {
            let shell = guest(&[("ready pista\n", 0)]);
            let (result, runs) = open(&apps(&shell), &[sentence]);
            assert_eq!(runs, [Some("pista".into())], "{sentence}");
            assert_eq!(result, Err(Problem::Ended(vec![sentence.into()])));
        }
    }

    #[test]
    fn a_sandbox_that_does_not_answer_opens_nothing() {
        for (lack, problem) in [
            (Lack::Timeout, Problem::NoAnswer),
            (Lack::Off, Problem::Off),
            (Lack::Asleep, Problem::Access(Lack::Asleep)),
        ] {
            let shell = guest(&[]);
            shell.answers.lock().unwrap().push(Err(lack));
            let (result, runs) = open(&apps(&shell), &["broken"]);
            assert_eq!(runs, []);
            assert_eq!(result, Err(problem));
        }
    }

    #[test]
    fn stopping_cancels_an_app_launch_instead_of_opening_as_root() {
        let shell = guest(&[("stopping\n", 0)]);
        let (result, runs) = open(&apps(&shell), &["broken"]);
        assert!(matches!(result, Err(Problem::Access(_))));
        assert!(runs.is_empty());
    }

    #[test]
    fn a_successful_root_window_still_reports_the_package_error() {
        use crate::session::{Jobs, Session};
        use crate::words::Words;
        let mut session = Session::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words::EN,
        );
        let _ = session.refresh();
        let pages = &mut session.inside;
        let key = pages
            .act("1", crate::guest::apps::Act::Launch("draw".into()))
            .unwrap();
        let attempt = Attempt::NoAccount(Root {
            reason: "account.reason.packages",
            detail: "mirror refused".into(),
        });
        let notice = pages.notice(&key, attempt.notice().unwrap());
        assert!(
            notice.contains("root") && notice.contains("mirror refused"),
            "{notice}"
        );
    }

    #[test]
    fn only_a_fallback_launch_reports_root_and_creation_has_its_own_step() {
        let shell = guest(&[("missing\n", 0), ("no-name\n", 0)]);
        let mut making = 0;
        let (user, attempt) = apps(&shell)
            .first_account("draw", &mut || making += 1)
            .unwrap();
        assert_eq!(making, 1);
        assert_eq!(user, None);
        assert_eq!(
            attempt.notice(),
            Some(("account.reason.name", String::new()))
        );
        assert_eq!(Attempt::Remembered.notice(), None);
    }

    #[test]
    fn a_missing_account_is_made_with_its_own_longer_limit() {
        let shell = guest(&[("missing\n", 0), ("ready dev\n", 0)]);
        let (_, runs) = open(&apps(&shell), &["broken"]);
        assert_eq!(runs, [Some("dev".into())]);
        let asked = shell.asked.lock().unwrap();
        assert!(asked[0].0.starts_with("check ") && asked[0].1 == Limit::READ.time);
        assert!(asked[1].0.starts_with("create ") && asked[1].1 == CREATE_ACCOUNT);
        assert!(valid_account(asked[1].0.split_once(' ').unwrap().1));
    }

    #[cfg(unix)]
    fn program(path: &std::path::Path, body: &str) {
        let status = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"",
                "sh",
            ])
            .arg(path)
            .arg(body)
            .status();
        assert!(status.unwrap().success());
    }

    /// The POSIX shells of this computer. A guest runs the script with `sh`.
    #[cfg(unix)]
    fn shells() -> impl Iterator<Item = &'static str> {
        ["/bin/sh", "/bin/dash"]
            .into_iter()
            .filter(|path| std::path::Path::new(path).exists())
    }

    /// Runs the real guest script with stand-ins for D-Bus and the account tools.
    #[cfg(unix)]
    fn run_guest(shell: &str, app: &str, user: Option<&str>) -> (tempfile::TempDir, String) {
        use std::fs;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_str().unwrap().to_owned();
        for dir in [
            "bin",
            "proc/1",
            "proc/sys/kernel/random",
            "home/pista",
            "run/firecrab/apps/fctest",
        ] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        fs::write(root.path().join("proc/sys/kernel/random/boot_id"), "boot\n").unwrap();
        let stat = format!("1 (fake name) S {}67\n", "0 ".repeat(18));
        fs::write(root.path().join("proc/1/stat"), stat).unwrap();
        let bin = root.path().join("bin");
        program(&bin.join("dbus-run-session"), r#"shift; exec "$@""#);
        program(
            &bin.join("setpriv"),
            &format!(
                r#"echo "$*" >> {path}/setpriv; while [ "${{1#--}}" != "$1" ]; do shift; done; exec "$@""#
            ),
        );
        program(
            &bin.join("getent"),
            &format!(
                r#"[ "$*" = "passwd pista" ] && echo "pista:x:1000:1001:Pista,,,:{path}/home/pista:/bin/bash""#
            ),
        );
        program(&bin.join("chown"), &format!(r#"echo "$*" >> {path}/chown"#));
        program(&bin.join("draw"), app);
        let account = user.map(|user| run_as(user, None)).unwrap_or_default();
        let guest = script("draw", "en", None, &["draw".into()], &account)
            .replace("/run/firecrab", &format!("{path}/run/firecrab"))
            .replace("/proc/self/stat", "/proc/1/stat")
            .replace("/proc/$1/stat", "/proc/1/stat")
            .replace("/proc/", &format!("{path}/proc/"));
        let out = std::process::Command::new(shell)
            .arg("-s")
            .env(
                "XDG_RUNTIME_DIR",
                root.path().join("run/firecrab/apps/fctest"),
            )
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .stdin(fs::File::open(write(&root, &guest)).unwrap())
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(
            fs::read_to_string(root.path().join("run/firecrab/apps/fctest/id")).unwrap(),
            "draw\n"
        );
        (root, String::from_utf8(out.stdout).unwrap())
    }

    #[cfg(unix)]
    fn write(root: &tempfile::TempDir, text: &str) -> std::path::PathBuf {
        let path = root.path().join("guest.sh");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn the_guest_records_the_real_exit_code_even_after_a_forged_line_or_a_signal() {
        for shell in shells() {
            let code = |root: &tempfile::TempDir| {
                std::fs::read_to_string(root.path().join("run/firecrab/apps/fctest/code")).unwrap()
            };
            let (root, out) = run_guest(shell, "echo 'fctest 0'; echo broken; exit 3", None);
            assert_eq!(out, "fctest 0\nbroken\n");
            assert_eq!(code(&root), "3\n");
            let (root, out) = run_guest(shell, "echo closed", None);
            assert_eq!(out, "closed\n");
            assert_eq!(code(&root), "0\n");
            let (root, _) = run_guest(shell, "kill -TERM $$", None);
            assert_eq!(code(&root), "143\n");
            assert!(!root.path().join("setpriv").exists());
            assert!(!root.path().join("chown").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_app_and_its_bus_run_under_the_account_in_its_home() {
        for shell in shells() {
            let app = r#"[ "$HOME" = "$PWD" ] && [ "$USER" = pista ] && [ "$LOGNAME" = pista ] && [ "$SHELL" = /bin/bash ] && echo ready"#;
            let (root, out) = run_guest(shell, app, Some("pista"));
            assert_eq!(out, "ready\n");
            let args = std::fs::read_to_string(root.path().join("setpriv")).unwrap();
            assert!(args.starts_with("--reuid=1000 --regid=1001 --init-groups env "));
            assert!(args.contains(" dbus-run-session -- "));
            assert!(!root.path().join("chown").exists());
        }
    }
}

#[test]
fn file_urls_are_escaped_and_single_file_fields_can_share_an_argument() {
    let mut entry = Entry {
        app: Default::default(),
        path: "/a.desktop".into(),
        directory: None,
        icon: None,
        exec: "draw --open=%u %%".into(),
    };
    assert_eq!(
        arguments(&entry, Some("/보고서 (1).odt")).unwrap(),
        [
            "draw",
            "--open=file:///%EB%B3%B4%EA%B3%A0%EC%84%9C%20%281%29.odt",
            "%"
        ]
    );
    assert_eq!(arguments(&entry, None).unwrap(), ["draw", "--open=", "%"]);
    entry.exec = "draw --open=%f".into();
    assert_eq!(
        arguments(&entry, Some("/a b")).unwrap(),
        ["draw", "--open=/a b"]
    );
    entry.exec = "draw --open=%U".into();
    assert_eq!(arguments(&entry, Some("/a b")), Err(Problem::Invalid));
}

#[test]
fn early_display_errors_have_a_specific_explanation() {
    assert_eq!(
        early_exit(vec!["Gtk-WARNING **: Cannot open display:".into()]),
        Problem::X11
    );
    let lines = vec!["Cannot open document".into()];
    assert_eq!(early_exit(lines.clone()), Problem::Ended(lines));
}

#[test]
fn the_desktop_reader_keeps_only_absolute_working_directories_and_quotes_them() {
    for (path, want) in [
        ("/opt/Pete's work", Some("/opt/Pete's work")),
        ("relative", None),
    ] {
        let text =
            format!("[Desktop Entry]\nName=Draw\nType=Application\nExec=draw\nPath={path}\n");
        let files = format!(
            "/usr/share/applications/draw.desktop\t{}\n",
            STANDARD.encode(text)
        );
        let entries = super::desktop::entries(&files, "ko", &Default::default(), None);
        assert_eq!(entries[0].directory.as_deref(), want);
        let command = script("draw", "ko", want, &["draw".into()], "");
        assert_eq!(
            command.contains("cd -- '/opt/Pete'\\''s work' || exit 1"),
            want.is_some()
        );
    }
}
