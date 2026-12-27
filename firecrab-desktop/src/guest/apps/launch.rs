use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::super::access::Access;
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
            r#"[ -d "$1" ] && [ ! -L "$1" ] && [ -f "$2" ] && [ ! -L "$2" ] && cat "$2""#,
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
        display: &mut Display,
        id: &str,
        lang: &str,
    ) -> Result<Window, Problem> {
        self.registered(id)?;
        self.launch(access, display, id, lang, None)
    }

    pub fn launch(
        &self,
        access: &Access,
        display: &mut Display,
        id: &str,
        lang: &str,
        file: Option<&Document>,
    ) -> Result<Window, Problem> {
        if file.is_some_and(|doc| doc.app != id || doc.vm != self.vm.id) || !valid_id(lang) {
            return Err(Problem::Invalid);
        }
        let entry = self.entry(id)?;
        let argv = arguments(&entry, file.map(|d| d.path.as_str()))?;
        let tag = nonce()?;
        let dir = format!("/run/firecrab/apps/{tag}");
        let socket = format!("{dir}/waypipe");
        let setup = self.ask(
            &[(
                "ready",
                r#"
command -v waypipe >/dev/null && command -v dbus-run-session >/dev/null || exit 1
mkdir -p /run/firecrab/apps && mkdir "$1" && chmod 700 "$1"
"#,
            )],
            &[&dir],
        )?;
        if setup.get("ready").is_err() {
            return Err(Lack::Windows.into());
        }
        let guest = script(&dir, id, lang, entry.directory.as_deref(), &argv);
        let bridge = display.bridge(access, &self.vm, &socket, guest, &tag)?;
        let mut window = Window::open(bridge)?;
        let began = Instant::now();
        loop {
            if let Some(lines) = window.ended()? {
                return Err(early_exit(lines));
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
                if let Some(lines) = window.ended()? {
                    return Err(early_exit(lines));
                }
                return Ok(window);
            }
        }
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
    Problem::Program(lines)
}

fn script(dir: &str, id: &str, lang: &str, directory: Option<&str>, argv: &[String]) -> String {
    let args = argv.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let observer = quote(&[include_str!("life.sh"), include_str!("frame.sh")].concat());
    let locale = include_str!("locale.sh").replace("@language@", &lang.replace('-', "_"));
    let cd = directory
        .map(|path| format!("cd -- {} || exit 1", quote(path)))
        .unwrap_or_default();
    format!(
        r#"umask 077
export XDG_RUNTIME_DIR={dir}
printf '%s\n' '{id}' > "$XDG_RUNTIME_DIR/id"
{locale}
{cd}
waypipe -n --unlink-socket -s "$XDG_RUNTIME_DIR/waypipe" server -- dbus-run-session -- sh -c {observer} sh '{id}' {args} </dev/null 2>&1 | tail -n 20 | cut -c 1-800
rm -f "$XDG_RUNTIME_DIR/pid" "$XDG_RUNTIME_DIR/id" "$XDG_RUNTIME_DIR/bus" "$XDG_RUNTIME_DIR/waypipe"
rmdir "$XDG_RUNTIME_DIR" 2>/dev/null || :
"#
    )
}

pub struct Window {
    child: Child,
    _bridge: Bridge,
}

impl Window {
    fn open(mut bridge: Bridge) -> Result<Self, Problem> {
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
            _bridge: bridge,
        })
    }

    /// Waypipe reports connections but does not confirm a mapped window.
    pub fn key(&self) -> &'static str {
        "apps_started"
    }

    pub fn ended(&mut self) -> Result<Option<Vec<String>>, Problem> {
        if self.child.try_wait().map_err(Lack::from)?.is_none() {
            return Ok(None);
        }
        let mut bytes = vec![];
        if let Some(out) = self.child.stdout.take() {
            out.take(65536)
                .read_to_end(&mut bytes)
                .map_err(Lack::from)?;
        }
        if let Some(err) = self.child.stderr.take() {
            err.take(65536)
                .read_to_end(&mut bytes)
                .map_err(Lack::from)?;
        }
        Ok(Some(last_lines(&String::from_utf8_lossy(&bytes))))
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
    use crate::guest::apps::App;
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
            "/run/firecrab/apps/a",
            "draw",
            "ko",
            None,
            &["draw".into(), "a'$(date)".into()],
        );
        assert!(script.contains("server -- dbus-run-session --"));
        assert!(script.contains("'a'\\''$(date)'"));
        assert!(script.find("FIRECRAB_APP").unwrap() > script.find("dbus-run-session").unwrap());
        assert!(script.contains("tail -n 20"));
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
    assert_eq!(early_exit(lines.clone()), Problem::Program(lines));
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
        let command = script(
            "/run/firecrab/apps/example",
            "draw",
            "ko",
            want,
            &["draw".into()],
        );
        assert_eq!(
            command.contains("cd -- '/opt/Pete'\\''s work' || exit 1"),
            want.is_some()
        );
    }
}
