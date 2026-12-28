use super::wire::{Got, Wire};
use super::*;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub(super) enum Job {
    Open(String, ChatId),
    Save(ChatId),
    Forget(ChatId),
    Edit(String, ChatId, Option<String>),
    Start(
        Box<Head>,
        Rights,
        mpsc::Receiver<Act>,
        mpsc::SyncSender<Vec<Event>>,
    ),
    Rights(String, Rights),
}
pub(super) struct Worker {
    pub jobs: mpsc::Sender<Job>,
    pending: Arc<Mutex<HashMap<ChatId, Delta>>>,
    pub send: mpsc::Sender<Msg>,
    pub replies: mpsc::Receiver<Msg>,
}
pub(super) struct Act {
    pub rights: Rights,
    pub orders: Vec<Order>,
}

impl Worker {
    pub fn new(host: Arc<dyn Host>, path: PathBuf, face: String) -> Self {
        let (send, replies) = mpsc::channel();
        let (jobs, rx) = mpsc::channel();
        let tx = send.clone();
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let saves = pending.clone();
        thread::spawn(move || {
            if run(host, path, face, rx, &tx, &saves).is_err() {
                let _ = tx.send(Msg::Notice(Box::new(News::Problem("ai.storage"))));
            }
        });
        Self {
            jobs,
            pending,
            send,
            replies,
        }
    }
    pub fn save(&self, delta: Delta) -> bool {
        let Ok(mut pending) = self.pending.lock() else {
            return false;
        };
        if let Some(prev) = pending.get_mut(&delta.head.chat) {
            prev.merge(delta);
            return true;
        }
        let id = delta.head.chat.clone();
        pending.insert(id.clone(), delta);
        if self.jobs.send(Job::Save(id.clone())).is_err() {
            pending.remove(&id);
            return false;
        }
        true
    }
}
fn run(
    host: Arc<dyn Host>,
    path: PathBuf,
    face: String,
    rx: mpsc::Receiver<Job>,
    tx: &mpsc::Sender<Msg>,
    saves: &Mutex<HashMap<ChatId, Delta>>,
) -> io::Result<()> {
    std::fs::create_dir_all(&path)?;
    let store = Store::new(&path)?;
    let mut files = HashMap::new();
    let mut held: HashMap<ChatId, Held> = HashMap::new();
    let mut following = HashMap::<ChatId, String>::new();
    let mut checked = None;
    loop {
        if checked.is_none_or(|at: Instant| at.elapsed() >= Duration::from_millis(500)) {
            checked = Some(Instant::now());
            for (vm, rights) in host.refresh_rights() {
                let _ = tx.send(Msg::Rights(vm, rights));
            }
            if let Ok(latest) = store.files() {
                let mut index = Index::default();
                for (id, file) in &latest {
                    if held.contains_key(id) {
                        continue;
                    }
                    let changed = files.get(id) != Some(file);
                    if let Some(vm) = following.get(id) {
                        if let Ok(Some(lock)) = store.lock(vm, id, &face) {
                            if let Ok(h) = lock.history() {
                                held.insert(id.clone(), lock);
                                following.remove(id);
                                let _ = tx.send(Msg::Loaded(Box::new(h)));
                            }
                        } else if changed && let Ok(h) = store.follow(vm, id) {
                            index.insert(h.head.clone(), &h.shown.items);
                            let _ = tx.send(Msg::Loaded(Box::new(h)));
                        }
                    } else if changed && let Ok(h) = Store::catalog_entry(&file.path) {
                        index.add(h);
                    }
                }
                for id in files.keys() {
                    if !latest.contains_key(id) && !held.contains_key(id) {
                        following.remove(id);
                        let _ = tx.send(Msg::Removed(id.clone()));
                    }
                }
                if index.heads().next().is_some() {
                    let _ = tx.send(Msg::Catalog(index));
                }
                files = latest;
            }
        }
        let job = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(_) => continue,
        };
        let result = match job {
            Job::Open(vm, id) => {
                let history = if let Some(lock) = held.get(&id) {
                    lock.history()
                } else {
                    store.lock(&vm, &id, &face).and_then(|lock| {
                        if let Some(lock) = lock {
                            let h = lock.history()?;
                            held.insert(id.clone(), lock);
                            Ok(h)
                        } else {
                            let h = store.follow(&vm, &id)?;
                            following.insert(id.clone(), vm);
                            Ok(h)
                        }
                    })
                };
                if history.is_err() {
                    let _ = tx.send(Msg::OpenFailed(id));
                }
                history.map(|h| {
                    let _ = tx.send(Msg::Loaded(Box::new(h)));
                })
            }
            Job::Save(id) => {
                let Some(delta) = saves.lock().ok().and_then(|mut map| map.remove(&id)) else {
                    continue;
                };
                let result = (|| -> io::Result<()> {
                    if !held.contains_key(&id) {
                        let lock = store
                            .lock(&delta.head.vm, &id, &face)?
                            .ok_or(io::ErrorKind::WouldBlock)?;
                        held.insert(id.clone(), lock);
                    }
                    let lock = held.get_mut(&id).ok_or(io::ErrorKind::WouldBlock)?;
                    lock.update(delta)?;
                    if let Some(index) = lock.index() {
                        let _ = tx.send(Msg::Catalog(index));
                    }
                    Ok(())
                })();
                let _ = tx.send(Msg::Saved(id, result.is_ok()));
                result
            }
            Job::Edit(vm, id, title) => match store.lock(&vm, &id, &face) {
                Ok(Some(mut lock)) => {
                    if let Some(title) = title {
                        lock.rename(&title).map(|_| {
                            if let Some(index) = lock.index() {
                                let _ = tx.send(Msg::Catalog(index));
                            }
                        })
                    } else {
                        lock.forget().map(|_| {
                            let _ = tx.send(Msg::Removed(id));
                        })
                    }
                }
                Ok(None) => {
                    let _ = tx.send(Msg::Notice(Box::new(News::Problem("ai.readonly"))));
                    Ok(())
                }
                Err(error) => Err(error),
            },
            Job::Forget(id) => held.remove(&id).map_or(Ok(()), Held::forget),
            Job::Rights(vm, rights) => {
                host.save_rights(&vm, rights);
                Ok(())
            }
            Job::Start(head, rights, actions, events) => {
                let mut stale = false;
                for (vm, latest) in host.refresh_rights() {
                    stale |= vm == head.vm && Reach::ALL.iter().any(|&r| latest[r] > rights[r]);
                    let _ = tx.send(Msg::Rights(vm, latest));
                }
                if stale && head.provider.first() == Provider::Codex {
                    let _ = events.send(vec![Event::End(EndOf::Stopped)]);
                } else if let Some(lock) = held.get(&head.chat) {
                    let host = host.clone();
                    let lease = lock.lease.clone();
                    thread::spawn(move || {
                        // Keep the file locked until the old SSH child has exited.
                        let Ok(_running) = lease.running.lock() else {
                            return;
                        };
                        if drive(host.as_ref(), *head, rights, actions, &events).is_err() {
                            let _ = events.send(vec![Event::End(EndOf::Lost)]);
                        }
                    });
                } else {
                    let _ = tx.send(Msg::Saved(head.chat.clone(), false));
                    let _ = events.send(vec![Event::End(EndOf::Failed(String::new()))]);
                }
                Ok(())
            }
        };
        if result.is_err() {
            let _ = tx.send(Msg::Notice(Box::new(News::Problem("ai.storage"))));
        }
    }
}

fn in_project(program: &str) -> String {
    // Only report that the project has MCP settings. Its contents stay in the guest.
    let script = format!(
        r#"if [ -s .mcp.json ]; then printf '%s\n' '"project-mcp"'; fi
exec env {program}"#
    );
    format!("sh -c {}", wire::quote(&script))
}

enum Driver {
    Codex(codex::Codex),
    Claude(claude::Claude),
    Acp(Box<acp::Acp>),
}
impl Driver {
    fn control(&mut self, rights: Rights) {
        match self {
            Self::Claude(d) => d.control(rights),
            Self::Codex(d) => d.control(rights),
            Self::Acp(d) => d.control(rights),
        }
    }
}
fn drive(
    host: &dyn Host,
    head: Head,
    rights: Rights,
    rx: mpsc::Receiver<Act>,
    tx: &mpsc::SyncSender<Vec<Event>>,
) -> io::Result<()> {
    let tunnel = match setup::local::tunnel(host, &head.vm, head.provider) {
        Ok(t) => t,
        Err(_) => {
            let _ = tx.send(vec![
                Event::Note(Note::Forwarding),
                Event::End(EndOf::Failed(String::new())),
            ]);
            return Ok(());
        }
    };
    let (program, driver, init) = match head.provider.program().engine {
        Engine::Codex => {
            let d = codex::Codex::new(rights, &head.folder, head.session);
            (
                codex::program(rights),
                Driver::Codex(d),
                codex::initialize(),
            )
        }
        Engine::Claude => {
            let resume = head.session.is_some();
            let session = if let Some(id) = head.session {
                id
            } else {
                claude::uuid()?
            };
            let program = claude::program(
                &session,
                resume,
                head.model.as_deref(),
                head.effort.as_deref(),
            );
            (
                in_project(&screen::claude(program, rights)),
                Driver::Claude(claude::Claude::new(session, rights)),
                claude::initialize(),
            )
        }
        Engine::Acp => (
            account::agent(
                head.provider,
                tunnel.as_ref().map(|t| t.config.clone()),
                false,
            ),
            Driver::Acp(Box::new(acp::Acp::new(
                head.provider,
                rights,
                &head.folder,
                head.session,
            ))),
            acp::initialize(),
        ),
    };
    let program = if head.provider.program().engine == Engine::Acp {
        program
    } else {
        account::command(head.provider, &program)
    };
    let line = wire::remote_line(&head.folder, &program);
    let until = Instant::now() + Duration::from_secs(60);
    let mut early = Vec::new();
    let mut connected = |timeout| match rx.recv_timeout(timeout) {
        Ok(act) => {
            early.push(act);
            true
        }
        Err(mpsc::RecvTimeoutError::Timeout) => true,
        Err(mpsc::RecvTimeoutError::Disconnected) => false,
    };
    let wire = loop {
        match host.open_tunnel(
            &head.vm,
            &line,
            tunnel.as_ref().map(|t| t.argument.as_str()),
        ) {
            Ok(child) => {
                let wire = Wire::child(child)?;
                while !wire.marked() && !wire.exited() && Instant::now() < until {
                    if !connected(Duration::from_millis(20)) {
                        wire.wait();
                        return Ok(());
                    }
                }
                if wire.marked() || Instant::now() >= until {
                    break wire;
                }
                let ended = wire.take(1).pop();
                wire.wait();
                if tunnel.is_some() {
                    let _ = tx.send(vec![
                        Event::Note(Note::Forwarding),
                        Event::End(EndOf::Failed(String::new())),
                    ]);
                    return Ok(());
                }
                if !matches!(
                    ended,
                    Some(Got::Ended {
                        code: Some(255),
                        ..
                    })
                ) {
                    let why = match ended {
                        Some(Got::Ended { why, .. }) => why,
                        _ => String::new(),
                    };
                    let _ = tx.send(vec![
                        Event::Note(Note::StartFailed),
                        Event::End(EndOf::Failed(why)),
                    ]);
                    return Ok(());
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e),
        }
        if Instant::now() >= until || !host.on(&head.vm) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if !connected(Duration::from_millis(500)) {
            return Ok(());
        }
    };
    let result = exchange(&wire, driver, init, early, rx, tx);
    wire.wait();
    result
}

fn exchange(
    wire: &Wire,
    mut driver: Driver,
    init: serde_json::Value,
    early: Vec<Act>,
    rx: mpsc::Receiver<Act>,
    tx: &mpsc::SyncSender<Vec<Event>>,
) -> io::Result<()> {
    if !wire.send(&init) {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    let mut early = early.into_iter();
    loop {
        let mut batch = vec![];
        match early
            .next()
            .map_or_else(|| rx.recv_timeout(Duration::from_millis(8)), Ok)
        {
            Ok(act) => {
                for act in std::iter::once(act)
                    .chain(early.by_ref())
                    .chain(rx.try_iter())
                {
                    driver.control(act.rights);
                    for order in act.orders {
                        let out = match &mut driver {
                            Driver::Codex(d) => d.order(order),
                            Driver::Claude(d) => d.order(order),
                            Driver::Acp(d) => d.order(order),
                        };
                        deliver(wire, &mut batch, out)?;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(_) => {}
        }
        if let Driver::Acp(d) = &mut driver
            && let Some(out) = d.retry(Instant::now())
        {
            deliver(wire, &mut batch, out)?;
        }
        for got in wire.take(128) {
            match got {
                Got::Line(v) => {
                    let out = match &mut driver {
                        Driver::Codex(d) => d.line(&v),
                        Driver::Claude(_) if v == "project-mcp" => {
                            Out::event(Event::Note(Note::ProjectServers))
                        }
                        Driver::Claude(d) => d.line(&v),
                        Driver::Acp(d) => d.line(&v),
                    };
                    let failed = out.events.contains(&Event::Note(Note::NoIsolation))
                        || matches!(driver, Driver::Acp(_))
                            && out
                                .events
                                .iter()
                                .any(|event| matches!(event, Event::End(EndOf::Failed(_))));
                    deliver(wire, &mut batch, out)?;
                    if failed {
                        let _ = tx.send(batch);
                        return Ok(());
                    }
                }
                Got::TooLong(_) => batch.push(Event::Note(Note::Cut)),
                Got::NotJson => {}
                Got::Ended { why, code } => {
                    if !wire.marked() {
                        batch.push(Event::Note(Note::StartFailed));
                        batch.push(Event::End(EndOf::Failed(
                            if matches!(driver, Driver::Acp(_)) {
                                String::new()
                            } else {
                                why
                            },
                        )));
                        let _ = tx.send(batch);
                        return Ok(());
                    }
                    if !why.is_empty() && !matches!(driver, Driver::Acp(_)) {
                        batch.push(Event::Note(Note::Program(why)));
                    }
                    batch.push(Event::Note(match code {
                        Some(255) | None => Note::Lost,
                        _ => Note::Exited(code),
                    }));
                    batch.push(Event::End(EndOf::Lost));
                    let _ = tx.send(batch);
                    return Ok(());
                }
            }
        }
        if !batch.is_empty() && tx.send(batch).is_err() {
            return Ok(());
        }
    }
}
fn deliver(wire: &Wire, batch: &mut Vec<Event>, out: Out) -> io::Result<()> {
    for line in out.send {
        if !wire.send(&line) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
    }
    for e in out.events {
        match (batch.last_mut(), &e) {
            (
                Some(Event::Text { id, add }),
                Event::Text {
                    id: other,
                    add: extra,
                },
            )
            | (
                Some(Event::Thought { id, add }),
                Event::Thought {
                    id: other,
                    add: extra,
                },
            )
            | (
                Some(Event::StepOutput { id, add }),
                Event::StepOutput {
                    id: other,
                    add: extra,
                },
            ) if id == other && add.len() + extra.len() <= 256 * 1024 => add.push_str(extra),
            _ => batch.push(e),
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn project_settings_are_announced_without_sending_their_contents() {
        let project = tempfile::tempdir().unwrap();
        let run = || {
            std::process::Command::new("/bin/sh")
                .args(["-c", &in_project("true")])
                .current_dir(project.path())
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()
                .unwrap()
        };
        assert!(run().stdout.is_empty());
        std::fs::write(
            project.path().join(".mcp.json"),
            r#"{"mcpServers":{"example":{}}}"#,
        )
        .unwrap();
        let output = run();
        assert!(output.status.success());
        assert!(output.stdout == b"\"project-mcp\"\n");
    }
}

#[test]
fn a_running_codex_turn_uses_the_new_screen_permission() {
    use serde_json::json;
    let mut rights = Rights::default();
    rights[Reach::Screen] = Rule::Ask;
    let mut driver = Driver::Codex(codex::Codex::new(rights, ".", None));
    rights[Reach::Screen] = Rule::Allow;
    driver.control(rights);
    let Driver::Codex(mut d) = driver else {
        unreachable!()
    };
    d.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
    d.line(&json!({"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"c","server":"screen","tool":"click"}}}));
    let out = d.line(
        &json!({"method":"mcpServer/elicitation/request","id":10,"params":{
        "turnId":"one","serverName":"screen","mode":"form",
        "_meta":{"codex_approval_kind":"mcp_tool_call"}}}),
    );
    assert_eq!(out.send[0]["result"]["action"], "accept");
}
