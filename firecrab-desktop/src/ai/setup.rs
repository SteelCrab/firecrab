pub(crate) mod local;
pub(super) mod login;
pub(super) mod models;
mod quota;
pub use login::{Credentials, valid_url};
mod download;
mod pinned;
use super::driver::{string, text};
use super::wire::{Got, Wire, quote, remote_line};
use super::*;
use crate::guest::shell::Shell;
use crate::guest::{Lack, Place};
use crate::words::Words;
pub(crate) use download::Download;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, mpsc::Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

pub struct Install {
    pub program: &'static str,
    pub host: &'static str,
    pub url: &'static str,
    pub terms: &'static str,
    pub size: &'static str,
    pub version: &'static str,
}
pub fn install(provider: Provider) -> Option<Install> {
    match provider.first() {
        Provider::Codex => Some(Install {
            program: view::provider(provider),
            host: "chatgpt.com",
            url: "https://chatgpt.com/codex/install.sh",
            terms: "https://openai.com/policies/terms-of-use/",
            size: "≈200 MB",
            version: versions::CODEX,
        }),
        Provider::Claude => Some(Install {
            program: view::provider(provider),
            host: "claude.ai",
            url: "https://claude.ai/install.sh",
            terms: "https://www.anthropic.com/legal/consumer-terms",
            size: "126–351 MB",
            version: versions::CLAUDE,
        }),
        _ => {
            let p = provider.program();
            let build = p.builds.first()?;
            let host = build.url.strip_prefix("https://")?.split('/').next()?;
            Some(Install {
                program: view::provider(provider),
                host,
                url: build.url,
                terms: p.terms,
                size: p.size,
                version: p.version,
            })
        }
    }
}
/// Signs in as root, whose agents the app runs. Their installers use a folder that a login
/// shell may not search.
pub fn sign_in(shell: &dyn Shell, vm: &Place, line: &str) -> Result<Command, Lack> {
    shell.command(vm, &["sh", "-lc", &sign_in_line(line)], true)
}
pub(crate) fn sign_in_line(line: &str) -> String {
    format!("PATH=\"$HOME/.local/bin:$PATH\"; export PATH; {line}")
}
/// The command that signs in to an agent in a terminal, for the agents that need one.
pub(crate) fn login_line(provider: Provider) -> Option<String> {
    (provider.first() == Provider::Claude).then(|| login::terminal(provider))
}
/// The same in the terminal of this computer.
pub(crate) fn open_sign_in(
    host: &dyn crate::host::Host,
    vm: &Place,
    line: &str,
    words: Words,
) -> Result<(), String> {
    let access = host.guests().access().ok_or(Lack::Elsewhere);
    let command = access
        .and_then(|access| sign_in(access.as_ref(), vm, line))
        .map_err(|lack| lack.message(words))?;
    let args: Vec<_> = command.get_args().map(Into::into).collect();
    crate::terminal::open(
        Path::new(command.get_program()),
        &args,
        command.get_current_dir(),
        &vm.name,
        false,
        words,
    )
}
pub fn login_url(url: &str) -> bool {
    valid_url(Provider::Codex, url)
}
fn packages(id: &str, alpine: &str) -> String {
    let run = r#"case "$firecrab_family" in
        apk) apk add --no-cache curl bash @alpine@ ;;
        apt) apt_run update && apt_run install curl bash $(firecrab_apt_session curl bash) ;;
        dnf) dnf install -y curl bash ;;
        *) exit 1 ;;
    esac"#;
    let job = include_str!("../guest/apps/job.sh")
        .replace("@init@", include_str!("../guest/apps/init.sh"))
        .replace("@ledger@", include_str!("../guest/apps/ledger.awk"))
        .replace("@loading@", "no")
        .replace("@family@", "$firecrab_family")
        .replace("@auto@", "no")
        .replace("@remove@", "no")
        .replace("@dry@", ":")
        .replace("@run@", run)
        .replace("@approved@", "")
        .replace("@add@", "")
        .replace("@stamp@", "")
        .replace("@prepare@", "")
        .replace("@indexes@", "/dev/null")
        .replace("@gone@", "");
    include_str!("setup/packages.sh")
        .replace("@job@", &job)
        .replace("@life@", include_str!("../guest/apps/life.sh"))
        .replace("@id@", id)
        .replace("@alpine@", alpine)
}

pub fn prepare(provider: Provider) -> Option<String> {
    Some(format!("sh -c {}", quote(&install_script(provider)?)))
}

fn install_script(provider: Provider) -> Option<String> {
    if provider.program().engine == Engine::Acp {
        return pinned::install(provider);
    }
    let provider = provider.first();
    let source = install(provider)?;
    let (name, command) = match provider {
        Provider::Codex => (
            "codex",
            format!(
                "CODEX_NON_INTERACTIVE=1 CODEX_RELEASE={} sh codex.sh",
                source.version
            ),
        ),
        Provider::Claude => ("claude", format!("bash claude.sh {}", source.version)),
        _ => return None,
    };
    let id = format!("agent-{}", ChatId::new().ok()?);
    let alpine = if provider == Provider::Claude {
        "libgcc libstdc++ ripgrep"
    } else {
        ""
    };
    let packages = packages(&id, alpine);
    let script = format!(
        r#"set -eu
umask 077
printf '%s\n' '"check"'
space=$(df -Pk "$HOME" | awk 'END {{print $4}}')
memory=$(awk '/^MemAvailable:/ {{print $2}}' /proc/meminfo)
[ "$space" -ge 1572864 ] && [ "$memory" -ge 716800 ] || {{ printf '%s\n' '"resources"'; exit 1; }}
{packages}
work=$(mktemp -d)
trap 'rc=$?; rm -rf -- "$work"; exit "$rc"' EXIT
cd "$work"
printf '%s\n' '"download"'
curl -fsSL --proto '=https' --proto-redir '=https' {} -o {name}.sh
printf '%s\n' '"install"'
{command} >&2
{name} --version >/dev/null"#,
        source.url
    );
    Some(script)
}
fn discover() -> String {
    use std::fmt::Write;
    let mut script = String::from(pinned::PLATFORM);
    script.push_str(r#"
for name in codex claude; do
    path=$(command -v "$name") || continue
    case "$path" in *[!A-Za-z0-9_./-]*) continue;; esac
    version=$("$path" --version 2>/dev/null | head -n 1 | grep -Eo '[0-9]+\.[0-9]+\.[0-9]+' | head -n 1)
    printf '{"program":"%s","path":"%s","version":"%s"}\n' "$name" "$path" "$version"
done
if command -v claude >/dev/null; then
    claude auth status 2>/dev/null | tr -d '\n'
    printf '\n'
fi
"#);
    for p in Provider::ALL {
        let a = p.program();
        if a.engine == Engine::Acp {
            let supported = if a.glibc == 0 {
                "true".into()
            } else {
                let musl = if a.builds.iter().any(|b| b.musl) {
                    " || [ \"$libc\" = musl ]"
                } else {
                    ""
                };
                format!(r#"[ "$minor" -ge {} ]{musl}"#, a.glibc)
            };
            let _ = writeln!(
                script,
                r#"if ! ( {supported} ) || {{ [ "$arch" != aarch64 ] && [ "$arch" != x86_64 ]; }}; then
    printf '%s\n' '{{"program":"{}","unsupported":true}}'
elif [ -x {} ]; then
    printf '%s\n' '{{"program":"{}","version":"{}"}}'
fi"#,
                p.id(),
                account::binary(p),
                p.id(),
                a.version
            );
        }
        let _ = writeln!(
            script,
            r#"for file in "$HOME"/.local/share/firecrab/ai/{}-*/connected; do
    [ -f "$file" ] || continue
    dir=$(dirname "$file")
    n=$(basename "$dir" | cut -d- -f2)
    case "$n" in ''|*[!0-9]*) continue;; esac
    printf '{{"account":"{}-%s"}}\n' "$n"
done"#,
            p.id().to_ascii_lowercase(),
            p.id()
        );
    }
    script.push_str("exit 0");
    format!("timeout 20 sh -c {}", quote(&script))
}

// Closing stdin also cancels outstanding requests in app-server.
fn account(
    host: &dyn Host,
    vm: &str,
    stop: &std::sync::mpsc::Receiver<()>,
    limit: Instant,
) -> Option<Value> {
    if Instant::now() >= limit
        || !matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
    {
        return None;
    }
    let wire = host
        .open(vm, &remote_line("/root", "codex app-server"))
        .and_then(Wire::child)
        .ok()?;
    if !wire.send(&codex::initialize()) {
        return None;
    }
    let mut sent = false;
    while Instant::now() < limit
        && matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
    {
        for got in wire.take(64) {
            match got {
                Got::Line(v) if !sent && v["id"] == 1 => {
                    if !v["result"].is_object()
                        || !wire.send(&json!({"method":"initialized"}))
                        || !wire.send(&json!({"id":2,"method":"account/read","params":{"refreshToken":false}}))
                    {
                        return None;
                    }
                    sent = true;
                }
                Got::Line(v) if sent && v["id"] == 2 => return Some(v),
                Got::Ended { .. } => return None,
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    None
}

fn agents(lines: &[Value]) -> Vec<Agent> {
    let known = SystemTime::now();
    let mut values = vec![];
    let mut accounts = Provider::ALL.to_vec();
    let mut connected = std::collections::HashSet::new();
    for value in lines {
        if let Some(p) = string(&value["account"]).and_then(|s| Provider::try_from(s).ok())
            && p.own()
            && connected.insert(p)
            && p.number() > 1
        {
            accounts.push(p);
        }
    }
    for provider in accounts {
        let name = if provider.program().engine == Engine::Acp {
            provider.id()
        } else {
            provider.program().name
        };
        let Some(program) = lines.iter().find(|v| v["program"] == name) else {
            values.push(Agent {
                known,
                provider,
                path: None,
                state: Availability::Missing,
                email: None,
            });
            continue;
        };
        let version = text(&program["version"]);
        let mut email = None;
        let state = if program["unsupported"] == true {
            Availability::Unsupported
        } else if !versions::supported(provider, &version) {
            Availability::Old
        } else if provider.own() {
            if connected.contains(&provider) {
                Availability::Ready(version)
            } else {
                Availability::NoLogin
            }
        } else if provider == Provider::Codex {
            let reply = lines.iter().find(|v| v["id"] == 2).map(|v| &v["result"]);
            match reply.and_then(|v| v.get("account")) {
                Some(Value::Object(account)) => {
                    email = account.get("email").and_then(string);
                    Availability::Ready(version)
                }
                Some(Value::Null) if reply.is_some_and(|v| v["requiresOpenaiAuth"] == true) => {
                    Availability::NoLogin
                }
                _ => Availability::Unchecked,
            }
        } else if provider == Provider::Claude {
            match lines.iter().find_map(|v| v["loggedIn"].as_bool()) {
                Some(true) => Availability::Ready(version),
                Some(false) => Availability::NoLogin,
                None => Availability::Unchecked,
            }
        } else {
            Availability::Ready(version)
        };
        values.push(Agent {
            known,
            provider,
            path: string(&program["path"]),
            state,
            email,
        });
    }
    values.sort_by_key(|a| {
        (
            Provider::ALL.iter().position(|p| *p == a.provider.first()),
            a.provider.number(),
        )
    });
    values
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Task {
    Discover,
    Models(Provider),
    Prepare(Provider),
    Login(Provider),
    Logout(Provider),
}
pub(super) struct Running {
    _cancel: Sender<()>,
    pub(super) input: Option<std::sync::mpsc::SyncSender<String>>,
    thread: thread::JoinHandle<()>,
}
impl Running {
    pub fn finished(&self) -> bool {
        self.thread.is_finished()
    }
}
pub(super) fn spawn(host: Arc<dyn Host>, vm: String, task: Task, tx: Sender<Msg>) -> Running {
    let (stop, check) = std::sync::mpsc::channel();
    let thread = thread::spawn(move || {
        if let Err(error) = run(host.as_ref(), &vm, task, &tx, &check) {
            let message = mask(&error);
            let msg = match task {
                Task::Login(provider) => Msg::Notice(Box::new(News::LoginFailed {
                    vm,
                    provider,
                    reason: message,
                })),
                Task::Models(p) => Msg::Fault {
                    vm,
                    provider: Some(p),
                    message,
                },
                Task::Discover => Msg::Fault {
                    vm,
                    provider: None,
                    message,
                },
                _ => Msg::Notice(Box::new(if message.is_empty() {
                    News::Problem("ai.offline")
                } else {
                    News::Program(message)
                })),
            };
            let _ = tx.send(msg);
        }
    });
    Running {
        _cancel: stop,
        input: None,
        thread,
    }
}
struct PreparationClock {
    start: Instant,
    waiting: bool,
}

impl PreparationClock {
    fn new(start: Instant) -> Self {
        Self {
            start,
            waiting: false,
        }
    }
    fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.start) >= Duration::from_secs(900)
    }
    fn waiting(&mut self, waiting: bool, now: Instant) {
        if self.waiting != waiting {
            self.start = now;
            self.waiting = waiting;
        }
    }
}

fn preparation(
    wire: Wire,
    vm: &str,
    provider: Provider,
    tx: &Sender<Msg>,
    stop: &std::sync::mpsc::Receiver<()>,
) -> Result<(), String> {
    let mut clock = PreparationClock::new(Instant::now());
    let mut current: Option<Step> = None;
    let mut rate = crate::download::Rate::default();
    let publish = |step| {
        let _ = tx.send(Msg::Notice(Box::new(News::Prepared {
            vm: vm.into(),
            provider,
            step,
        })));
    };
    let mut report = |next: Option<Step>, state| {
        if let Some(ref next) = next
            && next.download.is_some()
        {
            if let Some(step) = current.as_mut().filter(|s| s.id == next.id) {
                step.download = next.download.clone();
                publish(step.clone());
            }
            return;
        }
        if let Some(mut step) = current.take() {
            step.state = state;
            step.took = SystemTime::now().duration_since(step.at).ok();
            publish(step);
        }
        if let Some(mut step) = next {
            step.at = SystemTime::now();
            current = Some(step.clone());
            publish(step);
        }
    };
    // The shared job owns its transaction. Cancel only at the two boundaries.
    let stopped = || !matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    let mut packages = false;
    let mut cancelled = false;
    while !clock.expired(Instant::now()) {
        cancelled |= stopped();
        if cancelled && !packages {
            report(None, StepState::Unknown);
            return Ok(());
        }
        for got in wire.take(64) {
            match got {
                Got::Line(v) if v == "waiting" => {
                    packages = false;
                    if !clock.waiting {
                        clock.waiting(true, Instant::now());
                        report(
                            Some(Step::new("check", What::Setup(SetupPhase::Waiting))),
                            StepState::Done,
                        );
                    }
                }
                Got::Line(v) if v == "wait-expired" => {
                    report(None, StepState::Failed);
                    return Ok(());
                }
                Got::Line(v) if v == "packages" || v == "packages-done" => {
                    if cancelled || stopped() {
                        report(None, StepState::Unknown);
                        return Ok(());
                    }
                    if clock.waiting {
                        clock.waiting(false, Instant::now());
                        report(
                            Some(Step::new("check", What::Setup(SetupPhase::Check))),
                            StepState::Done,
                        );
                    }
                    packages = v == "packages";
                    let decision = if packages { "start" } else { "continue" };
                    if !wire.send(&json!(decision)) {
                        report(None, StepState::Failed);
                        return Err(String::new());
                    }
                }
                Got::Line(v) if v.get("downloaded").is_some() => {
                    if let Some(step) = download::sample(&v, &mut rate, clock.start.elapsed()) {
                        report(Some(step), StepState::Running);
                    }
                }
                Got::Line(v) if v == "resources" => {
                    report(None, StepState::Failed);
                    let _ = tx.send(Msg::Notice(Box::new(News::Problem("ai.resources"))));
                    return Ok(());
                }
                Got::Line(v) if matches!(v.as_str(), Some("check" | "download" | "install")) => {
                    let phase = match v.as_str() {
                        Some("check") => SetupPhase::Check,
                        Some("download") => SetupPhase::Download,
                        _ => SetupPhase::Install,
                    };
                    let step = Step::new(text(&v), What::Setup(phase));
                    report(Some(step), StepState::Done);
                }
                Got::Ended { code: Some(0), .. } => {
                    report(None, StepState::Done);
                    return Ok(());
                }
                Got::Ended { why, .. } => {
                    report(None, StepState::Failed);
                    return if clock.waiting { Ok(()) } else { Err(why) };
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    report(None, StepState::Failed);
    if !clock.waiting {
        let _ = tx.send(Msg::Notice(Box::new(News::Problem("ai.install.timeout"))));
    }
    Ok(())
}

fn run(
    host: &dyn Host,
    vm: &str,
    task: Task,
    tx: &Sender<Msg>,
    stop: &std::sync::mpsc::Receiver<()>,
) -> Result<(), String> {
    let program = match task {
        Task::Discover => discover(),
        Task::Logout(p) => account::logout(p),
        Task::Prepare(p) => prepare(p).ok_or_else(String::new)?,
        Task::Models(p) if p.program().engine == Engine::Acp => {
            models::read(host, vm, p, tx, stop, None)?;
            if matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                quota::read(host, vm, p, tx, stop);
            }
            return Ok(());
        }
        Task::Models(p) if p.first() == Provider::Claude => account::command(
            p,
            &claude::program(
                &claude::uuid().map_err(|_| String::new())?,
                false,
                None,
                None,
            ),
        ),
        Task::Login(p) | Task::Models(p) => account::command(p, "codex app-server"),
    };
    let line = remote_line("/root", &program);
    // Both SSH connections, the version probes and the account reply share one deadline.
    let discovery_start = Instant::now();
    let wire = host
        .open(vm, &line)
        .and_then(Wire::child)
        .map_err(|e| e.to_string())?;
    match task {
        Task::Prepare(provider) => {
            return preparation(wire, vm, provider, tx, stop);
        }
        Task::Login(_) | Task::Models(_) if !matches!(task,Task::Models(p) if p.first()==Provider::Claude) =>
        {
            wire.send(&codex::initialize());
        }
        Task::Models(p) if p.first() == Provider::Claude => {
            wire.send(&claude::initialize());
        }
        _ => {}
    }
    let start = Instant::now();
    let mut rows = vec![];
    let mut models = vec![];
    let mut login = None;
    let limit = match task {
        Task::Discover => discovery_start + Duration::from_secs(30),
        Task::Models(_) | Task::Logout(_) => start + Duration::from_secs(30),
        Task::Login(_) => start + Duration::from_secs(600),
        Task::Prepare(_) => unreachable!(),
    };
    while Instant::now() < limit {
        if !matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            return Ok(());
        }
        for got in wire.take(64) {
            match got {
                Got::Line(v) => match task {
                    Task::Discover
                        if v["program"].is_string()
                            || v["loggedIn"].is_boolean()
                            || v["account"].is_string() =>
                    {
                        rows.push(v)
                    }
                    Task::Discover => {}
                    Task::Models(p) if p.first() == Provider::Claude => {
                        if v["response"]["request_id"] == "init" {
                            if v["response"]["subtype"] != "success" {
                                return Err(text(&v["response"]["error"]));
                            }
                            let models = claude::models(&v["response"]["response"]);
                            let _ = tx.send(Msg::Models {
                                vm: vm.into(),
                                provider: p,
                                models,
                            });
                            return Ok(());
                        }
                    }
                    Task::Prepare(_) | Task::Logout(_) => {}
                    Task::Login(provider) | Task::Models(provider) => {
                        if v["error"].is_object() {
                            if matches!(task, Task::Login(_)) {
                                let _ = tx.send(Msg::Notice(Box::new(News::Problem(
                                    "ai.login.terminal",
                                ))));
                            }
                            return Err(text(&v["error"]["message"]));
                        }
                        if v["id"] == 1 {
                            wire.send(&json!({"method":"initialized"}));
                            wire.send(&if matches!(task,Task::Login(_)){json!({"id":2,"method":"account/login/start","params":{"type":"chatgptDeviceCode"}})}else{json!({"id":2,"method":"model/list","params":{"includeHidden":false}})});
                        }
                        if v["id"] == 2 {
                            let result = &v["result"];
                            if matches!(task, Task::Login(_)) {
                                let url = text(&result["verificationUrl"]);
                                if !login_url(&url) {
                                    return Err(String::new());
                                }
                                login = string(&result["loginId"]);
                                let code = string(&result["userCode"]);
                                tx.send(Msg::Notice(Box::new(News::Login {
                                    vm: vm.into(),
                                    provider,
                                    url,
                                    code,
                                })))
                                .map_err(|_| String::new())?;
                            } else {
                                models.extend(codex::models(result));
                                if let Some(cursor) = string(&result["nextCursor"]) {
                                    wire.send(&json!({"id":2,"method":"model/list","params":{"cursor":cursor,"includeHidden":false}}));
                                } else {
                                    let _ = tx.send(Msg::Models {
                                        vm: vm.into(),
                                        provider,
                                        models,
                                    });
                                    return Ok(());
                                }
                            }
                        }
                        if v["method"] == "account/login/completed"
                            && login.is_some()
                            && string(&v["params"]["loginId"]) == login
                        {
                            if v["params"]["success"] != true {
                                return Err(text(&v["params"]["error"]));
                            }
                            if provider.own() {
                                let mark = format!(
                                    "sh -c {}",
                                    quote(&format!(
                                        r#"{}echo codex > "$base/connected""#,
                                        account::prefix(provider)
                                    ))
                                );
                                let mut remote = host
                                    .open(vm, &remote_line("/root", &mark))
                                    .map_err(|_| String::new())?;
                                if !remote.wait().is_ok_and(|status| status.success()) {
                                    return Err(String::new());
                                }
                            }
                            let _ = tx.send(Msg::Notice(Box::new(News::LoggedIn {
                                vm: vm.into(),
                                provider,
                            })));
                            return Ok(());
                        }
                    }
                },
                Got::Ended { code: Some(0), .. } if let Task::Logout(provider) = task => {
                    if provider.first() == Provider::Local {
                        host.save_endpoint(vm, provider, None);
                    }
                    let _ = tx.send(Msg::Recheck(vm.into(), provider));
                    return Ok(());
                }
                Got::Ended { code: Some(0), .. } if matches!(task, Task::Discover) => {
                    if rows.iter().any(|v| {
                        v["program"] == "codex"
                            && versions::supported(Provider::Codex, &text(&v["version"]))
                    }) {
                        rows.extend(account(host, vm, stop, limit));
                    }
                    if !matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                        return Ok(());
                    }
                    let _ = tx.send(Msg::Agents {
                        vm: vm.into(),
                        agents: agents(&rows),
                    });
                    return Ok(());
                }
                Got::Ended { why, .. } => return Err(why),
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    if matches!(task, Task::Login(_)) {
        return Err("ai.login.timeout".into());
    }
    Err(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_for_another_job_does_not_use_the_installation_time() {
        let start = Instant::now();
        let mut clock = PreparationClock::new(start);
        clock.waiting(true, start);
        let install = start + Duration::from_secs(720);
        assert!(!clock.expired(install));
        clock.waiting(false, install);
        assert!(!clock.expired(install + Duration::from_secs(899)));
        assert!(clock.expired(install + Duration::from_secs(900)));
    }

    #[test]
    fn an_unreadable_account_answer_does_not_mean_sign_in_is_required() {
        for bad in [
            Value::Null,
            json!({"id":2,"result":{"requiresOpenaiAuth":true}}),
            json!({"id":1,"result":{"account":null,"requiresOpenaiAuth":true}}),
            json!({"id":2,"result":{"account":null,"requiresOpenaiAuth":false}}),
            json!({"loggedIn":"bad"}),
        ] {
            let rows = agents(&[
                json!({"program":"codex","version":versions::CODEX}),
                json!({"program":"claude","version":versions::CLAUDE}),
                bad,
            ]);
            for agent in &rows[..2] {
                assert_eq!(
                    view::agent(agent, crate::words::Words::EN).0,
                    "Could not check"
                );
            }
        }
    }

    #[test]
    fn install_facts_separate_the_host_from_the_full_download_address() {
        for (provider, program, host) in [
            (Provider::Codex, "Codex", "chatgpt.com"),
            (Provider::Claude, "Claude", "claude.ai"),
        ] {
            let info = install(provider).unwrap();
            assert_eq!(info.program, program);
            assert_eq!(info.host, host);
            assert!(info.url.starts_with(&format!("https://{host}/")));
            assert!(info.terms.starts_with("https://"));
        }
        assert_eq!(install(Provider::Codex).unwrap().size, "≈200 MB");
    }

    #[test]
    fn one_probe_distinguishes_missing_old_and_unsigned_programs() {
        let lines = [
            json!({"program":"codex","path":"/bin/codex","version":"0.180.0"}),
            json!({"program":"claude","path":"/bin/claude","version":"2.1.357"}),
            json!({"loggedIn":false}),
            json!({"id":2,"result":{"account":null,"requiresOpenaiAuth":true}}),
        ];
        let found = agents(&lines);
        assert!(matches!(found[0].state, Availability::NoLogin));
        assert!(matches!(found[1].state, Availability::Old));
        assert!(matches!(found[2].state, Availability::Missing));
        let online = agents(&[
            lines[0].clone(),
            json!({"id":2,"result":{"account":{"type":"chatgpt","email":"me@example.com"}}}),
        ]);
        assert!(matches!(online[0].state, Availability::Ready(_)));
        assert!(!format!("{online:?}").contains('@'));
    }

    /// The installer of Claude does not add its folder to the search path of a login shell.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_finds_the_program_that_the_installer_put_in_the_home_folder() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("fc-agent");
        std::fs::write(&program, "#!/bin/sh\necho \"$*\"\n").unwrap();
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        let shell = crate::guest::shell::Local::new(home.path());
        let vm = Place {
            on: true,
            ..Place::default()
        };
        let output = sign_in(&shell, &vm, "fc-agent auth login")
            .unwrap()
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"auth login\n", "{output:?}");
    }

    #[cfg(unix)]
    #[test]
    fn the_shell_can_parse_every_remote_script_without_running_it() {
        for provider in Provider::ALL {
            assert!(
                Command::new("/bin/sh")
                    .args(["-n", "-c", &install_script(provider).unwrap()])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        for program in [
            discover(),
            prepare(Provider::Codex).unwrap(),
            prepare(Provider::Claude).unwrap(),
            codex::program(Rights::default()),
            claude::program("session", true, Some("a'b"), None),
        ] {
            let line = remote_line("- $HOME '한글\n", &program);
            assert!(
                Command::new("/bin/sh")
                    .args(["-n", "-c", &line])
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}
