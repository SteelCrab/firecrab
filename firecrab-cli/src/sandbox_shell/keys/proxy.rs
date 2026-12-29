//! The user's SSH client owns the session. Only setup uses the operator's SSH key.
use super::super::{Context, Service, account, choose, sandboxes, start::Wait};
use super::*;
use crate::api_client::ApiClient;
use crate::micromanager::guest_ssh::{Target, quote};
use firecrab_api_types::{ShellAccessVm, VmState};
use std::fs;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) const SERVICE: Error = Error(
    "service",
    "Could not reach this computer's Firecrab service.",
);
const MISSING: Error = Error(
    "missing",
    "Use the name or id of a sandbox on this computer.",
);
pub(super) const OFF: Error = Error("off", "Turn on the sandbox and try again.");
pub(super) const CONNECT: Error = Error(
    "connect",
    "Could not connect to the sandbox. Check it with firecrab shell.",
);
pub(super) const ACCOUNT: Error = Error(
    "account",
    "Could not prepare the account. Open the sandbox with firecrab shell and try again.",
);

pub(super) fn base() -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        use crate::micromanager::local;
        local::api_base(&local::home().map_err(|_| SERVICE)?).map_err(|_| SERVICE)
    }
    #[cfg(not(target_os = "macos"))]
    crate::api_client::default_api_base().map_err(|_| SERVICE)
}

pub(super) fn context(until: Option<Instant>) -> Result<Context> {
    let api = base()?;
    if !crate::api_client::is_loopback(&api) {
        return Err(SERVICE);
    }
    #[cfg(any(target_os = "macos", windows))]
    let home = crate::micromanager::managed_directory().map_err(|_| SERVICE)?;
    #[cfg(target_os = "linux")]
    let home = std::env::temp_dir();
    #[cfg(any(target_os = "macos", windows))]
    let controller_id =
        local::read_json::<String>(&home.join("runtime/resource-controller-id.json"))?;
    #[cfg(target_os = "linux")]
    let controller_id = String::new();
    let mut client = ApiClient::try_new(api.clone()).map_err(|_| SERVICE)?;
    if let Some(until) = until {
        client.limit_reads(until);
    }
    let context = Context {
        api: Service {
            client,
            pause: Duration::from_millis(250),
            patience: Duration::ZERO,
        },
        home,
        plain_api: Some(api),
        controller_id,
        memory_mib: None,
        mac_user: Some(wanted()),
        ask: Box::new(|_, _| Ok(false)),
        pick: Box::new(|_| Err(super::super::Failure(MISSING.1.into()))),
        say: Box::new(super::super::show),
        poll: Duration::from_millis(500),
        limit: if until.is_some() {
            Duration::ZERO
        } else {
            Duration::from_secs(600)
        },
        notice: Duration::from_secs(30),
        install: account::CREATE_LIMIT,
        #[cfg(test)]
        ssh: None,
    };
    #[cfg(any(target_os = "macos", windows))]
    super::super::check_service(&context).map_err(|_| SERVICE)?;
    Ok(context)
}

pub(super) fn list(context: &Context) -> Result<Vec<ShellAccessVm>> {
    let mut vms = sandboxes(context).map_err(|_| SERVICE)?;
    vms.retain(|v| v.owner.is_none() && choose::valid_vm_name(&v.name));
    Ok(vms)
}

pub(super) fn find<'a>(vms: &'a [ShellAccessVm], name: &str) -> Result<&'a ShellAccessVm> {
    if let Ok(id) = Uuid::parse_str(name)
        && let Some(vm) = vms.iter().find(|v| v.id == id)
    {
        return vm.owner.is_none().then_some(vm).ok_or(MISSING);
    }
    let mut matches = vms
        .iter()
        .filter(|v| v.owner.is_none() && v.name.eq_ignore_ascii_case(name));
    let vm = matches.next().ok_or(MISSING)?;
    if matches.next().is_some() {
        return Err(Error(
            "ambiguous",
            "Several sandboxes have this name. Use the sandbox id.",
        ));
    }
    Ok(vm)
}

pub(super) fn host(input: &str) -> Result<String> {
    input
        .to_ascii_lowercase()
        .strip_suffix(".firecrab")
        .filter(|s| choose::valid_vm_name(s))
        .map(str::to_owned)
        .ok_or(MISSING)
}

pub(super) fn pin(files: &Files, name: &str, key: &str) -> Result<()> {
    if !choose::valid_vm_name(name)
        || !key.starts_with("ssh-ed25519 ")
        || local::inspect(key).is_err()
    {
        return Err(CONNECT);
    }
    let path = files.dir.join("known_hosts");
    let text = match fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        other => other?,
    };
    let host = format!("{name}.firecrab");
    let mut lines = String::new();
    for line in text.lines() {
        if !line
            .split_whitespace()
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(&host))
        {
            lines.push_str(line);
            lines.push('\n');
        }
    }
    let fields = key.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    lines.push_str(&format!("{host} {fields}\n"));
    if text != lines {
        local::replace(&path, lines.as_bytes(), None)?;
    }
    Ok(())
}

pub(super) fn authorized(keys: &[String]) -> String {
    let mut lines = String::new();
    if !keys.is_empty() {
        lines.push_str("# BEGIN Firecrab SSH keys\n");
        for key in keys {
            lines.push_str(&key.split_whitespace().take(2).collect::<Vec<_>>().join(" "));
            lines.push('\n');
        }
        lines.push_str("# END Firecrab SSH keys\n");
    }
    include_str!("authorize.sh").replace("@keys@", &quote(&lines))
}

pub(super) fn account_script(context: &Context) -> String {
    // Bash 5.1 misparses nested case patterns inside a command substitution.
    format!(
        "set -eu\nprepare_account() {{\n{}\n}}\nanswer=$(prepare_account create {})\ncase $answer in 'ready '*|unsupported) ;; *) exit 32;; esac\nprintf '%s\\n' \"$answer\"\n",
        account::SCRIPT,
        context.account()
    )
}

pub(super) fn account_name(line: &str) -> Result<String> {
    match account::parse(line.as_bytes(), &[]) {
        Ok(account::Account::Ready { user, .. }) => Ok(user),
        Ok(account::Account::Unsupported(_)) => Ok("root".into()),
        _ => Err(ACCOUNT),
    }
}

#[cfg(target_os = "linux")]
type Lease = tempfile::TempDir;
#[cfg(any(target_os = "macos", windows))]
type Lease = Option<std::net::TcpStream>;

// Keep a managed service awake, or give the Linux operator connection a private,
// short-lived directory. No operator material belongs in the user's SSH folder.
pub(super) fn target(context: &Context, vm: &ShellAccessVm) -> Result<(Target, Lease)> {
    #[cfg(target_os = "linux")]
    let lease = tempfile::Builder::new()
        .prefix("firecrab-ssh-")
        .tempdir_in(&context.home)?;
    #[cfg(any(target_os = "macos", windows))]
    let lease = if context.limit.is_zero() {
        // Best-effort revocation never wakes a sleeping manager.
        None
    } else {
        crate::micromanager::hold_for_ssh(&context.home).map_err(|_| SERVICE)?
    };
    let mut wait = Wait::new(context, &vm.name);
    loop {
        let now = context.vm(vm.id, &vm.name).map_err(|_| MISSING)?;
        match now.state {
            VmState::Running | VmState::Starting => {
                #[cfg(target_os = "linux")]
                let next = super::super::reach::target(&context.api, lease.path(), &now);
                #[cfg(any(target_os = "macos", windows))]
                let next = context.target(&now);
                if let Some(target) = next.map_err(|_| CONNECT)? {
                    return Ok((target, lease));
                }
            }
            VmState::Resuming => {}
            _ => return Err(OFF),
        }
        wait.pause("Waiting for the SSH server.")
            .map_err(|_| CONNECT)?;
    }
}

// An off can race an account installation or a previous off. Never restore the
// snapshot sent before the remote call. Re-read, then correct a stale block.
fn synchronize(
    files: &Files,
    target: &Target,
    vm: &ShellAccessVm,
    mut sent: Option<Vec<String>>,
    until: Instant,
) -> Result<bool> {
    loop {
        let keys = {
            let _lock = files.lock()?;
            let mut state = files.state()?;
            let keys = files.active(&state, vm.id);
            if sent.as_ref() == Some(&keys) {
                if keys.is_empty() && state.granted.remove(&vm.id) {
                    if !state.accounts.by_id.contains_key(&vm.id)
                        && !state
                            .keys
                            .iter()
                            .any(|k| k.sandboxes.as_ref().is_some_and(|ids| ids.contains(&vm.id)))
                    {
                        state.names.remove(&vm.id);
                    }
                    files.save(&state)?;
                }
                return Ok(!keys.is_empty());
            }
            if !keys.is_empty() && state.granted.insert(vm.id) {
                state.names.insert(vm.id, vm.name.clone());
                files.save(&state)?;
            }
            keys
        };
        let limit = until
            .checked_duration_since(Instant::now())
            .ok_or(CONNECT)?;
        let result = target
            .run(
                "root",
                "sh -se",
                Some(authorized(&keys).as_bytes()),
                limit,
                1024,
            )
            .map_err(|_| CONNECT)?;
        if result.code != Some(0) {
            return Err(CONNECT);
        }
        sent = Some(keys);
    }
}

pub(super) fn revoke(
    files: &Files,
    state: &local::State,
    inventory: Option<&(Context, Vec<ShellAccessVm>)>,
    until: Instant,
) -> Vec<String> {
    std::thread::scope(|scope| {
        let mut pending = Vec::new();
        let mut jobs = Vec::new();
        for id in &state.granted {
            let name = state
                .names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.to_string());
            let Some((context, vm)) = inventory
                .and_then(|(cx, vms)| vms.iter().find(|vm| vm.id == *id).map(|vm| (cx, vm)))
            else {
                pending.push(name);
                continue;
            };
            if vm.state != VmState::Running || Instant::now() >= until {
                pending.push(name);
                continue;
            }
            let Ok((guest, lease)) = target(context, vm) else {
                pending.push(name);
                continue;
            };
            let job = scope.spawn(move || {
                let _lease = lease;
                synchronize(files, &guest, vm, None, until).is_ok()
            });
            jobs.push((name, job));
        }
        for (name, job) in jobs {
            if !job.join().unwrap_or(false) {
                pending.push(name);
            }
        }
        pending
    })
}

const DISABLED: Error = Error("disabled", "Turn on an SSH key on this computer first.");
const LOGIN: Error = Error(
    "account",
    "This account does not exist in the sandbox. Choose an existing account.",
);

pub(super) fn login_script(user: &str) -> String {
    format!("id -u -- {} >/dev/null 2>&1 || exit 36\n", quote(user))
}

const PREPARING: &str = "Preparing SSH access. The first connection can take several minutes.";

fn login_account(context: &Context, target: &Target, first: bool) -> Result<String> {
    use account::{Account, Action, Reply};
    let ask = |action| match account::prepare(target, action, context.account(), false) {
        Ok(Reply::Answer(answer)) => Ok(answer),
        Ok(Reply::Unreachable(_)) => Err(NOT_READY),
        Ok(Reply::TimedOut) | Err(_) => Err(ACCOUNT),
    };
    if first {
        (context.say)(PREPARING);
    }
    let mut answer = ask(Action::Check)?;
    if answer == Account::Missing {
        if !first {
            (context.say)(PREPARING);
        }
        answer = ask(Action::Create(context.install))?;
    }
    match answer {
        Account::Ready { user, .. } => Ok(user),
        Account::Unsupported(_) => Ok("root".into()),
        Account::Outdated => Err(Error(
            "account",
            "Restart the sandbox to prepare the account.",
        )),
        Account::NoName => Err(Error(
            "account",
            "No account name is available in the sandbox.",
        )),
        Account::Stopping => Err(Error(
            "account",
            "The sandbox is stopping. Try again in a moment.",
        )),
        Account::NoPackages { reason, offline } => {
            if !reason.is_empty() {
                (context.say)(&reason);
            }
            Err(Error(
                "account",
                if offline {
                    "The sandbox is offline. Connect it to the internet and try again."
                } else {
                    "Could not install the packages for the sandbox account."
                },
            ))
        }
        Account::Missing => Err(ACCOUNT),
    }
}

fn prepare(
    files: &Files,
    context: &Context,
    vm: &ShellAccessVm,
    name: &str,
    user: &str,
    target: &Target,
) -> Result<()> {
    let (keys, first) = {
        let _lock = files.lock()?;
        let mut state = files.state()?;
        let keys = files.active(&state, vm.id);
        if keys.is_empty() && !state.granted.contains(&vm.id) {
            return Err(DISABLED);
        }
        let first = !keys.is_empty() && state.granted.insert(vm.id);
        if first {
            state.names.insert(vm.id, vm.name.clone());
            files.save(&state)?;
        }
        (keys, first)
    };
    if keys.is_empty() {
        synchronize(
            files,
            target,
            vm,
            None,
            Instant::now() + Duration::from_secs(20),
        )?;
        return Err(DISABLED);
    }
    let account = if user == "root" {
        None
    } else {
        Some(login_account(context, target, first)?)
    };
    let mut script = String::from("set -eu\n") + &login_script(user);
    if account.as_deref().is_some_and(|login| login != "root") {
        script.push_str(&format!(
            "mkdir -p /run/firecrab\nprintf '%s\\n' {} > /run/firecrab/shell-name\n",
            quote(&vm.name)
        ));
    }
    script.push_str(&authorized(&keys));
    let out = target
        .run(
            "root",
            "sh -s",
            Some(script.as_bytes()),
            context.install,
            128,
        )
        .map_err(|_| CONNECT)?;
    match out.code {
        Some(0 | 36) => {}
        Some(255) => return Err(NOT_READY),
        _ => return Err(ACCOUNT),
    }
    if out.code == Some(0)
        && !synchronize(
            files,
            target,
            vm,
            Some(keys),
            Instant::now() + Duration::from_secs(20),
        )?
    {
        return Err(DISABLED);
    }
    let _lock = files.lock()?;
    let mut state = files.state()?;
    if files.active(&state, vm.id).is_empty() {
        return Err(DISABLED);
    }
    if let Some(account) = account {
        if account == "root" {
            (context.say)(&format!(
                "This sandbox lacks the tools to create an account. Use root with ssh root@{name}.firecrab."
            ));
        }
        state.record(vm, account, context.account());
        files.save(&state)?;
    } else {
        (context.say)("This connection uses root.");
    }
    if out.code == Some(36) {
        return Err(LOGIN);
    }
    pin(files, name, &target.host_key()?)
}

const NOT_READY: Error = Error("connect", "The SSH server is not ready.");

fn connect(name: &str, user: &str) -> Result<()> {
    if user.is_empty()
        || user.starts_with('-')
        || user.len() > 256
        || user.chars().any(char::is_control)
    {
        return Err(LOGIN);
    }
    let context = context(None)?;
    let vms = list(&context)?;
    let vm = find(&vms, name)?;
    let files = files()?;
    // A root login never touches the account or GitHub key being prepared.
    let guard = (user != "root").then(|| files.lock_vm(vm.id)).transpose()?;
    {
        let _lock = files.lock()?;
        let mut state = files.state()?;
        let stale = vm.name.eq_ignore_ascii_case(name) && state.stale_login(vm, user);
        files.inventory(&mut state, &vms)?;
        if stale {
            return Err(Error(
                "account",
                "This sandbox replaced another one with the same name. The old login was removed.",
            ));
        }
    }
    let mut wait = Wait::new(&context, &vm.name);
    let (target, _lease) = loop {
        let (guest, lease) = target(&context, vm)?;
        match prepare(&files, &context, vm, name, user, &guest) {
            Ok(()) => break (guest, lease),
            Err(NOT_READY) => wait.pause(NOT_READY.1).map_err(|_| CONNECT)?,
            Err(e) => return Err(e),
        }
    };
    drop(guard);
    #[cfg(target_os = "linux")]
    drop(_lease);
    target.relay().map_err(|_| CONNECT)
}

pub(crate) fn run(input: &str, user: &str) -> i32 {
    crate::micromanager::report_to_stderr();
    let Ok(name) = host(input) else {
        eprintln!("{}", MISSING.1);
        return 1;
    };
    match connect(&name, user) {
        Ok(()) => 0,
        Err(OFF) => {
            eprintln!("{name} is off. Turn it on: firecrab vm start {name}");
            1
        }
        Err(Error(_, message)) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
