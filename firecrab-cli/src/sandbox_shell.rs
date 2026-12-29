//! `firecrab shell`: a Linux shell in a sandbox (a MicroVM) of this Mac.

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use firecrab_api_types::{
    HostStatusResponse, ShellAccessResponse, ShellAccessVm, VmResponse, VmShutdownVerdict, VmState,
};
use uuid::Uuid;

use self::account::Account;
use self::choose::Choice;
use self::service::Service;
use crate::api_client::ApiError;
use crate::micromanager::guest_ssh::Target;
use crate::vm::{NO_INTERNET, UNCLEAN_SHUTDOWN};

mod account;
mod ask;
mod choose;
mod create;
pub(crate) mod keys;
mod reach;
mod refusal;
mod service;
#[cfg(unix)]
mod session;
mod start;
mod text;

const STILL_WORKING: &str = "Still working. On a slow connection this can take several minutes.";
const OLDER_SERVICE: &str =
    "The Firecrab service is older than this command. Run `firecrab update --apply`.";

/// The arguments of `firecrab shell`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// Sandbox name or id. Without it, open the default sandbox (initially ubuntu).
    name: Option<String>,
    /// Distribution of a sandbox that does not exist yet.
    #[arg(long, value_enum)]
    distro: Option<Distro>,
    /// vCPUs of a new sandbox.
    #[arg(long)]
    cpu: Option<u8>,
    /// Memory of a new sandbox.
    #[arg(long, value_name = "MIB")]
    ram: Option<u32>,
    /// Disk size of a new sandbox.
    #[arg(long, value_name = "GIB")]
    disk_gb: Option<u16>,
    /// Answer yes to every question.
    #[arg(short, long)]
    yes: bool,
    /// Run this command instead of a shell.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Distro {
    Ubuntu,
}

impl Distro {
    /// The name `--distro` takes, which is also the default sandbox name.
    fn name(self) -> &'static str {
        match self {
            Self::Ubuntu => "ubuntu",
        }
    }
}

/// Why no command ran: the text goes to stderr and the exit code is 125.
#[derive(Debug)]
pub(super) struct Failure(pub String);

type Ask = dyn Fn(&str, bool) -> Result<bool, Failure>;
type Pick = dyn Fn(&[ShellAccessVm]) -> Result<usize, Failure>;

/// Everything a run needs from outside, so that tests can replace it.
struct Context {
    api: Service,
    home: PathBuf,
    /// Where a plain `firecrab vm …` of this terminal goes. None when that
    /// cannot be known, for example with a broken list of saved hosts.
    plain_api: Option<String>,
    /// The identity of `home`: its service reports the same one.
    controller_id: String,
    /// Memory of the management VM.
    memory_mib: Option<u32>,
    mac_user: Option<String>,
    /// Asks a yes-or-no question with this default.
    ask: Box<Ask>,
    /// Returns the index of the sandbox to open.
    pick: Box<Pick>,
    /// Shows one line of progress or a note.
    say: Box<dyn Fn(&str)>,
    /// The pause between two looks.
    poll: Duration,
    /// The longest time of one wait.
    limit: Duration,
    /// After this time a wait says why it goes on, and a login that was refused
    /// for so long ends it.
    notice: Duration,
    /// The longest time of the script that adds the account.
    install: Duration,
    /// Runs instead of the real ssh.
    #[cfg(test)]
    ssh: Option<PathBuf>,
}

impl Context {
    /// The name for a new account.
    fn account(&self) -> &str {
        choose::wanted_account(self.mac_user.as_deref())
    }

    /// The `firecrab vm` command for the sandbox `name`, for a hint. It names
    /// the service of this context when a plain one would reach another.
    fn vm_command(&self, action: &str, name: &str) -> String {
        let local = self.api.client.base_url();
        match &self.plain_api {
            Some(plain) if on_this_mac(plain, local) => format!("firecrab vm {action} {name}"),
            _ => format!("firecrab --api {local} vm {action} {name}"),
        }
    }

    /// Goes on only after a yes. `refused` is the text for a no.
    fn agree(
        &self,
        args: &Args,
        question: &str,
        default: bool,
        refused: &str,
    ) -> Result<(), Failure> {
        if args.yes || (self.ask)(question, default)? {
            Ok(())
        } else {
            Err(Failure(refused.to_owned()))
        }
    }

    /// One look at the VM of the sandbox `name`.
    fn vm(&self, id: Uuid, name: &str) -> Result<VmResponse, Failure> {
        self.api
            .get(&format!("/api/vms/{id}"))
            .map_err(|error| refusal::about(name, error))
    }

    /// See [`reach::target`].
    fn target(&self, vm: &VmResponse) -> Result<Option<Target>, Failure> {
        #[cfg(all(test, unix))]
        if let Some(program) = &self.ssh {
            let identity = reach::identity(&self.api, vm)?;
            return Ok(identity.map(|identity| {
                Target::fixture(self.home.clone(), vm.id, identity.address, program.clone())
            }));
        }
        reach::target(&self.api, &self.home, vm)
    }
}

/// The sandbox that this run opens.
struct Sandbox {
    id: Uuid,
    name: String,
}

/// What this run has done so far.
#[derive(Default)]
struct Run {
    /// It created the sandbox, or followed the preparation of another terminal.
    created: bool,
    /// It started or resumed the sandbox, or the preparation above did.
    started: bool,
    /// The same without a resume: only a boot writes Firecrab's files.
    booted: bool,
}

/// A sandbox with an account to log in to.
struct Ready {
    target: Target,
    user: String,
    sandbox: String,
}

/// Runs `firecrab shell` and returns its exit code: the code of the command, or
/// 125 when no command ran.
#[cfg(target_os = "macos")]
pub fn run(args: Args, api: Option<&str>, host: Option<&str>) -> i32 {
    crate::micromanager::report_to_stderr();
    open_on_this_mac(&args, api, host).unwrap_or_else(|Failure(message)| {
        show(&message);
        125
    })
}

/// Shows text to the person. Parts of it can come from a sandbox, a registry or
/// the API.
fn show(text: &str) {
    crate::micromanager::report!("{}", text::clean(text));
}

#[cfg(target_os = "macos")]
fn open_on_this_mac(args: &Args, api: Option<&str>, host: Option<&str>) -> Result<i32, Failure> {
    use crate::api_client::ApiClient;
    use crate::micromanager::{controller_id, local};

    let home = local::home().map_err(no_service)?;
    let environment = std::env::var("FIRECRAB_API").ok();
    check_api(
        api,
        environment.as_deref(),
        host,
        &local::api_base(&home).map_err(no_service)?,
    )?;
    // It keeps the management VM awake, so it must live until the session ends.
    let service = local::ensure_running().map_err(no_service)?;
    let context = Context {
        api: Service {
            client: ApiClient::try_new(service.api.clone())?,
            pause: Duration::from_millis(500),
            patience: Duration::from_secs(15),
        },
        home: service.home.clone(),
        plain_api: crate::api_client::resolve_api_base(None, None).ok(),
        controller_id: controller_id(&service.home).map_err(|error| Failure(error.to_string()))?,
        memory_mib: local::allocated_memory_mib(&service.home),
        mac_user: local::user_name(),
        ask: Box::new(ask::yes_or_no),
        pick: Box::new(ask::which),
        say: Box::new(show),
        poll: Duration::from_millis(500),
        limit: Duration::from_secs(600),
        notice: Duration::from_secs(30),
        install: account::CREATE_LIMIT,
        #[cfg(test)]
        ssh: None,
    };
    let code = open(&context, args);
    drop(service);
    code
}

#[cfg(target_os = "macos")]
fn no_service(error: crate::micromanager::local::Error) -> Failure {
    let mut message = error.to_string();
    if let Some(hint) = error.recovery_hint() {
        message.push('\n');
        message.push_str(hint);
    }
    Failure(message)
}

/// Opens the sandbox and runs the command or a login shell in it.
#[cfg(unix)]
fn open(context: &Context, args: &Args) -> Result<i32, Failure> {
    let ready = ready(context, args)?;
    session::run(&ready.target, &ready.user, &ready.sandbox, &args.command)
}

/// Everything before the session.
fn ready(context: &Context, args: &Args) -> Result<Ready, Failure> {
    check_service(context)?;
    let mut run = Run::default();
    let sandbox = find(context, args, &mut run)?;
    let id = sandbox.id;
    let ready = enter(context, args, sandbox, &mut run)?;
    if args.name.is_none()
        && args.distro.is_none()
        && let Err(error) = choose::remember(&context.home, id)
    {
        (context.say)(&format!("Could not remember the default sandbox: {error}"));
    }
    Ok(ready)
}

/// The API must be the one of `context.home`: its keys and its management VM
/// are used for the connection.
fn check_service(context: &Context) -> Result<(), Failure> {
    let host: HostStatusResponse = context.api.get("/api/host")?;
    match host.platform.and_then(|platform| platform.controller_id) {
        Some(id) if id == context.controller_id => Ok(()),
        Some(_) => Err(Failure(format!(
            "The service at {} belongs to another Firecrab installation. Check it with `firecrab service status`.",
            context.api.client.base_url()
        ))),
        None => Err(Failure(OLDER_SERVICE.to_owned())),
    }
}

// An installation from before the default was recorded may rename ubuntu
// before the first shell is opened. Only the local service owns this file.
#[cfg(target_os = "macos")]
pub(crate) fn renamed(base: &str, vm: &VmResponse, listed: &[Uuid]) {
    use crate::micromanager::local;
    if vm.name != "ubuntu" {
        return;
    }
    let Ok(home) = local::home() else {
        return;
    };
    if let Ok(api) = local::api_base(&home) {
        remember_rename(&home, base, &api, vm.id, listed);
    }
}

#[cfg(any(target_os = "macos", test))]
fn remember_rename(home: &std::path::Path, base: &str, api: &str, id: Uuid, listed: &[Uuid]) {
    if !on_this_mac(base, api) || choose::remembered(home).is_some_and(|old| listed.contains(&old))
    {
        return;
    }
    if let Err(error) = choose::remember(home, id) {
        eprintln!("Could not remember the default sandbox: {error}");
    }
}

/// Finds the sandbox that `args` name, or creates it.
fn find(context: &Context, args: &Args, run: &mut Run) -> Result<Sandbox, Failure> {
    // Since when the name is taken by a sandbox that is not in the list.
    let mut taken: Option<Instant> = None;
    loop {
        let vm = match choose::for_home(
            &context.home,
            &sandboxes(context)?,
            args.name.as_deref(),
            args.distro,
        )? {
            Choice::Open(vm) => vm,
            Choice::Pick(mut vms) => vms.swap_remove((context.pick)(&vms)?),
            Choice::Create { name } => {
                if let Some(setup) = create::under_way(context, |setup| setup.name == name)? {
                    note_unused_size(context, args);
                    return create::follow(context, setup, run);
                }
                if let Some(sandbox) = create::create(context, args, &name, taken.is_some(), run)? {
                    return Ok(sandbox);
                }
                if taken.get_or_insert_with(Instant::now).elapsed() >= context.limit {
                    return Err(Failure(format!(
                        "Another sandbox already has this name: `{name}`. Look for it with `firecrab vm list`."
                    )));
                }
                thread::sleep(context.poll);
                continue;
            }
        };
        note_unused_size(context, args);
        // Another terminal may still be creating it. A start from here would
        // make that fail.
        if matches!(vm.state, VmState::Created | VmState::Starting)
            && let Some(setup) = create::under_way(context, |setup| setup.vm_id == vm.id)?
        {
            return create::follow(context, setup, run);
        }
        return Ok(Sandbox {
            id: vm.id,
            name: vm.name,
        });
    }
}

fn sandboxes(context: &Context) -> Result<Vec<ShellAccessVm>, Failure> {
    match context.api.get::<ShellAccessResponse>("/api/shell-access") {
        Ok(answer) => Ok(answer.vms),
        Err(ApiError::Http { status: 404, .. }) => Err(Failure(OLDER_SERVICE.to_owned())),
        Err(error) => Err(error.into()),
    }
}

fn note_unused_size(context: &Context, args: &Args) {
    if args.cpu.is_some() || args.ram.is_some() || args.disk_gb.is_some() {
        (context.say)("note: --cpu, --ram and --disk-gb apply only to a new sandbox.");
    }
}

/// Powers the sandbox on when it is off, and makes sure that it has an account.
fn enter(
    context: &Context,
    args: &Args,
    sandbox: Sandbox,
    run: &mut Run,
) -> Result<Ready, Failure> {
    // Since when the account is added, and whether it was said to take long.
    let (mut adding, mut told): (Option<Instant>, bool) = (None, false);
    let (mut may_restart, mut restarted) = (false, false);
    loop {
        let (target, mut account) = start::reach(context, &sandbox, run)?;
        if account == Account::Missing {
            if adding.is_none() {
                agree_to_account(context, args, &sandbox, run)?;
                (context.say)(&format!("Adding the account `{}`…", context.account()));
            }
            let began = *adding.get_or_insert_with(Instant::now);
            let started = run.started;
            match start::add_account(context, &sandbox, &target, began, &mut told, started)? {
                Some(answer) => account = answer,
                None => continue,
            }
        }
        match account {
            Account::Ready { user, offline } => {
                if run.started {
                    warn(context, &sandbox, run, offline);
                }
                return Ok(Ready {
                    target,
                    user,
                    sandbox: sandbox.name,
                });
            }
            Account::Outdated if run.booted || restarted => {
                return Err(no_account(context, &sandbox.name, Account::Outdated));
            }
            Account::Outdated if !may_restart => {
                agree_to_restart(context, args, &sandbox, run)?;
                // Another terminal may have restarted it during the question,
                // and a person may work in it now. So look again first.
                may_restart = true;
            }
            Account::Outdated => {
                (context.say)(&format!("Restarting `{}`…", sandbox.name));
                start::stop(context, &sandbox)?;
                // It is off now, and the next look starts it.
                run.started = false;
                restarted = true;
            }
            account => return Err(no_account(context, &sandbox.name, account)),
        }
    }
}

/// The account of a new sandbox needs no question of its own.
fn agree_to_account(
    context: &Context,
    args: &Args,
    sandbox: &Sandbox,
    run: &Run,
) -> Result<(), Failure> {
    if run.created {
        return Ok(());
    }
    let (user, name) = (context.account(), &sandbox.name);
    let refused = if run.started {
        format!("No account was added. `{name}` keeps running.")
    } else {
        "No account was added. Nothing was changed.".to_owned()
    };
    context.agree(
        args,
        &format!("Add the account {user} with password-free sudo to {name}?"),
        true,
        &refused,
    )
}

fn agree_to_restart(
    context: &Context,
    args: &Args,
    sandbox: &Sandbox,
    run: &Run,
) -> Result<(), Failure> {
    let name = &sandbox.name;
    let refused = if run.started {
        format!("`{name}` was not restarted. It keeps running.")
    } else {
        format!("`{name}` was not restarted. Nothing was changed.")
    };
    context.agree(
        args,
        &format!(
            "{name} was started by an older Firecrab. Restart it now? Programs running in it will stop."
        ),
        false,
        &refused,
    )
}

/// What a person should know after a start. A warning that cannot be read does
/// not keep the shell closed.
fn warn(context: &Context, sandbox: &Sandbox, run: &Run, offline: bool) {
    if run.booted
        && let Ok(vm) = context.vm(sandbox.id, &sandbox.name)
    {
        if vm.previous_shutdown == Some(VmShutdownVerdict::Unclean) {
            (context.say)(&format!("warning: {UNCLEAN_SHUTDOWN}"));
        }
        if let Some(message) = crate::kernel::rollback(&vm) {
            (context.say)(&message);
        }
    }
    if offline {
        (context.say)(&format!("warning: {NO_INTERNET}"));
    }
}

/// Why `account` is not an account to log in to.
fn no_account(context: &Context, name: &str, account: Account) -> Failure {
    Failure(match account {
        Account::Outdated => {
            "Firecrab could not write its files to this disk. It may be full.".to_owned()
        }
        Account::Stopping => format!("{name} is stopping. Try again in a moment."),
        Account::Unsupported(detail) => {
            let missing = if detail.is_empty() {
                "The account needs useradd, usermod, userdel, getent, bash, sudo, visudo and setpriv."
            } else {
                &detail
            };
            format!(
                "No supported package manager was found in `{name}`. {missing}\nOpen its root console with {}.",
                context.vm_command("console", name)
            )
        }
        Account::NoPackages { reason, .. } => {
            let reason = if reason.is_empty() {
                reason
            } else {
                format!("\n{reason}")
            };
            format!(
                "Could not install the packages for the account. The first use of a sandbox needs the internet. Check the connection and try again.{reason}"
            )
        }
        Account::NoName => format!(
            "No account was added: `{}` and `dev` are both in use in `{name}`. Its root console: {}",
            context.account(),
            context.vm_command("console", name)
        ),
        Account::Missing | Account::Ready { .. } => {
            format!("`{name}` did not add the account. Try again.")
        }
    })
}

/// `firecrab shell` reaches the sandbox through this Mac's management VM, so it
/// refuses every setting that points at another API. A saved current host is
/// not a setting of this run and is ignored.
pub(super) fn check_api(
    flag: Option<&str>,
    env: Option<&str>,
    host: Option<&str>,
    local: &str,
) -> Result<(), Failure> {
    let elsewhere = |url: &str| !on_this_mac(url, local);
    let setting = if host.is_some() {
        "--host"
    } else if flag.is_some_and(elsewhere) {
        "--api"
    } else if env.is_some_and(|url| !url.is_empty() && elsewhere(url)) {
        "FIRECRAB_API"
    } else {
        return Ok(());
    };
    Err(Failure(format!(
        "`firecrab shell` works only with this Mac's own service. Remove {setting} and try again."
    )))
}

/// `url` reaches the same service as `local`, a loopback address. The loopback
/// names are one computer here: the docs give `localhost`, the service reports
/// `127.0.0.1`.
fn on_this_mac(url: &str, local: &str) -> bool {
    let service = |url: &str| {
        let url = crate::hosts::normalize_url(url).ok()?;
        if !crate::api_client::is_loopback(&url) {
            return None;
        }
        let url = reqwest::Url::parse(&url).ok()?;
        (url.path() == "/").then(|| (url.scheme().to_owned(), url.port_or_known_default()))
    };
    service(url).is_some_and(|wanted| service(local) == Some(wanted))
}

#[cfg(all(test, unix))]
mod flow_tests;

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    const LOCAL: &str = "http://127.0.0.1:5523";

    #[test]
    fn a_local_rename_keeps_the_default_through_a_loopback_alias() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        remember_rename(dir.path(), "http://localhost:5523", LOCAL, id, &[id]);
        assert_eq!(choose::remembered(dir.path()), Some(id));
    }

    #[test]
    fn a_rename_replaces_only_a_default_the_service_no_longer_lists() {
        let dir = tempfile::tempdir().unwrap();
        let old = Uuid::new_v4();
        let id = Uuid::new_v4();
        choose::remember(dir.path(), old).unwrap();
        remember_rename(dir.path(), LOCAL, LOCAL, id, &[id, old]);
        remember_rename(dir.path(), "http://127.0.0.1:5524", LOCAL, id, &[id]);
        assert_eq!(choose::remembered(dir.path()), Some(old));
        remember_rename(dir.path(), LOCAL, LOCAL, id, &[id]);
        assert_eq!(choose::remembered(dir.path()), Some(id));
    }

    #[derive(Debug, Parser)]
    struct Shell {
        #[command(flatten)]
        args: Args,
    }

    fn parse(line: &[&str]) -> Result<Args, clap::Error> {
        Shell::try_parse_from(line).map(|shell| shell.args)
    }

    #[test]
    fn a_command_needs_two_dashes() {
        assert!(parse(&["shell", "make", "test"]).is_err());
        let args = parse(&["shell", "dev", "--", "make", "-j4"]).unwrap();
        assert_eq!(args.name.as_deref(), Some("dev"));
        assert_eq!(args.command, ["make", "-j4"]);
        let args = parse(&["shell", "--", "ls"]).unwrap();
        assert_eq!(args.name, None);
        assert_eq!(args.command, ["ls"]);
    }

    #[test]
    fn the_creation_options_have_the_names_of_vm_create() {
        let args = parse(&[
            "shell",
            "dev",
            "--distro",
            "ubuntu",
            "--cpu",
            "4",
            "--ram",
            "2048",
            "--disk-gb",
            "32",
            "-y",
        ])
        .unwrap();
        assert_eq!(args.distro, Some(Distro::Ubuntu));
        assert_eq!(
            (args.cpu, args.ram, args.disk_gb),
            (Some(4), Some(2048), Some(32))
        );
        assert!(args.yes);
        assert!(args.command.is_empty());
    }

    /// The exit codes that the guide gives for a size.
    #[test]
    fn a_size_that_cannot_be_read_is_a_usage_error() {
        for line in [["shell", "--ram", "4GB"], ["shell", "--cpu", "300"]] {
            assert_eq!(parse(&line).unwrap_err().exit_code(), 2, "{line:?}");
        }
        // Outside the limits, but readable: the service refuses it, with 125.
        assert!(parse(&["shell", "--cpu", "33", "--ram", "3", "--disk-gb", "4"]).is_ok());
    }

    #[test]
    fn another_computer_is_refused() {
        let refusal = |flag, env, host| check_api(flag, env, host, LOCAL).unwrap_err().0;
        assert!(refusal(None, Some("https://build.example"), None).contains("FIRECRAB_API"));
        assert!(refusal(Some("http://127.0.0.1:1"), None, None).contains("--api"));
        assert!(refusal(None, None, Some("office")).contains("--host"));
        assert!(refusal(Some("not a url"), None, None).contains("--api"));
        for url in [
            "http://localhost:5524",
            "https://localhost:5523",
            "http://127.0.0.1:5523/other",
            // Another computer with the same port.
            "http://192.0.2.7:5523",
        ] {
            assert!(
                refusal(None, Some(url), None).contains("FIRECRAB_API"),
                "{url}"
            );
        }
        // The flag does not hide another computer in the environment.
        assert!(refusal(Some(LOCAL), Some("https://build.example"), None).contains("FIRECRAB_API"));
    }

    #[test]
    fn this_computer_is_accepted() {
        let same = format!("{LOCAL}/");
        for (flag, env) in [
            (None, None),
            (Some(same.as_str()), None),
            (None, Some(same.as_str())),
            (None, Some("")),
            // The docs give `localhost`, the service reports `127.0.0.1`.
            (None, Some("http://localhost:5523")),
            (Some("http://localhost:5523/"), None),
            (None, Some("http://localhost:5523/")),
        ] {
            assert!(
                check_api(flag, env, None, LOCAL).is_ok(),
                "{flag:?} {env:?}"
            );
        }
    }
}
