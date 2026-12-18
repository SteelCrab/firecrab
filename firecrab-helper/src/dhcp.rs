//! DHCP for guest VMs: a `dnsmasq` child process bound only to the Firecrab
//! bridge (`fcbr0`), handing out the exact IP each VM's IPAM lease already
//! reserved (MAC-keyed static reservations, no dynamic pool). Legacy networks
//! forward DNS to the host resolver. Private networks use a separate daemon
//! without upstreams; their local name view is shared within that group. Private
//! VM names follow IPAM reservations, independently of guest DHCP renewal.
//! Reservations are rewritten as one full snapshot per `sync_dhcp_leases` call — write, validate, atomically
//! swap, reload — never edited in place.

use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use firecrab_api_types::MicroNetworkDnsMode;
use firecrab_helper_protocol::network::{
    DhcpLeaseEntry, Ipv6AddressMode, MacAddr, MicroNetworkSpec, guest_hostname,
};
use thiserror::Error;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(test)]
#[path = "dhcp_private_dns_tests.rs"]
mod private_dns_tests;

/// Where the live host-reservation file lives; `sync_dhcp_leases` only ever
/// replaces it via an atomic rename, never edits it in place.
const HOSTS_FILE: &str = "/run/firecrab/dnsmasq-hosts.conf";
/// dnsmasq starts as root but normally drops to an unprivileged account
/// before it handles SIGHUP.  The reservation snapshot has to remain
/// readable by that account when a later sync atomically replaces it.
/// It only contains MAC/IP/hostname mappings, not credentials.
const DNSMASQ_READABLE_MODE: u32 = 0o644;

/// Failure modes for syncing DHCP reservations or (re)starting dnsmasq.
#[derive(Debug, Error)]
pub enum DhcpError {
    /// The persisted Pipe manifest cannot supply a valid internal DNS snapshot.
    #[error("failed to read internal service routes: {0}")]
    ServiceRoutes(String),
    /// Couldn't write the candidate hosts file.
    #[error("failed to write DHCP hosts file {path}")]
    Write {
        /// The path that couldn't be written.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't rename the validated candidate onto the live path.
    #[error("failed to swap in the new DHCP hosts file at {path}")]
    Swap {
        /// The live path the candidate couldn't be renamed onto.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't spawn `dnsmasq` (or, during validation, itself).
    #[error("failed to spawn dnsmasq")]
    Spawn(#[source] io::Error),
    /// `dnsmasq --test` rejected the generated config.
    #[error("dnsmasq rejected the generated config: {stderr}")]
    ConfigInvalid {
        /// dnsmasq's stderr output.
        stderr: String,
    },
    /// Couldn't signal the running dnsmasq process to reload.
    #[error("failed to reload the running dnsmasq process")]
    Reload(#[source] io::Error),
    /// A stale address could not be retired safely.
    #[error("failed to retire DHCP lease {ip}: {reason}")]
    StaleLease {
        /// The address that still has an active DHCP lease.
        ip: Ipv4Addr,
        /// Why cleanup could not be confirmed.
        reason: String,
    },
    /// The resolver's lease database cannot be read for reconciliation.
    #[error("cannot read resolver lease database {path}: {source}")]
    LeaseDatabase {
        /// The expected resolver-owned lease file.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// More than one independent failure, none of which may hide the others.
    /// Pool sync returns this for reservation/daemon errors. Lease retirement
    /// uses it when several stale leases fail; a single lease keeps [`Self::StaleLease`].
    #[error("{0}")]
    Collected(String),
    /// A new dnsmasq exited before it could serve the snapshot.
    #[error("dnsmasq exited during startup: {0}")]
    Exited(String),
    /// Couldn't inspect the supervised dnsmasq process.
    #[error("failed to inspect the running dnsmasq process")]
    Inspect(#[source] io::Error),
}

/// Operator-installed bus policy. The copy staged under the package prefix
/// does not grant ownership until it is installed on the system bus.
const DBUS_POLICY_FILE: &str = "/etc/dbus-1/system.d/firecrab-dhcp-control.conf";
/// GetVersion probes before DeleteDhcpLease is abandoned for DHCPRELEASE.
const BUS_NAME_ATTEMPTS: usize = 5;
/// First wait after the bus name is missing. Later waits double, up to the cap.
const BUS_READY_STEP: Duration = Duration::from_millis(20);
const BUS_READY_CAP: Duration = Duration::from_millis(200);
/// How long a replaced daemon may take to exit before DeleteDhcpLease is refused.
const ORPHAN_EXIT_BOUND: Duration = Duration::from_millis(1_000);
const ORPHAN_EXIT_STEP: Duration = Duration::from_millis(20);
/// Two identical reads are required. A single empty or partial rewrite is not success.
const LEASE_READ_ATTEMPTS: usize = 8;
const LEASE_READ_PAUSE: Duration = Duration::from_millis(5);
/// Best-effort retirement for one pool: readiness probes, `DeleteDhcpLease`,
/// and DHCPRELEASE. The API drops the helper call at about 5s. Two pools, the
/// orphan-exit wait, and the startup probe also run in that window, so this
/// slice stays short. A resolver that answers the first probe is not delayed.
const RETIREMENT_BUDGET: Duration = Duration::from_millis(750);
/// Stop bus-name probes while this much of [`RETIREMENT_BUDGET`] remains so
/// deletion or DHCPRELEASE can still start inside the same bound.
const RETIREMENT_RESERVE: Duration = Duration::from_millis(200);
/// Operator or image override. Used when it exists; a missing file is not
/// an error and the distro file below is read instead.
const SYSTEM_BUS_CONF: &str = "/etc/dbus-1/system.conf";
/// Distro system bus config. dbus-daemon's compiled-in default.
const DISTRO_BUS_CONF: &str = "/usr/share/dbus-1/system.conf";
/// How many nested `<include>` / `<includedir>` steps are followed. The main
/// file is depth 0. A deeper chain, or a cycle, means ownership is unknown.
const MAX_BUS_INCLUDE_DEPTH: usize = 16;

/// Where a host interaction is reported. Production prints it; tests record it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReportLevel {
    Warn,
    Error,
}

/// One finished child command. `status` is the `ExitStatus` display text.
#[derive(Debug)]
struct Captured {
    success: bool,
    stdout: String,
    stderr: String,
    status: String,
}

/// Host commands the resolver-native path has to issue. Tests supply a fake
/// so the decisions can run without dnsmasq, D-Bus, or a network namespace.
trait HostOps: Send + Sync {
    fn report(&self, level: ReportLevel, message: &str);

    /// Program actually executed by [`spawn_resolver`]. Tests point this
    /// at `/bin/false` so a mistaken restart cannot start a real dnsmasq.
    fn resolver_program(&self) -> String {
        "dnsmasq".to_owned()
    }

    async fn run(&self, program: &str, args: &[String]) -> io::Result<Captured>;

    /// Run `program` and keep its output. When `timeout` elapses first the
    /// child is killed and reaped, and the error kind is
    /// [`io::ErrorKind::TimedOut`]. A zero timeout does not start it.
    /// The wait is asynchronous and does not block the runtime.
    async fn run_bounded(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> io::Result<Captured>;

    /// `true` once `pid` can no longer own a bus name (exited or zombie).
    async fn process_gone(&self, pid: u32) -> bool;

    fn read_to_string<'a>(
        &'a self,
        path: &'a Path,
    ) -> impl Future<Output = io::Result<String>> + Send + 'a;

    /// `*.conf` entries in a directory, if the directory can be listed.
    /// `NotFound` means the directory is absent and contributes no rules.
    fn list_files<'a>(
        &'a self,
        directory: &'a Path,
    ) -> impl Future<Output = io::Result<Vec<PathBuf>>> + Send + 'a {
        async move {
            let _ = directory;
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "policy directory is not listed",
            ))
        }
    }

    /// Host SELinux state. `if_selinux_enabled="yes"` bus includes are
    /// followed only when this is true. `selinux_root_relative="yes"`
    /// fragments are context maps and are never followed.
    fn selinux_enabled(&self) -> bool;
}

/// Real processes and the real filesystem.
struct SystemPlatform;

impl HostOps for SystemPlatform {
    fn report(&self, level: ReportLevel, message: &str) {
        match level {
            ReportLevel::Warn => eprintln!("[WARN] {message}"),
            ReportLevel::Error => eprintln!("[ERROR] {message}"),
        }
    }

    async fn run(&self, program: &str, args: &[String]) -> io::Result<Captured> {
        let output = Command::new(program)
            .args(args)
            .kill_on_drop(true)
            .output()
            .await?;
        Ok(Captured {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            status: output.status.to_string(),
        })
    }

    async fn run_bounded(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> io::Result<Captured> {
        if timeout.is_zero() {
            return Err(budget_timeout(program));
        }
        let mut child = Command::new(program)
            .args(args)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        finish_bounded_child(&mut child, timeout, program).await
    }

    async fn process_gone(&self, pid: u32) -> bool {
        // SAFETY: signal 0 sends nothing; it only probes whether `pid` exists
        // and is signalable, per kill(2).
        if unsafe { libc::kill(pid as i32, 0) } != 0 {
            return true;
        }
        match tokio::fs::read_to_string(format!("/proc/{pid}/stat")).await {
            Ok(stat) => proc_state(&stat) == Some('Z'),
            // Unreadable /proc means the process is already gone.
            Err(_) => true,
        }
    }

    async fn read_to_string(&self, path: &Path) -> io::Result<String> {
        tokio::fs::read_to_string(path).await
    }

    async fn list_files(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        let mut entries = tokio::fs::read_dir(directory).await?;
        let mut paths = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("conf") {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }

    fn selinux_enabled(&self) -> bool {
        Path::new("/sys/fs/selinux/enforce").exists()
    }
}

fn budget_timeout(program: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("{program} exceeded the retirement budget"),
    )
}

/// Wait for `child`, or kill and reap it when `timeout` elapses. Dropping
/// the wait does not reap, so the timeout path always calls `kill`, which
/// signals and waits. Pipes are read only after a normal exit; a helper
/// that fills them and stalls is killed by the same deadline.
async fn finish_bounded_child(
    child: &mut Child,
    timeout: Duration,
    program: &str,
) -> io::Result<Captured> {
    if timeout.is_zero() {
        reap_after_kill(child).await?;
        return Err(budget_timeout(program));
    }
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => {
            let stdout = read_child_pipe(&mut child.stdout).await?;
            let stderr = read_child_pipe(&mut child.stderr).await?;
            Ok(Captured {
                success: status.success(),
                stdout,
                stderr,
                status: status.to_string(),
            })
        }
        Ok(Err(error)) => Err(error),
        Err(_elapsed) => {
            reap_after_kill(child).await?;
            Err(budget_timeout(program))
        }
    }
}

async fn read_child_pipe(pipe: &mut Option<impl AsyncReadExt + Unpin>) -> io::Result<String> {
    let mut buf = Vec::new();
    if let Some(pipe) = pipe.as_mut() {
        pipe.read_to_end(&mut buf).await?;
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn reap_after_kill(child: &mut Child) -> io::Result<()> {
    match child.kill().await {
        Ok(()) => Ok(()),
        // Already exited, or the dropped wait reaped it before the kill.
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(()),
        Err(error) => Err(error),
    }
}

/// Two independent single-writer pools keep private answers out of the legacy
/// forwarding cache. Adding a private network leaves legacy runtime files and
/// the supervised/orphaned legacy daemon untouched.
#[derive(Debug)]
pub struct DhcpActor {
    /// Existing forwarding daemon and its unchanged runtime paths.
    legacy: DhcpPool,
    /// Separate no-upstream daemon shared only by private DNS networks.
    private: DhcpPool,
}

/// One resolver process owns only networks with this immutable DNS posture.
#[derive(Debug)]
struct DhcpPool {
    /// Lease revision, process and exact inputs last acknowledged by this pool.
    state: Mutex<DhcpState>,
    /// Derives all owned PID/config/lease/service-host files for this pool.
    hosts_path: PathBuf,
    /// Committed deployment routes supply the reloadable local DNS names.
    manifest_path: PathBuf,
    /// Immutable partition key; a lease belongs only to its network's pool.
    mode: MicroNetworkDnsMode,
}

#[derive(Debug, Default)]
struct DhcpState {
    /// The supervised dnsmasq child, once first spawned.
    child: Option<Child>,
    /// Lease generation of the snapshot currently applied, if any.
    applied_revision: Option<u64>,
    /// Retained so a delayed older request can repair service drift without
    /// rolling back the newest successfully applied reservations.
    applied_leases: Vec<DhcpLeaseEntry>,
    /// The MicroNetwork set the running dnsmasq's base config was rendered
    /// for. dnsmasq only reads its main config file at startup — SIGHUP
    /// re-reads the `dhcp-hostsfile` and nothing else — so a network being
    /// created or deleted has to restart the process, not just reload it.
    served_networks: Option<Vec<MicroNetworkSpec>>,
    /// Resolver pid signaled during a native restart that was not observed
    /// to exit. Native deletion stays off until a later sync sees this pid
    /// gone; otherwise `DeleteDhcpLease` can hit the previous bus-name owner.
    unresolved_predecessor: Option<u32>,
    /// A D-Bus-enabled start exited before it could serve. Later syncs keep
    /// the non-D-Bus resolver instead of replacing a working daemon again.
    dbus_start_failed: bool,
}

impl DhcpActor {
    /// Creates both pools without starting either resolver.
    pub fn new() -> Self {
        let manifest =
            PathBuf::from(std::env::var_os("CONFDIR").unwrap_or_else(|| "/etc/firecrab".into()))
                .join("pipe/manifest.json");
        Self::at(PathBuf::from(HOSTS_FILE), manifest)
    }

    /// Paths for the legacy pool remain byte-for-byte compatible with older releases.
    fn at(hosts: PathBuf, manifest: PathBuf) -> Self {
        Self {
            legacy: DhcpPool {
                state: Mutex::default(),
                hosts_path: hosts.clone(),
                manifest_path: manifest.clone(),
                mode: MicroNetworkDnsMode::LegacyForward,
            },
            private: DhcpPool {
                state: Mutex::default(),
                hosts_path: hosts.with_file_name("dnsmasq-private-hosts.conf"),
                manifest_path: manifest,
                mode: MicroNetworkDnsMode::PrivateOnly,
            },
        }
    }
}

impl Default for DhcpActor {
    fn default() -> Self {
        Self::new()
    }
}

/// Renders `leases` into dnsmasq's `dhcp-host=` reservation file format,
/// tagging each with its deterministic guest hostname (see
/// [`guest_hostname`]) so the guest picks it up from DHCP option 12.
/// Drops a v6 reservation unless that lease sits in a DHCPv6 network.
/// SLAAC guests derive the address from the RA; putting it in
/// `dhcp-hostsfile` would describe an assignment dnsmasq never makes.
fn dhcpv6_reservations_only(
    leases: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
) -> Vec<DhcpLeaseEntry> {
    leases
        .iter()
        .copied()
        .map(|mut lease| {
            let dhcpv6 = micro_networks
                .iter()
                .find(|network| network.contains(lease.ipv4))
                .and_then(|network| network.ipv6.as_ref())
                .is_some_and(|ipv6| ipv6.address_mode == Ipv6AddressMode::Dhcpv6);
            if !dhcpv6 {
                lease.ipv6 = None;
            }
            lease
        })
        .collect()
}

fn render_hosts_file(leases: &[DhcpLeaseEntry]) -> String {
    let mut rendered = String::new();
    for lease in leases {
        // No `dhcp-host=` prefix: unlike a plain `--conf-file`, dnsmasq's
        // `--dhcp-hostsfile` expects the bare `mac,ip,hostname` triplet per
        // line — the prefix (valid in a real conf file) makes it try to
        // parse the literal text "dhcp-host" as the leading MAC/hex field
        // and reject the whole file with "bad hex constant", silently
        // dropping every reservation.
        // A dual-stack reservation carries the v6 address in the brackets
        // dnsmasq uses to tell the two families apart on one line; a
        // v4-only lease renders exactly the line it always did.
        let ipv6 = match lease.ipv6 {
            Some(ipv6) => format!("[{ipv6}],"),
            None => String::new(),
        };
        rendered.push_str(&format!(
            "{},{},{}{}\n",
            lease.mac,
            lease.ipv4,
            ipv6,
            guest_hostname(lease.vm_id)
        ));
    }
    rendered
}

/// DHCP host declarations enter DNS only after negotiation. Private names must
/// also survive an expired dynamic lease or a resolver restart without a guest.
fn render_vm_hosts_file(leases: &[DhcpLeaseEntry]) -> String {
    let mut rendered = String::new();
    for lease in leases {
        let name = guest_hostname(lease.vm_id);
        rendered.push_str(&format!("{} {name} {name}.internal\n", lease.ipv4));
        if let Some(ipv6) = lease.ipv6 {
            rendered.push_str(&format!("{ipv6} {name} {name}.internal\n"));
        }
    }
    rendered
}

/// Force-releases dnsmasq's active lease for any `(ip, mac)` pair its own
/// lease database (`active_leases`) has that `current` doesn't — i.e. an IP
/// whose active lease belongs to a MAC that no longer holds the static
/// reservation for it (typically: freed by a deleted VM and immediately
/// handed to a new one, since this project's IPAM reuses addresses right
/// away). Needed because the static `dhcp-hostsfile` reservations this
/// module manages only take effect for *new* DHCP negotiations — reloading
/// a changed reservation via SIGHUP does not invalidate an already-active
/// lease. Reading the lease file back (rather than diffing against
/// whatever snapshot this process last applied) also catches leases still
/// active from a *previous* net-helper/dnsmasq lifetime — the lease
/// database is a file on disk, read back in on every dnsmasq spawn,
/// unaffected by our own process restarting. Without this, a stale lease
/// blocks the new MAC ("no address available") until the old one's full
/// `dhcp-range` lease time (an hour) naturally expires.
///
/// On the opt-in resolver path, an address already reserved for a different
/// MAC is not deleted by address (that would drop the replacement). It is
/// handed to DHCPRELEASE, and a failure of that fallback is only a warning.
/// Every other stale lease is still processed; failures are returned together.
#[cfg(test)]
async fn release_stale_leases(
    hosts_path: &Path,
    current: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
) -> Result<(), DhcpError> {
    let system = SystemPlatform;
    let opted_in = dhcp_control_enabled();
    release_stale_leases_with(
        &system,
        hosts_path,
        current,
        micro_networks,
        retirement_limits(opted_in, opted_in, true),
    )
    .await
}

/// Resolver-native retirement for one sync.
///
/// `native_delete` is whether `DeleteDhcpLease` may run. `bounded` is whether
/// the operator opted in. Opt-in caps probes and `dhcp_release` with
/// [`RetirementClock`] even when preflight failed and deletion stays off.
/// The default path leaves `bounded` false so `dhcp_release` has no deadline.
/// `daemon_gone` is false when a replaced dnsmasq may still own the bus name;
/// `DeleteDhcpLease` is then refused.
struct NativeRetirement {
    native_delete: bool,
    bounded: bool,
    daemon_gone: bool,
    bus_step: Duration,
    /// Wall-clock bound for probes, deletion, and DHCPRELEASE together.
    budget: Duration,
}

fn retirement_limits(native_delete: bool, bounded: bool, daemon_gone: bool) -> NativeRetirement {
    NativeRetirement {
        native_delete,
        bounded,
        daemon_gone,
        bus_step: BUS_READY_STEP,
        budget: RETIREMENT_BUDGET,
    }
}

async fn release_stale_leases_with<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
    current: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
    native: NativeRetirement,
) -> Result<(), DhcpError> {
    // The default DHCPRELEASE path has no deadline. Opt-in retirement is
    // bounded even when DeleteDhcpLease is unavailable, so a hung
    // dhcp_release cannot consume the API's helper timeout.
    let clock = native
        .bounded
        .then(|| RetirementClock::budget(native.budget));
    let (active, lease_text) = if native.bounded {
        let path = runtime_path(hosts_path, "leases");
        let text = read_until_stable(ops, &path, LEASE_READ_ATTEMPTS, LEASE_READ_PAUSE).await?;
        (parse_lease_file(&text), Some(text))
    } else {
        // Default path: one read, and a missing file means nothing to release.
        (active_leases(hosts_path).await, None)
    };
    let stale = stale_leases(active, current);
    let native_ready =
        native_delete_ready(ops, hosts_path, &stale, current, &native, clock.as_ref()).await;
    let ctx = Retire {
        hosts_path,
        current,
        micro_networks,
        lease_text: lease_text.as_deref(),
        native_ready,
        bounded: native.bounded,
        clock: clock.as_ref(),
    };
    let mut failures = Vec::new();
    for (ip, mac) in stale {
        if ctx.bounded && ctx.clock.is_some_and(RetirementClock::expired) {
            failures.push(DhcpError::StaleLease {
                ip,
                reason:
                    "retirement deadline reached; remaining leases are retried on the next sync"
                        .into(),
            });
            break;
        }
        if let Err(error) = retire_one(ops, &ctx, ip, mac).await {
            failures.push(error);
        }
    }
    collapse_errors(failures)
}

struct Retire<'a> {
    hosts_path: &'a Path,
    current: &'a [DhcpLeaseEntry],
    micro_networks: &'a [MicroNetworkSpec],
    lease_text: Option<&'a str>,
    native_ready: bool,
    /// Opt-in bound. False on the default path, which stays unbounded.
    bounded: bool,
    clock: Option<&'a RetirementClock>,
}

/// One wall-clock bound shared by readiness, deletion, and DHCPRELEASE.
struct RetirementClock {
    deadline: std::time::Instant,
}

impl RetirementClock {
    fn budget(budget: Duration) -> Self {
        Self {
            deadline: std::time::Instant::now() + budget,
        }
    }

    fn remaining(&self) -> Duration {
        self.deadline
            .saturating_duration_since(std::time::Instant::now())
    }

    fn expired(&self) -> bool {
        self.remaining().is_zero()
    }
}

/// Probe timeout that leaves [`RETIREMENT_RESERVE`] for deletion or fallback.
fn readiness_timeout(clock: &RetirementClock) -> Option<Duration> {
    let usable = clock.remaining().saturating_sub(RETIREMENT_RESERVE);
    if usable.is_zero() {
        None
    } else {
        Some(usable.min(Duration::from_secs(1)))
    }
}

fn call_timeout(clock: &RetirementClock, cap: Duration) -> Option<Duration> {
    let remaining = clock.remaining();
    if remaining.is_zero() {
        None
    } else {
        Some(remaining.min(cap))
    }
}

/// busctl treats a bare `0` as its 25s default, so the argument is never zero.
fn busctl_timeout_arg(limit: Duration) -> String {
    let millis = limit.as_millis().max(1);
    if millis.is_multiple_of(1000) {
        format!("--timeout={}s", millis / 1000)
    } else {
        format!("--timeout={millis}ms")
    }
}

async fn retire_one<P: HostOps + ?Sized>(
    ops: &P,
    ctx: &Retire<'_>,
    ip: Ipv4Addr,
    mac: MacAddr,
) -> Result<(), DhcpError> {
    // DeleteDhcpLease is keyed by address. A reassigned address, a bus name
    // that is not yet owned, or a daemon that has not exited all use the
    // MAC-keyed DHCPRELEASE path instead.
    if ctx.native_ready && resolver_delete_allowed(ip, ctx.current) {
        let present = checked_active_leases_with(ops, ctx.hosts_path).await?;
        if !present.contains(&(ip, mac)) {
            return Ok(());
        }
        delete_resolver_lease_with(ops, ctx.hosts_path, ip, ctx.clock).await?;
        let after = checked_active_leases_with(ops, ctx.hosts_path).await?;
        if let Err(reason) = deleted_lease_verified(&present, &after, ip) {
            return Err(DhcpError::StaleLease {
                ip,
                reason: reason.into(),
            });
        }
        return Ok(());
    }
    // The default path stays unbounded. Opt-in retirement, including a
    // preflight failure that never calls DeleteDhcpLease, must finish
    // inside the time still left in this pool's retirement budget.
    let bound = if ctx.bounded {
        let remaining = ctx
            .clock
            .map(RetirementClock::remaining)
            .unwrap_or(Duration::ZERO);
        if remaining.is_zero() {
            return Err(DhcpError::StaleLease {
                ip,
                reason: "retirement deadline reached before DHCPRELEASE".into(),
            });
        }
        Some(remaining)
    } else {
        None
    };
    let client_id = if let Some(text) = ctx.lease_text {
        lease_client_id(text, ip, mac)
    } else {
        active_client_id(ctx.hosts_path, ip, mac).await
    };
    if let Err(failure) = send_release(
        ops,
        ip,
        mac,
        &serving_interface(ip, ctx.micro_networks),
        client_id.as_deref(),
        bound,
    )
    .await
    {
        if let ReleaseFailure::TimedOut(detail) = failure {
            return Err(DhcpError::StaleLease {
                ip,
                reason: format!("dhcp_release timed out and was killed: {detail}"),
            });
        }
        report_release_failure(ops, ip, mac, &failure, ctx.bounded);
    }
    Ok(())
}

fn collapse_errors(errors: Vec<DhcpError>) -> Result<(), DhcpError> {
    let mut errors = errors.into_iter();
    let Some(first) = errors.next() else {
        return Ok(());
    };
    let Some(second) = errors.next() else {
        return Err(first);
    };
    let mut details = format!("{first}; {second}");
    for error in errors {
        details.push_str("; ");
        details.push_str(&error.to_string());
    }
    Err(DhcpError::Collected(details))
}

fn resolver_delete_allowed(ip: Ipv4Addr, current: &[DhcpLeaseEntry]) -> bool {
    !current.iter().any(|lease| lease.ipv4 == ip)
}

/// `Ok` only when `ip` is gone and every other pre-delete record is still
/// present. A truncated rewrite and a concurrent removal of an unrelated
/// lease look the same, so that result is inconclusive and must be retried.
fn deleted_lease_verified(
    before: &[(Ipv4Addr, MacAddr)],
    after: &[(Ipv4Addr, MacAddr)],
    ip: Ipv4Addr,
) -> Result<(), &'static str> {
    if after.iter().any(|(active, _)| *active == ip) {
        return Err("lease still present after resolver acknowledgement");
    }
    let lost_unrelated = before
        .iter()
        .any(|(other_ip, other_mac)| *other_ip != ip && !after.contains(&(*other_ip, *other_mac)));
    if lost_unrelated {
        return Err("lease file verification inconclusive: unrelated lease records disappeared");
    }
    Ok(())
}

// Opt-in until packaging and supported-platform coverage are established.
// The operator must install a root-only system bus policy for these names.
fn dhcp_control_enabled() -> bool {
    std::env::var("FIRECRAB_DHCP_DBUS").as_deref() == Ok("1")
}

fn dhcp_bus_name(hosts_path: &Path) -> &'static str {
    if hosts_path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("dnsmasq-private-"))
    {
        "uk.org.thekelleys.dnsmasq.firecrab_private"
    } else {
        "uk.org.thekelleys.dnsmasq.firecrab_legacy"
    }
}

async fn delete_resolver_lease_with<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
    ip: Ipv4Addr,
    clock: Option<&RetirementClock>,
) -> Result<(), DhcpError> {
    let Some(timeout) = clock.and_then(|clock| call_timeout(clock, Duration::from_secs(3))) else {
        return Err(DhcpError::StaleLease {
            ip,
            reason: "retirement deadline reached before DeleteDhcpLease".into(),
        });
    };
    let name = dhcp_bus_name(hosts_path);
    let address = ip.to_string();
    let timeout_arg = busctl_timeout_arg(timeout);
    let args = [
        "--system",
        timeout_arg.as_str(),
        "call",
        name,
        "/uk/org/thekelleys/dnsmasq",
        name,
        "DeleteDhcpLease",
        "s",
        address.as_str(),
    ]
    .map(str::to_owned);
    let output = ops
        .run("busctl", &args)
        .await
        .map_err(|error| DhcpError::StaleLease {
            ip,
            reason: error.to_string(),
        })?;
    if !output.success || !matches!(output.stdout.as_str(), "b true\n" | "b false\n") {
        return Err(DhcpError::StaleLease {
            ip,
            reason: format!("resolver control failed: {}", output.stderr),
        });
    }
    Ok(())
}

/// Confirm the running dnsmasq owns its bus name before an address delete.
/// A name that is still missing after the budget is not an error: the caller
/// falls back to DHCPRELEASE.
async fn confirm_bus_owner<P: HostOps + ?Sized>(
    ops: &P,
    name: &str,
    attempts: usize,
    mut pause: Duration,
    clock: &RetirementClock,
) -> Result<(), String> {
    let mut last = String::from("resolver bus name was not owned");
    if attempts == 0 {
        return Err(last);
    }
    for attempt in 0..attempts {
        if attempt > 0 {
            let Some(room) = readiness_timeout(clock) else {
                last = format!("retirement deadline reached before {name} answered");
                break;
            };
            let wait = pause.min(room);
            pause = pause.saturating_mul(2).min(BUS_READY_CAP);
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        let Some(timeout) = readiness_timeout(clock) else {
            last = format!("retirement deadline reached before {name} answered");
            break;
        };
        match bus_get_version(ops, name, timeout).await {
            Ok(()) => return Ok(()),
            Err(reason) => last = reason,
        }
    }
    Err(last)
}

async fn bus_get_version<P: HostOps + ?Sized>(
    ops: &P,
    name: &str,
    timeout: Duration,
) -> Result<(), String> {
    let timeout_arg = busctl_timeout_arg(timeout);
    let args = [
        "--system",
        timeout_arg.as_str(),
        "call",
        name,
        "/uk/org/thekelleys/dnsmasq",
        name,
        "GetVersion",
    ]
    .map(str::to_owned);
    let output = ops
        .run("busctl", &args)
        .await
        .map_err(|error| error.to_string())?;
    if output.success {
        return Ok(());
    }
    let detail = if output.stderr.is_empty() {
        output.status
    } else {
        output.stderr.trim().to_owned()
    };
    Err(format!("resolver bus name {name} is not owned: {detail}"))
}

async fn native_delete_ready<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
    stale: &[(Ipv4Addr, MacAddr)],
    current: &[DhcpLeaseEntry],
    native: &NativeRetirement,
    clock: Option<&RetirementClock>,
) -> bool {
    if !native.native_delete {
        return false;
    }
    let deletable = stale
        .iter()
        .any(|(ip, _)| resolver_delete_allowed(*ip, current));
    if !deletable {
        return false;
    }
    if !native.daemon_gone {
        ops.report(
            ReportLevel::Warn,
            "previous dnsmasq has not exited; retiring leases with DHCPRELEASE instead of DeleteDhcpLease",
        );
        return false;
    }
    let Some(clock) = clock else {
        return false;
    };
    match confirm_bus_owner(
        ops,
        dhcp_bus_name(hosts_path),
        BUS_NAME_ATTEMPTS,
        native.bus_step,
        clock,
    )
    .await
    {
        Ok(()) => true,
        Err(reason) => {
            ops.report(
                ReportLevel::Warn,
                &format!("resolver bus name is not owned ({reason}); falling back to DHCPRELEASE"),
            );
            false
        }
    }
}

/// Which bridge serves `ip` — the MicroNetwork whose subnet contains it.
/// Falls back to empty when none match (release becomes a best-effort no-op).
fn serving_interface(ip: Ipv4Addr, micro_networks: &[MicroNetworkSpec]) -> String {
    micro_networks
        .iter()
        .find(|network| {
            let mask = u32::MAX
                .checked_shl(32 - u32::from(network.prefix))
                .unwrap_or(0);
            u32::from(ip) & mask == u32::from(network.network_address()) & mask
        })
        .map(MicroNetworkSpec::bridge_name)
        .unwrap_or_default()
}

/// Reads dnsmasq's own lease database, returning every `(ip, mac)` pair it
/// currently considers actively leased. A missing or unreadable file is
/// treated as "no active leases" — the normal case right after a fresh
/// dnsmasq spawn that hasn't leased anything yet.
async fn active_leases(hosts_path: &Path) -> Vec<(Ipv4Addr, MacAddr)> {
    let Ok(text) = tokio::fs::read_to_string(runtime_path(hosts_path, "leases")).await else {
        return Vec::new();
    };
    parse_lease_file(&text)
}

/// On the opt-in control path, inability to inspect the lease file must
/// not look like proof that all leases were retired. A single read can land
/// in the middle of dnsmasq's in-place rewrite and look empty, so the read
/// has to come back the same twice.
#[cfg(test)]
async fn checked_active_leases(hosts_path: &Path) -> Result<Vec<(Ipv4Addr, MacAddr)>, DhcpError> {
    let system = SystemPlatform;
    checked_active_leases_with(&system, hosts_path).await
}

async fn checked_active_leases_with<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
) -> Result<Vec<(Ipv4Addr, MacAddr)>, DhcpError> {
    let path = runtime_path(hosts_path, "leases");
    let text = read_until_stable(ops, &path, LEASE_READ_ATTEMPTS, LEASE_READ_PAUSE).await?;
    Ok(parse_lease_file(&text))
}

async fn read_until_stable<P: HostOps + ?Sized>(
    ops: &P,
    path: &Path,
    attempts: usize,
    pause: Duration,
) -> Result<String, DhcpError> {
    let mut previous: Option<String> = None;
    let mut last_error: Option<io::Error> = None;
    let attempts = attempts.max(1);
    for attempt in 0..attempts {
        match ops.read_to_string(path).await {
            Ok(text) if previous.as_ref() == Some(&text) => return Ok(text),
            Ok(text) => {
                previous = Some(text);
                last_error = None;
            }
            Err(error) => {
                let missing = error.kind() == io::ErrorKind::NotFound && previous.is_none();
                last_error = Some(error);
                previous = None;
                if missing {
                    break;
                }
            }
        }
        if attempt + 1 < attempts {
            tokio::time::sleep(pause).await;
        }
    }
    Err(DhcpError::LeaseDatabase {
        path: path.to_owned(),
        source: last_error.unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::Interrupted,
                "lease file did not yield two identical reads",
            )
        }),
    })
}

/// Parses dnsmasq's own lease database format — split out from
/// [`active_leases`] so the parsing itself is testable without touching the
/// real lease file. Format is `<expiry> <mac> <ip> <hostname-or-*>
/// <client-id-or-*>`, one lease per line; a line that doesn't match (blank,
/// truncated, or holding an unparseable field) is skipped rather than
/// failing the whole read.
fn parse_lease_file(text: &str) -> Vec<(Ipv4Addr, MacAddr)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            fields.next()?; // expiry epoch, unused
            let mac: MacAddr = fields.next()?.parse().ok()?;
            let ip: Ipv4Addr = fields.next()?.parse().ok()?;
            Some((ip, mac))
        })
        .collect()
}

/// Active `(ip, mac)` pairs not matched by the same pair in `current` —
/// split out from `release_stale_leases` so the diff itself is testable
/// without touching the real lease file or running `dhcp_release`.
fn stale_leases(
    active: Vec<(Ipv4Addr, MacAddr)>,
    current: &[DhcpLeaseEntry],
) -> Vec<(Ipv4Addr, MacAddr)> {
    active
        .into_iter()
        .filter(|(ip, mac)| {
            !current
                .iter()
                .any(|lease| lease.ipv4 == *ip && lease.mac == *mac)
        })
        .collect()
}

/// Preserve the DHCP client identifier, when present. dnsmasq can key a
/// lease by client ID rather than hardware address.
fn lease_client_id(text: &str, ip: Ipv4Addr, mac: MacAddr) -> Option<String> {
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        fields.next()?;
        let found_mac: MacAddr = fields.next()?.parse().ok()?;
        let found_ip: Ipv4Addr = fields.next()?.parse().ok()?;
        fields.next()?;
        let id = fields.next()?;
        (found_ip == ip && found_mac == mac && id != "*").then(|| id.to_owned())
    })
}

async fn active_client_id(hosts_path: &Path, ip: Ipv4Addr, mac: MacAddr) -> Option<String> {
    let text = tokio::fs::read_to_string(runtime_path(hosts_path, "leases"))
        .await
        .ok()?;
    lease_client_id(&text, ip, mac)
}

/// Sends a DHCPRELEASE for `ip`/`mac` via the `dhcp_release` helper
/// (`dnsmasq-utils`) so dnsmasq drops the lease immediately instead of
/// waiting out its lease time. A non-zero exit is best-effort: the old lease
/// lingers until it expires, and the sync still succeeds. The default path
/// logs that failure at error; a resolver-native fallback logs a warning.
/// `bound` is set only for that native fallback. `None` keeps the default
/// path unbounded. A native timeout kills the helper and is a retirement
/// failure, which is logged and retried, not fatal to VM start.
enum ReleaseFailure {
    Exit(String),
    Spawn(String),
    TimedOut(String),
}

impl std::fmt::Display for ReleaseFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exit(status) => write!(formatter, "exited with {status}"),
            Self::Spawn(error) => write!(formatter, "{error}"),
            Self::TimedOut(detail) => write!(formatter, "timed out: {detail}"),
        }
    }
}

fn release_error_text(ip: Ipv4Addr, mac: MacAddr, failure: &ReleaseFailure) -> String {
    match failure {
        ReleaseFailure::Exit(status) => format!("dhcp_release {ip} {mac} exited with {status}"),
        ReleaseFailure::Spawn(error) => format!("failed to run dhcp_release {ip} {mac}: {error}"),
        ReleaseFailure::TimedOut(detail) => {
            format!("dhcp_release {ip} {mac} timed out and was killed: {detail}")
        }
    }
}

fn report_release_failure<P: HostOps + ?Sized>(
    ops: &P,
    ip: Ipv4Addr,
    mac: MacAddr,
    failure: &ReleaseFailure,
    native: bool,
) {
    if native {
        ops.report(
            ReportLevel::Warn,
            &format!("DHCPRELEASE fallback for {ip} {mac} failed ({failure}); continuing"),
        );
    } else {
        ops.report(ReportLevel::Error, &release_error_text(ip, mac, failure));
    }
}

async fn send_release<P: HostOps + ?Sized>(
    ops: &P,
    ip: Ipv4Addr,
    mac: MacAddr,
    interface: &str,
    client_id: Option<&str>,
    bound: Option<Duration>,
) -> Result<(), ReleaseFailure> {
    let args = [
        interface.to_owned(),
        ip.to_string(),
        mac.to_string(),
        client_id.unwrap_or("*").to_owned(),
    ];
    let outcome = match bound {
        Some(limit) => ops.run_bounded("dhcp_release", &args, limit).await,
        None => ops.run("dhcp_release", &args).await,
    };
    match outcome {
        Ok(output) if output.success => Ok(()),
        Ok(output) => Err(ReleaseFailure::Exit(output.status)),
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            Err(ReleaseFailure::TimedOut(error.to_string()))
        }
        Err(error) => Err(ReleaseFailure::Spawn(error.to_string())),
    }
}

/// The fixed (lease-independent) part of dnsmasq's config: bound only to
/// the Firecrab bridge, static-reservations-only (no dynamic pool — an
/// unreserved MAC gets nothing), DNS forwarding left at dnsmasq's default
/// (reads the host's own `/etc/resolv.conf`). `bind-dynamic` rather than
/// `bind-interfaces`: on a host with several other interfaces (docker0,
/// virbr0, the uplink...), `bind-interfaces`' wildcard socket can't reliably
/// tell which interface a broadcast-flag-0 DHCPDISCOVER arrived on, so the
/// unicast DHCPOFFER a client without a broadcast flag expects never goes
/// out — `bind-dynamic` binds directly to `fcbr0` instead.
///
/// dnsmasq also binds every loopback address unless told otherwise, and
/// guests never query it there. WSL2 already listens on `10.255.255.254:53`
/// on `lo`, and a host resolver may own `127.0.0.1:53`; either makes
/// dnsmasq exit with "Address already in use", so `lo` is excluded.
#[cfg(test)]
fn render_base_config(hosts_file: &Path, micro_networks: &[MicroNetworkSpec]) -> String {
    render_base_config_mode(hosts_file, micro_networks, dhcp_control_enabled())
}

fn render_base_config_mode(
    hosts_file: &Path,
    micro_networks: &[MicroNetworkSpec],
    enable_dbus: bool,
) -> String {
    // One `interface=`/`dhcp-range=` pair per served MicroNetwork. dnsmasq
    // picks the range matching the interface a request arrived on, so a VM
    // on a given bridge is offered that network's reservation only.
    // Zero networks: no interface= lines, which is why `sync_dhcp_leases`
    // never starts dnsmasq without a network to serve.
    let served: String = micro_networks
        .iter()
        .map(|network| {
            // A dual-stack network gets a second range on the same
            // interface: addresses come from the guest itself under SLAAC
            // (`ra-stateless` advertises the prefix and hands out
            // configuration only) or from this file's reservations under
            // DHCPv6 (`static`, exactly like the v4 range above).
            let range6 = match &network.ipv6 {
                Some(ipv6) => {
                    let mode = match ipv6.address_mode {
                        Ipv6AddressMode::Slaac => "ra-stateless",
                        Ipv6AddressMode::Dhcpv6 => "static",
                    };
                    format!(
                        "dhcp-range={},{mode},{}\n",
                        ipv6.network_address(),
                        ipv6.prefix
                    )
                }
                None => String::new(),
            };
            format!(
                "interface={}\ndhcp-range={},static\n{range6}",
                network.bridge_name(),
                network.network_address()
            )
        })
        .collect();
    // Router advertisements are what makes a guest configure a v6 address
    // and a default route at all; an IPv4-only host never enables them.
    let enable_ra = if micro_networks.iter().any(|network| network.ipv6.is_some()) {
        "enable-ra\n"
    } else {
        ""
    };
    let private = micro_networks
        .iter()
        .any(|network| network.dns_mode == MicroNetworkDnsMode::PrivateOnly);
    let dns_policy = if private {
        "no-resolv\nno-poll\nno-hosts\nlocal=/#/\ndomain=internal\n"
    } else {
        ""
    };
    let dbus = if enable_dbus {
        format!("enable-dbus={}\n", dhcp_bus_name(hosts_file))
    } else {
        String::new()
    };
    let vm_dns = if private {
        format!("addn-hosts={}\n", vm_hosts_path(hosts_file).display())
    } else {
        String::new()
    };
    format!(
        "{served}\
         {enable_ra}\
         {dbus}\
         bind-dynamic\n\
         except-interface=lo\n\
         {dns_policy}\
         local=/internal/\n\
         addn-hosts={}\n\
         {vm_dns}\
         dhcp-hostsfile={}\n\
         dhcp-leasefile={}\n\
         pid-file={}\n\
         log-dhcp\n",
        service_hosts_path(hosts_file).display(),
        hosts_file.display(),
        runtime_path(hosts_file, "leases").display(),
        runtime_path(hosts_file, "pid").display(),
    )
}

/// Applies `leases` as the complete set of DHCP reservations, starting
/// dnsmasq if it isn't already running or reloading it otherwise. A
/// `revision` at or behind the last one actually applied is a stale/
/// out-of-order snapshot and is silently ignored rather than clobbering
/// newer state.
///
/// Both pools are always attempted. A failure to write or start one pool is
/// collected with the other's and returned at the end, so a legacy failure
/// cannot skip private reservations. Lease retirement is not one of those
/// failures: reservations are written first, and a retirement problem is
/// logged and retried on the next sync. VM start treats this `Result` as
/// fatal, so a stuck lease must not fail the call once the hosts file is in
/// place — otherwise every start on the host blocks until the lease expires.
pub async fn sync_dhcp_leases(
    actor: &DhcpActor,
    revision: u64,
    leases: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
) -> Result<(), DhcpError> {
    let system = SystemPlatform;
    sync_pools(
        actor,
        revision,
        leases,
        micro_networks,
        &system,
        dhcp_control_enabled(),
        Path::new(DBUS_POLICY_FILE),
    )
    .await
}

async fn sync_pools<P: HostOps + ?Sized>(
    actor: &DhcpActor,
    revision: u64,
    leases: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
    ops: &P,
    native_requested: bool,
    policy_path: &Path,
) -> Result<(), DhcpError> {
    let mut failures = Vec::new();
    for pool in [&actor.legacy, &actor.private] {
        let networks: Vec<_> = micro_networks
            .iter()
            .filter(|network| network.dns_mode == pool.mode)
            .cloned()
            .collect();
        let reservations: Vec<_> = leases
            .iter()
            .filter(|lease| networks.iter().any(|network| network.contains(lease.ipv4)))
            .copied()
            .collect();
        if let Err(error) = sync_pool_with(
            pool,
            revision,
            &reservations,
            &networks,
            ops,
            native_requested,
            policy_path,
        )
        .await
        {
            failures.push(format!(
                "{}: {}",
                pool_label(pool.mode),
                error_chain(&error)
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(DhcpError::Collected(format!(
            "DHCP sync failed: {}",
            failures.join("; ")
        )))
    }
}

fn pool_label(mode: MicroNetworkDnsMode) -> &'static str {
    match mode {
        MicroNetworkDnsMode::LegacyForward => "legacy",
        MicroNetworkDnsMode::PrivateOnly => "private",
    }
}

/// Display text plus each `source`, matching the helper protocol's chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut detail = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        detail.push_str(": ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    detail
}

fn log_retirement<P: HostOps + ?Sized>(ops: &P, result: Result<(), DhcpError>) {
    if let Err(error) = result {
        ops.report(
            ReportLevel::Warn,
            &format!(
                "DHCP lease retirement failed after reservations were applied ({error}); cleanup is retried on the next sync and does not block VM start"
            ),
        );
    }
}

/// `true` only when the operator asked for resolver-native retirement and this
/// host can actually run it. A missing D-Bus build, a policy that does not
/// allow the name, or a policy set that cannot be read leaves `enable-dbus`
/// out so the running daemon is not replaced by one that exits immediately.
/// One file's text is not the active policy: comments are ignored, and
/// dbus-daemon's classes apply across every loaded file. Within
/// `context="default"`, then root `user`/`group` policy, then
/// `context="mandatory"`, a later rule overrides an earlier one. A higher
/// class wins even when it appears first.
async fn effective_native<P: HostOps + ?Sized>(
    ops: &P,
    requested: bool,
    hosts_path: &Path,
    policy_path: &Path,
) -> bool {
    if !requested {
        return false;
    }
    match resolver_native_support(ops, dhcp_bus_name(hosts_path), policy_path).await {
        Ok(()) => true,
        Err(reason) => {
            ops.report(
                ReportLevel::Warn,
                &format!(
                    "resolver-native DHCP is unavailable ({reason}); leaving enable-dbus out and using DHCPRELEASE"
                ),
            );
            false
        }
    }
}

async fn resolver_native_support<P: HostOps + ?Sized>(
    ops: &P,
    name: &str,
    policy_path: &Path,
) -> Result<(), String> {
    let output = ops
        .run("dnsmasq", &["--version".to_owned()])
        .await
        .map_err(|error| format!("could not run dnsmasq --version: {error}"))?;
    let text = format!("{}{}", output.stdout, output.stderr);
    if !dnsmasq_dbus_compiled(&text) {
        return Err("dnsmasq compile options do not include DBus".into());
    }
    let documents = load_bus_policies(ops, policy_path, name).await?;
    if policies_allow_ownership(&documents, name) {
        Ok(())
    } else {
        Err(format!("bus policy does not allow owning {name}"))
    }
}

/// The main system bus config with `<include>` and `<includedir>` expanded in
/// the order dbus-daemon applies them. Only documents that walk reaches are
/// evaluated. `policy_path` has to be one of those files: an unread copy is
/// not appended and cannot grant ownership. A missing or unreadable main
/// config, a broken include, or a required include that cannot be read means
/// ownership cannot be established. `ignore_missing="yes"` skips an absent
/// file or directory.
async fn load_bus_policies<P: HostOps + ?Sized>(
    ops: &P,
    policy_path: &Path,
    name: &str,
) -> Result<Vec<String>, String> {
    let (path, text) = read_main_system_conf(ops, name).await?;
    let mut walk = BusIncludeWalk::default();
    let expanded = expand_known(ops, &path, &text, name, 0, &mut walk).await?;
    let policy_path = normalize_logical(policy_path);
    if !walk.loaded.iter().any(|loaded| loaded == &policy_path) {
        return Err(ownership_unestablished(
            name,
            &format!(
                "policy file {} is not loaded by the bus configuration",
                policy_path.display()
            ),
        ));
    }
    Ok(vec![expanded])
}

fn ownership_unestablished(name: &str, detail: &str) -> String {
    format!("bus ownership of {name} cannot be established: {detail}")
}

#[derive(Default)]
struct BusIncludeWalk {
    /// Files currently being expanded. A repeat is a cycle.
    stack: Vec<PathBuf>,
    /// Every file whose text was expanded, in visit order.
    loaded: Vec<PathBuf>,
}

enum BusIncludeKind {
    File,
    Dir,
}

struct BusIncludeSpan {
    /// Byte index of `<` in the scanned slice.
    start: usize,
    /// Byte index just after the element, in the scanned slice.
    end: usize,
    kind: BusIncludeKind,
    ignore_missing: bool,
    /// Skipped include. `selinux_root_relative="yes"` always matches: those
    /// paths are relative to the SELinux policy root and map contexts, not
    /// bus policy. Other `if_selinux_enabled="yes"` includes are skipped
    /// only while SELinux is disabled.
    skip: bool,
    target: String,
}

async fn read_main_system_conf<P: HostOps + ?Sized>(
    ops: &P,
    name: &str,
) -> Result<(PathBuf, String), String> {
    let primary = PathBuf::from(SYSTEM_BUS_CONF);
    match ops.read_to_string(&primary).await {
        Ok(text) => Ok((primary, text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let fallback = PathBuf::from(DISTRO_BUS_CONF);
            match ops.read_to_string(&fallback).await {
                Ok(text) => Ok((fallback, text)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Err(
                    ownership_unestablished(name, "system bus config cannot be found"),
                ),
                Err(error) => Err(ownership_unestablished(
                    name,
                    &format!("{} cannot be read: {error}", fallback.display()),
                )),
            }
        }
        Err(error) => Err(ownership_unestablished(
            name,
            &format!("{} cannot be read: {error}", primary.display()),
        )),
    }
}

fn expand_known<'a, P: HostOps + ?Sized + 'a>(
    ops: &'a P,
    path: &'a Path,
    text: &'a str,
    name: &'a str,
    depth: usize,
    walk: &'a mut BusIncludeWalk,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>> {
    // Boxed so nested includes can call back into this walk without an
    // infinitely sized async future.
    Box::pin(async move {
        let path = normalize_logical(path);
        if depth > MAX_BUS_INCLUDE_DEPTH {
            return Err(ownership_unestablished(
                name,
                &format!("include depth exceeded at {}", path.display()),
            ));
        }
        if walk.stack.iter().any(|seen| seen == &path) {
            return Err(ownership_unestablished(
                name,
                &format!("include cycle at {}", path.display()),
            ));
        }
        walk.stack.push(path.clone());
        walk.loaded.push(path.clone());
        let expanded =
            splice_bus_includes(ops, &path, &strip_xml_comments(text), name, depth, walk).await;
        walk.stack.pop();
        expanded
    })
}

async fn read_and_expand<P: HostOps + ?Sized>(
    ops: &P,
    path: &Path,
    name: &str,
    depth: usize,
    ignore_missing: bool,
    walk: &mut BusIncludeWalk,
) -> Result<Option<String>, String> {
    match ops.read_to_string(path).await {
        Ok(text) => expand_known(ops, path, &text, name, depth, walk)
            .await
            .map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound && ignore_missing => Ok(None),
        Err(error) => Err(ownership_unestablished(
            name,
            &format!("{} cannot be read: {error}", path.display()),
        )),
    }
}

async fn expand_includedir<P: HostOps + ?Sized>(
    ops: &P,
    directory: &Path,
    name: &str,
    depth: usize,
    ignore_missing: bool,
    walk: &mut BusIncludeWalk,
) -> Result<String, String> {
    let mut paths = match ops.list_files(directory).await {
        Ok(paths) => paths,
        Err(error) if error.kind() == io::ErrorKind::NotFound && ignore_missing => {
            return Ok(String::new());
        }
        Err(error) => {
            return Err(ownership_unestablished(
                name,
                &format!("{} cannot be read: {error}", directory.display()),
            ));
        }
    };
    paths.retain(|path| path.extension().and_then(|ext| ext.to_str()) == Some("conf"));
    paths.sort_by(|left, right| includedir_order(left, right));
    let mut out = String::new();
    for path in paths {
        if let Some(text) = read_and_expand(ops, &path, name, depth + 1, false, walk).await? {
            out.push_str(&text);
            out.push('\n');
        }
    }
    Ok(out)
}

fn includedir_order(left: &Path, right: &Path) -> std::cmp::Ordering {
    left.file_name()
        .cmp(&right.file_name())
        .then_with(|| left.as_os_str().cmp(right.as_os_str()))
}

async fn splice_bus_includes<P: HostOps + ?Sized>(
    ops: &P,
    path: &Path,
    text: &str,
    name: &str,
    depth: usize,
    walk: &mut BusIncludeWalk,
) -> Result<String, String> {
    let mut out = String::new();
    let mut cursor = 0;
    while let Some(found) = next_bus_include(&text[cursor..], ops.selinux_enabled()) {
        let span = found.map_err(|detail| {
            ownership_unestablished(
                name,
                &format!("{} cannot be parsed: {detail}", path.display()),
            )
        })?;
        out.push_str(&text[cursor..cursor + span.start]);
        if !span.skip {
            let resolved = resolve_include(path, &span.target);
            let included = match span.kind {
                BusIncludeKind::File => {
                    read_and_expand(ops, &resolved, name, depth + 1, span.ignore_missing, walk)
                        .await?
                        .unwrap_or_default()
                }
                BusIncludeKind::Dir => {
                    expand_includedir(ops, &resolved, name, depth, span.ignore_missing, walk)
                        .await?
                }
            };
            out.push_str(&included);
        }
        cursor += span.end;
    }
    out.push_str(&text[cursor..]);
    Ok(out)
}

fn next_bus_include(text: &str, selinux_enabled: bool) -> Option<Result<BusIncludeSpan, String>> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let after = &text[index + 1..];
        let (kind, name) = if element_named(after, "includedir") {
            (BusIncludeKind::Dir, "includedir")
        } else if element_named(after, "include") {
            (BusIncludeKind::File, "include")
        } else {
            index += 1;
            continue;
        };
        let tag_rest = &after[name.len()..];
        let Some(gt) = tag_rest.find('>') else {
            return Some(Err("unclosed include tag".into()));
        };
        let raw_inside = &tag_rest[..gt];
        let self_closing = raw_inside.trim_end().ends_with('/');
        let attrs = raw_inside.trim().trim_end_matches('/').trim();
        let ignore_missing = xml_attr(attrs, "ignore_missing")
            .is_some_and(|value| value.eq_ignore_ascii_case("yes"));
        let selinux_only = xml_attr(attrs, "if_selinux_enabled")
            .is_some_and(|value| value.eq_ignore_ascii_case("yes"));
        let selinux_root_relative = xml_attr(attrs, "selinux_root_relative")
            .is_some_and(|value| value.eq_ignore_ascii_case("yes"));
        // Policy-root fragments map SELinux contexts. They are not bus rules
        // on a host with SELinux enabled. Other SELinux-gated includes are
        // ordinary bus config and are followed only then.
        let skip = selinux_root_relative || (selinux_only && !selinux_enabled);
        let content_at = index + 1 + name.len() + gt + 1;
        if self_closing {
            if skip {
                return Some(Ok(BusIncludeSpan {
                    start: index,
                    end: content_at,
                    kind,
                    ignore_missing,
                    skip,
                    target: String::new(),
                }));
            }
            return Some(Err("empty include path".into()));
        }
        let content = &text[content_at..];
        let Some((close_at, close_end)) = find_close_tag(content, name) else {
            return Some(Err(format!("missing </{name}>")));
        };
        let target = content[..close_at].trim().to_owned();
        if target.is_empty() && !skip {
            return Some(Err("empty include path".into()));
        }
        return Some(Ok(BusIncludeSpan {
            start: index,
            end: content_at + close_end,
            kind,
            ignore_missing,
            skip,
            target,
        }));
    }
    None
}

fn element_named(text: &str, name: &str) -> bool {
    let Some(rest) = text.strip_prefix(name) else {
        return false;
    };
    rest.starts_with(|ch: char| ch.is_ascii_whitespace() || ch == '/' || ch == '>')
}

fn find_close_tag(text: &str, name: &str) -> Option<(usize, usize)> {
    let needle = format!("</{name}");
    let mut offset = 0;
    while let Some(rel) = text[offset..].find(&needle) {
        let start = offset + rel;
        let after = &text[start + needle.len()..];
        let trimmed = after.trim_start();
        if trimmed.starts_with('>') {
            let end = start + needle.len() + (after.len() - trimmed.len()) + 1;
            return Some((start, end));
        }
        offset = start + needle.len();
    }
    None
}

fn resolve_include(from_file: &Path, spec: &str) -> PathBuf {
    let spec = Path::new(spec);
    let joined = if spec.is_absolute() {
        spec.to_path_buf()
    } else {
        match from_file.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.join(spec),
            _ => Path::new("/").join(spec),
        }
    };
    normalize_logical(&joined)
}

fn normalize_logical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `no-DBus` is unsupported, and so is a compile line that never mentions DBus.
/// The token is matched whole so `no-DBus` is not read as DBus support.
fn dnsmasq_dbus_compiled(version_text: &str) -> bool {
    let Some(options) = version_text.lines().find_map(|line| {
        line.split_once("Compile time options:")
            .map(|(_, rest)| rest)
    }) else {
        return false;
    };
    let mut enabled = false;
    for token in options.split_whitespace() {
        if token.eq_ignore_ascii_case("no-dbus") {
            return false;
        }
        if token.eq_ignore_ascii_case("dbus") {
            enabled = true;
        }
    }
    enabled
}

/// dbus-daemon applies `context="default"` first, then user/group policy,
/// then `context="mandatory"`. A higher class wins even when it appears
/// earlier in the files. Within one class, a later rule overrides an earlier
/// one. No matching rule means the name is not allowed.
fn policies_allow_ownership(documents: &[String], name: &str) -> bool {
    let mut decisions = OwnDecisions::default();
    for document in documents {
        collect_own_rules(&strip_xml_comments(document), name, &mut decisions);
    }
    decisions.resolve()
}

/// Root may own `name` under dbus-daemon's policy classes.
///
/// Rules before the first `<policy>` element count as user policy, which is
/// how a single allow line is read. After that, `context="default"`,
/// `context="mandatory"`, and root `user`/`group` blocks apply (`root` or
/// `0`). Within a class the later rule wins. `own="*"` is not a decision
/// about this name: a wildcard in an unrelated file must not hide a specific
/// allow, and a startup that still exits is restored without D-Bus.
#[cfg(test)]
fn bus_ownership_permitted(policy: &str, name: &str) -> bool {
    let mut decisions = OwnDecisions::default();
    collect_own_rules(&strip_xml_comments(policy), name, &mut decisions);
    decisions.resolve()
}

#[derive(Clone, Copy)]
enum OwnTier {
    Default,
    User,
    Mandatory,
}

#[derive(Default)]
struct OwnDecisions {
    default: Option<bool>,
    user: Option<bool>,
    mandatory: Option<bool>,
}

impl OwnDecisions {
    fn set(&mut self, tier: OwnTier, allow: bool) {
        let slot = match tier {
            OwnTier::Default => &mut self.default,
            OwnTier::User => &mut self.user,
            OwnTier::Mandatory => &mut self.mandatory,
        };
        *slot = Some(allow);
    }

    fn resolve(self) -> bool {
        self.mandatory
            .or(self.user)
            .or(self.default)
            .unwrap_or(false)
    }
}

fn strip_xml_comments(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = &rest[start + 4..];
        if let Some(end) = rest.find("-->") {
            rest = &rest[end + 3..];
        } else {
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn collect_own_rules(document: &str, name: &str, decisions: &mut OwnDecisions) {
    // Text before the first `<policy>` is user policy, matching a snippet
    // that is only an allow or deny line.
    let mut tier = Some(OwnTier::User);
    for raw in document.split('<').skip(1) {
        let Some((tag, _)) = raw.split_once('>') else {
            continue;
        };
        let tag = tag.trim();
        if tag.is_empty() || tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        let closing = tag.starts_with('/');
        let body = tag.trim_start_matches('/').trim_end_matches('/');
        let name_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let element = &body[..name_end];
        if element.eq_ignore_ascii_case("policy") {
            tier = if closing { None } else { policy_tier(body) };
            continue;
        }
        if closing {
            continue;
        }
        let Some(tier) = tier else {
            continue;
        };
        let allow = if element.eq_ignore_ascii_case("allow") {
            true
        } else if element.eq_ignore_ascii_case("deny") {
            false
        } else {
            continue;
        };
        if xml_attr(body, "own").is_some_and(|owned| owned == name) {
            decisions.set(tier, allow);
        }
    }
}

/// Class of one `<policy>` element for the root helper, if it applies at all.
fn policy_tier(tag: &str) -> Option<OwnTier> {
    if let Some(at_console) = xml_attr(tag, "at_console")
        && !at_console.eq_ignore_ascii_case("false")
    {
        return None;
    }
    if let Some(context) = xml_attr(tag, "context") {
        if !policy_matches_root(tag) {
            return None;
        }
        return if context.eq_ignore_ascii_case("default") {
            Some(OwnTier::Default)
        } else if context.eq_ignore_ascii_case("mandatory") {
            Some(OwnTier::Mandatory)
        } else {
            None
        };
    }
    policy_matches_root(tag).then_some(OwnTier::User)
}

/// `user`/`group` of `root` or `0`, or a policy that names neither.
fn policy_matches_root(tag: &str) -> bool {
    if let Some(user) = xml_attr(tag, "user") {
        return user.eq_ignore_ascii_case("root") || user == "0";
    }
    if let Some(group) = xml_attr(tag, "group") {
        return group.eq_ignore_ascii_case("root") || group == "0";
    }
    true
}

fn xml_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(index) = rest.find(key) {
        let boundary = index == 0
            || rest.as_bytes()[index - 1].is_ascii_whitespace()
            || rest.as_bytes()[index - 1] == b'/';
        let tail = &rest[index + key.len()..];
        if !boundary {
            rest = &rest[index + key.len()..];
            continue;
        }
        let tail = tail.trim_start();
        if !tail.starts_with('=') {
            rest = &rest[index + key.len()..];
            continue;
        }
        let value = tail[1..].trim_start();
        let quote = value.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value = &value[quote.len_utf8()..];
        let end = value.find(quote)?;
        return Some(&value[..end]);
    }
    None
}

/// Apply only one group's changes so unrelated lease revisions preserve its cache.
#[cfg(test)]
async fn sync_pool(
    actor: &DhcpPool,
    revision: u64,
    leases: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
) -> Result<(), DhcpError> {
    let system = SystemPlatform;
    sync_pool_with(
        actor,
        revision,
        leases,
        micro_networks,
        &system,
        dhcp_control_enabled(),
        Path::new(DBUS_POLICY_FILE),
    )
    .await
}

async fn sync_pool_with<P: HostOps + ?Sized>(
    actor: &DhcpPool,
    revision: u64,
    leases: &[DhcpLeaseEntry],
    micro_networks: &[MicroNetworkSpec],
    ops: &P,
    native_requested: bool,
    policy_path: &Path,
) -> Result<(), DhcpError> {
    let mut state = actor.state.lock().await;
    let (_, services_changed) = write_service_dns(actor).await?;
    let hosts_path = actor.hosts_path.as_path();
    let mut networks_changed = state.served_networks.as_deref() != Some(micro_networks);
    let dnsmasq_running = owned_child_running(&mut state)?
        || (state.child.is_none() && running_orphan_pid(hosts_path).await.is_some());
    let (revision, leases) = snapshot_reservations(&state, revision, leases, micro_networks);
    let vm_dns_changed = write_vm_dns(actor, &leases, micro_networks).await?;
    // Without a bridge to serve, dnsmasq's config has no `interface=` line,
    // and dnsmasq then answers DNS on every host interface, uplink included.
    // Nothing to serve means nothing runs.
    if micro_networks.is_empty() {
        stop_running_dnsmasq(&mut state, hosts_path).await;
        state.served_networks = Some(Vec::new());
        state.applied_revision = Some(revision);
        state.applied_leases = leases;
        return Ok(());
    }

    // Decided before the config is rendered, so an unsupported host never has
    // enable-dbus written. A previous native start that exited is not tried
    // again: that would replace the restored non-D-Bus resolver on every sync.
    let enable_dbus = !state.dbus_start_failed
        && effective_native(ops, native_requested, hosts_path, policy_path).await;
    let hosts_content = render_hosts_file(&leases);
    let base_content = render_base_config_mode(hosts_path, micro_networks, enable_dbus);
    let base_matches = file_matches(&base_config_path(hosts_path), &base_content).await;
    let hosts_match = file_matches(hosts_path, &hosts_content).await;
    // A helper restart can adopt the previous daemon only when its pinned
    // command line and both durable inputs match the exact current snapshot.
    if state.served_networks.is_none() && dnsmasq_running && base_matches && hosts_match {
        state.served_networks = Some(micro_networks.to_vec());
        state.applied_leases = leases.clone();
        networks_changed = false;
    }
    if (state.applied_leases == leases
        && !networks_changed
        && dnsmasq_running
        && base_matches
        && hosts_match)
        || can_skip_snapshot(
            state.applied_revision,
            revision,
            networks_changed,
            dnsmasq_running,
            base_matches && hosts_match,
        )
    {
        // No new inputs: preserve this group's cache. A changed service file
        // still needs SIGHUP; changed lease/base files take the repair path.
        if services_changed || vm_dns_changed {
            if let Some(child) = state.child.as_mut() {
                reload(child)?;
            } else if let Some(pid) = running_orphan_pid(hosts_path).await {
                reload_pid(pid)?;
            }
        }
        state.applied_revision = Some(state.applied_revision.unwrap_or(0).max(revision));
        // An unchanged snapshot releases only when the operator opted in.
        // Preflight failure leaves DeleteDhcpLease off, but the opt-in
        // budget still bounds DHCPRELEASE.
        if native_requested {
            let serving_native = enable_dbus && !state.dbus_start_failed;
            let daemon_gone = native_daemon_gone(&mut state, ops, serving_native).await;
            log_retirement(
                ops,
                release_stale_leases_with(
                    ops,
                    hosts_path,
                    &leases,
                    micro_networks,
                    retirement_limits(serving_native, true, daemon_gone),
                )
                .await,
            );
        }
        return Ok(());
    }

    let candidate_path = hosts_path.with_extension("tmp");
    write_atomic_candidate(&candidate_path, &hosts_content).await?;
    validate_with(ops, &candidate_path, micro_networks, enable_dbus).await?;
    tokio::fs::rename(&candidate_path, hosts_path)
        .await
        .map_err(|source| DhcpError::Swap {
            path: hosts_path.to_owned(),
            source,
        })?;

    if networks_changed || !base_matches || !dnsmasq_running {
        // Restart rather than reload, and tear down an orphan from a prior
        // net-helper lifetime too: whatever is running was configured for a
        // different set of interfaces, so reusing it would leave the new
        // network's bridge unserved (or keep answering on a deleted one).
        // Only the resolver-native restart waits for that process to exit;
        // the default path signals and returns, as it always has.
        let stop = stop_running_dnsmasq_bounded(
            &mut state,
            hosts_path,
            ops,
            enable_dbus,
            ORPHAN_EXIT_BOUND,
            ORPHAN_EXIT_STEP,
        )
        .await;
        record_stop(&mut state, stop);
        let child = spawn_resolver(
            ops,
            hosts_path,
            micro_networks,
            &mut state.dbus_start_failed,
            enable_dbus,
        )
        .await?;
        state.child = Some(child);
        state.served_networks = Some(micro_networks.to_vec());
    } else {
        match state.child.as_mut() {
            Some(child) => reload(child)?,
            // No Child handle in *this* process's memory doesn't mean no
            // dnsmasq is running — a prior net-helper instance (before a
            // restart) may have spawned one that's still alive, orphaned but
            // otherwise healthy, tracked only by its own pid file. Reusing it
            // is what makes a restart not silently strand every VM started
            // afterwards without a working DHCP reload target.
            None => match running_orphan_pid(hosts_path).await {
                Some(pid) => reload_pid(pid)?,
                None => {
                    let child = spawn_resolver(
                        ops,
                        hosts_path,
                        micro_networks,
                        &mut state.dbus_start_failed,
                        enable_dbus,
                    )
                    .await?;
                    state.child = Some(child);
                }
            },
        }
    }

    // The reservation snapshot has already been installed. Remember it
    // even when retirement fails, so delayed snapshots cannot roll it back.
    // The identical-snapshot path retries the resolver cleanup. The error is
    // logged, not returned: this Result is what VM start treats as fatal.
    state.applied_revision = Some(revision);
    state.applied_leases = leases.clone();
    let serving_native = enable_dbus && !state.dbus_start_failed;
    let daemon_gone = native_daemon_gone(&mut state, ops, serving_native).await;
    log_retirement(
        ops,
        release_stale_leases_with(
            ops,
            hosts_path,
            &leases,
            micro_networks,
            retirement_limits(serving_native, native_requested, daemon_gone),
        )
        .await,
    );
    Ok(())
}

/// Network changes still apply, but cannot roll back newer IPAM reservations.
fn snapshot_reservations(
    state: &DhcpState,
    revision: u64,
    leases: &[DhcpLeaseEntry],
    networks: &[MicroNetworkSpec],
) -> (u64, Vec<DhcpLeaseEntry>) {
    match state.applied_revision {
        Some(applied) if revision < applied => (applied, state.applied_leases.clone()),
        _ => (revision, dhcpv6_reservations_only(leases, networks)),
    }
}

/// Whether this snapshot can be skipped as stale/duplicate. A changed
/// network set never counts as stale, however old its revision: the set of
/// interfaces dnsmasq serves is not part of the lease snapshot, so a
/// MicroNetwork created before it holds any VM bumps no lease revision at
/// all and would otherwise never reach dnsmasq's config.
fn is_stale_snapshot(applied_revision: Option<u64>, revision: u64, networks_changed: bool) -> bool {
    !networks_changed && applied_revision.is_some_and(|applied| applied >= revision)
}

/// A duplicate lease snapshot is safe to skip only while the process serving
/// it is still alive. VM starts resend the same revision, so this health gate
/// is also how a crashed dnsmasq is recovered without operator intervention.
fn can_skip_snapshot(
    applied_revision: Option<u64>,
    revision: u64,
    networks_changed: bool,
    dnsmasq_running: bool,
    files_match: bool,
) -> bool {
    dnsmasq_running
        && files_match
        && is_stale_snapshot(applied_revision, revision, networks_changed)
}

/// Reaps an exited supervised child and reports whether it is still running.
/// Merely retaining a [`Child`] handle is not a liveness check: an exited,
/// unreaped child still has a PID and accepts `kill(pid, 0)` as a zombie.
fn owned_child_running(state: &mut DhcpState) -> Result<bool, DhcpError> {
    let Some(child) = state.child.as_mut() else {
        return Ok(false);
    };
    match child.try_wait().map_err(DhcpError::Inspect)? {
        None => Ok(true),
        Some(status) => {
            eprintln!("[WARN] dnsmasq exited with {status}; restarting it on this DHCP sync");
            state.child = None;
            Ok(false)
        }
    }
}

/// Terminates whatever dnsmasq is currently running — this process's own
/// child if it has one, otherwise an orphan left by a previous net-helper
/// lifetime (found via its pid file). Best-effort: if nothing is running, or
/// the signal fails because it already exited, there is nothing to clean up
/// and the caller can go straight to spawning a replacement.
async fn stop_running_dnsmasq(state: &mut DhcpState, hosts_path: &Path) {
    let system = SystemPlatform;
    // The default path does not wait. Resolver-native restarts pass `true`.
    let _ = stop_running_dnsmasq_bounded(
        state,
        hosts_path,
        &system,
        false,
        ORPHAN_EXIT_BOUND,
        ORPHAN_EXIT_STEP,
    )
    .await;
}

/// Outcome of signaling the resolver this pool was tracking.
struct SignaledStop {
    /// Nothing was running, or the signaled process has exited.
    gone: bool,
    /// Pid that was signaled, when this stop waited for it.
    signaled: Option<u32>,
    /// Pid that may still own the bus name.
    still_running: Option<u32>,
}

/// When `wait_for_exit` is false the signal is unchanged from the DHCPRELEASE
/// path: fire and return, without recording a predecessor.
async fn stop_running_dnsmasq_bounded<P: HostOps + ?Sized>(
    state: &mut DhcpState,
    hosts_path: &Path,
    ops: &P,
    wait_for_exit: bool,
    bound: Duration,
    step: Duration,
) -> SignaledStop {
    if let Some(mut child) = state.child.take() {
        let pid = child.id();
        let stopped = child.kill().await.is_ok();
        if !wait_for_exit {
            return SignaledStop {
                gone: true,
                signaled: None,
                still_running: None,
            };
        }
        if stopped {
            return SignaledStop {
                gone: true,
                signaled: pid,
                still_running: None,
            };
        }
        return SignaledStop {
            gone: false,
            signaled: pid,
            still_running: pid,
        };
    }
    if let Some(pid) = running_orphan_pid(hosts_path).await {
        // SAFETY: sending a signal is memory-safe; a stale/reused pid only
        // risks misdelivering the signal, not memory unsafety.
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        if !wait_for_exit {
            return SignaledStop {
                gone: true,
                signaled: None,
                still_running: None,
            };
        }
        let gone = wait_until_gone(ops, pid, bound, step).await;
        return SignaledStop {
            gone,
            signaled: Some(pid),
            still_running: (!gone).then_some(pid),
        };
    }
    SignaledStop {
        gone: true,
        signaled: None,
        still_running: None,
    }
}

fn record_stop(state: &mut DhcpState, stop: SignaledStop) {
    if let Some(pid) = stop.still_running {
        state.unresolved_predecessor = Some(pid);
    } else if stop.gone && state.unresolved_predecessor == stop.signaled {
        state.unresolved_predecessor = None;
    }
}

/// `true` when native deletion may run. A predecessor that was not seen to
/// exit keeps deletion off until a later sync observes that pid gone.
async fn native_daemon_gone<P: HostOps + ?Sized>(
    state: &mut DhcpState,
    ops: &P,
    serving_native: bool,
) -> bool {
    if !serving_native {
        return true;
    }
    predecessor_cleared(state, ops).await
}

async fn predecessor_cleared<P: HostOps + ?Sized>(state: &mut DhcpState, ops: &P) -> bool {
    let Some(pid) = state.unresolved_predecessor else {
        return true;
    };
    if ops.process_gone(pid).await {
        state.unresolved_predecessor = None;
        true
    } else {
        false
    }
}

/// Poll until `pid` cannot own a bus name, or until `bound` elapses.
async fn wait_until_gone<P: HostOps + ?Sized>(
    ops: &P,
    pid: u32,
    bound: Duration,
    step: Duration,
) -> bool {
    let start = std::time::Instant::now();
    loop {
        if ops.process_gone(pid).await {
            return true;
        }
        if start.elapsed() >= bound {
            return false;
        }
        tokio::time::sleep(step).await;
    }
}

/// Reads dnsmasq's own pid file and returns its pid if that process is
/// still alive and is not a zombie. `kill(pid, 0)` alone is insufficient:
/// Linux reports success for an unreaped zombie, which cannot serve DHCP or
/// react to SIGHUP.
async fn running_orphan_pid(hosts_path: &Path) -> Option<u32> {
    let text = tokio::fs::read_to_string(runtime_path(hosts_path, "pid"))
        .await
        .ok()?;
    let pid: u32 = text.trim().parse().ok()?;
    // SAFETY: signal 0 sends nothing; it only probes whether `pid` exists
    // and is signalable, per kill(2).
    if unsafe { libc::kill(pid as i32, 0) } != 0 {
        return None;
    }
    let stat = tokio::fs::read_to_string(format!("/proc/{pid}/stat"))
        .await
        .ok()?;
    if !proc_state(&stat).is_some_and(|state| state != 'Z') {
        return None;
    }
    let command = tokio::fs::read(format!("/proc/{pid}/cmdline")).await.ok()?;
    is_firecrab_dnsmasq(&command, &base_config_path(hosts_path)).then_some(pid)
}

/// A stale/reused PID file must never turn an unrelated process into our
/// reload/stop target. Orphans must serve this helper's own config file.
fn is_firecrab_dnsmasq(command: &[u8], config_path: &Path) -> bool {
    let mut arguments = command.split(|byte| *byte == 0);
    let Some(program) = arguments
        .next()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    else {
        return false;
    };
    let expected_config = format!("--conf-file={}", config_path.display());
    Path::new(program)
        .file_name()
        .is_some_and(|name| name == "dnsmasq")
        && arguments.any(|argument| argument == expected_config.as_bytes())
}

/// Extracts the one-character process state after `/proc/<pid>/stat`'s
/// parenthesized command name. Use the last delimiter because a command name
/// itself may contain `)` characters.
fn proc_state(stat: &str) -> Option<char> {
    stat.rsplit_once(") ")?.1.chars().next()
}

/// Tells `pid` (not necessarily a process this instance spawned) to
/// re-read its hosts file.
fn reload_pid(pid: u32) -> Result<(), DhcpError> {
    // SAFETY: as in `reload` — sending a signal is memory-safe.
    let result = unsafe { libc::kill(pid as i32, libc::SIGHUP) };
    if result < 0 {
        return Err(DhcpError::Reload(io::Error::last_os_error()));
    }
    Ok(())
}
/// A live process plus matching file bytes is the minimum evidence needed
/// for a duplicate revision. Missing, edited, or unreadable files are repaired.
async fn file_matches(path: &Path, expected: &str) -> bool {
    let Ok(content) = tokio::fs::read_to_string(path).await else {
        return false;
    };
    let Ok(metadata) = tokio::fs::metadata(path).await else {
        return false;
    };
    content == expected && metadata.permissions().mode() & 0o444 == 0o444
}

/// Writes `content` to `path` and fsyncs it before returning, so a crash
/// right after this call can never leave a half-written candidate file.
async fn write_atomic_candidate(path: &Path, content: &str) -> Result<(), DhcpError> {
    // Doesn't rely on the net-helper socket happening to share the same
    // parent directory (today `/run/firecrab/` for both, but that's a
    // coincidence of the default paths, not something this module should
    // depend on) — ensured directly instead.
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| DhcpError::Write {
                path: path.to_owned(),
                source,
            })?;
    }
    let mut file = File::create(path)
        .await
        .map_err(|source| DhcpError::Write {
            path: path.to_owned(),
            source,
        })?;
    // `dnsmasq` initially opens its config as root, then drops privileges.
    // A later SIGHUP reopens `dhcp-hostsfile` as that unprivileged account,
    // so relying on the helper's umask (which can produce 0600) would leave
    // a newly atomically-renamed reservation snapshot unreadable and make
    // every newly allocated IP appear unavailable.
    file.set_permissions(std::fs::Permissions::from_mode(DNSMASQ_READABLE_MODE))
        .await
        .map_err(|source| DhcpError::Write {
            path: path.to_owned(),
            source,
        })?;
    file.write_all(content.as_bytes())
        .await
        .map_err(|source| DhcpError::Write {
            path: path.to_owned(),
            source,
        })?;
    file.sync_all().await.map_err(|source| DhcpError::Write {
        path: path.to_owned(),
        source,
    })
}

/// Validates the base config (interface/range/hostsfile-path directives)
/// via `dnsmasq --test`, without starting a real dnsmasq. A rejected
/// candidate leaves the live hosts file untouched, since the caller only
/// renames it in on success. Note `--test` does not deeply validate the
/// *content* of the referenced hosts file — only its own directives — but
/// that content only ever comes from already-typed `MacAddr`/`Ipv4Addr`
/// values (see [`render_hosts_file`]), so there is no path that could hand
/// it malformed lines to catch in the first place.
#[cfg(test)]
async fn validate(
    candidate_hosts_path: &Path,
    micro_networks: &[MicroNetworkSpec],
) -> Result<(), DhcpError> {
    let system = SystemPlatform;
    validate_with(
        &system,
        candidate_hosts_path,
        micro_networks,
        dhcp_control_enabled(),
    )
    .await
}

async fn validate_with<P: HostOps + ?Sized>(
    ops: &P,
    candidate_hosts_path: &Path,
    micro_networks: &[MicroNetworkSpec],
    enable_dbus: bool,
) -> Result<(), DhcpError> {
    let config = render_base_config_mode(candidate_hosts_path, micro_networks, enable_dbus);
    let config_path = candidate_hosts_path.with_extension("test-conf");
    write_atomic_candidate(&config_path, &config).await?;

    // dnsmasq's getopt parsing rejects `--conf-file <path>` as two argv
    // entries ("junk found in command line") — it must be one `--conf-file=`
    // argument.
    let args = [
        "--test".to_owned(),
        format!("--conf-file={}", config_path.display()),
    ];
    let output = ops.run("dnsmasq", &args).await.map_err(DhcpError::Spawn)?;
    let _ = tokio::fs::remove_file(&config_path).await;

    if output.success {
        Ok(())
    } else {
        Err(DhcpError::ConfigInvalid {
            stderr: output.stderr,
        })
    }
}

/// Derive separate private runtime files while preserving all legacy names.
fn runtime_path(hosts: &Path, suffix: &str) -> PathBuf {
    let private = hosts
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("dnsmasq-private-"));
    let prefix = if private {
        "dnsmasq-private"
    } else {
        "dnsmasq"
    };
    let separator = if matches!(suffix, "services.hosts" | "vms.hosts") {
        "-"
    } else {
        "."
    };
    hosts.with_file_name(format!("{prefix}{separator}{suffix}"))
}

/// Where the base config (bridge/range/hostsfile directives) is written —
/// must differ from `hosts_path` itself. `hosts_path` already ends in
/// `.conf`, so deriving this via `.with_extension("conf")` would be a no-op
/// and collide the two files into one. Every `sync_dhcp_leases` call then
/// overwrites that shared path with nothing but bare lease lines, wiping out
/// the base config's own `interface=`/`dhcp-range=`/`dhcp-hostsfile=`
/// directives — and dnsmasq's SIGHUP-triggered hostsfile reload rejects the
/// `dhcp-host=`-prefixed lines it left behind ("bad hex constant"), silently
/// breaking every reservation for the process's whole lifetime.
fn base_config_path(hosts_path: &Path) -> PathBuf {
    runtime_path(hosts_path, "conf")
}

fn service_hosts_path(hosts_path: &Path) -> PathBuf {
    runtime_path(hosts_path, "services.hosts")
}

/// Independent IPAM-backed records, never replaced by a Pipe service refresh.
fn vm_hosts_path(hosts_path: &Path) -> PathBuf {
    runtime_path(hosts_path, "vms.hosts")
}

/// Keep VM records separate from Pipe routes so a service refresh cannot erase
/// reserved VM names. Legacy forwarding keeps its existing lease-based behavior.
async fn write_vm_dns(
    actor: &DhcpPool,
    leases: &[DhcpLeaseEntry],
    networks: &[MicroNetworkSpec],
) -> Result<bool, DhcpError> {
    if actor.mode != MicroNetworkDnsMode::PrivateOnly {
        return Ok(false);
    }
    // Configuration-only changes can remove a network without advancing the
    // lease revision. Its retained checkpoint must not keep publishing names.
    let leases: Vec<_> = leases
        .iter()
        .filter(|lease| {
            networks
                .iter()
                .any(|network| network.dns_mode == actor.mode && network.contains(lease.ipv4))
        })
        .copied()
        .collect();
    write_dns_hosts(
        &vm_hosts_path(&actor.hosts_path),
        &render_vm_hosts_file(&leases),
    )
    .await
}

/// Skip identical readable input; otherwise publish a complete atomic snapshot.
async fn write_dns_hosts(path: &Path, text: &str) -> Result<bool, DhcpError> {
    if file_matches(path, text).await {
        return Ok(false);
    }
    let candidate = path.with_extension("tmp");
    write_atomic_candidate(&candidate, text).await?;
    tokio::fs::rename(candidate, path)
        .await
        .map_err(|source| DhcpError::Swap {
            path: path.to_owned(),
            source,
        })?;
    Ok(true)
}

async fn write_service_dns(actor: &DhcpPool) -> Result<(bool, bool), DhcpError> {
    use firecrab_helper_protocol::pipe::Config;
    let text = match Config::read(&actor.manifest_path) {
        Ok(mut config) => {
            config.routes.retain(|route| {
                route
                    .network
                    .as_ref()
                    .is_some_and(|network| network.dns_mode == actor.mode)
            });
            config.internal_dns_hosts()
        }
        Err(_) if !actor.manifest_path.exists() => String::new(),
        Err(error) => return Err(DhcpError::ServiceRoutes(error.to_string())),
    };
    let changed = write_dns_hosts(&service_hosts_path(&actor.hosts_path), &text).await?;
    Ok((!text.is_empty(), changed))
}

/// Rebuild DNS from committed routes after a Pipe transaction. SIGHUP also clears
/// cached negative answers, so a newly published service resolves immediately.
pub async fn refresh_service_dns(actor: &DhcpActor) -> Result<(), DhcpError> {
    for pool in [&actor.legacy, &actor.private] {
        refresh_pool_service_dns(pool).await?;
    }
    Ok(())
}

/// Reload service records in one pool, leaving the other pool's cache intact.
async fn refresh_pool_service_dns(actor: &DhcpPool) -> Result<(), DhcpError> {
    let mut state = actor.state.lock().await;
    let (has_services, changed) = write_service_dns(actor).await?;
    if !changed && !has_services {
        return Ok(());
    }
    if owned_child_running(&mut state)? {
        if changed {
            reload(state.child.as_mut().expect("live dnsmasq child"))?;
        }
    } else if let Some(pid) = running_orphan_pid(&actor.hosts_path).await {
        if changed {
            reload_pid(pid)?;
        }
    } else if let Some(networks) = state
        .served_networks
        .clone()
        .filter(|networks| !networks.is_empty())
    {
        let child = spawn_for_recovery(
            &SystemPlatform,
            &mut state,
            &actor.hosts_path,
            &networks,
            dhcp_control_enabled(),
            Path::new(DBUS_POLICY_FILE),
        )
        .await?;
        state.child = Some(child);
    } else if has_services {
        return Err(DhcpError::ServiceRoutes(
            "DNS is not running; reconcile the MicroNetworks before publishing internal routes"
                .into(),
        ));
    }
    Ok(())
}

/// Service-DNS recovery uses the same preflight and the same restore as a
/// lease sync: a native start that exits is replaced by a non-D-Bus resolver.
async fn spawn_for_recovery<P: HostOps + ?Sized>(
    ops: &P,
    state: &mut DhcpState,
    hosts_path: &Path,
    micro_networks: &[MicroNetworkSpec],
    native_requested: bool,
    policy_path: &Path,
) -> Result<Child, DhcpError> {
    let enable_dbus = !state.dbus_start_failed
        && effective_native(ops, native_requested, hosts_path, policy_path).await;
    spawn_resolver(
        ops,
        hosts_path,
        micro_networks,
        &mut state.dbus_start_failed,
        enable_dbus,
    )
    .await
}

/// Starts dnsmasq. When `enable_dbus` is set and the process exits during
/// startup, the non-D-Bus configuration is written back and the resolver is
/// started without D-Bus so DHCP and DNS keep working. The flag is latched
/// only after that restored resolver is running. A bind failure or an
/// orphan that also exits is not recorded as a D-Bus failure, so a later
/// sync can try the native configuration again.
async fn spawn_resolver<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
    micro_networks: &[MicroNetworkSpec],
    dbus_start_failed: &mut bool,
    enable_dbus: bool,
) -> Result<Child, DhcpError> {
    if !enable_dbus {
        return spawn_dnsmasq_once(ops, hosts_path, micro_networks, false).await;
    }
    match spawn_dnsmasq_once(ops, hosts_path, micro_networks, true).await {
        Ok(child) => Ok(child),
        Err(DhcpError::Exited(status)) => {
            ops.report(
                ReportLevel::Warn,
                &format!(
                    "D-Bus resolver exited during startup ({status}); restoring non-D-Bus configuration so DHCP and DNS keep working"
                ),
            );
            match spawn_dnsmasq_once(ops, hosts_path, micro_networks, false).await {
                Ok(child) => {
                    *dbus_start_failed = true;
                    Ok(child)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

/// Starts dnsmasq bound to the live hosts file, in the foreground so this
/// process supervises it directly (matching how Firecracker's own child
/// processes are supervised, rather than a separately-managed systemd
/// unit — every privileged host process this project runs is owned by
/// `firecrab-helper` alone).
async fn spawn_dnsmasq_once<P: HostOps + ?Sized>(
    ops: &P,
    hosts_path: &Path,
    micro_networks: &[MicroNetworkSpec],
    enable_dbus: bool,
) -> Result<Child, DhcpError> {
    let config_path = base_config_path(hosts_path);
    write_atomic_candidate(
        &config_path,
        &render_base_config_mode(hosts_path, micro_networks, enable_dbus),
    )
    .await?;

    let mut child = Command::new(ops.resolver_program())
        .arg("--keep-in-foreground")
        .arg(format!("--conf-file={}", config_path.display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(DhcpError::Spawn)?;
    // Bind/configuration failures happen immediately. Do not cache this
    // revision as served by a child that has already exited.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    if let Some(status) = child.try_wait().map_err(DhcpError::Inspect)? {
        return Err(DhcpError::Exited(status.to_string()));
    }
    Ok(child)
}

/// Tells a running dnsmasq to re-read its hosts file.
fn reload(child: &mut Child) -> Result<(), DhcpError> {
    let Some(pid) = child.id() else {
        return Err(DhcpError::Reload(io::Error::new(
            io::ErrorKind::NotFound,
            "dnsmasq has already exited",
        )));
    };
    // SAFETY: sending a signal is memory-safe; a stale/reused pid only
    // risks misdelivering the signal, not memory unsafety.
    let result = unsafe { libc::kill(pid as i32, libc::SIGHUP) };
    if result < 0 {
        return Err(DhcpError::Reload(io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;

    use firecrab_helper_protocol::network::MicroNetworkIpv6Spec;
    use uuid::Uuid;

    use super::*;

    fn isolated_actor(dir: &tempfile::TempDir) -> DhcpActor {
        DhcpActor::at(
            dir.path().join("dnsmasq-hosts.conf"),
            dir.path().join("pipe.json"),
        )
    }

    #[tokio::test]
    async fn service_dns_rebuilds_from_durable_routes_and_refuses_damaged_manifests() {
        use firecrab_helper_protocol::pipe::{Config, ServiceRouteRequest};
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let config: Config =
            serde_json::from_value(serde_json::json!({"routes":[],"tunnel":null})).unwrap();
        let publish: ServiceRouteRequest = serde_json::from_value(serde_json::json!({
            "action":"publish_internal", "owner":{"serviceId":Uuid::from_u128(1),"deploymentId":Uuid::from_u128(2)},
            "name":"api", "network":{"micro_network_id":Uuid::from_u128(3),"gateway":"172.30.0.1","prefix":24},
            "upstreams":["172.30.0.2:8080"]
        })).unwrap();
        let next = publish.updated_config(&config).unwrap();
        tokio::fs::write(
            &actor.legacy.manifest_path,
            serde_json::to_vec(&next).unwrap(),
        )
        .await
        .unwrap();
        assert!(write_service_dns(&actor.legacy).await.unwrap().0);
        assert!(
            refresh_service_dns(&actor).await.is_err(),
            "an absent DNS runtime must not confirm publication"
        );
        let path = service_hosts_path(&actor.legacy.hosts_path);
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "172.30.0.1 api.internal\n"
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        tokio::fs::write(&path, "203.0.113.1 api.internal\n")
            .await
            .unwrap();
        write_service_dns(&actor.legacy).await.unwrap();
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            next.internal_dns_hosts()
        );
        // The next helper lifetime repairs DNS using the same persisted routes.
        let reopened = isolated_actor(&dir);
        write_service_dns(&reopened.legacy).await.unwrap();
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            next.internal_dns_hosts()
        );
        tokio::fs::write(&actor.legacy.manifest_path, "invalid")
            .await
            .unwrap();
        assert!(refresh_service_dns(&actor).await.is_err());
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            next.internal_dns_hosts()
        );
        tokio::fs::write(
            &actor.legacy.manifest_path,
            serde_json::to_vec(&config).unwrap(),
        )
        .await
        .unwrap();
        refresh_service_dns(&actor).await.unwrap();
        assert_eq!(tokio::fs::read_to_string(&path).await.unwrap(), "");
        let base = render_base_config(&actor.legacy.hosts_path, &[]);
        assert!(base.contains("local=/internal/\n"));
        assert!(base.contains(&format!("addn-hosts={}\n", path.display())));
    }

    fn lease(vm_id: u128, ipv4: &str, mac: &str) -> DhcpLeaseEntry {
        DhcpLeaseEntry {
            vm_id: Uuid::from_u128(vm_id),
            ipv4: ipv4.parse().unwrap(),
            ipv6: None,
            mac: mac.parse().unwrap(),
        }
    }

    #[test]
    fn render_hosts_file_emits_one_line_per_lease_with_its_hostname() {
        let leases = [
            lease(1, "172.30.0.5", "02:fc:00:00:00:05"),
            lease(2, "172.30.0.6", "02:fc:00:00:00:06"),
        ];
        let rendered = render_hosts_file(&leases);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0],
            format!(
                "02:fc:00:00:00:05,172.30.0.5,{}",
                guest_hostname(Uuid::from_u128(1))
            )
        );
    }

    #[test]
    fn render_hosts_file_of_an_empty_snapshot_is_empty() {
        assert_eq!(render_hosts_file(&[]), "");
    }

    fn active(ipv4: &str, mac: &str) -> (Ipv4Addr, MacAddr) {
        (ipv4.parse().unwrap(), mac.parse().unwrap())
    }

    #[tokio::test]
    async fn control_reconciliation_does_not_treat_missing_lease_file_as_empty() {
        let temp = tempfile::tempdir().unwrap();
        let hosts = temp.path().join("dnsmasq-hosts.conf");
        assert!(checked_active_leases(&hosts).await.is_err());
        tokio::fs::write(runtime_path(&hosts, "leases"), "")
            .await
            .unwrap();
        assert!(checked_active_leases(&hosts).await.unwrap().is_empty());
    }

    // Invoked only in a disposable network namespace with its own dnsmasq
    // and root-private test bus, never against the installed resolver.
    #[tokio::test]
    #[ignore = "requires isolated dnsmasq and a root-private fixture bus"]
    async fn resolver_retirement_live_fixture() {
        let fixture = std::env::var("FIRECRAB_DHCP_TEST_FIXTURE").expect("isolated fixture");
        let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").expect("private bus");
        assert!(address.starts_with("unix:path=/tmp/fc-dhcp-test."));
        assert!(dhcp_control_enabled());
        let hosts = Path::new(&fixture).join("dnsmasq-private-hosts.conf");
        let live = active("192.0.2.9", "02:fc:00:00:00:09");
        assert_eq!(checked_active_leases(&hosts).await.unwrap().len(), 2);
        let protected = [
            lease(2, "192.0.2.5", "02:fc:00:00:00:02"),
            lease(9, "192.0.2.9", "02:fc:00:00:00:09"),
        ];
        // Already reserved for a different MAC: DeleteDhcpLease must not run.
        // DHCPRELEASE for the old client is best-effort and must not fail the sync.
        release_stale_leases(&hosts, &protected, &[]).await.unwrap();
        assert!(checked_active_leases(&hosts).await.unwrap().contains(&live));
        let current = [lease(9, "192.0.2.9", "02:fc:00:00:00:09")];
        release_stale_leases(&hosts, &current, &[]).await.unwrap();
        assert_eq!(checked_active_leases(&hosts).await.unwrap(), vec![live]);
        release_stale_leases(&hosts, &current, &[]).await.unwrap();
        assert_eq!(checked_active_leases(&hosts).await.unwrap(), vec![live]);
    }

    #[test]
    fn resolver_delete_never_targets_a_current_reservation() {
        let (ip, _) = active("172.30.0.5", "02:fc:00:00:00:01");
        assert!(resolver_delete_allowed(ip, &[]));
        assert!(!resolver_delete_allowed(
            ip,
            &[lease(2, "172.30.0.5", "02:fc:00:00:00:02")]
        ));
        assert!(resolver_delete_allowed(
            ip,
            &[lease(2, "172.30.0.6", "02:fc:00:00:00:02")]
        ));
    }

    #[test]
    fn client_id_is_preserved_for_matching_pair_only() {
        let (ip, mac) = active("172.30.0.5", "02:fc:00:00:00:01");
        let text = "1784810338 02:fc:00:00:00:01 172.30.0.5 old 01:02:fc:00:00:00:01\n";
        assert_eq!(
            lease_client_id(text, ip, mac).as_deref(),
            Some("01:02:fc:00:00:00:01")
        );
        assert!(lease_client_id(&text.replace("01:02:fc:00:00:00:01", "*"), ip, mac).is_none());
        assert!(lease_client_id(text, "172.30.0.6".parse().unwrap(), mac).is_none());
    }

    #[test]
    fn resolver_control_names_separate_private_and_legacy() {
        assert_ne!(
            dhcp_bus_name(Path::new("/run/firecrab/dnsmasq-private-hosts.conf")),
            dhcp_bus_name(Path::new("/run/firecrab/dnsmasq-hosts.conf"))
        );
    }

    #[test]
    fn stale_leases_flags_an_ip_reused_by_a_different_mac() {
        // Regression: a deleted VM's IP handed straight to a new VM's new
        // MAC (this project's IPAM reuses addresses immediately) must be
        // force-released, or dnsmasq refuses it as still actively leased
        // to the old MAC until the lease's full hour expires.
        let old = active("172.30.0.5", "02:fc:00:00:00:01");
        let current = [lease(2, "172.30.0.5", "02:fc:00:00:00:02")];
        assert_eq!(stale_leases(vec![old], &current), vec![old]);
    }

    #[test]
    fn stale_leases_flags_a_deleted_vms_ip_even_with_no_replacement() {
        let old = active("172.30.0.5", "02:fc:00:00:00:01");
        assert_eq!(stale_leases(vec![old], &[]), vec![old]);
    }

    #[test]
    fn stale_leases_ignores_an_unchanged_reservation() {
        let old = active("172.30.0.5", "02:fc:00:00:00:01");
        let current = [lease(1, "172.30.0.5", "02:fc:00:00:00:01")];
        assert!(stale_leases(vec![old], &current).is_empty());
    }

    #[test]
    fn parse_lease_file_reads_one_ip_mac_pair_per_line() {
        let text = "\
            1784810338 02:fc:00:00:00:01 172.30.0.5 fc-abc123456789 *\n\
            1784810400 02:fc:00:00:00:02 172.30.0.6 * 01:02:fc:00:00:00:02\n";
        assert_eq!(
            parse_lease_file(text),
            vec![
                active("172.30.0.5", "02:fc:00:00:00:01"),
                active("172.30.0.6", "02:fc:00:00:00:02"),
            ]
        );
    }

    #[test]
    fn parse_lease_file_skips_blank_and_malformed_lines_instead_of_failing() {
        let text = "\n \
            not-enough-fields\n\
            1784810338 not-a-mac 172.30.0.5 fc-abc123456789 *\n\
            1784810338 02:fc:00:00:00:01 not-an-ip fc-abc123456789 *\n\
            1784810338 02:fc:00:00:00:03 172.30.0.7 fc-abc123456789 *\n";
        assert_eq!(
            parse_lease_file(text),
            vec![active("172.30.0.7", "02:fc:00:00:00:03")]
        );
    }

    #[test]
    fn parse_lease_file_of_an_empty_string_is_empty() {
        assert!(parse_lease_file("").is_empty());
    }

    #[tokio::test]
    async fn duplicate_dhcp_revision_requires_unchanged_readable_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("hosts.conf");
        assert!(!file_matches(&path, "reservation").await);
        write_atomic_candidate(&path, "reservation").await.unwrap();
        assert!(file_matches(&path, "reservation").await);
        tokio::fs::write(&path, "tampered").await.unwrap();
        assert!(!file_matches(&path, "reservation").await);
        assert!(!can_skip_snapshot(Some(5), 5, false, true, false));
        write_atomic_candidate(&path, "reservation").await.unwrap();
        tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .await
            .unwrap();
        assert!(!file_matches(&path, "reservation").await);
    }

    #[test]
    fn base_config_path_never_collides_with_the_hosts_file_it_describes() {
        // Regression: `base_config_path` used to be derived via
        // `hosts_path.with_extension("conf")`, a no-op for a path that
        // already ends in `.conf` — it silently returned `hosts_path`
        // itself, so `spawn_dnsmasq` wrote the base config on top of the
        // live lease-reservation file (see its doc comment for the fallout).
        let hosts_path = Path::new(HOSTS_FILE);
        let config_path = base_config_path(hosts_path);
        assert_ne!(config_path, hosts_path);
    }

    fn sample_network(id: u128, gateway: &str, prefix: u8) -> MicroNetworkSpec {
        MicroNetworkSpec {
            dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
            micro_network_id: Uuid::from_u128(id),
            gateway: gateway.parse().unwrap(),
            prefix,
            // DHCP is served on the network's own bridge either way — the
            // internet toggle only governs what leaves it.
            internet_enabled: true,
            uplink: None,
            ipv6: None,
        }
    }

    #[test]
    fn private_dns_has_no_upstream_and_uses_independent_runtime_files() {
        let actor = DhcpActor::at(
            PathBuf::from(HOSTS_FILE),
            PathBuf::from("/missing-manifest"),
        );
        let legacy = sample_network(1, "172.30.1.1", 24);
        let private = MicroNetworkSpec {
            dns_mode: MicroNetworkDnsMode::PrivateOnly,
            ..sample_network(2, "172.30.2.1", 24)
        };
        let old = render_base_config(&actor.legacy.hosts_path, &[legacy]);
        let strict = render_base_config(&actor.private.hosts_path, std::slice::from_ref(&private));
        for option in [
            "no-resolv\n",
            "no-poll\n",
            "no-hosts\n",
            "local=/#/\n",
            "domain=internal\n",
        ] {
            assert!(strict.contains(option), "{option}");
            assert!(
                !old.contains(option),
                "legacy behavior must remain unchanged"
            );
        }
        assert!(strict.contains(&format!("interface={}\n", private.bridge_name())));
        assert!(strict.contains("dhcp-range=172.30.2.0,static\n"));
        assert!(
            !strict.contains("auth-server"),
            "authoritative mode disables DHCP on that interface"
        );
        for suffix in ["conf", "pid", "leases", "services.hosts"] {
            assert_ne!(
                runtime_path(&actor.legacy.hosts_path, suffix),
                runtime_path(&actor.private.hosts_path, suffix)
            );
        }
        assert!(strict.contains("pid-file=/run/firecrab/dnsmasq-private.pid\n"));
        assert!(strict.contains("dhcp-leasefile=/run/firecrab/dnsmasq-private.leases\n"));
    }

    #[tokio::test]
    async fn service_dns_files_share_names_only_within_the_same_posture_group() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = |id, ip, mode| MicroNetworkSpec {
            dns_mode: mode,
            ..sample_network(id, ip, 24)
        };
        let config = serde_json::json!({ "routes": [
            {"owner":{"serviceId":Uuid::from_u128(10),"deploymentId":Uuid::from_u128(11)}, "host":"legacy.internal", "upstreams":["172.30.1.2:8080"], "network":network(1,"172.30.1.1",MicroNetworkDnsMode::LegacyForward)},
            {"owner":{"serviceId":Uuid::from_u128(20),"deploymentId":Uuid::from_u128(21)}, "host":"private-one.internal", "upstreams":["172.30.2.2:8080"], "network":network(2,"172.30.2.1",MicroNetworkDnsMode::PrivateOnly)},
            {"owner":{"serviceId":Uuid::from_u128(30),"deploymentId":Uuid::from_u128(31)}, "host":"private-two.internal", "upstreams":["172.30.3.2:8080"], "network":network(3,"172.30.3.1",MicroNetworkDnsMode::PrivateOnly)}
        ], "tunnel":null });
        tokio::fs::write(
            &actor.legacy.manifest_path,
            serde_json::to_vec(&config).unwrap(),
        )
        .await
        .unwrap();
        write_service_dns(&actor.legacy).await.unwrap();
        write_service_dns(&actor.private).await.unwrap();
        let legacy = tokio::fs::read_to_string(service_hosts_path(&actor.legacy.hosts_path))
            .await
            .unwrap();
        let private = tokio::fs::read_to_string(service_hosts_path(&actor.private.hosts_path))
            .await
            .unwrap();
        assert_eq!(legacy, "172.30.1.1 legacy.internal\n");
        assert_eq!(
            private,
            "172.30.2.1 private-one.internal\n172.30.3.1 private-two.internal\n"
        );
        assert_eq!(
            write_service_dns(&actor.private).await.unwrap(),
            (true, false)
        );
    }

    #[tokio::test]
    async fn unrelated_lease_revision_preserves_the_legacy_process_and_durable_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let networks = vec![sample_network(1, "172.30.1.1", 24)];
        let leases = vec![lease(1, "172.30.1.2", "02:fc:00:00:00:01")];
        let path = &actor.legacy.hosts_path;
        let config = render_base_config(path, &networks);
        write_atomic_candidate(&base_config_path(path), &config)
            .await
            .unwrap();
        write_atomic_candidate(path, &render_hosts_file(&leases))
            .await
            .unwrap();
        write_service_dns(&actor.legacy).await.unwrap();
        let mut child = Command::new("sleep")
            .arg("60")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        {
            let mut state = actor.legacy.state.lock().await;
            state.child = Some(child);
            state.served_networks = Some(networks.clone());
            state.applied_leases = leases.clone();
            state.applied_revision = Some(1);
        }
        sync_pool(&actor.legacy, 2, &leases, &networks)
            .await
            .unwrap();
        let mut state = actor.legacy.state.lock().await;
        child = state.child.take().unwrap();
        assert_eq!(child.id(), Some(pid));
        assert!(
            child.try_wait().unwrap().is_none(),
            "SIGHUP would terminate this stand-in; unchanged pools must not clear their cache"
        );
        assert_eq!(state.applied_revision, Some(2));
        assert_eq!(
            tokio::fs::read_to_string(base_config_path(path))
                .await
                .unwrap(),
            config
        );
        child.kill().await.unwrap();
    }

    #[tokio::test]
    async fn matching_legacy_orphan_is_adopted_after_a_helper_restart() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let networks = vec![sample_network(1, "172.30.1.1", 24)];
        let leases = vec![lease(1, "172.30.1.2", "02:fc:00:00:00:01")];
        let path = &actor.legacy.hosts_path;
        let config = base_config_path(path);
        write_atomic_candidate(&config, &render_base_config(path, &networks))
            .await
            .unwrap();
        write_atomic_candidate(path, &render_hosts_file(&leases))
            .await
            .unwrap();
        write_service_dns(&actor.legacy).await.unwrap();
        let mut command = Command::new("sh");
        command.as_std_mut().arg0("dnsmasq");
        let mut child = command
            .arg("-c")
            .arg("read -r _")
            .arg(format!("--conf-file={}", config.display()))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        tokio::fs::write(runtime_path(path, "pid"), pid.to_string())
            .await
            .unwrap();
        sync_pool(&actor.legacy, 7, &leases, &networks)
            .await
            .unwrap();
        let state = actor.legacy.state.lock().await;
        assert!(
            state.child.is_none(),
            "the process belongs to the previous helper lifetime"
        );
        assert_eq!(state.served_networks, Some(networks));
        assert_eq!(state.applied_leases, leases);
        assert!(
            child.try_wait().unwrap().is_none(),
            "adoption must not signal/restart the matching resolver"
        );
        assert_eq!(running_orphan_pid(path).await, Some(pid));
        child.kill().await.unwrap();
    }

    #[test]
    fn base_config_binds_only_the_firecrab_bridge_and_is_static_only() {
        let config = render_base_config(Path::new("/run/firecrab/dnsmasq-hosts.conf"), &[]);
        assert!(config.contains("bind-dynamic"));
        // No MicroNetworks: no interface= lines (empty explicit set).
        assert!(!config.lines().any(|line| line.starts_with("interface=")));
        // Loopback is never served, so another listener there cannot stop dnsmasq.
        assert!(config.contains("except-interface=lo\n"));
    }

    #[test]
    fn base_config_serves_every_micro_network_bridge_with_its_own_range() {
        let networks = [
            sample_network(0x1234, "172.31.0.1", 24),
            sample_network(0x5678, "172.32.0.1", 24),
        ];
        let config = render_base_config(Path::new("/run/firecrab/dnsmasq-hosts.conf"), &networks);

        assert!(!config.contains("interface=fcbr0"));
        for network in networks {
            assert!(config.contains(&format!("interface={}", network.bridge_name())));
            assert!(config.contains(&format!("dhcp-range={},static", network.network_address())));
        }
    }

    fn dual_stack_network(
        id: u128,
        gateway: &str,
        v6_gateway: &str,
        address_mode: Ipv6AddressMode,
    ) -> MicroNetworkSpec {
        MicroNetworkSpec {
            ipv6: Some(MicroNetworkIpv6Spec {
                gateway: v6_gateway.parse().unwrap(),
                prefix: 64,
                address_mode,
            }),
            ..sample_network(id, gateway, 24)
        }
    }

    #[test]
    fn a_slaac_network_is_served_router_advertisements_and_no_addresses() {
        let network = dual_stack_network(
            0x1234,
            "172.31.0.1",
            "fd00:1234:5678:9abc::1",
            Ipv6AddressMode::Slaac,
        );
        let config = render_base_config(Path::new("/run/hosts"), &[network]);
        assert!(config.contains("enable-ra"));
        // ra-stateless: the guest builds its own address from the prefix, so
        // dnsmasq hands out configuration only, never an address.
        assert!(config.contains("dhcp-range=fd00:1234:5678:9abc::,ra-stateless,64"));
    }

    #[test]
    fn a_dhcpv6_network_is_served_a_static_range_like_its_v4_one() {
        let network = dual_stack_network(
            0x1234,
            "172.31.0.1",
            "fd00:1234:5678:9abc::1",
            Ipv6AddressMode::Dhcpv6,
        );
        let config = render_base_config(Path::new("/run/hosts"), &[network]);
        assert!(config.contains("enable-ra"));
        assert!(config.contains("dhcp-range=fd00:1234:5678:9abc::,static,64"));
        assert!(!config.contains("ra-stateless"));
    }

    #[test]
    fn an_ipv4_only_network_is_served_no_router_advertisements() {
        let config = render_base_config(
            Path::new("/run/hosts"),
            &[sample_network(0x1234, "172.31.0.1", 24)],
        );
        assert!(!config.contains("enable-ra"));
        assert!(!config.contains("dhcp-range=fd"));
    }

    #[test]
    fn a_dual_stack_reservation_carries_both_addresses_on_one_line() {
        let mut lease = lease(1, "172.31.0.5", "02:fc:00:00:00:05");
        lease.ipv6 = Some("fd00:1234:5678:9abc::5".parse().unwrap());
        let rendered = render_hosts_file(&[lease]);
        // dnsmasq wants the v6 address bracketed, alongside the v4 one.
        assert_eq!(
            rendered,
            format!(
                "02:fc:00:00:00:05,172.31.0.5,[fd00:1234:5678:9abc::5],{}\n",
                guest_hostname(Uuid::from_u128(1))
            )
        );
    }

    #[test]
    fn an_ipv4_only_reservation_is_unchanged_by_dual_stack_support() {
        let rendered = render_hosts_file(&[lease(1, "172.31.0.5", "02:fc:00:00:00:05")]);
        assert!(!rendered.contains('['));
    }

    #[test]
    fn slaac_leases_drop_the_bracketed_ipv6_reservation() {
        let mut lease = lease(1, "172.31.0.5", "02:fc:00:00:00:05");
        lease.ipv6 = Some("fd00:1234:5678:9abc::5".parse().unwrap());
        let slaac = dual_stack_network(
            0x1234,
            "172.31.0.1",
            "fd00:1234:5678:9abc::1",
            Ipv6AddressMode::Slaac,
        );
        let dhcpv6 = dual_stack_network(
            0x1234,
            "172.31.0.1",
            "fd00:1234:5678:9abc::1",
            Ipv6AddressMode::Dhcpv6,
        );
        let slaac_only = dhcpv6_reservations_only(&[lease], &[slaac]);
        assert_eq!(slaac_only[0].ipv6, None);
        assert_eq!(
            dhcpv6_reservations_only(&[lease], &[dhcpv6])[0].ipv6,
            lease.ipv6
        );
        assert!(!render_hosts_file(&slaac_only).contains('['));
    }

    #[test]
    fn a_lease_is_released_through_the_bridge_that_actually_serves_it() {
        let networks = [sample_network(0x1234, "172.31.0.1", 24)];
        // Inside the MicroNetwork's subnet -> its own bridge.
        assert_eq!(
            serving_interface("172.31.0.7".parse().unwrap(), &networks),
            networks[0].bridge_name()
        );
        // Outside every MicroNetwork -> empty (no implicit default bridge).
        assert_eq!(
            serving_interface("172.30.0.7".parse().unwrap(), &networks),
            ""
        );
    }

    #[tokio::test]
    async fn write_atomic_candidate_creates_a_missing_parent_directory() {
        // Regression: this must not depend on the net-helper socket's own
        // bind happening to have already created the same directory — a
        // custom FIRECRAB_NET_HELPER_SOCK elsewhere would leave nothing to
        // implicitly create /run/firecrab (or wherever HOSTS_FILE lives).
        let dir = tempfile::Builder::new()
            .prefix("fc-dhcp")
            .tempdir_in("/tmp")
            .expect("create tempdir");
        let nested = dir.path().join("does/not/exist/yet/hosts.tmp");

        write_atomic_candidate(&nested, "dhcp-host=02:fc:00:00:00:05,172.30.0.5\n")
            .await
            .expect("write candidate");

        assert!(nested.exists());
    }

    #[tokio::test]
    async fn write_atomic_candidate_is_readable_after_dnsmasq_drops_privileges() {
        // Regression: the helper's restrictive umask used to leave the
        // atomic replacement at 0600 root-owned. dnsmasq had already dropped
        // privileges by the time SIGHUP asked it to reload this file, so it
        // kept the previous reservations and reported new MACs as having no
        // address available.
        let dir = tempfile::Builder::new()
            .prefix("fc-dhcp")
            .tempdir_in("/tmp")
            .expect("create tempdir");
        let candidate = dir.path().join("hosts.tmp");

        write_atomic_candidate(&candidate, "02:fc:00:00:00:05,172.30.0.5,fc-test\n")
            .await
            .expect("write candidate");

        let mode = std::fs::metadata(&candidate)
            .expect("read candidate metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, DNSMASQ_READABLE_MODE);
    }

    #[tokio::test]
    async fn a_valid_snapshot_passes_dnsmasq_test_validation() {
        let dir = tempfile::Builder::new()
            .prefix("fc-dhcp")
            .tempdir_in("/tmp")
            .expect("create tempdir");
        let candidate = dir.path().join("hosts.tmp");
        let leases = [lease(1, "172.30.0.5", "02:fc:00:00:00:05")];
        write_atomic_candidate(&candidate, &render_hosts_file(&leases))
            .await
            .expect("write candidate");

        validate(&candidate, &[]).await.expect("dnsmasq --test");
    }

    #[tokio::test]
    async fn a_malformed_base_directive_fails_dnsmasq_test_validation() {
        // dnsmasq's --test only deeply parses the main config file's own
        // directives, not the *content* of a file a directive points at
        // (confirmed manually: a garbage dhcp-hostsfile line still passes
        // --test, since dnsmasq only checks it can open that path). That's
        // fine here because dhcp-host lines are rendered from already
        // strongly-typed `MacAddr`/`Ipv4Addr` — there's no code path that
        // could hand render_hosts_file malformed content in the first
        // place. So the meaningful thing to prove --test actually catches
        // is a broken *base* config directive.
        let dir = tempfile::Builder::new()
            .prefix("fc-dhcp")
            .tempdir_in("/tmp")
            .expect("create tempdir");
        let config_path = dir.path().join("bad.conf");
        write_atomic_candidate(&config_path, "dhcp-range=not,valid,at,all\n")
            .await
            .expect("write candidate");

        let output = Command::new("dnsmasq")
            .arg("--test")
            .arg(format!("--conf-file={}", config_path.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .await
            .expect("run dnsmasq --test");
        assert!(!output.status.success());
    }

    #[tokio::test]
    async fn empty_network_snapshot_stops_dnsmasq_even_at_an_unchanged_revision() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        {
            let mut state = actor.legacy.state.lock().await;
            state.applied_revision = Some(5);
            state.served_networks = Some(Vec::new());
            state.child = Some(
                Command::new("sleep")
                    .arg("60")
                    .spawn()
                    .expect("spawn stand-in dnsmasq"),
            );
        }

        // A live child with no served networks is unsafe even at an unchanged
        // revision. Stop it, then preserve the newest lease generation when
        // a delayed older snapshot arrives.
        assert!(
            sync_pool(
                &actor.legacy,
                5,
                &[lease(1, "172.30.0.5", "02:fc:00:00:00:05")],
                &[]
            )
            .await
            .is_ok()
        );
        assert!(
            sync_pool(
                &actor.legacy,
                3,
                &[lease(1, "172.30.0.5", "02:fc:00:00:00:05")],
                &[]
            )
            .await
            .is_ok()
        );

        let state = actor.legacy.state.lock().await;
        assert!(state.child.is_none());
        assert_eq!(state.applied_revision, Some(5));
        assert_eq!(
            state.applied_leases,
            vec![lease(1, "172.30.0.5", "02:fc:00:00:00:05")]
        );
    }

    #[tokio::test]
    async fn with_no_micro_network_dnsmasq_is_stopped_instead_of_serving_every_interface() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        {
            let mut state = actor.legacy.state.lock().await;
            state.applied_revision = Some(5);
            state.served_networks = Some(vec![sample_network(0x1234, "172.31.0.1", 24)]);
            state.child = Some(
                Command::new("sleep")
                    .arg("60")
                    .spawn()
                    .expect("spawn stand-in dnsmasq"),
            );
        }

        // Even matching empty files cannot justify a daemon serving no bridges.
        write_atomic_candidate(
            &base_config_path(&actor.legacy.hosts_path),
            &render_base_config(&actor.legacy.hosts_path, &[]),
        )
        .await
        .unwrap();
        write_atomic_candidate(&actor.legacy.hosts_path, "")
            .await
            .unwrap();
        {
            let mut state = actor.legacy.state.lock().await;
            state.served_networks = Some(vec![]);
        }
        assert!(sync_dhcp_leases(&actor, 6, &[], &[]).await.is_ok());
        let state = actor.legacy.state.lock().await;
        assert!(state.child.is_none(), "the running dnsmasq is stopped");
        assert_eq!(state.served_networks.as_deref(), Some(&[][..]));
        assert_eq!(state.applied_revision, Some(6));
    }

    #[test]
    fn a_changed_network_set_is_never_stale_however_old_its_revision() {
        // Same revision, same networks: nothing to do.
        assert!(is_stale_snapshot(Some(5), 5, false));
        // Older revision, same networks: an out-of-order snapshot to ignore.
        assert!(is_stale_snapshot(Some(5), 3, false));
        // Creating a MicroNetwork bumps no lease revision (it holds no VMs
        // yet), so the revision alone would skip it and dnsmasq would never
        // learn to serve the new bridge.
        assert!(!is_stale_snapshot(Some(5), 5, true));
        assert!(!is_stale_snapshot(Some(5), 3, true));
        // Nothing applied yet is never stale.
        assert!(!is_stale_snapshot(None, 0, false));
    }

    #[test]
    fn a_stale_snapshot_is_reapplied_when_dnsmasq_is_dead() {
        assert!(can_skip_snapshot(Some(5), 5, false, true, true));
        assert!(!can_skip_snapshot(Some(5), 5, false, false, true));
    }

    #[test]
    fn orphan_pid_must_belong_to_dnsmasq_serving_our_config() {
        let config = Path::new("/run/firecrab/dnsmasq.conf");
        assert!(is_firecrab_dnsmasq(
            b"dnsmasq\0--keep-in-foreground\0--conf-file=/run/firecrab/dnsmasq.conf\0",
            config,
        ));
        assert!(!is_firecrab_dnsmasq(b"sleep\x0060\0", config));
        assert!(!is_firecrab_dnsmasq(
            b"/usr/sbin/dnsmasq\0--conf-file=/etc/dnsmasq.conf\0",
            config,
        ));
        assert!(!is_firecrab_dnsmasq(b"", config));
    }

    #[tokio::test]
    async fn empty_snapshot_cannot_stop_dnsmasq_from_another_runtime_directory() {
        let own_dir = tempfile::tempdir().unwrap();
        let other_dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&own_dir);
        let other = isolated_actor(&other_dir);
        let other_config = base_config_path(&other.legacy.hosts_path);
        // A shell blocked on stdin mimics dnsmasq's argv without opening sockets.
        tokio::fs::write(&other_config, "# isolated signal target\n")
            .await
            .unwrap();
        let mut command = Command::new("sh");
        command.as_std_mut().arg0("dnsmasq");
        let mut child = command
            .arg("-c")
            .arg("read -r _")
            .arg(format!("--conf-file={}", other_config.display()))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(
            child.try_wait().unwrap().is_none(),
            "signal target must be running"
        );
        let pid = child.id().unwrap().to_string();
        for hosts_path in [&actor.legacy.hosts_path, &other.legacy.hosts_path] {
            tokio::fs::write(runtime_path(hosts_path, "pid"), &pid)
                .await
                .unwrap();
        }

        assert_eq!(running_orphan_pid(&actor.legacy.hosts_path).await, None);
        assert!(sync_dhcp_leases(&actor, 1, &[], &[]).await.is_ok());
        assert!(
            child.try_wait().unwrap().is_none(),
            "another instance must survive"
        );
        assert_eq!(
            running_orphan_pid(&other.legacy.hosts_path).await,
            child.id()
        );

        stop_running_dnsmasq(&mut DhcpState::default(), &other.legacy.hosts_path).await;
        tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
            .await
            .expect("the matching instance must stop")
            .unwrap();
    }

    #[test]
    fn runtime_files_stay_in_the_hosts_directory() {
        let hosts = Path::new("/tmp/private-firecrab/dnsmasq-hosts.conf");
        let config = render_base_config(hosts, &[]);
        assert!(config.contains("dhcp-hostsfile=/tmp/private-firecrab/dnsmasq-hosts.conf\n"));
        assert!(config.contains("dhcp-leasefile=/tmp/private-firecrab/dnsmasq.leases\n"));
        assert!(config.contains("pid-file=/tmp/private-firecrab/dnsmasq.pid\n"));
        assert!(!config.contains("/run/firecrab/"));
    }

    #[test]
    fn proc_state_distinguishes_a_zombie_even_with_parentheses_in_comm() {
        assert_eq!(proc_state("42 (dnsmasq) S 1 2 3"), Some('S'));
        assert_eq!(proc_state("42 (dns)masq) Z 1 2 3"), Some('Z'));
        assert_eq!(proc_state("malformed"), None);
    }

    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    type ShellHandler = Box<dyn FnMut(&str, &[String]) -> io::Result<Captured> + Send>;

    struct ReadScript {
        queue: VecDeque<io::Result<String>>,
        sticky: Option<String>,
    }

    struct FakeState {
        handler: ShellHandler,
        reads: HashMap<PathBuf, ReadScript>,
        gone: VecDeque<bool>,
        reports: Vec<(ReportLevel, String)>,
        calls: Vec<(String, Vec<String>)>,
        dirs: HashMap<PathBuf, std::result::Result<Vec<PathBuf>, io::ErrorKind>>,
        /// When set, `dhcp_release` is a real `sleep 30` killed by `run_bounded`.
        hang_release: bool,
        hung_pid: Option<u32>,
        last_timeout: Option<Duration>,
    }

    struct Fake {
        program: String,
        /// `if_selinux_enabled="yes"` includes are followed only when set.
        selinux: bool,
        inner: Mutex<FakeState>,
    }

    impl Fake {
        fn new(
            handler: impl FnMut(&str, &[String]) -> io::Result<Captured> + Send + 'static,
        ) -> Self {
            Self {
                program: "/bin/false".to_owned(),
                selinux: false,
                inner: Mutex::new(FakeState {
                    handler: Box::new(handler),
                    reads: HashMap::new(),
                    gone: VecDeque::new(),
                    reports: Vec::new(),
                    calls: Vec::new(),
                    dirs: HashMap::new(),
                    hang_release: false,
                    hung_pid: None,
                    last_timeout: None,
                }),
            }
        }

        fn stub_dir(&self, dir: &Path, files: Vec<PathBuf>) {
            self.inner
                .lock()
                .unwrap()
                .dirs
                .insert(dir.to_owned(), Ok(files));
        }

        fn stub_dir_err(&self, dir: &Path, kind: io::ErrorKind) {
            self.inner
                .lock()
                .unwrap()
                .dirs
                .insert(dir.to_owned(), Err(kind));
        }

        fn stub_reads(&self, path: &Path, values: impl IntoIterator<Item = String>) {
            self.inner.lock().unwrap().reads.insert(
                path.to_owned(),
                ReadScript {
                    queue: values.into_iter().map(Ok).collect(),
                    sticky: None,
                },
            );
        }

        fn stub_sticky(&self, path: &Path, value: &str) {
            self.inner.lock().unwrap().reads.insert(
                path.to_owned(),
                ReadScript {
                    queue: VecDeque::new(),
                    sticky: Some(value.to_owned()),
                },
            );
        }

        fn stub_read_error(&self, path: &Path, kind: io::ErrorKind) {
            self.inner.lock().unwrap().reads.insert(
                path.to_owned(),
                ReadScript {
                    queue: VecDeque::from([Err(io::Error::new(kind, "unreadable policy"))]),
                    sticky: None,
                },
            );
        }

        fn hang_dhcp_release(&self) {
            self.inner.lock().unwrap().hang_release = true;
        }

        fn hung_pid(&self) -> Option<u32> {
            self.inner.lock().unwrap().hung_pid
        }

        fn last_timeout(&self) -> Option<Duration> {
            self.inner.lock().unwrap().last_timeout
        }

        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.inner.lock().unwrap().calls.clone()
        }

        fn reports(&self) -> Vec<(ReportLevel, String)> {
            self.inner.lock().unwrap().reports.clone()
        }
    }

    impl HostOps for Fake {
        fn report(&self, level: ReportLevel, message: &str) {
            self.inner
                .lock()
                .unwrap()
                .reports
                .push((level, message.to_owned()));
        }

        fn resolver_program(&self) -> String {
            self.program.clone()
        }

        fn selinux_enabled(&self) -> bool {
            self.selinux
        }

        async fn list_files(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
            match self.inner.lock().unwrap().dirs.get(directory) {
                Some(Ok(files)) => Ok(files.clone()),
                Some(Err(kind)) => Err(io::Error::new(*kind, "policy directory unreadable")),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "policy directory not stubbed",
                )),
            }
        }

        async fn run(&self, program: &str, args: &[String]) -> io::Result<Captured> {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push((program.to_owned(), args.to_vec()));
            (inner.handler)(program, args)
        }

        async fn run_bounded(
            &self,
            program: &str,
            args: &[String],
            timeout: Duration,
        ) -> io::Result<Captured> {
            let hang = {
                let mut inner = self.inner.lock().unwrap();
                inner.calls.push((program.to_owned(), args.to_vec()));
                inner.last_timeout = Some(timeout);
                inner.hang_release && program == "dhcp_release"
            };
            if !hang {
                let mut inner = self.inner.lock().unwrap();
                return (inner.handler)(program, args);
            }
            let mut child = Command::new("sleep")
                .arg("30")
                .kill_on_drop(true)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            if let Some(pid) = child.id() {
                self.inner.lock().unwrap().hung_pid = Some(pid);
            }
            finish_bounded_child(&mut child, timeout, program).await
        }

        async fn process_gone(&self, _pid: u32) -> bool {
            self.inner.lock().unwrap().gone.pop_front().unwrap_or(false)
        }

        async fn read_to_string(&self, path: &Path) -> io::Result<String> {
            let mut inner = self.inner.lock().unwrap();
            let Some(script) = inner.reads.get_mut(path) else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no stub for {}", path.display()),
                ));
            };
            if let Some(next) = script.queue.pop_front() {
                return next;
            }
            script.sticky.clone().map(Ok).unwrap_or_else(|| {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "lease read script exhausted",
                ))
            })
        }
    }

    fn capture(success: bool, stdout: &str, stderr: &str) -> Captured {
        Captured {
            success,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
            status: if success {
                "exit status: 0".to_owned()
            } else {
                "exit status: 1".to_owned()
            },
        }
    }

    fn lease_row(mac: &str, ip: &str, client_id: &str) -> String {
        format!("1784810338 {mac} {ip} host {client_id}\n")
    }

    fn native_on() -> NativeRetirement {
        NativeRetirement {
            native_delete: true,
            bounded: true,
            daemon_gone: true,
            bus_step: Duration::ZERO,
            // Large enough that instant fakes still exercise every probe.
            budget: Duration::from_secs(30),
        }
    }

    fn dbus_banner() -> Captured {
        capture(
            true,
            "",
            "Dnsmasq version 2.92\nCompile time options: IPv6 GNU-getopt DBus no-UBus\n",
        )
    }

    fn allow_both_names() -> String {
        format!(
            "<allow own=\"{}\"/>\n<allow own=\"{}\"/>\n",
            dhcp_bus_name(Path::new("dnsmasq-hosts.conf")),
            dhcp_bus_name(Path::new("dnsmasq-private-hosts.conf")),
        )
    }

    fn stub_included_policy(fake: &Fake, policy: &Path, body: &str) {
        fake.stub_sticky(policy, body);
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            &format!(
                "<busconfig><include>{}</include></busconfig>\n",
                policy.display()
            ),
        );
    }

    fn root_own(allow: bool, name: &str) -> String {
        let verb = if allow { "allow" } else { "deny" };
        format!("<policy user=\"root\"><{verb} own=\"{name}\"/></policy>\n")
    }

    async fn seed_running(
        pool: &DhcpPool,
        networks: &[MicroNetworkSpec],
        enable_dbus: bool,
    ) -> u32 {
        write_atomic_candidate(
            &base_config_path(&pool.hosts_path),
            &render_base_config_mode(&pool.hosts_path, networks, enable_dbus),
        )
        .await
        .unwrap();
        let child = Command::new("sleep")
            .arg("60")
            .kill_on_drop(true)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        let mut state = pool.state.lock().await;
        state.child = Some(child);
        state.served_networks = Some(networks.to_vec());
        pid
    }

    #[test]
    fn dnsmasq_compile_line_without_dbus_or_with_no_dbus_is_unsupported() {
        assert!(!dnsmasq_dbus_compiled(
            "Dnsmasq version 2.90\nCompile time options: IPv6 GNU-getopt no-UBus\n"
        ));
        assert!(!dnsmasq_dbus_compiled(
            "Compile time options: IPv6 GNU-getopt no-DBus no-UBus\n"
        ));
        assert!(dnsmasq_dbus_compiled(
            "Compile time options: IPv6 GNU-getopt DBus no-UBus\n"
        ));
        assert!(!dnsmasq_dbus_compiled("Dnsmasq version 2.90\n"));
    }

    #[tokio::test]
    async fn unsupported_dnsmasq_leaves_enable_dbus_out_of_the_config() {
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let network = sample_network(1, "10.0.0.1", 24);
        for banner in [
            "Dnsmasq version 2.90\nCompile time options: IPv6 GNU-getopt no-UBus\n",
            "Dnsmasq version 2.90\nCompile time options: IPv6 GNU-getopt no-DBus no-UBus\n",
        ] {
            let banner = banner.to_owned();
            let fake = Fake::new(move |program, args| {
                assert_eq!(program, "dnsmasq");
                assert!(args.iter().any(|arg| arg == "--version"));
                Ok(capture(true, "", &banner))
            });
            let enabled = effective_native(&fake, true, hosts, Path::new("/no/such/policy")).await;
            assert!(!enabled);
            let config = render_base_config_mode(hosts, std::slice::from_ref(&network), enabled);
            assert!(
                !config.contains("enable-dbus"),
                "unsupported dnsmasq must not be restarted with enable-dbus"
            );
            assert!(
                fake.reports()
                    .iter()
                    .any(|(_, message)| message.contains("do not include DBus"))
            );
        }
    }

    #[tokio::test]
    async fn missing_or_denying_bus_policy_leaves_enable_dbus_out() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        assert!(!bus_ownership_permitted(
            &format!("<deny own=\"{name}\"/>"),
            name
        ));
        assert!(bus_ownership_permitted(
            &format!("<allow own=\"{name}\"/>"),
            name
        ));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let fake = Fake::new(|program, args| {
            assert_eq!(program, "dnsmasq");
            assert!(args.iter().any(|arg| arg == "--version"));
            Ok(dbus_banner())
        });
        stub_included_policy(&fake, policy, &format!("<deny own=\"{name}\"/>"));
        let enabled = effective_native(&fake, true, hosts, policy).await;
        assert!(!enabled);
        let config = render_base_config_mode(hosts, &[sample_network(1, "10.0.0.1", 24)], enabled);
        assert!(!config.contains("enable-dbus"));
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("does not allow owning"))
        );
    }

    #[tokio::test]
    async fn supported_dnsmasq_and_policy_include_enable_dbus() {
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        stub_included_policy(&fake, policy, &allow_both_names());
        assert!(effective_native(&fake, true, hosts, policy).await);
        let config = render_base_config_mode(hosts, &[sample_network(1, "10.0.0.1", 24)], true);
        assert!(config.contains(&format!("enable-dbus={}\n", dhcp_bus_name(hosts))));
    }

    #[tokio::test]
    async fn unsupported_dbus_does_not_replace_the_running_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let pid = seed_running(&actor.legacy, std::slice::from_ref(&network), false).await;
        let fake = Fake::new(|_program, args| {
            if args.iter().any(|arg| arg == "--version") {
                return Ok(capture(
                    true,
                    "",
                    "Compile time options: IPv6 GNU-getopt no-DBus no-UBus\n",
                ));
            }
            if args.iter().any(|arg| arg == "--test") {
                return Ok(capture(true, "", ""));
            }
            panic!("unexpected command {args:?}");
        });
        let reservation = lease(1, "172.30.0.6", "02:fc:00:00:00:06");
        sync_pool_with(
            &actor.legacy,
            1,
            &[reservation],
            &[network],
            &fake,
            true,
            Path::new("/no/policy"),
        )
        .await
        .unwrap();
        let state = actor.legacy.state.lock().await;
        assert_eq!(state.child.as_ref().unwrap().id(), Some(pid));
        drop(state);
        let base = tokio::fs::read_to_string(base_config_path(&actor.legacy.hosts_path))
            .await
            .unwrap();
        assert!(!base.contains("enable-dbus"));
        let hosts = tokio::fs::read_to_string(&actor.legacy.hosts_path)
            .await
            .unwrap();
        assert!(hosts.contains("172.30.0.6"));
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("leaving enable-dbus out"))
        );
        assert!(fake.calls().iter().all(|(program, _)| program != "busctl"));
    }

    #[tokio::test]
    async fn reassigned_address_falls_back_to_release_and_sync_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:0a", "10.0.0.5", "01:02:fc:00:00:00:0a");
        let fake = Fake::new(|program, _args| {
            assert_eq!(program, "dhcp_release");
            Ok(capture(true, "", ""))
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        let network = sample_network(1, "10.0.0.1", 24);
        let current = [lease(2, "10.0.0.5", "02:fc:00:00:00:0b")];
        release_stale_leases_with(
            &fake,
            &hosts,
            &current,
            std::slice::from_ref(&network),
            native_on(),
        )
        .await
        .unwrap();
        let calls = fake.calls();
        assert!(calls.iter().all(|(program, _)| program != "busctl"));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "dhcp_release");
        assert_eq!(
            calls[0].1,
            vec![
                network.bridge_name(),
                "10.0.0.5".to_owned(),
                "02:fc:00:00:00:0a".to_owned(),
                "01:02:fc:00:00:00:0a".to_owned(),
            ]
        );
        assert!(fake.reports().is_empty());
    }

    #[tokio::test]
    async fn reassigned_release_failure_warns_and_still_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:0a", "10.0.0.5", "*");
        let fake = Fake::new(|_program, _args| Ok(capture(false, "", "no such device")));
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        release_stale_leases_with(
            &fake,
            &hosts,
            &[lease(2, "10.0.0.5", "02:fc:00:00:00:0b")],
            &[],
            native_on(),
        )
        .await
        .unwrap();
        let reports = fake.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].0, ReportLevel::Warn);
        assert!(reports[0].1.contains("10.0.0.5"));
        assert!(reports[0].1.contains("fallback"));
        assert!(reports[0].1.contains("exited with exit status: 1"));
    }

    #[tokio::test]
    async fn one_stuck_lease_does_not_block_retirement_of_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = |mac, ip| lease_row(mac, ip, "*");
        let fifth = row("02:fc:00:00:00:05", "10.0.0.5");
        let sixth = row("02:fc:00:00:00:06", "10.0.0.6");
        let seventh = row("02:fc:00:00:00:07", "10.0.0.7");
        let all = format!("{fifth}{sixth}{seventh}");
        let without_seventh = format!("{fifth}{sixth}");
        let mut reads = Vec::new();
        for _ in 0..5 {
            reads.push(all.clone());
            reads.push(all.clone());
        }
        reads.push(without_seventh.clone());
        reads.push(without_seventh);
        let fake = Fake::new(|program, args| {
            assert_eq!(program, "busctl");
            if args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            let ip = args.last().map(String::as_str).unwrap_or("");
            if ip == "10.0.0.5" {
                Ok(capture(false, "", "stuck\n"))
            } else {
                Ok(capture(true, "b true\n", ""))
            }
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), reads);
        let error = release_stale_leases_with(&fake, &hosts, &[], &[], native_on())
            .await
            .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("10.0.0.5"), "{text}");
        assert!(text.contains("stuck"), "{text}");
        assert!(text.contains("10.0.0.6"), "{text}");
        assert!(text.contains("still present"), "{text}");
        assert!(text.contains(';'), "{text}");
        let deleted: Vec<_> = fake
            .calls()
            .into_iter()
            .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
            .filter_map(|(_, args)| args.last().cloned())
            .collect();
        assert_eq!(
            deleted,
            vec![
                "10.0.0.5".to_owned(),
                "10.0.0.6".to_owned(),
                "10.0.0.7".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn bus_name_retries_until_owned_then_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let mut reads = vec![row.clone(), row.clone(), row.clone(), row];
        reads.push(String::new());
        reads.push(String::new());
        let attempts = std::sync::atomic::AtomicUsize::new(0);
        let fake = Fake::new(move |_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                let seen = attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if seen < 2 {
                    return Ok(capture(false, "", "Call failed: ServiceUnknown\n"));
                }
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            Ok(capture(true, "b true\n", ""))
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), reads);
        release_stale_leases_with(&fake, &hosts, &[], &[], native_on())
            .await
            .unwrap();
        let versions = fake
            .calls()
            .into_iter()
            .filter(|(_, args)| args.iter().any(|arg| arg == "GetVersion"))
            .count();
        assert_eq!(versions, 3);
        assert_eq!(
            fake.calls()
                .into_iter()
                .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
                .count(),
            1
        );
        assert!(fake.reports().is_empty());
    }

    #[tokio::test]
    async fn bus_name_retry_exhaustion_falls_back_to_release() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "01:aa");
        let fake = Fake::new(|program, args| {
            if program == "busctl" {
                assert!(args.iter().any(|arg| arg == "GetVersion"));
                return Ok(capture(false, "", "Call failed: ServiceUnknown\n"));
            }
            assert_eq!(program, "dhcp_release");
            Ok(capture(true, "", ""))
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        release_stale_leases_with(&fake, &hosts, &[], &[], native_on())
            .await
            .unwrap();
        let calls = fake.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|(program, args)| {
                    program == "busctl" && args.iter().any(|arg| arg == "GetVersion")
                })
                .count(),
            BUS_NAME_ATTEMPTS
        );
        assert!(
            calls
                .iter()
                .all(|(_, args)| !args.iter().any(|arg| arg == "DeleteDhcpLease"))
        );
        assert!(calls.iter().any(|(program, args)| {
            program == "dhcp_release"
                && args.get(2).map(String::as_str) == Some("02:fc:00:00:00:05")
        }));
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("falling back to DHCPRELEASE"))
        );
    }

    #[tokio::test]
    async fn previous_daemon_still_running_falls_back_to_release() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let fake = Fake::new(|program, _args| {
            assert_eq!(program, "dhcp_release");
            Ok(capture(true, "", ""))
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        release_stale_leases_with(
            &fake,
            &hosts,
            &[],
            &[],
            NativeRetirement {
                native_delete: true,
                bounded: true,
                daemon_gone: false,
                bus_step: Duration::ZERO,
                budget: Duration::from_secs(30),
            },
        )
        .await
        .unwrap();
        assert!(fake.calls().iter().all(|(program, _)| program != "busctl"));
        assert!(
            fake.calls()
                .iter()
                .any(|(program, _)| program == "dhcp_release")
        );
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("has not exited"))
        );
    }

    #[tokio::test]
    async fn orphan_wait_returns_on_exit_and_stops_at_the_bound() {
        let leaving = Fake::new(|_program, _args| Ok(capture(true, "", "")));
        leaving.inner.lock().unwrap().gone = VecDeque::from([false, false, true]);
        assert!(wait_until_gone(&leaving, u32::MAX, Duration::from_secs(2), Duration::ZERO).await);
        let stuck = Fake::new(|_program, _args| Ok(capture(true, "", "")));
        stuck.inner.lock().unwrap().gone = VecDeque::from([false]);
        assert!(!wait_until_gone(&stuck, u32::MAX, Duration::ZERO, Duration::ZERO).await);
    }

    #[tokio::test]
    async fn torn_lease_reads_stabilize_or_fail() {
        let path = Path::new("/tmp/dnsmasq.leases");
        let full = lease_row("02:fc:00:00:00:01", "10.0.0.5", "*");
        let partial = "1784810338 02:fc:00:00:00:01 10.0.0".to_owned();
        let empty_then = Fake::new(|_p, _a| Ok(capture(true, "", "")));
        empty_then.stub_reads(path, [String::new(), full.clone(), full.clone()]);
        let text = read_until_stable(&empty_then, path, 8, Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(text, full);
        assert_eq!(
            parse_lease_file(&text),
            vec![active("10.0.0.5", "02:fc:00:00:00:01")]
        );

        let partial_then = Fake::new(|_p, _a| Ok(capture(true, "", "")));
        partial_then.stub_reads(path, [partial, full.clone(), full.clone()]);
        assert_eq!(
            read_until_stable(&partial_then, path, 8, Duration::ZERO)
                .await
                .unwrap(),
            full
        );

        let mut alternating = Vec::new();
        for index in 0..8 {
            alternating.push(if index % 2 == 0 {
                String::new()
            } else {
                full.clone()
            });
        }
        let never = Fake::new(|_p, _a| Ok(capture(true, "", "")));
        never.stub_reads(path, alternating);
        let error = read_until_stable(&never, path, 8, Duration::ZERO)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("did not yield two identical reads"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn delete_verification_does_not_succeed_on_a_torn_empty_read() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let fake = Fake::new(|_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            Ok(capture(true, "b true\n", ""))
        });
        fake.stub_reads(
            &runtime_path(&hosts, "leases"),
            [
                row.clone(),
                row.clone(),
                row.clone(),
                row.clone(),
                String::new(),
                row.clone(),
                row,
            ],
        );
        let error = release_stale_leases_with(&fake, &hosts, &[], &[], native_on())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("still present"), "{error}");
        assert_eq!(
            fake.calls()
                .into_iter()
                .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn legacy_retirement_failure_still_writes_both_pools() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let legacy_net = sample_network(1, "172.30.0.1", 24);
        let private_net = MicroNetworkSpec {
            dns_mode: MicroNetworkDnsMode::PrivateOnly,
            ..sample_network(2, "172.31.0.1", 24)
        };
        let legacy_pid = seed_running(&actor.legacy, std::slice::from_ref(&legacy_net), true).await;
        let private_pid =
            seed_running(&actor.private, std::slice::from_ref(&private_net), true).await;
        let policy = dir.path().join("policy.conf");
        let legacy_row = lease_row("02:fc:00:00:00:05", "172.30.0.5", "*");
        let private_row = lease_row("02:fc:00:00:00:15", "172.31.0.5", "*");
        let mut private_reads = vec![
            private_row.clone(),
            private_row.clone(),
            private_row.clone(),
            private_row,
        ];
        private_reads.push(String::new());
        private_reads.push(String::new());
        let fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(dbus_banner());
            }
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--test") {
                return Ok(capture(true, "", ""));
            }
            if program == "busctl" && args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            if program == "busctl" && args.iter().any(|arg| arg == "DeleteDhcpLease") {
                if args.iter().any(|arg| arg.contains("firecrab_legacy")) {
                    return Ok(capture(false, "", "stuck\n"));
                }
                return Ok(capture(true, "b true\n", ""));
            }
            panic!("unexpected {program} {args:?}");
        });
        stub_included_policy(&fake, &policy, &allow_both_names());
        fake.stub_reads(
            &runtime_path(&actor.legacy.hosts_path, "leases"),
            [
                legacy_row.clone(),
                legacy_row.clone(),
                legacy_row.clone(),
                legacy_row,
            ],
        );
        fake.stub_reads(
            &runtime_path(&actor.private.hosts_path, "leases"),
            private_reads,
        );
        sync_pools(
            &actor,
            4,
            &[
                lease(6, "172.30.0.6", "02:fc:00:00:00:06"),
                lease(7, "172.31.0.6", "02:fc:00:00:00:07"),
            ],
            &[legacy_net, private_net],
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        let legacy_hosts = tokio::fs::read_to_string(&actor.legacy.hosts_path)
            .await
            .unwrap();
        let private_hosts = tokio::fs::read_to_string(&actor.private.hosts_path)
            .await
            .unwrap();
        assert!(legacy_hosts.contains("172.30.0.6"), "{legacy_hosts}");
        assert!(private_hosts.contains("172.31.0.6"), "{private_hosts}");
        assert_eq!(
            actor.legacy.state.lock().await.child.as_ref().unwrap().id(),
            Some(legacy_pid)
        );
        assert_eq!(
            actor
                .private
                .state
                .lock()
                .await
                .child
                .as_ref()
                .unwrap()
                .id(),
            Some(private_pid)
        );
        assert!(fake.reports().iter().any(|(_, message)| {
            message.contains("172.30.0.5") && message.contains("does not block VM start")
        }));
        let deleted: Vec<_> = fake
            .calls()
            .into_iter()
            .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
            .filter_map(|(_, args)| args.last().cloned())
            .collect();
        assert_eq!(
            deleted,
            vec!["172.30.0.5".to_owned(), "172.31.0.5".to_owned()]
        );
    }

    #[tokio::test]
    async fn a_rejected_legacy_config_still_writes_private_reservations() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let legacy_net = sample_network(1, "172.30.0.1", 24);
        let private_net = MicroNetworkSpec {
            dns_mode: MicroNetworkDnsMode::PrivateOnly,
            ..sample_network(2, "172.31.0.1", 24)
        };
        write_atomic_candidate(&actor.legacy.hosts_path, "OLD\n")
            .await
            .unwrap();
        seed_running(&actor.legacy, std::slice::from_ref(&legacy_net), false).await;
        seed_running(&actor.private, std::slice::from_ref(&private_net), false).await;
        let fake = Fake::new(|_program, args| {
            let config = args.iter().find(|arg| arg.contains("conf-file="));
            let legacy = config.is_some_and(|arg| !arg.contains("dnsmasq-private-"));
            if legacy {
                Ok(capture(false, "", "legacy config rejected\n"))
            } else {
                Ok(capture(true, "", ""))
            }
        });
        let error = sync_pools(
            &actor,
            2,
            &[
                lease(6, "172.30.0.6", "02:fc:00:00:00:06"),
                lease(7, "172.31.0.6", "02:fc:00:00:00:07"),
            ],
            &[legacy_net, private_net],
            &fake,
            false,
            Path::new("/no/policy"),
        )
        .await
        .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("legacy"), "{text}");
        assert!(text.contains("legacy config rejected"), "{text}");
        assert_eq!(
            tokio::fs::read_to_string(&actor.legacy.hosts_path)
                .await
                .unwrap(),
            "OLD\n"
        );
        let private_hosts = tokio::fs::read_to_string(&actor.private.hosts_path)
            .await
            .unwrap();
        assert!(private_hosts.contains("172.31.0.6"), "{private_hosts}");
    }

    #[tokio::test]
    async fn failures_in_both_pools_are_returned_together() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let legacy_net = sample_network(1, "172.30.0.1", 24);
        let private_net = MicroNetworkSpec {
            dns_mode: MicroNetworkDnsMode::PrivateOnly,
            ..sample_network(2, "172.31.0.1", 24)
        };
        let fake = Fake::new(|_program, _args| Ok(capture(false, "", "rejected\n")));
        let error = sync_pools(
            &actor,
            1,
            &[lease(6, "172.30.0.6", "02:fc:00:00:00:06")],
            &[legacy_net, private_net],
            &fake,
            false,
            Path::new("/no/policy"),
        )
        .await
        .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("legacy"), "{text}");
        assert!(text.contains("private"), "{text}");
        assert!(text.contains("rejected"), "{text}");
    }

    #[tokio::test]
    async fn default_release_path_logs_and_does_not_fail_the_sync() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let leases = runtime_path(&hosts, "leases");
        tokio::fs::write(
            &leases,
            lease_row("02:fc:00:00:00:0a", "10.0.0.5", "01:02:fc:00:00:00:0a"),
        )
        .await
        .unwrap();
        let network = sample_network(1, "10.0.0.1", 24);
        let fake = Fake::new(|program, _args| {
            assert_eq!(program, "dhcp_release");
            Ok(capture(false, "", ""))
        });
        release_stale_leases_with(
            &fake,
            &hosts,
            &[],
            std::slice::from_ref(&network),
            NativeRetirement {
                native_delete: false,
                bounded: false,
                daemon_gone: true,
                bus_step: Duration::ZERO,
                budget: Duration::from_secs(30),
            },
        )
        .await
        .unwrap();
        let reports = fake.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].0, ReportLevel::Error);
        assert_eq!(
            reports[0].1,
            "dhcp_release 10.0.0.5 02:fc:00:00:00:0a exited with exit status: 1"
        );
        assert_eq!(fake.calls()[0].1[0], network.bridge_name());
        assert_eq!(fake.calls()[0].1[3], "01:02:fc:00:00:00:0a");
        assert!(fake.calls().iter().all(|(program, _)| program != "busctl"));
    }

    fn timeout_arg(args: &[String]) -> Duration {
        let raw = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--timeout="))
            .unwrap_or("0s");
        if let Some(millis) = raw.strip_suffix("ms") {
            Duration::from_millis(millis.parse().unwrap_or(0))
        } else if let Some(seconds) = raw.strip_suffix('s') {
            Duration::from_secs(seconds.parse().unwrap_or(0))
        } else {
            Duration::from_secs(raw.parse().unwrap_or(0))
        }
    }

    #[test]
    fn retirement_budget_fits_under_the_helper_timeout() {
        // Two pools, each with an orphan-exit wait, a startup probe, and one
        // retirement pass, stay inside the API's 5s helper timeout.
        let worst = (RETIREMENT_BUDGET + ORPHAN_EXIT_BOUND + Duration::from_millis(100)) * 2;
        assert!(worst < Duration::from_secs(5), "{worst:?}");
    }

    #[tokio::test]
    async fn truncated_rewrite_that_drops_unrelated_leases_is_inconclusive() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let target = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let other = lease_row("02:fc:00:00:00:09", "10.0.0.9", "*");
        let full = format!("{target}{other}");
        let fake = Fake::new(|_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            Ok(capture(true, "b true\n", ""))
        });
        fake.stub_reads(
            &runtime_path(&hosts, "leases"),
            [
                full.clone(),
                full.clone(),
                full.clone(),
                full,
                String::new(),
                String::new(),
            ],
        );
        let error = release_stale_leases_with(
            &fake,
            &hosts,
            &[lease(9, "10.0.0.9", "02:fc:00:00:00:09")],
            &[],
            native_on(),
        )
        .await
        .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("inconclusive"), "{text}");
        assert!(text.contains("10.0.0.5"), "{text}");
        assert!(!text.contains("still present"), "{text}");
    }

    #[tokio::test]
    async fn delete_that_keeps_unrelated_leases_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let target = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let other = lease_row("02:fc:00:00:00:09", "10.0.0.9", "*");
        let full = format!("{target}{other}");
        let fake = Fake::new(|_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            Ok(capture(true, "b true\n", ""))
        });
        fake.stub_reads(
            &runtime_path(&hosts, "leases"),
            [
                full.clone(),
                full.clone(),
                full.clone(),
                full,
                other.clone(),
                other,
            ],
        );
        release_stale_leases_with(
            &fake,
            &hosts,
            &[lease(9, "10.0.0.9", "02:fc:00:00:00:09")],
            &[],
            native_on(),
        )
        .await
        .unwrap();
        assert_eq!(
            fake.calls()
                .into_iter()
                .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn responsive_resolver_deletes_on_the_first_probe() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let fake = Fake::new(|_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                return Ok(capture(true, "s \"2.92\"\n", ""));
            }
            Ok(capture(true, "b true\n", ""))
        });
        fake.stub_reads(
            &runtime_path(&hosts, "leases"),
            [
                row.clone(),
                row.clone(),
                row.clone(),
                row,
                String::new(),
                String::new(),
            ],
        );
        let started = std::time::Instant::now();
        release_stale_leases_with(
            &fake,
            &hosts,
            &[],
            &[],
            NativeRetirement {
                native_delete: true,
                bounded: true,
                daemon_gone: true,
                bus_step: Duration::ZERO,
                budget: RETIREMENT_BUDGET,
            },
        )
        .await
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        let calls = fake.calls();
        assert_eq!(
            calls
                .iter()
                .filter(|(_, args)| args.iter().any(|arg| arg == "GetVersion"))
                .count(),
            1
        );
        assert_eq!(
            calls
                .iter()
                .filter(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn hung_readiness_probe_stays_inside_the_retirement_budget() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:05", "10.0.0.5", "*");
        let budget = Duration::from_millis(350);
        let fake = Fake::new(move |_program, args| {
            if args.iter().any(|arg| arg == "GetVersion") {
                std::thread::sleep(timeout_arg(args));
                return Ok(capture(false, "", "Call failed: NameHasNoOwner\n"));
            }
            assert!(
                args.iter().all(|arg| arg != "DeleteDhcpLease"),
                "delete must not run once the readiness budget is spent"
            );
            Ok(capture(true, "", ""))
        });
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        let started = std::time::Instant::now();
        release_stale_leases_with(
            &fake,
            &hosts,
            &[],
            &[],
            NativeRetirement {
                native_delete: true,
                bounded: true,
                daemon_gone: true,
                bus_step: Duration::from_millis(20),
                budget,
            },
        )
        .await
        .unwrap();
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        let calls = fake.calls();
        let probes = calls
            .iter()
            .filter(|(_, args)| args.iter().any(|arg| arg == "GetVersion"))
            .count();
        assert!(probes > 0 && probes < BUS_NAME_ATTEMPTS, "{probes}");
        for (_, args) in calls
            .iter()
            .filter(|(_, args)| args.iter().any(|arg| arg == "GetVersion"))
        {
            let timeout = timeout_arg(args);
            assert!(timeout < Duration::from_secs(1), "{timeout:?}");
            assert!(timeout <= budget, "{timeout:?}");
        }
        assert!(calls.iter().any(|(program, _)| program == "dhcp_release"));
    }

    #[tokio::test]
    async fn hung_dhcp_release_is_killed_and_sync_still_returns_ok() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let current = [lease(6, "172.30.0.6", "02:fc:00:00:00:06")];
        seed_running(&actor.legacy, std::slice::from_ref(&network), true).await;
        write_atomic_candidate(&actor.legacy.hosts_path, &render_hosts_file(&current))
            .await
            .unwrap();
        write_atomic_candidate(&service_hosts_path(&actor.legacy.hosts_path), "")
            .await
            .unwrap();
        {
            let mut state = actor.legacy.state.lock().await;
            state.applied_revision = Some(3);
            state.applied_leases = current.to_vec();
        }
        let policy = dir.path().join("policy.conf");
        let name = dhcp_bus_name(&actor.legacy.hosts_path);
        let row = lease_row("02:fc:00:00:00:05", "172.30.0.6", "*");
        let fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(dbus_banner());
            }
            panic!("unexpected {program} {args:?}");
        });
        stub_included_policy(&fake, &policy, &root_own(true, name));
        fake.stub_sticky(&runtime_path(&actor.legacy.hosts_path, "leases"), &row);
        fake.hang_dhcp_release();
        let started = std::time::Instant::now();
        sync_pool_with(
            &actor.legacy,
            3,
            &current,
            std::slice::from_ref(&network),
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        let elapsed = started.elapsed();
        assert!(
            elapsed < RETIREMENT_BUDGET + Duration::from_secs(2),
            "{elapsed:?}"
        );
        let timeout = fake.last_timeout().expect("release must be bounded");
        assert!(timeout <= RETIREMENT_BUDGET && timeout > Duration::from_millis(100));
        let pid = fake.hung_pid().expect("hung release must have a pid");
        assert!(
            std::fs::read_to_string(format!("/proc/{pid}/stat")).is_err(),
            "dhcp_release stand-in must be killed and reaped"
        );
        assert!(
            fake.calls()
                .iter()
                .any(|(program, _)| program == "dhcp_release")
        );
        assert!(fake.reports().iter().any(|(level, message)| {
            *level == ReportLevel::Warn
                && message.contains("timed out")
                && message.contains("does not block VM start")
        }));
        let mut child = actor.legacy.state.lock().await.child.take().unwrap();
        child.kill().await.unwrap();
    }

    #[tokio::test]
    async fn opt_in_bounds_release_when_preflight_fails_and_default_stays_unbounded() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let current = [lease(6, "172.30.0.6", "02:fc:00:00:00:06")];
        seed_running(&actor.legacy, std::slice::from_ref(&network), false).await;
        write_atomic_candidate(&actor.legacy.hosts_path, &render_hosts_file(&current))
            .await
            .unwrap();
        write_atomic_candidate(&service_hosts_path(&actor.legacy.hosts_path), "")
            .await
            .unwrap();
        {
            let mut state = actor.legacy.state.lock().await;
            state.applied_revision = Some(3);
            state.applied_leases = current.to_vec();
        }
        let row = lease_row("02:fc:00:00:00:05", "172.30.0.5", "*");
        let fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(capture(
                    true,
                    "",
                    "Compile time options: IPv6 GNU-getopt no-DBus no-UBus\n",
                ));
            }
            if program == "dhcp_release" {
                panic!("opt-in retirement must bound dhcp_release when preflight fails");
            }
            panic!("unexpected {program} {args:?}");
        });
        fake.stub_sticky(&runtime_path(&actor.legacy.hosts_path, "leases"), &row);
        fake.hang_dhcp_release();
        let started = std::time::Instant::now();
        sync_pool_with(
            &actor.legacy,
            3,
            &current,
            std::slice::from_ref(&network),
            &fake,
            true,
            Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf"),
        )
        .await
        .unwrap();
        let elapsed = started.elapsed();
        assert!(
            elapsed < RETIREMENT_BUDGET + Duration::from_secs(2),
            "{elapsed:?}"
        );
        let timeout = fake
            .last_timeout()
            .expect("opt-in dhcp_release stays bounded when DeleteDhcpLease is off");
        assert!(timeout <= RETIREMENT_BUDGET && timeout > Duration::from_millis(100));
        assert!(
            fake.calls()
                .iter()
                .all(|(_, args)| !args.iter().any(|arg| arg == "DeleteDhcpLease"))
        );
        assert!(fake.reports().iter().any(|(level, message)| {
            *level == ReportLevel::Warn
                && message.contains("failed to retire DHCP lease")
                && message.contains("timed out")
                && message.contains("does not block VM start")
        }));
        let mut child = actor.legacy.state.lock().await.child.take().unwrap();
        child.kill().await.unwrap();

        let script = dir.path().join("resolver");
        write_resolver_script(&script, false);
        let plain = isolated_actor(&dir);
        let mut unbounded = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--test") {
                return Ok(capture(true, "", ""));
            }
            if program == "dhcp_release" {
                return Ok(capture(true, "", ""));
            }
            panic!("unexpected {program} {args:?}");
        });
        unbounded.program = script.to_string_lossy().into_owned();
        unbounded.hang_dhcp_release();
        let leases = runtime_path(&plain.legacy.hosts_path, "leases");
        tokio::fs::write(&leases, &row).await.unwrap();
        unbounded.stub_sticky(&leases, &row);
        let started = std::time::Instant::now();
        sync_pool_with(
            &plain.legacy,
            1,
            &current,
            std::slice::from_ref(&network),
            &unbounded,
            false,
            Path::new("/no/policy"),
        )
        .await
        .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the default dhcp_release path must not wait on the retirement budget"
        );
        assert!(unbounded.last_timeout().is_none());
        assert!(
            unbounded
                .calls()
                .iter()
                .any(|(program, _)| program == "dhcp_release")
        );
        let mut child = plain.legacy.state.lock().await.child.take().unwrap();
        child.kill().await.unwrap();
    }

    #[tokio::test]
    async fn exhausted_retirement_budget_skips_dhcp_release() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let row = lease_row("02:fc:00:00:00:0a", "10.0.0.5", "*");
        let fake = Fake::new(|program, _args| panic!("must not run {program}"));
        fake.stub_reads(&runtime_path(&hosts, "leases"), [row.clone(), row]);
        let error = release_stale_leases_with(
            &fake,
            &hosts,
            &[lease(2, "10.0.0.5", "02:fc:00:00:00:0b")],
            &[],
            NativeRetirement {
                native_delete: true,
                bounded: true,
                daemon_gone: true,
                bus_step: Duration::ZERO,
                budget: Duration::ZERO,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("retried"), "{error}");
        assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    }

    #[tokio::test]
    async fn bounded_command_kills_a_hung_child_and_returns_a_normal_exit() {
        let system = SystemPlatform;
        let started = std::time::Instant::now();
        let error = system
            .run_bounded("sleep", &["30".to_owned()], Duration::from_millis(150))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
        let ok = system
            .run_bounded("true", &[], Duration::from_secs(2))
            .await
            .unwrap();
        assert!(ok.success);
        let skipped = system
            .run_bounded("sleep", &["30".to_owned()], Duration::ZERO)
            .await
            .unwrap_err();
        assert_eq!(skipped.kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn pool_failures_keep_each_os_error_cause() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let legacy_net = sample_network(1, "172.30.0.1", 24);
        let private_net = MicroNetworkSpec {
            dns_mode: MicroNetworkDnsMode::PrivateOnly,
            ..sample_network(2, "172.31.0.1", 24)
        };
        let fake = Fake::new(|_program, args| {
            let legacy = args
                .iter()
                .any(|arg| arg.contains("conf-file=") && !arg.contains("dnsmasq-private-"));
            if legacy {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "No such file or directory",
                ))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Operation not permitted",
                ))
            }
        });
        let error = sync_pools(
            &actor,
            1,
            &[lease(6, "172.30.0.6", "02:fc:00:00:00:06")],
            &[legacy_net, private_net],
            &fake,
            false,
            Path::new("/no/policy"),
        )
        .await
        .unwrap_err();
        let text = error.to_string();
        assert!(text.contains("legacy"), "{text}");
        assert!(text.contains("private"), "{text}");
        assert!(text.contains("failed to spawn dnsmasq"), "{text}");
        assert!(text.contains("No such file or directory"), "{text}");
        assert!(text.contains("Operation not permitted"), "{text}");
        assert_eq!(fake.calls().len(), 2, "{:?}", fake.calls());
    }

    #[test]
    fn ownership_rules_ignore_comments_and_keep_the_last_root_match() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let commented = format!(
            "<!--\n<allow own=\"{name}\"/>\n-->\n<policy context=\"default\"><deny own=\"{name}\"/></policy>\n"
        );
        assert!(!bus_ownership_permitted(&commented, name));
        let same_line = format!("<!-- <allow own=\"{name}\"/> -->\n");
        assert!(!bus_ownership_permitted(&same_line, name));
        let trailing = format!("<allow own=\"{name}\"/> <!-- trailing -->\n");
        assert!(bus_ownership_permitted(&trailing, name));
        let later_deny = format!(
            "<policy user=\"root\"><allow own=\"{name}\"/></policy>\n<policy user=\"root\"><deny own=\"{name}\"/></policy>\n"
        );
        assert!(!bus_ownership_permitted(&later_deny, name));
        let other_user = format!(
            "<policy user=\"root\"><allow own=\"{name}\"/></policy>\n<policy user=\"nobody\"><deny own=\"{name}\"/></policy>\n"
        );
        assert!(bus_ownership_permitted(&other_user, name));
        let shipped = include_str!("../../packaging/dbus/firecrab-dhcp-control.conf");
        assert!(bus_ownership_permitted(
            shipped,
            "uk.org.thekelleys.dnsmasq.firecrab_legacy"
        ));
        assert!(bus_ownership_permitted(
            shipped,
            "uk.org.thekelleys.dnsmasq.firecrab_private"
        ));
    }

    #[test]
    fn ownership_follows_dbus_policy_precedence_across_documents() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let mandatory_deny =
            format!("<policy context=\"mandatory\"><deny own=\"{name}\"/></policy>\n");
        let user_allow = root_own(true, name);
        let user_deny = root_own(false, name);
        let default_deny = format!("<policy context=\"default\"><deny own=\"{name}\"/></policy>\n");
        let default_allow =
            format!("<policy context=\"default\"><allow own=\"{name}\"/></policy>\n");

        assert!(
            !policies_allow_ownership(&[mandatory_deny.clone(), user_allow.clone()], name),
            "a mandatory deny in an earlier document beats a later user allow"
        );
        assert!(
            policies_allow_ownership(&[user_allow.clone(), default_deny.clone()], name),
            "a later default deny does not beat an earlier user allow"
        );
        assert!(
            !policies_allow_ownership(&[user_allow.clone(), user_deny.clone()], name),
            "within the user class a later deny still wins"
        );
        assert!(
            policies_allow_ownership(&[user_deny, user_allow], name),
            "within the user class a later allow still wins"
        );
        assert!(
            policies_allow_ownership(&[default_deny.clone(), default_allow], name),
            "within the default class a later allow still wins"
        );
        assert!(
            policies_allow_ownership(
                &[
                    default_deny.clone(),
                    format!("<policy user=\"0\"><allow own=\"{name}\"/></policy>\n"),
                ],
                name
            ),
            "user=\"0\" is root's user class and beats default"
        );
        assert!(
            policies_allow_ownership(
                &[
                    default_deny.clone(),
                    format!("<policy group=\"root\"><allow own=\"{name}\"/></policy>\n"),
                ],
                name
            ),
            "group=\"root\" is the user class and beats a later-or-earlier default deny"
        );
        assert!(
            !policies_allow_ownership(
                &[
                    format!("<policy group=\"0\"><allow own=\"{name}\"/></policy>\n"),
                    mandatory_deny,
                ],
                name
            ),
            "mandatory deny beats group=\"0\" even when the group rule is earlier"
        );
    }

    #[tokio::test]
    async fn later_loaded_policy_deny_leaves_enable_dbus_out() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf");
        let other = Path::new("/etc/dbus-1/system.d/zzz-deny.conf");
        let fake = Fake::new(|program, args| {
            assert_eq!(program, "dnsmasq");
            assert!(args.iter().any(|arg| arg == "--version"));
            Ok(dbus_banner())
        });
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig>\n\
             <includedir>/usr/share/dbus-1/system.d</includedir>\n\
             <includedir>/etc/dbus-1/system.d</includedir>\n\
             </busconfig>\n",
        );
        fake.stub_dir(Path::new("/usr/share/dbus-1/system.d"), Vec::new());
        fake.stub_dir(
            Path::new("/etc/dbus-1/system.d"),
            vec![policy.to_path_buf(), other.to_path_buf()],
        );
        fake.stub_sticky(
            policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        fake.stub_sticky(
            other,
            &format!("<policy user=\"root\"><deny own=\"{name}\"/></policy>\n"),
        );
        assert!(!effective_native(&fake, true, hosts, policy).await);
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("does not allow owning"))
        );
    }

    #[tokio::test]
    async fn unreadable_policy_directory_does_not_enable_dbus() {
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let name = dhcp_bus_name(hosts);
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig><includedir>/usr/share/dbus-1/system.d</includedir></busconfig>\n",
        );
        fake.stub_dir_err(
            Path::new("/usr/share/dbus-1/system.d"),
            io::ErrorKind::PermissionDenied,
        );
        fake.stub_sticky(
            policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        assert!(!effective_native(&fake, true, hosts, policy).await);
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("cannot be established"))
        );
    }

    fn reports_contain(fake: &Fake, text: &str) -> bool {
        fake.reports()
            .iter()
            .any(|(_, message)| message.contains(text))
    }

    #[tokio::test]
    async fn system_local_deny_leaves_enable_dbus_out() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf");
        let local = Path::new("/etc/dbus-1/system-local.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig>\n\
             <includedir>/etc/dbus-1/system.d</includedir>\n\
             <include ignore_missing=\"yes\">/etc/dbus-1/system-local.conf</include>\n\
             </busconfig>\n",
        );
        fake.stub_dir(
            Path::new("/etc/dbus-1/system.d"),
            vec![policy.to_path_buf()],
        );
        fake.stub_sticky(policy, &root_own(true, name));
        fake.stub_sticky(local, &root_own(false, name));
        assert!(!effective_native(&fake, true, hosts, policy).await);
        assert!(reports_contain(&fake, "does not allow owning"));
    }

    #[tokio::test]
    async fn system_conf_deny_yields_to_a_later_system_d_allow() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            &format!(
                "<busconfig>\n{}\
                 <includedir>/etc/dbus-1/system.d</includedir>\n\
                 </busconfig>\n",
                root_own(false, name)
            ),
        );
        fake.stub_dir(
            Path::new("/etc/dbus-1/system.d"),
            vec![policy.to_path_buf()],
        );
        fake.stub_sticky(policy, &root_own(true, name));
        assert!(effective_native(&fake, true, hosts, policy).await);
    }

    #[tokio::test]
    async fn system_conf_allow_yields_to_a_later_system_d_deny() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/zz-deny.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            &format!(
                "<busconfig>\n{}\
                 <includedir>/etc/dbus-1/system.d</includedir>\n\
                 </busconfig>\n",
                root_own(true, name)
            ),
        );
        fake.stub_dir(
            Path::new("/etc/dbus-1/system.d"),
            vec![policy.to_path_buf()],
        );
        fake.stub_sticky(policy, &root_own(false, name));
        assert!(!effective_native(&fake, true, hosts, policy).await);
        assert!(reports_contain(&fake, "does not allow owning"));
    }

    #[tokio::test]
    async fn includedir_entries_apply_in_sorted_filename_order() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let directory = Path::new("/etc/dbus-1/system.d");
        let allow = directory.join("a-allow.conf");
        let deny = directory.join("z-deny.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig><includedir>/etc/dbus-1/system.d</includedir></busconfig>\n",
        );
        // Listed backwards. Sorted order must apply the deny last.
        fake.stub_dir(directory, vec![deny.clone(), allow.clone()]);
        fake.stub_sticky(&allow, &root_own(true, name));
        fake.stub_sticky(&deny, &root_own(false, name));
        assert!(!effective_native(&fake, true, hosts, &allow).await);

        let early_deny = directory.join("a-deny.conf");
        let late_allow = directory.join("z-allow.conf");
        let reversed = Fake::new(|_program, _args| Ok(dbus_banner()));
        reversed.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig><includedir>/etc/dbus-1/system.d</includedir></busconfig>\n",
        );
        reversed.stub_dir(directory, vec![late_allow.clone(), early_deny.clone()]);
        reversed.stub_sticky(&early_deny, &root_own(false, name));
        reversed.stub_sticky(&late_allow, &root_own(true, name));
        assert!(effective_native(&reversed, true, hosts, &late_allow).await);
    }

    #[tokio::test]
    async fn missing_optional_system_local_conf_contributes_nothing() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig>\n\
             <includedir ignore_missing=\"yes\">/no/such/dbus.d</includedir>\n\
             <includedir>/etc/dbus-1/system.d</includedir>\n\
             <include ignore_missing=\"yes\">/etc/dbus-1/system-local.conf</include>\n\
             </busconfig>\n",
        );
        fake.stub_dir(
            Path::new("/etc/dbus-1/system.d"),
            vec![policy.to_path_buf()],
        );
        fake.stub_sticky(policy, &root_own(true, name));
        assert!(effective_native(&fake, true, hosts, policy).await);
        assert!(fake.reports().is_empty());
    }

    #[tokio::test]
    async fn missing_or_unreadable_main_config_leaves_enable_dbus_out() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let allow = root_own(true, name);

        let missing = Fake::new(|_program, _args| Ok(dbus_banner()));
        missing.stub_sticky(policy, &allow);
        assert!(!effective_native(&missing, true, hosts, policy).await);
        assert!(reports_contain(&missing, "cannot be found"));

        let unreadable = Fake::new(|_program, _args| Ok(dbus_banner()));
        unreadable.stub_read_error(Path::new(SYSTEM_BUS_CONF), io::ErrorKind::PermissionDenied);
        unreadable.stub_sticky(
            Path::new(DISTRO_BUS_CONF),
            &format!(
                "<busconfig><include>{}</include></busconfig>\n",
                policy.display()
            ),
        );
        unreadable.stub_sticky(policy, &allow);
        assert!(!effective_native(&unreadable, true, hosts, policy).await);
        assert!(reports_contain(&unreadable, "cannot be read"));
        assert!(reports_contain(&unreadable, SYSTEM_BUS_CONF));

        let broken = Fake::new(|_program, _args| Ok(dbus_banner()));
        broken.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<include>/etc/dbus-1/no-close.conf",
        );
        broken.stub_sticky(policy, &allow);
        assert!(!effective_native(&broken, true, hosts, policy).await);
        assert!(reports_contain(&broken, "cannot be parsed"));

        let required = Fake::new(|_program, _args| Ok(dbus_banner()));
        required.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<include>/etc/dbus-1/required.conf</include>\n",
        );
        required.stub_sticky(policy, &allow);
        assert!(!effective_native(&required, true, hosts, policy).await);
        assert!(reports_contain(&required, "cannot be read"));
    }

    #[tokio::test]
    async fn distro_system_conf_is_used_when_the_etc_file_is_absent() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(DISTRO_BUS_CONF),
            &format!(
                "<busconfig><include>{}</include></busconfig>\n",
                policy.display()
            ),
        );
        fake.stub_sticky(policy, &root_own(true, name));
        assert!(effective_native(&fake, true, hosts, policy).await);
    }

    #[tokio::test]
    async fn relative_nested_includes_resolve_beside_the_including_file() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/nested/leaf.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig><include>nested/mid.conf</include></busconfig>\n",
        );
        fake.stub_sticky(
            Path::new("/etc/dbus-1/nested/mid.conf"),
            "<include>leaf.conf</include>\n",
        );
        fake.stub_sticky(policy, &root_own(true, name));
        assert!(effective_native(&fake, true, hosts, policy).await);
    }

    #[tokio::test]
    async fn commented_include_and_selinux_conditional_are_not_loaded() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            &format!(
                "<!-- <include>/etc/dbus-1/missing-required.conf</include> -->\n\
                 <include if_selinux_enabled=\"yes\">/no/such/contexts</include>\n\
                 {}\n",
                root_own(true, name)
            ),
        );
        // The main file is loaded by the walk, so it is the policy under test.
        assert!(effective_native(&fake, true, hosts, Path::new(SYSTEM_BUS_CONF)).await);
    }

    #[tokio::test]
    async fn unloaded_policy_allow_cannot_grant_preflight_approval() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/etc/dbus-1/system.d/firecrab-dhcp-control.conf");
        let fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.stub_sticky(Path::new(SYSTEM_BUS_CONF), "<busconfig></busconfig>\n");
        fake.stub_sticky(policy, &root_own(true, name));
        assert!(!effective_native(&fake, true, hosts, policy).await);
        assert!(reports_contain(
            &fake,
            "is not loaded by the bus configuration"
        ));
    }

    #[tokio::test]
    async fn selinux_includes_follow_the_host_and_skip_policy_root_fragments() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let allow = Path::new("/etc/dbus-1/selinux-allow.conf");
        let gated = format!(
            "<busconfig><include if_selinux_enabled=\"yes\">{}</include></busconfig>\n",
            allow.display()
        );

        let disabled = Fake::new(|_program, _args| Ok(dbus_banner()));
        assert!(!disabled.selinux_enabled());
        disabled.stub_sticky(Path::new(SYSTEM_BUS_CONF), &gated);
        disabled.stub_sticky(allow, &root_own(true, name));
        assert!(!effective_native(&disabled, true, hosts, Path::new(SYSTEM_BUS_CONF)).await);
        assert!(reports_contain(&disabled, "does not allow owning"));

        let mut enabled = Fake::new(|_program, _args| Ok(dbus_banner()));
        enabled.selinux = true;
        enabled.stub_sticky(Path::new(SYSTEM_BUS_CONF), &gated);
        enabled.stub_sticky(allow, &root_own(true, name));
        assert!(effective_native(&enabled, true, hosts, Path::new(SYSTEM_BUS_CONF)).await);

        let directory = Path::new("/etc/dbus-1/selinux.d");
        let fragment = directory.join("allow.conf");
        let mut from_dir = Fake::new(|_program, _args| Ok(dbus_banner()));
        from_dir.selinux = true;
        from_dir.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<busconfig><includedir if_selinux_enabled=\"yes\">/etc/dbus-1/selinux.d</includedir></busconfig>\n",
        );
        from_dir.stub_dir(directory, vec![fragment.clone()]);
        from_dir.stub_sticky(&fragment, &root_own(true, name));
        assert!(effective_native(&from_dir, true, hosts, &fragment).await);

        let mut rooted = Fake::new(|_program, _args| Ok(dbus_banner()));
        rooted.selinux = true;
        rooted.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            &format!(
                "<busconfig>\n{}\
                 <include if_selinux_enabled=\"yes\" selinux_root_relative=\"yes\">contexts/dbus_contexts</include>\n\
                 </busconfig>\n",
                root_own(true, name)
            ),
        );
        // A deny beside the bus config, or at the SELinux policy root, must
        // not be read: this include is not a bus-policy fragment.
        rooted.stub_sticky(
            Path::new("/etc/dbus-1/contexts/dbus_contexts"),
            &root_own(false, name),
        );
        rooted.stub_sticky(
            Path::new("/etc/selinux/targeted/contexts/dbus_contexts"),
            &root_own(false, name),
        );
        assert!(effective_native(&rooted, true, hosts, Path::new(SYSTEM_BUS_CONF)).await);
    }

    #[tokio::test]
    async fn include_cycle_and_depth_limit_leave_enable_dbus_out() {
        let name = dhcp_bus_name(Path::new("dnsmasq-hosts.conf"));
        let hosts = Path::new("/tmp/dnsmasq-hosts.conf");
        let policy = Path::new("/tmp/firecrab-dhcp-control.conf");
        let allow = root_own(true, name);

        let cycle = Fake::new(|_program, _args| Ok(dbus_banner()));
        cycle.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<include>/etc/dbus-1/cycle-a.conf</include>\n",
        );
        cycle.stub_sticky(
            Path::new("/etc/dbus-1/cycle-a.conf"),
            "<include>/etc/dbus-1/cycle-b.conf</include>\n",
        );
        cycle.stub_sticky(
            Path::new("/etc/dbus-1/cycle-b.conf"),
            "<include>/etc/dbus-1/cycle-a.conf</include>\n",
        );
        cycle.stub_sticky(policy, &allow);
        assert!(!effective_native(&cycle, true, hosts, policy).await);
        assert!(reports_contain(&cycle, "include cycle"));

        let deep = Fake::new(|_program, _args| Ok(dbus_banner()));
        deep.stub_sticky(
            Path::new(SYSTEM_BUS_CONF),
            "<include>level-1.conf</include>\n",
        );
        for level in 1..=17 {
            let path = PathBuf::from(format!("/etc/dbus-1/level-{level}.conf"));
            let body = if level == 17 {
                allow.clone()
            } else {
                format!("<include>level-{}.conf</include>\n", level + 1)
            };
            deep.stub_sticky(&path, &body);
        }
        deep.stub_sticky(policy, &allow);
        assert!(!effective_native(&deep, true, hosts, policy).await);
        assert!(reports_contain(&deep, "include depth exceeded"));
    }

    fn write_resolver_script(path: &Path, exit_on_dbus: bool) {
        let body = if exit_on_dbus {
            "#!/bin/sh\nconf=\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    --conf-file=*) conf=${arg#--conf-file=} ;;\n  esac\ndone\nif grep -q enable-dbus \"$conf\"; then\n  exit 1\nfi\nexec sleep 30\n"
        } else {
            "#!/bin/sh\nexec sleep 30\n"
        };
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    struct StopChild(Option<Child>);

    impl Drop for StopChild {
        fn drop(&mut self) {
            if let Some(child) = self.0.as_mut() {
                let _ = child.start_kill();
            }
        }
    }

    #[tokio::test]
    async fn service_dns_recovery_restores_non_dbus_when_native_start_exits() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let script = dir.path().join("resolver");
        write_resolver_script(&script, true);
        let policy = dir.path().join("policy.conf");
        let name = dhcp_bus_name(&actor.legacy.hosts_path);
        let mut fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(dbus_banner());
            }
            panic!("unexpected {program} {args:?}");
        });
        fake.program = script.to_string_lossy().into_owned();
        stub_included_policy(
            &fake,
            &policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        let mut state = actor.legacy.state.lock().await;
        state.served_networks = Some(vec![network.clone()]);
        let child = spawn_for_recovery(
            &fake,
            &mut state,
            &actor.legacy.hosts_path,
            std::slice::from_ref(&network),
            true,
            &policy,
        )
        .await
        .unwrap();
        let mut guard = StopChild(Some(child));
        assert!(state.dbus_start_failed);
        let base = std::fs::read_to_string(base_config_path(&actor.legacy.hosts_path)).unwrap();
        assert!(!base.contains("enable-dbus"), "{base}");
        assert!(guard.0.as_mut().unwrap().try_wait().unwrap().is_none());
    }

    #[tokio::test]
    async fn dbus_start_failure_is_latched_only_after_the_fallback_stays_up() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("dnsmasq-hosts.conf");
        let network = sample_network(1, "172.30.0.1", 24);
        let both = dir.path().join("both-fail");
        std::fs::write(&both, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&both, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut fake = Fake::new(|program, args| panic!("unexpected {program} {args:?}"));
        fake.program = both.to_string_lossy().into_owned();
        let mut failed = false;
        let error = spawn_resolver(
            &fake,
            &hosts,
            std::slice::from_ref(&network),
            &mut failed,
            true,
        )
        .await
        .unwrap_err();
        assert!(matches!(&error, DhcpError::Exited(_)), "{error}");
        assert!(
            !failed,
            "a failed non-D-Bus retry must not latch dbus_start_failed"
        );

        let script = dir.path().join("dbus-only-fails");
        write_resolver_script(&script, true);
        fake.program = script.to_string_lossy().into_owned();
        let mut failed = false;
        let child = spawn_resolver(
            &fake,
            &hosts,
            std::slice::from_ref(&network),
            &mut failed,
            true,
        )
        .await
        .unwrap();
        let mut guard = StopChild(Some(child));
        assert!(failed);
        assert!(guard.0.as_mut().unwrap().try_wait().unwrap().is_none());
    }

    #[tokio::test]
    async fn permitted_policy_keeps_a_native_resolver_that_stays_up() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let script = dir.path().join("resolver");
        write_resolver_script(&script, false);
        let policy = dir.path().join("policy.conf");
        let name = dhcp_bus_name(&actor.legacy.hosts_path);
        let mut fake = Fake::new(|_program, _args| Ok(dbus_banner()));
        fake.program = script.to_string_lossy().into_owned();
        stub_included_policy(
            &fake,
            &policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        let mut state = actor.legacy.state.lock().await;
        state.served_networks = Some(vec![network.clone()]);
        let child = spawn_for_recovery(
            &fake,
            &mut state,
            &actor.legacy.hosts_path,
            std::slice::from_ref(&network),
            true,
            &policy,
        )
        .await
        .unwrap();
        let mut guard = StopChild(Some(child));
        assert!(!state.dbus_start_failed);
        let base = std::fs::read_to_string(base_config_path(&actor.legacy.hosts_path)).unwrap();
        assert!(base.contains(&format!("enable-dbus={name}\n")), "{base}");
        assert!(guard.0.as_mut().unwrap().try_wait().unwrap().is_none());
    }

    #[tokio::test]
    async fn failed_native_start_restores_non_dbus_and_does_not_replace_again() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let script = dir.path().join("resolver");
        write_resolver_script(&script, true);
        let policy = dir.path().join("policy.conf");
        let name = dhcp_bus_name(&actor.legacy.hosts_path);
        let mut fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(dbus_banner());
            }
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--test") {
                return Ok(capture(true, "", ""));
            }
            panic!("unexpected {program} {args:?}");
        });
        fake.program = script.to_string_lossy().into_owned();
        stub_included_policy(
            &fake,
            &policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        let old = seed_running(&actor.legacy, std::slice::from_ref(&network), false).await;
        let reservation = [lease(6, "172.30.0.6", "02:fc:00:00:00:06")];
        sync_pool_with(
            &actor.legacy,
            1,
            &reservation,
            std::slice::from_ref(&network),
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        let base = tokio::fs::read_to_string(base_config_path(&actor.legacy.hosts_path))
            .await
            .unwrap();
        assert!(!base.contains("enable-dbus"), "{base}");
        let new_pid = {
            let state = actor.legacy.state.lock().await;
            assert!(state.dbus_start_failed);
            let pid = state.child.as_ref().unwrap().id();
            assert_ne!(pid, Some(old));
            pid
        };
        let versions = |calls: &[(String, Vec<String>)]| {
            calls
                .iter()
                .filter(|(program, args)| {
                    program == "dnsmasq" && args.iter().any(|arg| arg == "--version")
                })
                .count()
        };
        let before = versions(&fake.calls());
        sync_pool_with(
            &actor.legacy,
            1,
            &reservation,
            std::slice::from_ref(&network),
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        let mut state = actor.legacy.state.lock().await;
        assert_eq!(state.child.as_ref().unwrap().id(), new_pid);
        assert!(state.child.as_mut().unwrap().try_wait().unwrap().is_none());
        let base = tokio::fs::read_to_string(base_config_path(&actor.legacy.hosts_path))
            .await
            .unwrap();
        assert!(!base.contains("enable-dbus"), "{base}");
        assert_eq!(versions(&fake.calls()), before);
        let mut child = state.child.take().unwrap();
        drop(state);
        child.kill().await.unwrap();
    }

    #[tokio::test]
    async fn reuse_path_releases_until_the_previous_daemon_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let network = sample_network(1, "172.30.0.1", 24);
        let current = [lease(6, "172.30.0.6", "02:fc:00:00:00:06")];
        seed_running(&actor.legacy, std::slice::from_ref(&network), true).await;
        write_atomic_candidate(&actor.legacy.hosts_path, &render_hosts_file(&current))
            .await
            .unwrap();
        // An empty service file is already current, so the sync does not
        // SIGHUP the stand-in process (sleep exits on that signal).
        write_atomic_candidate(&service_hosts_path(&actor.legacy.hosts_path), "")
            .await
            .unwrap();
        {
            let mut state = actor.legacy.state.lock().await;
            state.applied_revision = Some(3);
            state.applied_leases = current.to_vec();
            state.unresolved_predecessor = Some(u32::MAX);
        }
        let policy = dir.path().join("policy.conf");
        let name = dhcp_bus_name(&actor.legacy.hosts_path);
        let row = lease_row("02:fc:00:00:00:05", "172.30.0.5", "*");
        let fake = Fake::new(|program, args| {
            if program == "dnsmasq" && args.iter().any(|arg| arg == "--version") {
                return Ok(dbus_banner());
            }
            if program == "busctl" {
                if args.iter().any(|arg| arg == "GetVersion") {
                    return Ok(capture(true, "s \"2.92\"\n", ""));
                }
                return Ok(capture(true, "b true\n", ""));
            }
            if program == "dhcp_release" {
                return Ok(capture(true, "", ""));
            }
            panic!("unexpected {program} {args:?}");
        });
        stub_included_policy(
            &fake,
            &policy,
            &format!("<policy user=\"root\"><allow own=\"{name}\"/></policy>\n"),
        );
        fake.stub_sticky(&runtime_path(&actor.legacy.hosts_path, "leases"), &row);
        fake.inner.lock().unwrap().gone.push_back(false);
        sync_pool_with(
            &actor.legacy,
            3,
            &current,
            std::slice::from_ref(&network),
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        assert!(
            fake.calls()
                .iter()
                .all(|(_, args)| !args.iter().any(|arg| arg == "DeleteDhcpLease"))
        );
        assert!(
            fake.calls()
                .iter()
                .any(|(program, _)| program == "dhcp_release")
        );
        assert!(
            fake.reports()
                .iter()
                .any(|(_, message)| message.contains("has not exited"))
        );
        assert_eq!(
            actor.legacy.state.lock().await.unresolved_predecessor,
            Some(u32::MAX)
        );

        fake.inner.lock().unwrap().gone.push_back(true);
        sync_pool_with(
            &actor.legacy,
            3,
            &current,
            std::slice::from_ref(&network),
            &fake,
            true,
            &policy,
        )
        .await
        .unwrap();
        assert!(
            fake.calls()
                .iter()
                .any(|(_, args)| args.iter().any(|arg| arg == "DeleteDhcpLease"))
        );
        assert!(
            actor
                .legacy
                .state
                .lock()
                .await
                .unresolved_predecessor
                .is_none()
        );
    }

    #[tokio::test]
    async fn timed_out_exit_wait_is_carried_on_the_pool() {
        let dir = tempfile::tempdir().unwrap();
        let actor = isolated_actor(&dir);
        let config = base_config_path(&actor.legacy.hosts_path);
        tokio::fs::write(&config, "# target\n").await.unwrap();
        let mut command = Command::new("sh");
        command.as_std_mut().arg0("dnsmasq");
        let mut child = command
            .arg("-c")
            .arg("read -r _")
            .arg(format!("--conf-file={}", config.display()))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let pid = child.id().unwrap();
        tokio::fs::write(
            runtime_path(&actor.legacy.hosts_path, "pid"),
            pid.to_string(),
        )
        .await
        .unwrap();
        let fake = Fake::new(|_program, _args| Ok(capture(true, "", "")));
        fake.inner.lock().unwrap().gone.push_back(false);
        let mut state = DhcpState::default();
        let stop = stop_running_dnsmasq_bounded(
            &mut state,
            &actor.legacy.hosts_path,
            &fake,
            true,
            Duration::ZERO,
            Duration::ZERO,
        )
        .await;
        assert!(!stop.gone);
        assert_eq!(stop.still_running, Some(pid));
        record_stop(&mut state, stop);
        assert_eq!(state.unresolved_predecessor, Some(pid));
        assert!(!predecessor_cleared(&mut state, &fake).await);
        assert_eq!(state.unresolved_predecessor, Some(pid));
        fake.inner.lock().unwrap().gone.push_back(true);
        assert!(predecessor_cleared(&mut state, &fake).await);
        assert!(state.unresolved_predecessor.is_none());
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
}
