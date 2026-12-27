use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::super::access::Access;
use super::super::account::account;
use super::super::shell::{Lack, Limit, nonce, quote};
use super::desktop::Entry;
use super::display::{Bridge, Display};
use super::query::last_lines;
use super::{Apps, Problem, valid_id};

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
        let entry = self.entry(id)?;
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
        access: &Access,
        display: &Mutex<Display>,
        id: &str,
        lang: &str,
    ) -> Result<Window, Problem> {
        self.registered(id)?;
        self.launch(access, display, id, lang, None)
    }

    pub fn launch(
        &self,
        access: &Access,
        display: &Mutex<Display>,
        id: &str,
        lang: &str,
        file: Option<&Document>,
    ) -> Result<Window, Problem> {
        if file.is_some_and(|doc| doc.app != id || doc.vm != self.vm.id) || !valid_id(lang) {
            return Err(Problem::Invalid);
        }
        let entry = self.entry(id)?;
        let argv = arguments(&entry, file.map(|d| d.path.as_str()))?;
        self.as_account(id, |user| {
            let tag = nonce()?;
            let account = user.map(|user| run_as(user, file)).unwrap_or_default();
            let guest = script(&tag, id, lang, entry.directory.as_deref(), &argv, &account);
            self.window(access, display, &tag, guest)
        })
    }

    /// Opens as the account of `firecrab shell`, or as root where the sandbox cannot have
    /// one. An app that says it needs root opens once more as root and is remembered: the
    /// account has sudo without a password, so root gives it nothing new.
    fn as_account<W>(
        &self,
        id: &str,
        mut open: impl FnMut(Option<&str>) -> Result<W, Problem>,
    ) -> Result<W, Problem> {
        if self
            .needs_root
            .lock()
            .map_err(|_| Problem::Busy)?
            .contains(id)
        {
            return open(None);
        }
        let Some(user) = account(self.shell, &self.vm, &mut || {})? else {
            return match open(None) {
                Err(Problem::Ended(lines)) if refuses_root(&lines) => Err(Problem::Root(lines)),
                result => result,
            };
        };
        match open(Some(&user)) {
            Err(Problem::Ended(lines)) if needs_root(&lines) => {
                self.needs_root
                    .lock()
                    .map_err(|_| Problem::Busy)?
                    .insert(id.into());
                open(None)
            }
            result => result,
        }
    }

    fn window(
        &self,
        access: &Access,
        display: &Mutex<Display>,
        tag: &str,
        guest: String,
    ) -> Result<Window, Problem> {
        let dir = format!("/run/firecrab/apps/{tag}");
        let socket = format!("{dir}/waypipe");
        let setup = self.ask(
            &[(
                "ready",
                r#"
command -v waypipe >/dev/null && command -v dbus-run-session >/dev/null || exit 1
mkdir -p /run/firecrab/apps && chmod 711 /run/firecrab/apps && mkdir "$1" && chmod 700 "$1"
"#,
            )],
            &[&dir],
        )?;
        if setup.get("ready").is_err() {
            return Err(Lack::Windows.into());
        }
        // Held only here: an app that waits for its account must not stop the others.
        let bridge = display
            .lock()
            .map_err(|_| Problem::Busy)?
            .bridge(access, &self.vm, &socket, guest, tag)?;
        let mut window = Window::open(bridge, tag)?;
        let began = Instant::now();
        loop {
            if let Some(ended) = window.ended()? {
                return ending(ended).map(|()| window);
            }
            let left = Duration::from_secs(20).saturating_sub(began.elapsed());
            if left.is_zero() {
                return Err(Problem::WindowTimeout);
            }
            let probe = self.shell.run(
                &self.vm,
                &[
                    include_str!("life.sh"),
                    r#"
export LC_ALL=C
if alive "$1"; then
    sleep 2
    alive "$1"
else
    sleep 0.1
    exit 1
fi"#,
                ]
                .concat(),
                &[&dir],
                Limit {
                    time: left.min(Limit::READ.time),
                    bytes: 1024,
                },
            )?;
            if probe.code == 0 {
                return match window.ended()? {
                    Some(ended) => ending(ended).map(|()| window),
                    None => Ok(window),
                };
            }
        }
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

/// Prepares the folder for the account, then sets `$@` to the command that becomes it.
/// Nothing of the account runs before the folder and the socket are its own.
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
for n in 1 2 3 4 5; do [ ! -S "$XDG_RUNTIME_DIR/waypipe" ] || break; sleep 1; done
chmod go+x /run/firecrab && chown -h "$uid:$gid" "$XDG_RUNTIME_DIR/waypipe" && chown "$uid:$gid" "$XDG_RUNTIME_DIR" || exit 1
{staged}
cd -- "$home" || exit 1
set -- setpriv --reuid="$uid" --regid="$gid" --init-groups env HOME="$home" USER="$name" LOGNAME="$name" SHELL="${{login:-/bin/sh}}"
"#,
        user = quote(user)
    )
}

/// The last line is `<tag> <code>`, printed after everything of the app.
fn script(
    tag: &str,
    id: &str,
    lang: &str,
    directory: Option<&str>,
    argv: &[String],
    account: &str,
) -> String {
    let args = argv.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let observer = quote(&[include_str!("life.sh"), include_str!("frame.sh")].concat());
    let locale = include_str!("locale.sh").replace("@language@", &lang.replace('-', "_"));
    let cd = directory
        .map(|path| format!("cd -- {} || exit 1", quote(path)))
        .unwrap_or_default();
    format!(
        r#"umask 077
export XDG_RUNTIME_DIR=/run/firecrab/apps/{tag}
printf '%s\n' '{id}' > "$XDG_RUNTIME_DIR/id"
{locale}
{account}
{cd}
"$@" waypipe -n --unlink-socket -s "$XDG_RUNTIME_DIR/waypipe" server -- dbus-run-session -- sh -c {observer} sh '{id}' {args} </dev/null 2>&1 | tail -n 20 | cut -c 1-800
code=
[ -f "$XDG_RUNTIME_DIR/code" ] && [ ! -L "$XDG_RUNTIME_DIR/code" ] && code=$(head -c 4 "$XDG_RUNTIME_DIR/code")
rm -f "$XDG_RUNTIME_DIR/pid" "$XDG_RUNTIME_DIR/id" "$XDG_RUNTIME_DIR/bus" "$XDG_RUNTIME_DIR/waypipe" "$XDG_RUNTIME_DIR/code"
rmdir "$XDG_RUNTIME_DIR" 2>/dev/null || :
case $code in ''|*[!0-9]*) ;; *) printf '%s %s\n' '{tag}' "$code";; esac
"#
    )
}

/// Only the last line of stdout can carry the code, and only with the tag of this launch.
fn exit_code<'a>(out: &'a str, tag: &str) -> (&'a str, Option<i32>) {
    let body = out.strip_suffix('\n').unwrap_or(out);
    let (rest, last) = body.rsplit_once('\n').unwrap_or(("", body));
    match last
        .strip_prefix(tag)
        .and_then(|s| s.strip_prefix(' '))
        .and_then(|n| n.parse::<u8>().ok())
    {
        Some(code) => (rest, Some(code.into())),
        None => (out, None),
    }
}

/// The exit code of an app, if the guest could tell it, and its last lines.
pub struct Ended {
    pub code: Option<i32>,
    pub lines: Vec<String>,
}

pub struct Window {
    child: Child,
    tag: String,
    _bridge: Bridge,
}

impl Window {
    fn open(mut bridge: Bridge, tag: &str) -> Result<Self, Problem> {
        let mut child = spawn(&mut bridge.command)?;
        if let Err(error) = child
            .stdin
            .take()
            .ok_or(Problem::Invalid)?
            .write_all(&bridge.input)
        {
            stop(&mut child);
            return Err(Lack::from(error).into());
        }
        bridge.input.fill(0);
        bridge.input.clear();
        Ok(Self {
            child,
            tag: tag.into(),
            _bridge: bridge,
        })
    }

    /// Waypipe reports connections but does not confirm a mapped window.
    pub fn key(&self) -> &'static str {
        "apps_started"
    }

    pub fn ended(&mut self) -> Result<Option<Ended>, Problem> {
        if self.child.try_wait().map_err(Lack::from)?.is_none() {
            return Ok(None);
        }
        let mut out = vec![];
        if let Some(stdout) = self.child.stdout.take() {
            stdout
                .take(65536)
                .read_to_end(&mut out)
                .map_err(Lack::from)?;
        }
        let mut err = vec![];
        if let Some(stderr) = self.child.stderr.take() {
            stderr
                .take(65536)
                .read_to_end(&mut err)
                .map_err(Lack::from)?;
        }
        let out = String::from_utf8_lossy(&out);
        let (out, code) = exit_code(&out, &self.tag);
        let text = format!("{out}\n{}", String::from_utf8_lossy(&err));
        Ok(Some(Ended {
            code,
            lines: last_lines(&text),
        }))
    }
}

fn spawn(cmd: &mut Command) -> Result<Child, Problem> {
    Ok(cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Lack::from)?)
}

pub(super) fn stop(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    let _ = child.wait();
}

impl Drop for Window {
    fn drop(&mut self) {
        stop(&mut self.child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::account::{CREATE_ACCOUNT, valid_account};
    use crate::guest::apps::App;
    use crate::guest::shell::{End, Line, Output, Place, Shell, Stop};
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
        let script = script(
            "fca",
            "draw",
            "ko",
            None,
            &["draw".into(), "a'$(date)".into()],
            "",
        );
        assert!(script.contains("server -- dbus-run-session --"));
        assert!(script.contains("'a'\\''$(date)'"));
        assert!(script.find("FIRECRAB_APP").unwrap() > script.find("dbus-run-session").unwrap());
        assert!(script.contains("tail -n 20"));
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

    #[test]
    fn a_forged_code_line_in_the_output_is_not_believed() {
        let tag = "fc0123";
        assert_eq!(
            exit_code("fc0123 0\nbroken\nfc0123 3\n", tag),
            ("fc0123 0\nbroken", Some(3))
        );
        for out in [
            "fc0123 0\nbroken\n",
            "fc9999 0\n",
            "exit 0\n",
            "fc0123 0 more\n",
            "fc0123 300\n",
            "fc0123 -1\n",
            "fc0123  0\n",
            "",
        ] {
            assert_eq!(exit_code(out, tag), (out, None), "{out:?}");
        }
        assert_eq!(exit_code("fc0123 143", tag), ("", Some(143)));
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
                assert!(script.starts_with("command -v setpriv >/dev/null || "));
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
            let word = script.split_once("printf '").unwrap().1;
            let word = word.split_whitespace().next().unwrap();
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

    /// Opens with `lines` as the output of every run, and returns the accounts it ran as.
    fn open(apps: &Apps<'_>, lines: &[&str]) -> (Result<(), Problem>, Vec<Option<String>>) {
        let mut runs = vec![];
        let result = apps.as_account("org.gnome.Nautilus", |user| {
            runs.push(user.map(str::to_owned));
            Err(Problem::Ended(lines.iter().map(|&l| l.into()).collect()))
        });
        (result, runs)
    }

    #[test]
    fn an_app_opens_as_the_account_from_its_first_launch() {
        let shell = guest(&[("ready pista\n", 0)]);
        let apps = apps(&shell);
        let mut runs = vec![];
        let result = apps.as_account("org.gnome.Nautilus", |user| {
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

    /// Runs the real guest script with stand-ins for waypipe, D-Bus and the account tools.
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
        program(
            &bin.join("waypipe"),
            r#"while [ "$1" != -- ]; do shift; done; shift; exec "$@""#,
        );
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
        let socket = root.path().join("run/firecrab/apps/fctest/waypipe");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let account = user.map(|user| run_as(user, None)).unwrap_or_default();
        let guest = script("fctest", "draw", "en", None, &["draw".into()], &account)
            .replace("/run/firecrab", &format!("{path}/run/firecrab"))
            .replace("/proc/self/stat", "/proc/1/stat")
            .replace("/proc/$1/stat", "/proc/1/stat")
            .replace("/proc/", &format!("{path}/proc/"));
        let out = std::process::Command::new(shell)
            .arg("-s")
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .stdin(fs::File::open(write(&root, &guest)).unwrap())
            .output()
            .unwrap();
        assert!(!root.path().join("run/firecrab/apps/fctest").exists());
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
    fn the_guest_reports_the_code_of_the_app_after_its_output_and_a_signal_as_128_and_more() {
        for shell in shells() {
            let (_root, out) = run_guest(shell, "echo 'fctest 0'; echo broken; exit 3", None);
            assert!(
                out.ends_with("fctest 0\nbroken\nfctest 3\n"),
                "{shell}: {out}"
            );
            assert_eq!(exit_code(&out, "fctest").1, Some(3));
            let (_root, out) = run_guest(shell, "echo closed", None);
            assert_eq!(exit_code(&out, "fctest"), ("closed", Some(0)), "{shell}");
            let (root, out) = run_guest(shell, "kill -TERM $$", None);
            assert_eq!(out, "fctest 143\n", "{shell}");
            assert!(!root.path().join("setpriv").exists());
            assert!(!root.path().join("chown").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_account_gets_its_folder_and_socket_before_anything_runs_as_it() {
        for shell in shells() {
            let app = r#"echo "$HOME $USER $LOGNAME $SHELL $(pwd)"; exit 4"#;
            let (root, out) = run_guest(shell, app, Some("pista"));
            let path = root.path().to_str().unwrap();
            let home = format!("{path}/home/pista");
            assert_eq!(
                out,
                format!("{home} pista pista /bin/bash {home}\nfctest 4\n"),
                "{shell}"
            );
            let read = |name| std::fs::read_to_string(root.path().join(name)).unwrap();
            let dir = format!("{path}/run/firecrab/apps/fctest");
            assert_eq!(
                read("chown"),
                format!("-h 1000:1001 {dir}/waypipe\n1000:1001 {dir}\n")
            );
            let setpriv = read("setpriv");
            assert!(
                setpriv.starts_with(&format!(
                    "--reuid=1000 --regid=1001 --init-groups env HOME={home} USER=pista LOGNAME=pista SHELL=/bin/bash waypipe "
                )),
                "{setpriv}"
            );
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
        let command = script("fcexample", "draw", "ko", want, &["draw".into()], "");
        assert_eq!(
            command.contains("cd -- '/opt/Pete'\\''s work' || exit 1"),
            want.is_some()
        );
    }
}
