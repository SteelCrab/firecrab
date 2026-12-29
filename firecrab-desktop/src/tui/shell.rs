//! The event loop owns the terminal. During a shell it does not even poll for input.

use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::clipboard::CopyToClipboard;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::{DefaultTerminal, Terminal};

use crate::folders;
use crate::host::Host;
use crate::session::{self, Jobs, Msg, try_job};
use crate::settings::{Pictures, Store};
use crate::web::Server;
use crate::words::Words;

use super::pictures::Replies;
use super::{Effect, Tui};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::{Listener, Modes};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::{Listener, Modes};

const POLL: Duration = Duration::from_millis(50);

fn lock_screen() -> MutexGuard<'static, ()> {
    static SCREEN: Mutex<()> = Mutex::new(());
    SCREEN.lock().unwrap_or_else(|e| e.into_inner())
}

enum Foreground {
    Sandbox(String),
    Command(String, bool),
}

enum Answer {
    Session(Msg),
    Shell(Foreground, Result<Command, String>),
    Browser(Result<(), String>),
    Failed(String),
    Copied(String, bool),
    OutputCopied(Option<String>),
    Inside(String, Vec<String>),
    Checked(String, Option<PathBuf>),
}

pub fn run(host: Arc<dyn Host>, store: Store, words: Words) -> Result<(), String> {
    run_with_pictures(host, store, words, None)
}

pub fn run_with_pictures(
    host: Arc<dyn Host>,
    store: Store,
    words: Words,
    choice: Option<Pictures>,
) -> Result<(), String> {
    let usable = io::stdin().is_terminal() && io::stdout().is_terminal();
    #[cfg(unix)]
    let usable =
        usable && std::env::var_os("TERM").is_some_and(|term| !term.is_empty() && term != "dumb");
    if !usable {
        return Err(words.t("terminal.not_a_terminal").into());
    }
    let modes = Modes::save().map_err(|e| e.to_string())?;
    let saved = modes.clone();
    let drawing = thread::current().id();
    let previous: Arc<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync> =
        std::panic::take_hook().into();
    let hook = previous.clone();
    std::panic::set_hook(Box::new(move |info| {
        if thread::current().id() == drawing {
            // A draw panic already owns the screen lock.
            let _ = saved.leave_screen();
            hook(info);
        }
    }));
    let result = events(host, store, words, modes, choice);
    std::panic::set_hook(Box::new(move |info| previous(info)));
    result.map_err(|e| e.to_string())
}

fn read_event(
    pending: &mut VecDeque<Event>,
    mut read: impl FnMut(Duration) -> io::Result<Option<Event>>,
) -> io::Result<Option<Event>> {
    if let Some(event) = pending.pop_front() {
        return Ok(Some(event));
    }
    let Some(first) = read(POLL)? else {
        return Ok(None);
    };
    let Event::Key(key) = first else {
        return Ok(Some(first));
    };
    let KeyCode::Char(c) = key.code else {
        return Ok(Some(first));
    };
    if key.kind == KeyEventKind::Release || !plain(key) {
        return Ok(Some(first));
    }

    // Without bracketed paste, the terminal delivers a burst of ordinary keys.
    let mut text = String::from(c);
    let mut count = 1;
    let mut different = false;
    let mut following = read(Duration::ZERO)?;
    while let Some(Event::Key(key)) = following {
        if key.kind != KeyEventKind::Release {
            if !plain(key) {
                break;
            }
            let ch = match key.code {
                KeyCode::Char(ch) => ch,
                KeyCode::Enter => '\n',
                KeyCode::Tab => '\t',
                _ => break,
            };
            text.push(ch);
            different |= ch != c;
            count += 1;
        }
        pending.push_back(Event::Key(key));
        following = read(Duration::ZERO)?;
    }
    let event = if count >= 3 && different {
        pending.clear();
        Event::Paste(text)
    } else {
        first
    };
    pending.extend(following);
    Ok(Some(event))
}

fn plain(key: KeyEvent) -> bool {
    (key.modifiers - KeyModifiers::SHIFT).is_empty()
}

fn events(
    host: Arc<dyn Host>,
    store: Store,
    words: Words,
    modes: Modes,
    choice: Option<Pictures>,
) -> io::Result<()> {
    let (send, answers) = channel();
    let jobs = jobs(host.clone(), send.clone());
    let web = Arc::new(OnceLock::new());
    let browse = browser(host.clone(), send.clone(), web.clone());
    let paths = paths(send.clone());
    let mut app = Tui::new(host.clone(), jobs, store, words);
    #[cfg(unix)]
    let listener = {
        let runs = app.session.shutdown_handle();
        let web = web.clone();
        Listener::listen(modes.clone(), move || runs.shutdown_with(web.get()))?
    };
    #[cfg(windows)]
    let listener = Listener::listen(modes.clone())?;
    let mut guard = Guard {
        listener,
        replies: Replies::default(),
        modes,
        quit: false,
    };
    guard.modes.enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    guard.replies = app.detect_pictures(choice, terminal.size()?.into())?;
    let mut pending = VecDeque::new();
    let mut received = Instant::now();
    let mut dirty = true;
    let mut setup_tick = 0;
    'events: loop {
        for answer in answers.try_iter() {
            dirty |= receive(&mut app, answer, &mut terminal, &mut guard)?;
            if guard.quit {
                break 'events;
            }
        }
        dirty |= app.session.update_tick(crate::session::updates::now());
        let tick = app.session.setup.tick();
        dirty |= tick != setup_tick;
        setup_tick = tick;
        if let Some((line, cmd)) = app.session.setup_terminal() {
            let _ = send.send(Answer::Shell(Foreground::Command(line, false), Ok(cmd)));
        }
        if app.expire(Instant::now()) || dirty || app.running_tick() {
            let _screen = lock_screen();
            terminal.try_draw(|frame| {
                app.draw(frame);
                app.pictures.upload(io::stdout())
            })?;
            dirty = false;
        }
        if let Some(text) = app.chat.private_copy.take() {
            let response = send.clone();
            thread::spawn(move || {
                let _ = response.send(copy_output(text));
            });
        }
        if let Some((vm, line)) = app.chat.terminal.take()
            && let Some(sandbox) = app.session.vm(&vm).cloned()
            && let Some(access) = host.guests().access()
        {
            app.opening = Some(super::Opening::Command);
            app.chat.signing_in = Some(vm);
            let response = send.clone();
            let offline = app.words.t("ai.offline");
            thread::spawn(move || {
                let command = crate::ai::setup::sign_in(access.as_ref(), &(&sandbox).into(), &line)
                    .map_err(|_| offline.to_owned());
                let _ = response.send(Answer::Shell(Foreground::Sandbox(sandbox.name), command));
            });
        }
        while let Some(out) = app.guest.out.pop_front() {
            use super::guest::Out;
            let response = send.clone();
            match out {
                Out::Shell(title, command) => {
                    app.opening = Some(super::Opening::Command);
                    let _ = response.send(Answer::Shell(Foreground::Sandbox(title), Ok(*command)));
                }
                Out::Address(address, true) => {
                    let words = app.words;
                    thread::spawn(move || {
                        let _ = response.send(Answer::Browser(open_address(&address, words)));
                    });
                }
                Out::Address(address, false) => {
                    thread::spawn(move || {
                        let _ = response.send(Answer::Copied(address.clone(), copy(&address)));
                    });
                }
                Out::CopySecret => {
                    if let Some(text) = app.copy_secret() {
                        thread::spawn(move || {
                            let _ = response.send(copy_output(text));
                        });
                    }
                }
            }
        }
        let effect = if let Some(command) = app.foreground_command() {
            Some(command)
        } else {
            let queued = !pending.is_empty();
            let Some(event) = read_event(&mut pending, |wait| guard.replies.read(wait))? else {
                continue;
            };
            // A slow redraw between two queued keys is not a pause in typing.
            if !queued {
                received = Instant::now();
            }
            app.event_at(event, received)
        };
        let Some(effect) = effect else {
            continue;
        };
        dirty = matches!(
            effect,
            Effect::Redraw | Effect::Inside(_) | Effect::Shell { .. } | Effect::Command(_)
        );
        let answer = send.clone();
        let output = matches!(effect, Effect::CopyOutput(_));
        match effect {
            Effect::Redraw => {}
            Effect::Quit => break,
            Effect::Browser => {
                let _ = browse.send((app.hints.store(), app.words));
            }
            Effect::Github(public) => {
                use crate::session::ssh::{ADD, SETTINGS};
                let url = if public.is_some() { ADD } else { SETTINGS };
                let words = app.words;
                thread::spawn(move || {
                    if let Some(text) = public {
                        let _ = answer.send(copy_output(text));
                    }
                    let _ = answer.send(Answer::Browser(open_address(url, words)));
                });
            }
            Effect::Inside(text) => {
                let _ = paths.send((text, app.ssh_typing()));
            }
            Effect::Check(text) => {
                thread::spawn(move || {
                    let result = try_job(|| {
                        let folder = folders::typed(&text);
                        Answer::Checked(text, folder.is_dir().then_some(folder))
                    });
                    let _ = answer.send(result.unwrap_or_else(Answer::Failed));
                });
            }
            Effect::Copy(text) | Effect::CopyOutput(text) => {
                thread::spawn(move || {
                    let result = try_job(|| {
                        if output {
                            copy_output(text)
                        } else {
                            let ok = copy(&text);
                            Answer::Copied(text, ok)
                        }
                    });
                    let _ = answer.send(result.unwrap_or_else(Answer::Failed));
                });
            }
            Effect::Command(line) => {
                let host = host.clone();
                thread::spawn(move || {
                    let command = try_job(|| host.command(&line)).flatten();
                    let _ = answer.send(Answer::Shell(
                        Foreground::Command(line.shown(), line.applies_update()),
                        command,
                    ));
                });
            }
            Effect::Shell { vm, folder, name } => {
                let host = host.clone();
                let start = app.session.needs_start(&vm);
                thread::spawn(move || {
                    let command = try_job(|| {
                        if start {
                            host.act(&crate::host::Action::Start(vm.clone()))?;
                        }
                        host.shell(&vm, folder.as_deref())
                    })
                    .flatten();
                    let _ = answer.send(Answer::Shell(Foreground::Sandbox(name), command));
                });
            }
        }
    }
    app.session.shutdown_handle().shutdown_with(web.get());
    app.session.terminals.close_all();
    Ok(())
}

fn jobs(host: Arc<dyn Host>, send: Sender<Answer>) -> Jobs {
    let (refresh, asked) = channel();
    let answer = send.clone();
    thread::spawn(move || {
        session::watch(&*host, &asked, |msg| {
            answer.send(Answer::Session(msg)).is_ok()
        })
    });
    Jobs::Threads {
        refresh,
        send: Arc::new(move |msg| {
            // This face shows no terminals: a reader's wake-up would only flood its channel.
            if matches!(msg, Msg::Terminals) {
                return;
            }
            let _ = send.send(Answer::Session(msg));
        }),
    }
}

fn receive(
    app: &mut Tui,
    answer: Answer,
    terminal: &mut DefaultTerminal,
    guard: &mut Guard,
) -> io::Result<bool> {
    let words = app.words;
    match answer {
        Answer::Session(msg) => return Ok(app.apply(msg)),
        Answer::Shell(name, command) => {
            app.opening = None;
            match command {
                Ok(command) => {
                    if shell(terminal, command, words, &name, guard)?
                        && matches!(name, Foreground::Command(_, true))
                    {
                        app.session.update_applied();
                    }
                    if guard.quit {
                        guard.quit = app.quit() == Effect::Quit;
                        if guard.quit {
                            return Ok(false);
                        }
                        guard.modes.enter()?;
                        let _screen = lock_screen();
                        terminal.clear()?;
                    }
                    app.returned_from_shell();
                    if let Some(vm) = app.chat.signing_in.take()
                        && let Some(d) = &mut app.session.ai
                    {
                        let news = d.refresh_agents(&vm);
                        app.ai_news(news);
                    }
                }
                Err(error) => app.say(error, true),
            }
        }
        Answer::Inside(text, names) => app.inside(&text, names),
        Answer::Checked(text, folder) => app.checked(&text, folder),
        Answer::Browser(Ok(())) => app.say(words.t("web.opened").into(), false),
        Answer::Browser(Err(error)) | Answer::Failed(error) => app.say(error, true),
        Answer::Copied(address, ok) => {
            let _screen = lock_screen();
            copied(app, &address, ok, io::stdout());
        }
        Answer::OutputCopied(fallback) => {
            let _screen = lock_screen();
            copied_result(app, fallback.as_deref(), io::stdout());
        }
    }
    Ok(true)
}

// Unlike a public address, copied content never appears in the notification.
fn copy_output(text: String) -> Answer {
    Answer::OutputCopied((!copy(&text)).then_some(text))
}

fn copied_result(app: &mut Tui, fallback: Option<&str>, mut output: impl Write) {
    let (key, failed) = match fallback {
        None => ("copy.done", false),
        Some(text) if execute!(output, CopyToClipboard::to_clipboard_from(text)).is_ok() => {
            ("copy.asked", false)
        }
        Some(_) => ("copy.result_failed", true),
    };
    app.say(app.words.t(key).into(), failed);
}

fn copied(app: &mut Tui, address: &str, ok: bool, mut output: impl Write) {
    let words = app.words;
    if ok {
        app.say(words.copied(Some(address)), false);
        return;
    }
    let failed = execute!(output, CopyToClipboard::to_clipboard_from(address)).is_err();
    let key = if failed {
        "copy.address_failed"
    } else {
        "copy.asked_address"
    };
    app.say(words.fill(key, &[("address", address)]), failed);
}

fn paths(send: Sender<Answer>) -> Sender<(String, bool)> {
    let (ask, requests) = channel::<(String, bool)>();
    thread::spawn(move || {
        while let Ok(text) = requests.recv() {
            let (text, keys) = requests.try_iter().last().unwrap_or(text);
            let result = try_job(|| {
                if keys {
                    folders::key_paths(&text)
                } else {
                    folders::inside(&text)
                }
            })
            .map(|names| Answer::Inside(text, names));
            if send.send(result.unwrap_or_else(Answer::Failed)).is_err() {
                break;
            }
        }
    });
    ask
}

fn browser(
    host: Arc<dyn Host>,
    send: Sender<Answer>,
    web: Arc<OnceLock<session::Shutdown>>,
) -> Sender<(Store, Words)> {
    let (open, requests) = channel::<(Store, Words)>();
    thread::spawn(move || {
        let mut server = None;
        while let Ok((store, words)) = requests.recv() {
            let result = try_job(|| {
                let server = match &server {
                    Some(running) => running,
                    None => server.insert(Server::start(
                        host.clone().for_browser(words),
                        store,
                        words,
                        0,
                    )?),
                };
                web.get_or_init(|| server.shutdown_handle());
                server.open()
            })
            .flatten();
            if send.send(Answer::Browser(result)).is_err() {
                break;
            }
        }
    });
    open
}

fn clipboard_bytes<'a>(program: &str, text: &'a str) -> std::borrow::Cow<'a, [u8]> {
    if program != "clip" {
        return text.as_bytes().into();
    }
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>()
        .into()
}

/// False asks the event loop to send OSC 52 to the terminal itself.
fn copy(text: &str) -> bool {
    if std::env::var_os("SSH_CONNECTION").is_some() {
        return false;
    }
    let commands: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(windows) {
        &[("clip", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])]
    };
    for (name, args) in commands {
        let Ok(mut child) = Command::new(name)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let written = child
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(&clipboard_bytes(name, text)).is_ok());
        if child.wait().is_ok_and(|s| s.success()) && written {
            return true;
        }
    }
    false
}

fn open_address(address: &str, words: Words) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let opened = objc2::rc::autoreleasepool(|_| {
        use objc2_foundation::{NSString, NSURL};
        NSURL::URLWithString(&NSString::from_str(address))
            .is_some_and(|url| objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url))
    });
    #[cfg(not(target_os = "macos"))]
    let opened = open::that_detached(address).is_ok();
    opened
        .then_some(())
        .ok_or_else(|| words.t("web.open_failed").into())
}

fn screen(mut output: impl Write) -> io::Result<()> {
    execute!(output, EnterAlternateScreen, EnableMouseCapture)?;
    // Legacy Windows consoles have neither bracketed paste nor OSC 52.
    let _ = execute!(output, EnableFocusChange, EnableBracketedPaste);
    Ok(())
}

impl Modes {
    fn enter(&self) -> io::Result<()> {
        let _screen = lock_screen();
        #[cfg(windows)]
        self.enable_vt();
        terminal::enable_raw_mode()?;
        screen(io::stdout())
    }

    fn leave(&self) -> io::Result<()> {
        let _screen = lock_screen();
        self.leave_screen()
    }

    fn leave_screen(&self) -> io::Result<()> {
        let mouse = execute!(io::stdout(), DisableFocusChange, DisableMouseCapture);
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        let screen = execute!(io::stdout(), LeaveAlternateScreen, Show);
        let raw = terminal::disable_raw_mode();
        mouse.and(screen).and(raw).and(self.restore())
    }
}

struct Guard {
    listener: Listener,
    replies: Replies,
    modes: Modes,
    quit: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !thread::panicking() {
            let _ = self.modes.leave();
        }
    }
}

fn hold_shell(code: Option<i32>) -> bool {
    matches!(code, None | Some(..0 | 125 | 255))
}

#[test]
fn a_crashed_shell_keeps_its_diagnostic_on_screen() {
    for code in [
        None,
        Some(125),
        Some(255),
        Some(0xc000013a_u32 as i32),
        Some(0xc0000005_u32 as i32),
    ] {
        assert!(hold_shell(code), "{code:?}");
    }
    assert!(!hold_shell(Some(0)));
    assert!(!hold_shell(Some(1)));
}

fn entering(
    mut out: impl Write,
    command: &Command,
    words: Words,
    foreground: &Foreground,
) -> io::Result<()> {
    let hint = words.console_hint(command.get_args());
    match foreground {
        Foreground::Command(line, _) => writeln!(out, "$ {line}")?,
        Foreground::Sandbox(_) if hint.is_some() => {
            writeln!(out, "\x1b[2m{}\x1b[0m", words.t("account.console"))?;
        }
        Foreground::Sandbox(name) => writeln!(
            out,
            "{}",
            words.fill(
                "terminal.entering",
                &[("name", &crate::ai::view::detail(name))]
            )
        )?,
    }
    if let Some(hint) = hint {
        writeln!(out, "{hint}")?;
    }
    Ok(())
}

#[test]
fn an_older_command_names_root_before_showing_the_console() {
    let mut out = Vec::new();
    let mut command = Command::new("firecrab");
    command.args(["vm", "console", "dev"]);
    entering(
        &mut out,
        &command,
        Words::EN,
        &Foreground::Sandbox("dev".into()),
    )
    .unwrap();
    assert!(String::from_utf8(out).unwrap().contains("root"));
}

#[test]
fn entering_a_sandbox_in_this_terminal_does_not_announce_another_window() {
    for words in [Words::EN, Words::KO] {
        let mut out = Vec::new();
        let mut command = Command::new("example");
        command.arg("shell").arg("dev");
        entering(
            &mut out,
            &command,
            words,
            &Foreground::Sandbox("dev".into()),
        )
        .unwrap();
        let expected = words.fill("terminal.entering", &[("name", "dev")]);
        assert_eq!(String::from_utf8(out).unwrap(), format!("{expected}\n"));
    }
}

fn shell(
    terminal: &mut DefaultTerminal,
    mut command: Command,
    words: Words,
    foreground: &Foreground,
    guard: &mut Guard,
) -> io::Result<bool> {
    guard.modes.leave()?;
    entering(io::stdout(), &command, words, foreground)?;
    let result = guard.listener.run(&mut command);
    guard.modes.restore()?;
    let mut prompt = words.t("terminal.back");
    let success = result.as_ref().is_ok_and(|s| s.success());
    let wait = match result {
        Ok(_) if matches!(foreground, Foreground::Command(..)) => {
            prompt = words.t("terminal.back_done");
            true
        }
        Ok(status) => hold_shell(status.code()),
        Err(error) => {
            writeln!(io::stdout(), "{error}")?;
            true
        }
    };
    if wait {
        writeln!(io::stdout(), "{prompt}")?;
        terminal::enable_raw_mode()?;
        loop {
            let Some(Event::Key(key)) = guard.replies.read(POLL)? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            if key.code == KeyCode::Enter {
                break;
            }
            if super::input::ctrl_c(key.code, key.modifiers) {
                guard.quit = true;
                return Ok(success);
            }
        }
    }
    guard.modes.enter()?;
    // A full resize also clears the old frame, without asking the terminal for its cursor.
    let _screen = lock_screen();
    terminal.resize(terminal.size()?.into())?;
    Ok(success)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::mock::Mock;

    struct Limited;

    impl Write for Limited {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.starts_with(b"\x1b]52;") || bytes.starts_with(b"\x1b[?2004h") {
                return Err(io::ErrorKind::Unsupported.into());
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_terminal_without_bracketed_paste_can_still_open_the_screen() {
        screen(Limited).unwrap();
    }

    #[test]
    fn a_private_copy_never_echoes_the_text_in_a_notification() {
        let mut app = Tui::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        copied_result(&mut app, Some("sample-text"), Limited);
        assert!(
            !app.message
                .take()
                .unwrap()
                .issue
                .text
                .contains("sample-text")
        );
    }

    #[test]
    fn requesting_a_copy_leaves_the_address_on_screen_even_without_clipboard_support() {
        for korean in [false, true] {
            let words = if korean { Words::KO } else { Words::EN };
            let mut app = Tui::new(
                Arc::new(Mock::sample()),
                Jobs::Inline,
                Store::sample(),
                words,
            );
            let address = "172.31.240.10";
            copied(&mut app, address, true, Limited);
            assert_eq!(
                app.message.take().unwrap().issue.text,
                words.copied(Some(address))
            );
            copied(&mut app, address, false, Limited);
            assert!(app.failed());
            assert!(app.message.take().unwrap().issue.text.contains(address));
            copied(&mut app, address, false, io::sink());
            assert_eq!(
                app.message.take().unwrap().issue.text,
                words.fill("copy.asked_address", &[("address", address)])
            );
        }
    }
}

#[test]
fn closing_the_terminal_stops_commands_in_both_sessions_before_returning() {
    use crate::commands::{Exit, Form};
    use crate::mock::Mock;
    use crate::session::{Reply, Session};
    use std::sync::atomic::Ordering;

    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let catalog = mock.catalog().unwrap();
    let line = Form::new(catalog.command("service status").unwrap()).line();
    let (tx, rx) = channel();
    let session = || {
        let tx = tx.clone();
        let jobs = Jobs::Threads {
            refresh: channel().0,
            send: Arc::new(move |msg| {
                let _ = tx.send(msg);
            }),
        };
        let mut app = Session::new(mock.clone(), jobs, Words::EN);
        assert!(app.run(line.clone()).is_empty());
        app
    };
    let terminal = session();
    let browser = session();
    terminal
        .shutdown_handle()
        .shutdown_with(Some(&browser.shutdown_handle()));
    for _ in 0..2 {
        let Msg::Commands(reply) = rx.try_recv().unwrap() else {
            panic!()
        };
        let Reply::Ended(_, end) = *reply else {
            panic!()
        };
        assert_eq!(end.exit, Exit::Stopped);
    }
}

#[test]
fn the_terminal_face_never_wakes_for_terminals_it_does_not_show() {
    let (tx, rx) = channel();
    let Jobs::Threads { send, refresh } = jobs(Arc::new(crate::mock::Mock::sample()), tx) else {
        panic!()
    };
    send(Msg::Terminals);
    drop(refresh);
    assert!(
        rx.try_iter()
            .all(|answer| !matches!(answer, Answer::Session(Msg::Terminals)))
    );
}

#[cfg(test)]
mod paste {
    use super::*;

    fn events(input: Vec<Event>) -> Vec<Event> {
        let mut input = input.into_iter();
        let mut pending = Default::default();
        let mut output = Vec::new();
        while let Some(event) = read_event(&mut pending, |_| Ok(input.next())).unwrap() {
            output.push(event);
        }
        output
    }

    fn key(code: KeyCode) -> Event {
        Event::Key(code.into())
    }

    #[test]
    fn a_pasted_path_is_one_event_even_with_key_releases() {
        let mut input = Vec::new();
        for c in r"Desktop\today".chars() {
            input.push(key(KeyCode::Char(c)));
            input.push(Event::Key(KeyEvent::new_with_kind(
                KeyCode::Char(c),
                KeyModifiers::NONE,
                KeyEventKind::Release,
            )));
        }
        input.push(key(KeyCode::Tab));
        input.push(key(KeyCode::Enter));
        input.push(Event::Resize(80, 24));
        input.push(key(KeyCode::Esc));
        assert_eq!(
            events(input),
            [
                Event::Paste("Desktop\\today\t\n".into()),
                Event::Resize(80, 24),
                key(KeyCode::Esc)
            ]
        );
    }

    #[test]
    fn short_and_repeated_keys_stay_in_order_between_pastes() {
        let a = key(KeyCode::Char('a'));
        let b = key(KeyCode::Char('b'));
        let mut input = vec![
            a.clone(),
            b.clone(),
            key(KeyCode::Left),
            a.clone(),
            a.clone(),
            a.clone(),
            Event::FocusLost,
        ];
        let mut expected = input.clone();
        input.extend([a.clone(), b, a]);
        expected.push(Event::Paste("aba".into()));
        assert_eq!(events(input), expected);
    }
}

#[test]
fn a_shell_title_cannot_emit_terminal_controls_from_a_sandbox() {
    let mut out = Vec::new();
    entering(
        &mut out,
        &Command::new("example"),
        Words::EN,
        &Foreground::Sandbox("dev · api\u{1b}\nname".into()),
    )
    .unwrap();
    let title = String::from_utf8(out).unwrap();
    assert_eq!(title.lines().count(), 1);
    assert!(!title.contains('\u{1b}') && title.contains("api"));
}

#[test]
fn windows_clip_receives_utf16le_with_a_byte_order_mark() {
    assert_eq!(
        &*clipboard_bytes("clip", "한A🐚"),
        &[0xff, 0xfe, 0x5c, 0xd5, 65, 0, 0x3d, 0xd8, 0x1a, 0xdc]
    );
    assert_eq!(&*clipboard_bytes("wl-copy", "한A🐚"), "한A🐚".as_bytes());
}
