pub(super) mod daemon;
mod dev;
mod filesystem;
mod forward;
pub(super) mod lifecycle;
pub(crate) mod local;
mod processes;
mod provision;
mod provision_log;
mod repair;
pub(super) mod resource;
pub(super) mod ssh;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use super::dev::dashboard;
use super::{Command, DevCommand, debug, managed_home, manifest, report};

const HELPER_NAME: &str = "firecrab-micromanager-macos";
const HELPER_ENV: &str = "FIRECRAB_MICROMANAGER_HELPER";
const REPAIR_HINT: &str = "Recovery: run `firecrab service repair`, then retry the command.";
const INSTALL_HINT: &str = "Recovery: run `firecrab service install`.";
/// The guest powers itself off once its script ends. A shutdown that hangs
/// must not hang `install` with it: once the guest reports it is done, the
/// helper gets this long to see the VM stop, then is asked, then made, to.
const PROVISION_POWEROFF_GRACE: Duration = Duration::from_secs(120);
const PROVISION_STOP_GRACE: Duration = Duration::from_secs(30);
const PROVISION_POLL: Duration = Duration::from_millis(250);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] super::resource::Error),
    #[error("could not resolve the running firecrab executable: {0}")]
    CurrentExecutable(#[source] std::io::Error),
    #[error("could not find {0}; build or reinstall the signed macOS helper first")]
    MissingHelper(PathBuf),
    #[error(transparent)]
    Lifecycle(#[from] lifecycle::Error),
    #[error(transparent)]
    Daemon(#[from] daemon::Error),
    #[error(transparent)]
    Provision(#[from] provision::Error),
    #[error(transparent)]
    Repair(#[from] repair::Error),
    #[error(transparent)]
    Forward(#[from] forward::Error),
    #[error(transparent)]
    Dev(#[from] dev::Error),
    #[error(transparent)]
    Manifest(#[from] manifest::Error),
    #[error(transparent)]
    ManagedHome(#[from] managed_home::Error),
    #[error("could not launch EFI provisioning helper {path}: {source}")]
    ProvisionHelper {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("EFI provisioning helper exited with {0}")]
    ProvisionExit(std::process::ExitStatus),
    #[error("EFI provisioning helper stopped without a success or failure marker")]
    MissingProvisionMarker,
    #[error("could not render the debug report: {0}")]
    Render(#[from] serde_json::Error),
    #[error(transparent)]
    Settings(#[from] super::settings::Error),
    #[error(transparent)]
    Controller(#[from] super::controller::Error),
    #[error("private development environment: {detail}; inspect logs at {logs}")]
    PrivateDev { detail: String, logs: PathBuf },
    #[error("the management VM is not running; run `firecrab service start` first")]
    ShellNotRunning,
    #[error(
        "the management VM runs, but its API did not answer within {0} seconds; run `firecrab service debug --logs`"
    )]
    ApiSilent(u64),
    #[error(
        "the management VM did not become ready (launchd loaded={loaded}, VM ready={ready}, API reachable={api})"
    )]
    NotReady {
        loaded: bool,
        ready: bool,
        api: bool,
    },
    #[error("the management SSH key is missing from {0}; run `firecrab service reinstall`")]
    ShellCredentials(PathBuf),
    #[error("could not run ssh: {0}")]
    ShellSsh(#[source] std::io::Error),
    #[error(
        "could not launch macOS microManager helper {path}: {source}; reinstall the macOS CLI or set {HELPER_ENV}"
    )]
    Spawn {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl Error {
    /// Keep private failures actionable without suggesting primary lifecycle commands.
    fn private_development(self, logs: PathBuf) -> Self {
        let detail = match self {
            Self::ShellNotRunning => "the management VM is not running".to_owned(),
            Self::ShellCredentials(path) => {
                format!("the management SSH key is missing from {}", path.display())
            }
            Self::Dev(error) => match error {
                dev::Error::GuestNotReady => "management VM is not ready".to_owned(),
                dev::Error::GuestSshUnavailable { ip, detail } => format!(
                    "management VM SSH at {ip} is not ready: {detail} (source upload was not attempted)"
                ),
                dev::Error::GuestFilesystemUnhealthy(detail) => {
                    format!("management VM filesystem is unhealthy: {detail}")
                }
                dev::Error::GuestSshInterrupted(action) => {
                    format!("management SSH failed during {action}")
                }
                dev::Error::LocalApiUnavailable => {
                    "guest services are ready but the localhost API is unavailable".to_owned()
                }
                other => other.to_string(),
            },
            Self::Lifecycle(lifecycle::Error::AlreadyInstalled(path)) => {
                format!("microManager is already installed at {}", path.display())
            }
            Self::Repair(repair::Error::MissingFile(path)) => {
                format!("installed file is missing: {}", path.display())
            }
            Self::Repair(repair::Error::NotExecutable(path)) => {
                format!("installed file is not executable: {}", path.display())
            }
            Self::Repair(repair::Error::Daemon(error)) => error.to_string(),
            Self::Repair(repair::Error::Unhealthy(detail)) => {
                format!("management VM is unhealthy: {detail}")
            }
            private @ Self::PrivateDev { .. } => return private,
            other => other.to_string(),
        };
        Self::PrivateDev { detail, logs }
    }

    /// Keep service recovery advice separate from installation and source errors.
    pub fn recovery_hint(&self) -> Option<&'static str> {
        match self {
            Self::PrivateDev { .. } => None,
            Self::Daemon(daemon::Error::NotInstalled(_)) => {
                let installed = lifecycle::Layout::from_process_env()
                    .is_ok_and(|layout| repair::validate(&layout).is_ok());
                Some(if installed { REPAIR_HINT } else { INSTALL_HINT })
            }
            Self::Daemon(
                daemon::Error::Launchctl { .. }
                | daemon::Error::ReadyTimeout(_)
                | daemon::Error::StopTimeout(_)
                | daemon::Error::Processes(_)
                | daemon::Error::InvalidMarker(_)
                | daemon::Error::Io {
                    action:
                        "read daemon marker" | "query launchd service" | "query stopped launchd service",
                    ..
                },
            )
            | Self::NotReady { .. }
            | Self::Dev(
                dev::Error::GuestNotReady
                | dev::Error::GuestSshUnavailable { .. }
                | dev::Error::GuestFilesystemUnhealthy(_)
                | dev::Error::GuestSshInterrupted(_)
                | dev::Error::LocalApiUnavailable,
            ) => Some(REPAIR_HINT),
            _ => None,
        }
    }
}

pub fn run(command: Command) -> Result<i32, Error> {
    if let Some(code) = super::dev::instance::dispatch(&command)
        .map_err(|source| super::dev::io_error("select worktree development instance", source))?
    {
        return Ok(code);
    }
    match command {
        Command::Resource { options } => Ok(super::resource::run(options)?),
        Command::ResourceServer { home } => Ok(super::resource_server::run(home)?),
        Command::ResourceApply { id } => Ok(super::resource::run_apply(&id)?),
        Command::Install { yes } => run_install(false, yes),
        Command::Reinstall { yes } => run_install(true, yes),
        Command::Repair => run_repair(),
        Command::Uninstall { purge } => run_uninstall(purge),
        Command::Start => run_start(),
        Command::Stop => run_stop(),
        Command::Restart => {
            run_stop()?;
            run_start()
        }
        Command::Status => run_status(),
        Command::Settings { json, set } => Ok(super::settings::run(
            &lifecycle::Layout::from_process_env()?.managed_home,
            json,
            &set,
        )?),
        Command::Controller { home } => Ok(super::controller::run(&home)?),
        Command::Debug { json, logs, tail } => run_debug(debug::Options::new(json, logs, tail)),
        Command::Dev {
            command,
            source,
            port,
            release,
            restore,
            yes,
            ..
        } => {
            let layout = lifecycle::Layout::from_process_env()?;
            let private_logs = private_runtime(&layout.managed_home)?;
            let result = match command {
                Some(command) => run_dev_control(command),
                None => run_dev(source.as_deref(), port, release, restore, yes),
            };
            match private_logs {
                Some(logs) => result.map_err(|error| error.private_development(logs)),
                None => result,
            }
        }
        Command::Shell { command } => run_shell(&command),
        Command::ForwardPorts {
            manager,
            key,
            known_hosts,
        } => Ok(forward::run(forward::Manager {
            ip: manager,
            key,
            known_hosts,
        })?),
        helper_command => {
            let helper = helper_path(
                std::env::var_os(HELPER_ENV),
                std::env::current_exe().ok().as_deref(),
            );
            run_with_helper(&helper, &helper_command)
        }
    }
}

/// Resolve private ownership before choosing guidance; invalid state never becomes primary advice.
fn private_runtime(home: &Path) -> Result<Option<PathBuf>, Error> {
    super::dev::instance::load(home)
        .map(|instance| instance.map(|instance| instance.managed_home.join("runtime")))
        .map_err(|source| super::dev::io_error("read development instance guidance", source).into())
}

/// Return a selected instance's log path, or the established primary debug command.
fn development_logs(home: &Path) -> Result<String, Error> {
    Ok(match private_runtime(home)? {
        Some(logs) => format!("logs: {}", logs.display()),
        None => "logs: firecrab service debug --logs --tail 100".to_owned(),
    })
}

/// Select install inputs only after private ownership has been validated.
fn installation_manifest(home: &Path) -> Result<manifest::Manifest, Error> {
    super::dev::instance::load(home).map_err(|source| {
        super::dev::io_error("select development installation manifest", source)
    })?;
    Ok(manifest::Manifest::for_install(home)?)
}

fn run_install(reinstall: bool, assume_yes: bool) -> Result<i32, Error> {
    let cli_source = std::env::current_exe().map_err(Error::CurrentExecutable)?;
    let helper_source = resolve_helper_source(
        std::env::var_os(HELPER_ENV),
        Some(&cli_source),
        std::env::var_os("PATH"),
    )?;
    let layout = lifecycle::Layout::from_process_env()?;
    let binaries_in_place = same_file(&cli_source, &layout.cli_path())
        && same_file(&helper_source, &layout.helper_path());
    let install_binaries = reinstall || !binaries_in_place;
    if install_binaries {
        lifecycle::check_install(&cli_source, &helper_source, &layout, reinstall)?;
    }
    // Before anything changes, so declining the download leaves the host as it was.
    let manifest = installation_manifest(&layout.managed_home)?;
    let artifacts = provision::download_all(&layout.managed_home, &manifest, assume_yes)?;
    if reinstall {
        daemon::uninstall(&layout)?;
        managed_home::clear_installation_state(&layout.managed_home)?;
    } else {
        daemon::stop(&layout)?;
    }
    if install_binaries {
        lifecycle::install_from(&cli_source, &helper_source, &layout, reinstall)?;
    } else {
        report!("[PASS] binaries: already installed");
    }
    let prepared = provision::prepare(&layout.managed_home, &artifacts, &manifest, reinstall)?;
    let guest_result = ensure_guest_provisioned(&layout, &prepared)?;
    manifest.verify_provisioned(&guest_result, "kernel", &manifest.macos.kernel_version)?;
    let settings = manifest.runtime.clone().unwrap_or_default();
    let daemon_paths = daemon::install_with_runtime(
        &layout,
        &layout.helper_path(),
        &prepared.ssh_private_key,
        &settings,
    )?;
    let daemon_status = daemon::start_with_runtime(&layout, &settings)?;
    if !daemon_status.success() {
        return Err(daemon::Error::InvalidMarker(format!(
            "launchd loaded={}, ready={}, API reachable={}",
            daemon_status.loaded, daemon_status.ready, daemon_status.api_reachable
        ))
        .into());
    }
    let boot_marker_path = layout.managed_home.join("runtime/manager-ready");
    let boot_marker =
        fs::read_to_string(&boot_marker_path).map_err(|source| lifecycle::Error::Io {
            action: "read guest boot kernel",
            path: boot_marker_path,
            source,
        })?;
    if !manifest::marker_value_matches(&boot_marker, "kernel", &manifest.macos.kernel_version) {
        return Err(provision::Error::GuestProvision(format!(
            "management VM did not boot TOML kernel {}",
            manifest.macos.kernel_version
        ))
        .into());
    }
    manifest.save(&layout.managed_home)?;
    report!(
        "microManager {}\n  CLI: {}\n  helper: {}\n  managed data: {}\n  Debian {}: {}\n  Firecracker {}: {}\n  Firecrab {} host: {}\n  guest installer: {}\n  OS disk: {}\n  data disk: {}\n  cloud-init seed: {}\n  EFI variable store: {}\n  provision marker: {}\n  SSH key: {}\n  launchd: {}\n  API: {}/\n  guest: {}",
        if reinstall {
            "reinstalled"
        } else {
            "installed"
        },
        layout.cli_path().display(),
        layout.helper_path().display(),
        layout.managed_home.display(),
        manifest.macos.image_build,
        artifacts.debian_archive.display(),
        manifest.firecracker.version,
        artifacts.firecracker_archive.display(),
        manifest.firecrab.version,
        artifacts.firecrab_host_archive.display(),
        artifacts.firecrab_installer.display(),
        prepared.os_disk.display(),
        prepared.data_disk.display(),
        prepared.seed_iso.display(),
        prepared.efi_variable_store.display(),
        prepared.provision_marker.display(),
        prepared.ssh_private_key.display(),
        daemon_paths.plist.display(),
        super::dev::instance::api_url(&layout.managed_home)
            .map_err(|source| super::dev::io_error("read development API port", source))?,
        guest_result.lines().collect::<Vec<_>>().join(", ")
    );
    report!(
        "  manifest: {}",
        layout.managed_home.join(manifest::FILE_NAME).display()
    );
    Ok(0)
}

fn run_start() -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    if super::controller::configured(&layout.managed_home) {
        super::controller::start(&layout.managed_home)?;
        report!("[PASS] microManager: running (automatic wake enabled)");
        return Ok(0);
    }
    let status = start_service(&layout)?;
    print_daemon_status(&status, &layout);
    Ok(i32::from(!status.success()))
}

/// Boots the management VM through launchd. `daemon::start` stops a running
/// VM first, so call it only when the VM is off.
fn start_service(layout: &lifecycle::Layout) -> Result<daemon::Status, Error> {
    let paths = daemon::paths(layout)?;
    if paths.plist.is_file() && paths.wrapper.is_file() {
        provision::require_guest_provisioned(&layout.managed_home)?;
        daemon::install(
            layout,
            &layout.helper_path(),
            &layout.managed_home.join("runtime/manager_ed25519"),
        )?;
    }
    Ok(daemon::start(layout)?)
}

fn run_repair() -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    let status = repair::run(&layout)?;
    print_daemon_status(&status, &layout);
    report!("[PASS] guest boot report and local API: ready");
    report!("microManager repaired (data disk, credentials, and installed binaries preserved)");
    Ok(0)
}

fn run_dev(
    source: Option<&Path>,
    port: u16,
    release: bool,
    restore: bool,
    yes: bool,
) -> Result<i32, Error> {
    // Validate and archive before installing or starting anything.
    let checkout = if restore {
        None
    } else {
        Some(dev::Checkout::prepare(
            source.unwrap_or_else(|| Path::new(".")),
        )?)
    };
    let layout = lifecycle::Layout::from_process_env()?;
    let frontend = checkout
        .as_ref()
        .map(|checkout| dashboard::prepare(&checkout.root))
        .transpose()
        .map_err(dev::Error::from)?;
    let paths = daemon::paths(&layout)?;
    let _host_work = super::controller::HostWork::begin(&layout.managed_home)?;
    if !paths.wrapper.is_file() || !paths.plist.is_file() {
        if restore {
            return Err(daemon::Error::NotInstalled(paths.wrapper).into());
        }
        report!("[INSTALL] management VM for source development");
        run_install(false, yes)?;
    }
    let mut status = daemon::status(&layout)?;
    if !status.loaded {
        provision::require_guest_provisioned(&layout.managed_home)?;
        status = daemon::start(&layout)?;
    }
    // A failed development API can leave SSH usable without daemon-ready.
    let guest_marker = fs::read_to_string(&paths.manager_ready).unwrap_or_default();
    let ip = status
        .detail
        .as_deref()
        .and_then(manager_ip)
        .or_else(|| manager_ip(&guest_marker))
        .filter(|_| status.loaded)
        .ok_or(dev::Error::GuestNotReady)?;
    dev::deploy(&layout, ip, checkout.as_ref(), release)?;
    wait_for_dev_api(&layout)?;
    report!(
        "[PASS] API: {}/",
        super::dev::instance::api_url(&layout.managed_home)
            .map_err(|source| super::dev::io_error("read development API port", source))?
    );
    if let Some(source) = frontend {
        dashboard::start(&source, &layout.managed_home, port).map_err(dev::Error::from)?;
    } else {
        dashboard::stop(&layout.managed_home).map_err(dev::Error::from)?;
    }
    report!("  {}", development_logs(&layout.managed_home)?);
    Ok(0)
}

fn wait_for_dev_api(layout: &lifecycle::Layout) -> Result<(), Error> {
    let started = Instant::now();
    while !daemon::status(layout)?.api_reachable {
        if started.elapsed() >= Duration::from_secs(30) {
            return Err(dev::Error::LocalApiUnavailable.into());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

fn run_dev_control(command: DevCommand) -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    let ip = match running_guest_ip(&layout) {
        Ok(ip) => Some(ip),
        // The dashboard can outlive a management VM stopped by `service stop`.
        Err(Error::ShellNotRunning) if command == DevCommand::Stop => None,
        Err(error) => return Err(error),
    };
    let frontend = if matches!(command, DevCommand::Start | DevCommand::Restart) {
        let port = dashboard::port(&layout.managed_home).map_err(dev::Error::from)?;
        dashboard::check_port(&layout.managed_home, port).map_err(dev::Error::from)?;
        let source = dashboard::source(&layout.managed_home).map_err(dev::Error::from)?;
        Some((source, port))
    } else {
        None
    };
    if let Some(ip) = ip {
        dev::control(&layout, ip, command)?;
    }
    if command == DevCommand::Clean {
        dashboard::clean(&layout.managed_home).map_err(dev::Error::from)?;
        wait_for_dev_api(&layout)?;
        report!(
            "[PASS] installed release API: {}/",
            super::dev::instance::api_url(&layout.managed_home)
                .map_err(|source| super::dev::io_error("read development API port", source))?
        );
        return Ok(0);
    }
    if command != DevCommand::Start {
        dashboard::stop(&layout.managed_home).map_err(dev::Error::from)?;
    }
    if let Some((source, port)) = frontend {
        wait_for_dev_api(&layout)?;
        report!(
            "[PASS] API: {}/",
            super::dev::instance::api_url(&layout.managed_home)
                .map_err(|source| super::dev::io_error("read development API port", source))?
        );
        dashboard::start(&source, &layout.managed_home, port).map_err(dev::Error::from)?;
    }
    Ok(0)
}

fn run_stop() -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    if super::controller::active(&layout.managed_home) {
        super::controller::stop(&layout.managed_home)?;
        report!("[PASS] microManager: manually stopped (automatic wake blocked)");
        return Ok(0);
    }
    daemon::stop(&layout)?;
    report!("[PASS] launchd: stopped");
    Ok(0)
}

fn run_status() -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    if super::controller::active(&layout.managed_home) {
        return Ok(super::controller::print_status(&layout.managed_home)?);
    }
    let status = daemon::status(&layout)?;
    print_daemon_status(&status, &layout);
    print_log_paths(&layout);
    Ok(i32::from(!status.success()))
}

fn run_debug(options: debug::Options) -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    let private_logs = private_runtime(&layout.managed_home)?;
    let repair_available = private_logs.is_none() && repair::validate(&layout).is_ok();
    let mut report = debug::DebugReport::new(
        "macos",
        &layout.managed_home,
        options,
        &[
            ("daemon", "daemon.log"),
            ("console", "vm-console.log"),
            ("dashboard", "dev-dashboard.log"),
            ("provision", "guest-provision.log"),
        ],
    );
    report.capability = host_capability(&layout);
    match daemon::status(&layout) {
        Ok(status) => {
            let installed = daemon::paths(&layout)
                .is_ok_and(|paths| paths.plist.is_file() && paths.wrapper.is_file());
            report.service = if !installed {
                debug::Probe::fail(format!(
                    "managed launchd files are missing; {}",
                    match &private_logs {
                        Some(logs) =>
                            format!("inspect private development logs at {}", logs.display()),
                        None if repair_available => REPAIR_HINT.to_owned(),
                        None => INSTALL_HINT.to_owned(),
                    }
                ))
            } else if status.loaded {
                debug::Probe::pass("launchd agent loaded")
            } else {
                debug::Probe::fail(if private_logs.is_some() {
                    "launchd agent not loaded"
                } else {
                    "launchd agent not loaded; run `firecrab service start`"
                })
            };
            report.api = if installed && status.ready && status.api_reachable {
                debug::Probe::pass(format!(
                    "{}/",
                    super::dev::instance::api_url(&layout.managed_home).map_err(|source| {
                        super::dev::io_error("read development API port", source)
                    })?
                ))
            } else {
                debug::Probe::fail(
                    "local API is not ready for this managed home; inspect daemon and console logs",
                )
            };
            if installed && status.loaded && status.ready {
                let ip = status.detail.as_deref().and_then(manager_ip);
                report.guest = match ip {
                    Some(ip) => guest_units(&layout, ip),
                    None => debug::Probe::unavailable("daemon-ready has no valid management IP"),
                };
                if options.logs {
                    report.logs.push(debug::LogSource::guest(
                        "guest journal: firecrab-api + firecrab-helper",
                        ip.map_or_else(
                            || Err("management IP unavailable".to_string()),
                            |ip| guest_command(
                                &layout,
                                ip,
                                &format!(
                                    "journalctl --no-pager --output=short-iso -n {} -u firecrab-api -u firecrab-helper -u firecrab-net-helper",
                                    options.tail
                                ),
                            ),
                        ),
                        options.tail,
                    ));
                }
            } else {
                report.guest = debug::Probe::unavailable("management VM is not ready");
                if options.logs {
                    report.logs.push(debug::LogSource::guest(
                        "guest journal: firecrab-api + firecrab-helper",
                        Err("management VM is not running and was not started".to_string()),
                        options.tail,
                    ));
                }
            }
        }
        Err(error) => {
            report.service = debug::Probe::unavailable(error.to_string());
            report.guest = debug::Probe::unavailable("service status unavailable");
            report.api = debug::Probe::unavailable("service status unavailable");
        }
    }
    let guidance = private_logs
        .map(|logs| format!("inspect private development logs at {}", logs.display()))
        .or_else(|| repair_available.then(|| REPAIR_HINT.to_owned()));
    if let Some(guidance) = guidance {
        for probe in [&mut report.service, &mut report.guest, &mut report.api] {
            if probe.state != "pass" && !probe.detail.contains(&guidance) {
                probe.detail.push_str("; ");
                probe.detail.push_str(&guidance);
            }
        }
    }
    if let Err(error) = provision::require_guest_provisioned(&layout.managed_home) {
        report.guest = debug::Probe::fail(error.to_string());
        report.api =
            debug::Probe::fail("guest provisioning is incomplete; the local API cannot start");
    }
    if options.json {
        report!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        report!("{}", report.render_human());
    }
    Ok(0)
}

fn host_capability(layout: &lifecycle::Layout) -> debug::Capability {
    let sibling = helper_path(None, std::env::current_exe().ok().as_deref());
    let helper = std::env::var_os(HELPER_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if layout.helper_path().is_file() {
                layout.helper_path()
            } else {
                sibling
            }
        });
    let output = match ProcessCommand::new(&helper)
        .args(["doctor", "--json"])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            return debug::Capability::unavailable(format!(
                "could not run host capability helper {}: {error}",
                helper.display()
            ));
        }
    };
    match debug::Capability::from_json(&String::from_utf8_lossy(&output.stdout)) {
        Ok(capability) => capability,
        Err(error) => debug::Capability::unavailable(format!(
            "host capability helper returned no valid report: {error}"
        )),
    }
}

pub(super) fn management_ssh_arguments(
    home: &Path,
    session: ssh::Session,
) -> Result<Vec<OsString>, super::resource::Error> {
    let settings = ssh::load(home).map_err(|e| super::resource::Error::Invalid(e.to_string()))?;
    Ok(ssh::arguments(&home.join("runtime"), &settings, session))
}

/// A root shell in the management VM over its key-only SSH, or one command
/// run there as root.
fn run_shell(command: &[String]) -> Result<i32, Error> {
    use std::io::IsTerminal;

    let layout = lifecycle::Layout::from_process_env()?;
    let _lease = if super::controller::active(&layout.managed_home) {
        Some(super::controller::hold(&layout.managed_home)?)
    } else {
        None
    };
    let ip = running_guest_ip(&layout)?;
    let runtime = layout.managed_home.join("runtime");
    if !runtime.join("manager_ed25519").is_file() {
        return Err(Error::ShellCredentials(runtime));
    }
    let tty = command.is_empty() || io::stdin().is_terminal();
    let settings = ssh::load(&layout.managed_home)?;
    let status = ProcessCommand::new("/usr/bin/ssh")
        .args(ssh::arguments(&runtime, &settings, ssh::Session::Command))
        .args(shell_arguments(&runtime, ip, command, tty))
        .status()
        .map_err(Error::ShellSsh)?;
    let code = status.code().unwrap_or(1);
    if code == 255 {
        eprintln!("{REPAIR_HINT}");
    }
    Ok(code)
}

fn running_guest_ip(layout: &lifecycle::Layout) -> Result<std::net::IpAddr, Error> {
    let paths = daemon::paths(layout)?;
    let status = daemon::status(layout)?;
    let guest_marker = fs::read_to_string(&paths.manager_ready).unwrap_or_default();
    status
        .detail
        .as_deref()
        .and_then(manager_ip)
        .or_else(|| manager_ip(&guest_marker))
        .filter(|_| status.loaded)
        .ok_or(Error::ShellNotRunning)
}

pub(crate) fn guest_process(command: &[String]) -> Result<std::process::Command, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    let runtime = layout.managed_home.join("runtime");
    if !runtime.join("manager_ed25519").is_file() {
        return Err(Error::ShellCredentials(runtime));
    }
    let ip = running_guest_ip(&layout)?;
    let settings = ssh::load(&layout.managed_home)?;
    let mut process = ProcessCommand::new("/usr/bin/ssh");
    process
        .args(ssh::arguments(&runtime, &settings, ssh::Session::Command))
        .args(shell_arguments(&runtime, ip, command, false));
    Ok(process)
}

/// Non-interactive private input for native commands that operate in Linux.
pub(crate) fn run_guest_command(
    command: &[String],
    input: Option<std::fs::File>,
) -> Result<i32, Error> {
    let stdin = input
        .map(std::process::Stdio::from)
        .unwrap_or_else(std::process::Stdio::null);
    let status = guest_process(command)?
        .stdin(stdin)
        .status()
        .map_err(Error::ShellSsh)?;
    let code = status.code().unwrap_or(1);
    if code == 255 {
        eprintln!("{REPAIR_HINT}");
    }
    Ok(code)
}

/// OpenSSH parses an `-o` value again and expands percent tokens, even
/// when the entire value is passed as one process argument.
fn known_hosts_option(path: &Path) -> OsString {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let mut option = b"UserKnownHostsFile=\"".to_vec();
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'\\' | b'"' => option.push(b'\\'),
            b'%' => option.push(b'%'),
            _ => {}
        }
        option.push(byte);
    }
    option.push(b'"');
    OsString::from_vec(option)
}

/// `ssh` arguments for [`run_shell`]. ssh joins everything after the host
/// into one line for the remote shell, so each command argument is quoted to
/// arrive unchanged.
fn shell_arguments(
    runtime: &Path,
    ip: std::net::IpAddr,
    command: &[String],
    tty: bool,
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["-i".into(), runtime.join("manager_ed25519").into()];
    for option in [
        "BatchMode=yes",
        // The daemon trusts the guest's key the same way on first connect and
        // keeps it in the same file; a changed key is refused.
        "StrictHostKeyChecking=accept-new",
        "UpdateHostKeys=no",
        "LogLevel=ERROR",
    ] {
        arguments.extend(["-o".into(), option.into()]);
    }
    arguments.push("-o".into());
    arguments.push(known_hosts_option(&runtime.join("known_hosts")));
    if tty {
        arguments.push("-t".into());
    }
    arguments.push(format!("root@{ip}").into());
    if !command.is_empty() {
        let line: Vec<String> = command
            .iter()
            .map(|argument| format!("'{}'", argument.replace('\'', "'\\''")))
            .collect();
        arguments.push(line.join(" ").into());
    }
    arguments
}

fn manager_ip(marker: &str) -> Option<std::net::IpAddr> {
    marker
        .lines()
        .find_map(|line| line.strip_prefix("ip="))?
        .parse()
        .ok()
}

fn guest_units(layout: &lifecycle::Layout, ip: std::net::IpAddr) -> debug::Probe {
    match guest_command(
        layout,
        ip,
        "helper=firecrab-helper; if [ \"$(systemctl show --property=LoadState --value firecrab-helper.service)\" = not-found ]; then helper=firecrab-net-helper; fi; for unit in firecrab-api \"$helper\"; do systemctl is-active \"$unit\" || true; done",
    ) {
        Ok(states) => {
            let mut states = states.lines();
            let api = states.next().unwrap_or("unknown");
            let helper = states.next().unwrap_or("unknown");
            let detail = format!("firecrab-api={api}, firecrab-helper={helper}");
            if api == "active" && helper == "active" {
                debug::Probe::pass(detail)
            } else {
                debug::Probe::fail(detail)
            }
        }
        Err(error) => debug::Probe::unavailable(error),
    }
}

fn guest_command(
    layout: &lifecycle::Layout,
    ip: std::net::IpAddr,
    command: &str,
) -> Result<String, String> {
    let runtime = layout.managed_home.join("runtime");
    let key = runtime.join("manager_ed25519");
    let known_hosts = runtime.join("known_hosts");
    if !key.is_file() || !known_hosts.is_file() {
        return Err("management SSH credentials are not ready".to_string());
    }
    let settings = ssh::load(&layout.managed_home).map_err(|error| error.to_string())?;
    let output = ProcessCommand::new("/usr/bin/ssh")
        .args(ssh::arguments(&runtime, &settings, ssh::Session::Command))
        .arg("-i")
        .arg(&key)
        .args(["-o", "BatchMode=yes"])
        .args(["-o", "StrictHostKeyChecking=yes", "-o", "UpdateHostKeys=no"])
        .args(["-o", "LogLevel=ERROR"])
        .arg("-o")
        .arg(known_hosts_option(&known_hosts))
        .arg(format!("root@{ip}"))
        .arg(command)
        .output()
        .map_err(|error| format!("could not query management VM: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() {
        Ok(stdout)
    } else if !stdout.is_empty() {
        Err(stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

fn print_log_paths(layout: &lifecycle::Layout) {
    let runtime = layout.managed_home.join("runtime");
    report!("  logs: daemon {}", runtime.join("daemon.log").display());
    report!(
        "        console {}",
        runtime.join("vm-console.log").display()
    );
    report!(
        "        provision {}",
        runtime.join("guest-provision.log").display()
    );
}

fn print_daemon_status(status: &daemon::Status, layout: &lifecycle::Layout) {
    report!(
        "[{}] launchd: {}",
        if status.loaded { "PASS" } else { "FAILED" },
        if status.loaded {
            "loaded"
        } else {
            "not loaded"
        }
    );
    report!(
        "[{}] management_vm: {}",
        if status.ready { "PASS" } else { "FAILED" },
        status
            .detail
            .as_deref()
            .map(str::trim)
            .filter(|detail| !detail.is_empty())
            .unwrap_or("not ready")
            .replace('\n', ", ")
    );
    report!(
        "[{}] api: {}",
        if status.api_reachable {
            "PASS"
        } else {
            "FAILED"
        },
        if status.api_reachable {
            super::dev::instance::api_url(&layout.managed_home)
                .map(|url| format!("{url}/"))
                .unwrap_or_else(|error| format!("invalid development API state: {error}"))
        } else {
            "unreachable".to_owned()
        }
    );
    if !status.success() {
        match private_runtime(&layout.managed_home) {
            Ok(Some(logs)) => report!(
                "Recovery: inspect private development logs at {}",
                logs.display()
            ),
            Ok(None) if repair::validate(layout).is_ok() => report!("{REPAIR_HINT}"),
            Ok(None) => {}
            Err(error) => report!("{error}"),
        }
    }
}

fn ensure_guest_provisioned(
    layout: &lifecycle::Layout,
    prepared: &provision::PreparedLayout,
) -> Result<String, Error> {
    let failed = prepared.provision_marker.with_file_name("provision.failed");
    if failed.is_file() {
        fs::remove_file(&failed).map_err(|source| lifecycle::Error::Io {
            action: "clear prior provisioning failure",
            path: failed,
            source,
        })?;
    }
    if let Some(result) = provision::guest_result(prepared)? {
        report!("[PASS] guest: Debian provisioning (preserved)");
        return Ok(result);
    }
    // A stale "complete" would start the power-off clock before the guest boots.
    let phase = prepared.provision_marker.with_file_name("provision.phase");
    match fs::remove_file(&phase) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(lifecycle::Error::Io {
                action: "clear prior provisioning phase",
                path: phase,
                source,
            }
            .into());
        }
    }

    report!("[BOOT] Debian EFI provisioning VM");
    let log = prepared
        .provision_marker
        .with_file_name("guest-provision.log");
    managed_home::reject_symlink_components(&log)?;
    let mut output =
        provision_log::Output::new(log.clone()).map_err(|source| lifecycle::Error::Io {
            action: "read provisioning log",
            path: log.clone(),
            source,
        })?;
    report!("[LOGS] provisioning: {}", log.display());
    let helper = layout.helper_path();
    let mut child = ProcessCommand::new(&helper)
        .arg("provision")
        .env("FIRECRAB_MICROMANAGER_HOME", &layout.managed_home)
        .spawn()
        .map_err(|source| Error::ProvisionHelper {
            path: helper.clone(),
            source,
        })?;
    let run = wait_for_provisioning(
        &mut child,
        || {
            output.print_new(false);
            provision::guest_finished(prepared)
        },
        PROVISION_POWEROFF_GRACE,
        PROVISION_STOP_GRACE,
    );
    // The final output can arrive between the last poll and helper exit.
    output.print_new(true);
    let run = run.map_err(|source| Error::ProvisionHelper {
        path: helper,
        source,
    })?;
    match run {
        ProvisionRun::Exited(status) if !status.success() => {
            return Err(Error::ProvisionExit(status));
        }
        ProvisionRun::Exited(_) => {}
        ProvisionRun::Stopped => report!(
            "[WARNING] guest: provisioning finished but the VM did not power off within {}s; stopped it",
            PROVISION_POWEROFF_GRACE.as_secs()
        ),
    }
    // A stopped run still has to have left the success marker behind.
    let result = provision::guest_result(prepared)?.ok_or(Error::MissingProvisionMarker)?;
    report!("[PASS] guest: Debian provisioning");
    Ok(result)
}

#[derive(Debug)]
enum ProvisionRun {
    Exited(ExitStatus),
    /// The guest finished its script but never powered off, so the helper was stopped.
    Stopped,
}

fn wait_for_provisioning(
    child: &mut Child,
    mut guest_finished: impl FnMut() -> bool,
    poweroff_grace: Duration,
    stop_grace: Duration,
) -> io::Result<ProvisionRun> {
    let mut finished_at = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(ProvisionRun::Exited(status));
        }
        let finished = guest_finished();
        match finished_at {
            None if finished => finished_at = Some(Instant::now()),
            Some(at) if Instant::now().duration_since(at) >= poweroff_grace => break,
            _ => {}
        }
        thread::sleep(PROVISION_POLL);
    }
    // The helper turns SIGTERM into a VZ stop request; SIGKILL ends it outright.
    let _ = ProcessCommand::new("/bin/kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    let asked = Instant::now();
    while asked.elapsed() < stop_grace {
        if child.try_wait()?.is_some() {
            return Ok(ProvisionRun::Stopped);
        }
        thread::sleep(PROVISION_POLL);
    }
    let _ = child.kill();
    child.wait()?;
    Ok(ProvisionRun::Stopped)
}

fn run_uninstall(purge: bool) -> Result<i32, Error> {
    let layout = lifecycle::Layout::from_process_env()?;
    if purge {
        lifecycle::validate_purge(&layout)?;
    }
    super::controller::uninstall(&layout.managed_home)?;
    dashboard::stop(&layout.managed_home).map_err(dev::Error::from)?;
    daemon::uninstall(&layout)?;
    lifecycle::uninstall_at(&layout, purge)?;
    report!("microManager uninstalled");
    if purge {
        report!("  purged managed data: {}", layout.managed_home.display());
    } else {
        report!(
            "  preserved managed data: {}",
            layout.managed_home.display()
        );
    }
    Ok(0)
}

fn same_file(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn resolve_helper_source(
    override_path: Option<OsString>,
    current_exe: Option<&Path>,
    path: Option<OsString>,
) -> Result<PathBuf, Error> {
    let candidate = helper_path(override_path, current_exe);
    if candidate.is_file() {
        return Ok(candidate);
    }
    if candidate == Path::new(HELPER_NAME)
        && let Some(path) = path
        && let Some(found) = std::env::split_paths(&path)
            .map(|directory| directory.join(HELPER_NAME))
            .find(|candidate| candidate.is_file())
    {
        return Ok(found);
    }
    Err(Error::MissingHelper(candidate))
}

fn run_with_helper(helper: &Path, command: &Command) -> Result<i32, Error> {
    let arguments = command_arguments(command);
    let status = ProcessCommand::new(helper)
        .args(arguments)
        .status()
        .map_err(|source| Error::Spawn {
            path: helper.to_owned(),
            source,
        })?;
    Ok(status.code().unwrap_or(1))
}

fn helper_path(override_path: Option<OsString>, current_exe: Option<&Path>) -> PathBuf {
    if let Some(override_path) = override_path.filter(|value| !value.is_empty()) {
        return PathBuf::from(override_path);
    }
    if let Some(sibling) = current_exe
        .and_then(Path::parent)
        .map(|directory| directory.join(HELPER_NAME))
        .filter(|path| path.is_file())
    {
        return sibling;
    }
    PathBuf::from(HELPER_NAME)
}

fn command_arguments(command: &Command) -> Vec<OsString> {
    match command {
        Command::Repair => unreachable!("repair is handled by the CLI"),
        Command::Install { .. }
        | Command::Reinstall { .. }
        | Command::Uninstall { .. }
        | Command::Start
        | Command::Stop
        | Command::Restart
        | Command::Status
        | Command::Debug { .. }
        | Command::Resource { .. }
        | Command::ResourceServer { .. }
        | Command::ResourceApply { .. }
        | Command::Dev { .. }
        | Command::Shell { .. }
        | Command::ForwardPorts { .. } => {
            unreachable!("lifecycle and relay commands do not invoke the native helper")
        }
        Command::Settings { .. } | Command::Controller { .. } => {
            unreachable!("host controller commands do not invoke the native helper")
        }
        Command::Doctor { json } => {
            let mut arguments = vec![OsString::from("doctor")];
            if *json {
                arguments.push(OsString::from("--json"));
            }
            arguments
        }
        Command::Validate => vec![OsString::from("validate")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn installation_manifest_rejects_foreign_or_missing_private_ownership() {
        let directory = tempfile::tempdir().unwrap();
        let instance = super::super::dev::instance::test_instance(
            directory.path(),
            "0123456789abcdef",
            36001,
            36002,
        );
        let record = instance.managed_home.join("dev-instance.json");
        let mut foreign = instance.clone();
        foreign.managed_home = instance.primary_home.clone();
        fs::write(&record, serde_json::to_vec(&foreign).unwrap()).unwrap();
        assert!(installation_manifest(&instance.managed_home).is_err());
        fs::remove_file(record).unwrap();
        assert!(installation_manifest(&instance.managed_home).is_err());
        assert!(!instance.primary_home.exists());
    }

    #[test]
    fn service_runtime_failures_recommend_repair() {
        for error in [
            Error::Daemon(daemon::Error::ReadyTimeout(10)),
            Error::Daemon(daemon::Error::StopTimeout(40)),
            Error::Daemon(daemon::Error::Launchctl {
                action: "bootstrap",
                detail: "Input/output error".to_string(),
            }),
            Error::Daemon(daemon::Error::InvalidMarker("missing IP".to_string())),
            Error::Dev(dev::Error::GuestNotReady),
            Error::Dev(dev::Error::GuestSshUnavailable {
                ip: "192.0.2.7".parse().unwrap(),
                detail: "kex_exchange_identification: read: Connection reset by peer".to_string(),
            }),
            Error::Dev(dev::Error::GuestSshInterrupted("source upload")),
            Error::Dev(dev::Error::GuestFilesystemUnhealthy(
                "read-only root".into(),
            )),
            Error::Dev(dev::Error::LocalApiUnavailable),
        ] {
            assert_eq!(error.recovery_hint(), Some(REPAIR_HINT), "{error}");
        }
    }

    #[test]
    fn source_provisioning_and_repair_failures_keep_their_own_guidance() {
        for error in [
            Error::Dev(dev::Error::Checkout {
                path: PathBuf::from("/missing"),
                detail: "not a checkout".to_string(),
            }),
            Error::Dev(dev::Error::Command("guest development build/deployment")),
            Error::Provision(provision::Error::GuestProvision("incomplete".to_string())),
            Error::ShellCredentials(PathBuf::from("/missing")),
            Error::Repair(repair::Error::Unhealthy("SSH unavailable".to_string())),
        ] {
            assert_eq!(error.recovery_hint(), None, "{error}");
        }
    }

    #[test]
    fn private_runtime_errors_point_to_their_logs_without_primary_lifecycle_commands() {
        let directory = tempfile::tempdir().unwrap();
        let instance = super::super::dev::instance::test_instance(
            directory.path(),
            "0123456789abcdef",
            45121,
            45122,
        );
        let logs = private_runtime(&instance.managed_home).unwrap().unwrap();
        for error in [
            Error::ShellNotRunning,
            Error::ShellCredentials(instance.managed_home.join("runtime/manager_ed25519")),
            Error::Dev(dev::Error::GuestNotReady),
            Error::Dev(dev::Error::GuestSshUnavailable {
                ip: "192.0.2.7".parse().unwrap(),
                detail: "connection reset by peer".to_owned(),
            }),
            Error::Dev(dev::Error::GuestSshInterrupted("source upload")),
            Error::Dev(dev::Error::GuestFilesystemUnhealthy(
                "read-only root".into(),
            )),
            Error::Dev(dev::Error::LocalApiUnavailable),
            Error::Daemon(daemon::Error::ReadyTimeout(120)),
            Error::Lifecycle(lifecycle::Error::AlreadyInstalled(
                instance.install_dir.clone(),
            )),
            Error::Repair(repair::Error::MissingFile(
                instance.install_dir.join("firecrab"),
            )),
            Error::Repair(repair::Error::NotExecutable(
                instance.install_dir.join("firecrab"),
            )),
            Error::Repair(repair::Error::Unhealthy("API unavailable".into())),
        ] {
            let private = error.private_development(logs.clone());
            let message = private.to_string();
            assert_eq!(private.recovery_hint(), None);
            assert!(message.contains(logs.to_str().unwrap()), "{message}");
            for action in ["start", "repair", "reinstall", "install", "debug"] {
                assert!(
                    !message.contains(&format!("firecrab service {action}")),
                    "{message}"
                );
            }
        }
        let private_guidance = development_logs(&instance.managed_home).unwrap();
        assert!(private_guidance.contains(logs.to_str().unwrap()));
        assert!(!private_guidance.contains("firecrab service debug"));
        assert!(
            development_logs(&instance.primary_home)
                .unwrap()
                .contains("firecrab service debug")
        );
        fs::write(instance.managed_home.join("dev-instance.json"), b"invalid").unwrap();
        assert!(development_logs(&instance.managed_home).is_err());
    }
    fn shell_ip() -> std::net::IpAddr {
        "192.0.2.7".parse().unwrap()
    }

    #[test]
    fn openssh_preserves_known_host_paths_with_spaces_quotes_and_percent_tokens() {
        for path in [
            "/Users/test/Library/Application Support/Firecrab/runtime/known_hosts",
            "/tmp/tab\tquote\"single'back\\slash%h/known_hosts",
        ] {
            let output = ProcessCommand::new("/usr/bin/ssh")
                .args(["-G", "-T", "-o"])
                .arg(known_hosts_option(Path::new(path)))
                .arg("192.0.2.7")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let config = String::from_utf8(output.stdout).unwrap();
            let actual = config
                .lines()
                .find_map(|line| line.strip_prefix("userknownhostsfile "))
                .unwrap();
            assert_eq!(actual, path);
        }
    }

    #[test]
    fn the_shell_is_an_interactive_root_login_over_the_management_key() {
        let runtime = Path::new("/managed/runtime");
        let arguments = shell_arguments(runtime, shell_ip(), &[], true);
        let text: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        assert_eq!(text[..2], ["-i", "/managed/runtime/manager_ed25519"]);
        assert!(text.contains(&"-t".to_owned()));
        assert!(text.contains(&"StrictHostKeyChecking=accept-new".to_owned()));
        assert!(text.contains(&"UserKnownHostsFile=\"/managed/runtime/known_hosts\"".to_owned()));
        assert_eq!(text.last().unwrap(), "root@192.0.2.7");
    }

    #[test]
    fn a_shell_command_reaches_the_guest_with_each_argument_intact() {
        let runtime = Path::new("/managed/runtime");
        let command = ["sh", "-c", "echo it's here"].map(String::from);
        let arguments = shell_arguments(runtime, shell_ip(), &command, false);
        let text: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        assert!(!text.contains(&"-t".to_owned()), "no terminal without one");
        let at = text
            .iter()
            .position(|argument| argument == "root@192.0.2.7")
            .unwrap();
        // ssh joins its remaining arguments into one remote shell line, so
        // each argument is quoted for that shell.
        assert_eq!(text[at + 1..], ["'sh' '-c' 'echo it'\\''s here'"]);
    }

    #[test]
    fn debug_accepts_only_an_ip_from_the_ready_marker() {
        assert_eq!(
            manager_ip("vm_pid=42\nip=192.0.2.7\ntunnel_pid=43\n"),
            Some("192.0.2.7".parse().unwrap())
        );
        assert_eq!(manager_ip("ip=bad address\n"), None);
    }
    #[derive(Parser)]
    struct TestCli {
        #[command(subcommand)]
        command: Command,
    }

    #[test]
    fn explicit_helper_override_wins() {
        assert_eq!(
            helper_path(Some(OsString::from("/tmp/custom-helper")), None),
            Path::new("/tmp/custom-helper")
        );
    }

    #[test]
    fn sibling_helper_wins_before_path_lookup() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("firecrab");
        let helper = directory.path().join(HELPER_NAME);
        std::fs::write(&helper, b"helper").unwrap();
        assert_eq!(helper_path(None, Some(&executable)), helper);
    }

    #[test]
    fn missing_sibling_falls_back_to_path_name() {
        assert_eq!(
            helper_path(None, Some(Path::new("/tmp/firecrab"))),
            Path::new(HELPER_NAME)
        );
    }

    #[test]
    fn helper_exit_code_is_forwarded() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join(HELPER_NAME);
        std::fs::write(&helper, b"#!/bin/sh\nexit 7\n").unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();

        let code = run_with_helper(&helper, &Command::Doctor { json: false }).unwrap();
        assert_eq!(code, 7);
    }

    fn provisioning(script: &str) -> Child {
        ProcessCommand::new("/bin/sh")
            .args(["-c", script])
            .spawn()
            .unwrap()
    }

    const SHORT: Duration = Duration::from_millis(300);

    #[test]
    fn a_helper_that_exits_is_reported_as_is() {
        let mut child = provisioning("exit 3");
        let run = wait_for_provisioning(&mut child, || true, SHORT, SHORT).unwrap();
        assert!(matches!(run, ProvisionRun::Exited(status) if status.code() == Some(3)));
    }

    #[test]
    fn a_running_guest_is_never_stopped_before_it_finishes() {
        // Stands in for a guest that is still provisioning: it exits on its own.
        let mut child = provisioning("sleep 1; exit 0");
        let mut reports = 0;
        let run = wait_for_provisioning(
            &mut child,
            || {
                reports += 1;
                false
            },
            SHORT,
            SHORT,
        )
        .unwrap();
        assert!(matches!(run, ProvisionRun::Exited(status) if status.success()));
        assert!(
            reports > 1,
            "pending provisioning must keep reporting progress"
        );
    }

    #[test]
    fn a_finished_guest_that_never_powers_off_is_asked_to_stop() {
        let mut child = provisioning("exec sleep 600");
        let started = Instant::now();
        let run =
            wait_for_provisioning(&mut child, || true, SHORT, Duration::from_secs(30)).unwrap();
        assert!(matches!(run, ProvisionRun::Stopped));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "SIGTERM ended it well before the kill deadline"
        );
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn a_helper_that_ignores_the_stop_request_is_killed() {
        let mut child = provisioning("trap '' TERM; while :; do sleep 1; done");
        let run = wait_for_provisioning(&mut child, || true, SHORT, SHORT).unwrap();
        assert!(matches!(run, ProvisionRun::Stopped));
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn same_file_recognizes_canonical_and_symlink_paths() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("firecrab");
        let alias = directory.path().join("firecrab-alias");
        fs::write(&binary, b"binary").unwrap();
        symlink(&binary, &alias).unwrap();
        assert!(same_file(&binary, &binary));
        assert!(same_file(&binary, &alias));
        assert!(!same_file(&binary, &directory.path().join("missing")));
    }

    #[test]
    fn doctor_and_vm_commands_preserve_arguments() {
        let doctor = TestCli::try_parse_from(["test", "doctor", "--json"]).unwrap();
        assert_eq!(
            command_arguments(&doctor.command),
            [OsString::from("doctor"), OsString::from("--json")]
        );

        let validate = TestCli::try_parse_from(["test", "validate"]).unwrap();
        assert_eq!(command_arguments(&validate.command), ["validate"]);

        assert!(TestCli::try_parse_from(["test", "run"]).is_err());

        assert!(TestCli::try_parse_from(["test", "validate", "--kernel", "/tmp/Image"]).is_err());
    }
}
