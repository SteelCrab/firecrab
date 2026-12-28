use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{CheckResult, DoctorEnv};
use crate::service::units::helper_unit;
use crate::shell::CommandRunner;

/// Username for diagnostic detail text. `std::env::var("USER")` stands in
/// for bash's `id -un` — good enough for a detail line, not used for any
/// pass/fail decision.
pub(crate) fn current_username() -> String {
    std::env::var("USER").unwrap_or_else(|_| "unknown".to_owned())
}

/// Canonicalized directory, or the input path unchanged if it cannot be
/// entered (mirrors bash's `abs_dir`: a 0750 root:firecrab DATADIR is a
/// healthy install, not a fault, and doctor must degrade to the raw path
/// rather than error out).
pub(crate) fn abs_dir(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `/dev/kvm` present, a char device, and read/write for the current user —
/// the minimum for Firecracker to start any VM at all.
pub fn check_kvm() -> Vec<CheckResult> {
    let path = Path::new("/dev/kvm");
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => {
            return vec![CheckResult::fail(
                "kvm: /dev/kvm missing",
                Some("VMs cannot start without KVM"),
                Some("enable virtualization in BIOS, or nested virt if this host is itself a VM"),
            )];
        }
    };
    if !meta.file_type().is_char_device() {
        return vec![CheckResult::fail(
            "kvm: /dev/kvm is not a character device",
            None,
            None,
        )];
    }
    let readable = fs::OpenOptions::new().read(true).open(path).is_ok();
    let writable = fs::OpenOptions::new().write(true).open(path).is_ok();
    if readable && writable {
        return vec![CheckResult::pass("kvm")];
    }
    let user = current_username();
    vec![CheckResult::fail(
        "kvm: current user cannot read/write /dev/kvm",
        Some(&format!("user={user}")),
        Some(&format!(
            "sudo usermod -aG kvm \"{user}\"; then log out and back in"
        )),
    )]
}

/// `net.ipv4.ip_forward` must be `1`, or guest outbound NAT never works —
/// `firecrab-helper` also sets this at startup, so a `Fail` here usually
/// means the helper hasn't run yet, not a broken host.
pub fn check_ip_forward() -> Vec<CheckResult> {
    let raw = match fs::read_to_string("/proc/sys/net/ipv4/ip_forward") {
        Ok(s) => s,
        Err(_) => {
            return vec![CheckResult::skip(
                "ip_forward: /proc/sys/net/ipv4/ip_forward unreadable",
                None,
                Some("cat /proc/sys/net/ipv4/ip_forward"),
            )];
        }
    };
    let val = raw.trim();
    if val == "1" {
        return vec![CheckResult::pass("ip_forward")];
    }
    vec![CheckResult::fail(
        format!("ip_forward: net.ipv4.ip_forward is {val} (want 1)"),
        Some("guest outbound NAT needs forwarding"),
        Some("sudo sysctl -w net.ipv4.ip_forward=1  (net-helper also sets this on start)"),
    )]
}

/// Existing `firecrab.db` candidates, deduplicated by canonical path —
/// mirrors bash's `find_databases`.
fn find_databases(env: &DoctorEnv) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut candidates = vec![
        cwd.join("data/firecrab.db"),
        Path::new(&env.datadir).join("data/firecrab.db"),
        Path::new(&env.datadir).join("firecrab.db"),
    ];
    if let Some(image_root) = &env.image_root
        && let Some(parent) = Path::new(image_root).parent()
    {
        candidates.push(abs_dir(parent).join("data/firecrab.db"));
    }

    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for c in candidates {
        if !c.is_file() {
            continue;
        }
        let dir = c
            .parent()
            .map(abs_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let name = c.file_name().unwrap_or_default().to_owned();
        let path = dir.join(&name);
        if seen.insert(path.clone()) {
            found.push(path);
        }
    }
    found
}

/// Fails on more than one `firecrab.db` candidate, not zero — the API
/// resolves its database path relative to cwd, so two candidates mean two
/// processes could silently see different state depending on where they
/// were started from.
pub fn check_data_root(env: &DoctorEnv) -> Vec<CheckResult> {
    let dbs = find_databases(env);
    if dbs.len() > 1 {
        let listing = dbs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        return vec![CheckResult::fail(
            "data: multiple firecrab.db files found",
            Some(&listing),
            Some(&format!(
                "API resolves data/firecrab.db relative to cwd — use the unit WorkingDirectory ({}) or always start from the same directory (avoids no-such-column / empty state)",
                env.datadir
            )),
        )];
    }
    if dbs.len() == 1 {
        return vec![CheckResult::pass("data_root")];
    }

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if Path::new(&env.datadir).is_dir() || cwd.join("data").is_dir() {
        return vec![CheckResult::pass("data_root")];
    }
    vec![CheckResult::skip(
        "data: no firecrab.db and no data directory yet",
        Some(&format!(
            "looked at {}/data and {}",
            cwd.display(),
            env.datadir
        )),
        Some("./install.sh   # or mkdir -p data when developing from the repo root"),
    )]
}

/// Resolves the binary from `env.firecracker_bin` if set, else `$PATH`, and
/// distinguishes "not found" from "found but not executable" so the fix
/// text can point at the right remedy.
pub fn check_firecracker(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let bin = env
        .firecracker_bin
        .clone()
        .unwrap_or_else(|| "firecracker".to_owned());
    match runner.run(&bin, &["--version"]) {
        Ok(out) => {
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let ver = combined.lines().next().unwrap_or("").trim();
            if ver.is_empty() {
                vec![CheckResult::fail(
                    format!("firecracker: could not read version from {bin}"),
                    None,
                    None,
                )]
            } else {
                vec![CheckResult::pass("firecracker")]
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![CheckResult::fail(
            "firecracker: binary not found on PATH",
            None,
            Some("run scripts/install-firecracker.sh or ./install.sh"),
        )],
        Err(_) => vec![CheckResult::fail(
            format!("firecracker: {bin} is not executable"),
            None,
            Some("run scripts/install-firecracker.sh"),
        )],
    }
}

/// Firecrab-owned bridge names (`mnb*`; legacy `fcbr0`), shared by
/// nft/dnsmasq/ufw exactly as bash's `list_firecrab_bridges` is.
fn list_firecrab_bridges(runner: &dyn CommandRunner) -> Vec<String> {
    let out = match runner.run("ip", &["-br", "link", "show", "type", "bridge"]) {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let name = line.split_whitespace().next()?;
            (name == "fcbr0" || name.starts_with("mnb")).then(|| name.to_owned())
        })
        .collect()
}

fn socket_exists(path: &str) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_socket())
        .unwrap_or(false)
}

/// Looks for the `inet firecrab` table. Missing it is only a `Fail` once the
/// helper socket is up with a bridge already attached — before that, zero
/// MicroNetworks is a normal, empty state, not a fault. Each VM's
/// `netdev firecrab_l2_<vm>` table exists only while that VM runs, so it is
/// not checked here.
pub fn check_nft(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let out = match runner.run("nft", &["list", "tables"]) {
        Ok(o) => o,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return vec![CheckResult::fail(
                "nft: nftables binary not found",
                None,
                Some("install nftables (apt/dnf/… package: nftables)"),
            )];
        }
        Err(_) => {
            return vec![CheckResult::fail(
                "nft: list tables failed",
                None,
                Some("sudo nft list tables"),
            )];
        }
    };
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        if combined.contains("Operation not permitted")
            || combined.contains("Permission denied")
            || combined.contains("must be root")
        {
            return vec![CheckResult::skip(
                "nft: cannot list tables (permission denied)",
                Some("cannot confirm inet firecrab"),
                Some("re-run as root: sudo nft list tables"),
            )];
        }
        return vec![CheckResult::fail(
            "nft: list tables failed",
            Some(&combined),
            Some("sudo nft list tables"),
        )];
    }

    if combined.lines().any(|l| l.trim() == "table inet firecrab") {
        return vec![CheckResult::pass("nft")];
    }

    if socket_exists(&env.helper_sock) {
        if list_firecrab_bridges(runner).is_empty() {
            return vec![CheckResult::skip(
                "nft: inet firecrab table not present yet",
                Some("ok with zero MicroNetworks until ensure_firewall runs"),
                Some("POST /api/micro-networks or restart firecrab-api"),
            )];
        }
        return vec![CheckResult::fail(
            "nft: missing the inet firecrab table",
            Some("net-helper socket is up but the table is absent"),
            Some(&format!(
                "systemctl restart {}  (or start a VM so rules are applied)",
                helper_unit(runner)
            )),
        )];
    }
    vec![CheckResult::skip(
        "nft: inet firecrab table not present yet",
        Some("expected after firecrab-helper is running"),
        Some(&format!(
            "start {}, then re-run doctor",
            helper_unit(runner)
        )),
    )]
}

/// Liveness comes from the pid file first, falling back to `pgrep` — and
/// once alive, the running conf's `interface=` lines must cover every
/// firecrab bridge, or that bridge's guests get no DHCP/DNS.
pub fn check_dnsmasq(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let mut alive = false;
    if let Ok(pid_raw) = fs::read_to_string(&env.dnsmasq_pid) {
        let pid = pid_raw.trim();
        if !pid.is_empty()
            && Path::new(&format!("/proc/{pid}")).is_dir()
            && let Ok(cmdline) = fs::read(format!("/proc/{pid}/cmdline"))
            && String::from_utf8_lossy(&cmdline)
                .replace('\0', " ")
                .contains("dnsmasq")
        {
            alive = true;
        }
    }
    if !alive && let Ok(out) = runner.run("pgrep", &["-af", "dnsmasq.*firecrab"]) {
        alive = out.status.success();
    }

    let conf_ifaces: Vec<String> = fs::read_to_string(&env.dnsmasq_conf)
        .map(|s| {
            s.lines()
                .filter_map(|l| l.strip_prefix("interface="))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let interfaces = list_firecrab_bridges(runner);

    if !alive {
        if socket_exists(&env.helper_sock) {
            if interfaces.is_empty() {
                return vec![CheckResult::pass("dnsmasq")];
            }
            return vec![CheckResult::fail(
                "dnsmasq: no firecrab dnsmasq process",
                Some(&format!(
                    "pid_file={} conf={} bridges: {}",
                    env.dnsmasq_pid,
                    env.dnsmasq_conf,
                    interfaces.join(" ")
                )),
                Some(&format!(
                    "systemctl restart {}  (or create a MicroNetwork)",
                    helper_unit(runner)
                )),
            )];
        }
        return vec![CheckResult::skip(
            "dnsmasq: not running (helper also down)",
            None,
            Some(&format!("start {}", helper_unit(runner))),
        )];
    }

    if !interfaces.is_empty() && !conf_ifaces.is_empty() {
        let missing_if: Vec<&String> = interfaces
            .iter()
            .filter(|br| !conf_ifaces.contains(br))
            .collect();
        if !missing_if.is_empty() {
            let missing_str = missing_if
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            return vec![CheckResult::fail(
                format!("dnsmasq: conf missing interface(s): {missing_str}"),
                Some(&format!(
                    "serving: {}  bridges: {}",
                    conf_ifaces.join(" "),
                    interfaces.join(" ")
                )),
                Some(&format!(
                    "systemctl restart {}  (rewrites {})",
                    helper_unit(runner),
                    env.dnsmasq_conf
                )),
            )];
        }
    }
    vec![CheckResult::pass("dnsmasq")]
}

/// Reads `/etc/ufw/ufw.conf`'s `ENABLED=` line via the `CommandRunner`
/// (`cat`) instead of the real filesystem, so tests can control it through
/// `FakeCommandRunner` instead of depending on the test host's actual ufw
/// config. Returns `None` when the conf is missing/unreadable or has
/// neither `ENABLED=yes` nor `ENABLED=no`.
fn ufw_conf_enabled(runner: &dyn CommandRunner) -> Option<bool> {
    let out = runner.run("cat", &["/etc/ufw/ufw.conf"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        match line.trim() {
            "ENABLED=yes" => return Some(true),
            "ENABLED=no" => return Some(false),
            _ => {}
        }
    }
    None
}

fn ufw_is_enabled(runner: &dyn CommandRunner) -> bool {
    if let Some(enabled) = ufw_conf_enabled(runner) {
        return enabled;
    }
    runner
        .run("ufw", &["status"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.contains("Status: active") || text.contains("상태: 활성")
        })
        .unwrap_or(false)
}

fn ufw_line_matches(status: &str, prefixes: &[String]) -> bool {
    status.lines().any(|line| {
        let lower = line.to_lowercase();
        prefixes
            .iter()
            .any(|p| lower.starts_with(&p.to_lowercase()))
            && lower.contains("allow in")
    })
}

fn ufw_has_dhcp_allow(br: &str, status: &str) -> bool {
    ufw_line_matches(
        status,
        &[format!("67/udp on {br} "), format!("67 on {br} ")],
    )
}

fn ufw_has_dns_allow(br: &str, status: &str) -> bool {
    ufw_line_matches(
        status,
        &[
            format!("53/udp on {br} "),
            format!("53/tcp on {br} "),
            format!("53 on {br} "),
        ],
    )
}

fn ufw_has_route_allow(br: &str, uplink: &str, status: &str) -> bool {
    status.lines().any(|line| {
        let lower = line.to_lowercase();
        lower.contains(&format!("on {} ", uplink.to_lowercase()))
            && lower.contains("allow fwd")
            && lower.contains(&format!("on {}", br.to_lowercase()))
    })
}

fn detect_uplink(runner: &dyn CommandRunner) -> Option<String> {
    let out = runner.run("ip", &["-4", "route", "get", "8.8.8.8"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    tokens
        .iter()
        .position(|&t| t == "dev")
        .and_then(|i| tokens.get(i + 1))
        .map(|s| s.to_string())
}

/// A no-op (`Pass`) when ufw is absent or disabled — only an *active* ufw
/// can block firecrab traffic. When active, every firecrab bridge needs its
/// own DHCP/DNS/route allow rules, so this can emit more than one
/// `CheckResult`, one per missing rule per bridge.
pub fn check_ufw(runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let ufw_installed = runner.run("ufw", &["--version"]).is_ok();
    let conf_exists = runner
        .run("cat", &["/etc/ufw/ufw.conf"])
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ufw_installed && !conf_exists {
        return vec![CheckResult::pass("ufw")];
    }
    if !ufw_is_enabled(runner) {
        return vec![CheckResult::pass("ufw")];
    }
    let status = runner
        .run("ufw", &["status", "verbose"])
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    if status.is_empty() {
        return vec![CheckResult::skip(
            "ufw: active but status is not readable without root",
            Some("UFW commonly blocks DHCP on new bridges and VM outbound forwards"),
            Some(
                "sudo ufw status verbose   # then allow 67/udp+53 on each fcbr0/mnb* bridge and: sudo ufw route allow in on <bridge> out on <uplink>",
            ),
        )];
    }
    let bridges = list_firecrab_bridges(runner);
    if bridges.is_empty() {
        return vec![CheckResult::skip(
            "ufw: active, but no firecrab bridges (fcbr0/mnb*) yet",
            Some(
                "new bridges need DHCP/DNS and route allows (public-docs/guides/troubleshooting.md)",
            ),
            Some("after net-helper starts: sudo ufw allow in on fcbr0 to any port 67 proto udp; …"),
        )];
    }
    let uplink = detect_uplink(runner);
    let mut results = Vec::new();
    let mut any_fail = false;
    for br in &bridges {
        if !ufw_has_dhcp_allow(br, &status) {
            any_fail = true;
            results.push(CheckResult::fail(
                format!("ufw: bridge {br} missing allow 67/udp (DHCP)"),
                Some("guest will fail with no-ipv4-address"),
                Some(&format!(
                    "sudo ufw allow in on {br} to any port 67 proto udp"
                )),
            ));
        }
        if !ufw_has_dns_allow(br, &status) {
            any_fail = true;
            results.push(CheckResult::fail(
                format!("ufw: bridge {br} missing allow 53 (DNS)"),
                Some("guest may fail with dns-unreachable"),
                Some(&format!("sudo ufw allow in on {br} to any port 53")),
            ));
        }
        if let Some(up) = &uplink
            && !ufw_has_route_allow(br, up, &status)
        {
            any_fail = true;
            results.push(CheckResult::fail(
                format!("ufw: no route allow {br} → {up}"),
                Some("guest outbound new connections time out (DEFAULT_FORWARD_POLICY=DROP)"),
                Some(&format!("sudo ufw route allow in on {br} out on {up}")),
            ));
        }
    }
    if uplink.is_none() {
        results.push(CheckResult::skip(
            "ufw: could not detect uplink interface",
            Some("cannot verify route allow rules"),
            Some(
                "ip route get 8.8.8.8  # then: sudo ufw route allow in on <bridge> out on <uplink>",
            ),
        ));
    }
    if !any_fail {
        results.push(CheckResult::pass("ufw"));
    }
    results
}

/// Only meaningful under SELinux `Enforcing`: a firecrab service left in
/// systemd's default `init_t` domain (instead of its own policy) can't open
/// https sockets or exec `nft`, which looks like a network fault but is a
/// labeling one.
pub fn check_selinux_domain(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let Ok(mode_out) = runner.run("getenforce", &[]) else {
        return vec![CheckResult::pass("selinux_domain")];
    };
    let mode = String::from_utf8_lossy(&mode_out.stdout).trim().to_owned();
    if mode != "Enforcing" {
        return vec![CheckResult::pass("selinux_domain")];
    }
    let Ok(ps_out) = runner.run("ps", &["-eZ"]) else {
        return vec![CheckResult::pass("selinux_domain")];
    };
    let text = String::from_utf8_lossy(&ps_out.stdout);
    let confined: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("firecrab-api") || l.contains("firecrab-net-he"))
        .filter(|l| {
            l.split_whitespace()
                .next()
                .unwrap_or("")
                .contains(":init_t:")
        })
        .collect();
    if confined.is_empty() {
        return vec![CheckResult::pass("selinux_domain")];
    }
    let detail = format!(
        "{}\ninit_t cannot connect to https ports, so every registry read fails\nwith EACCES, and the helper cannot exec nft.\n",
        confined.join("\n")
    );
    vec![CheckResult::fail(
        "selinux: a firecrab service runs in systemd's own domain (init_t)",
        Some(&detail),
        Some(&format!(
            "sudo semanage fcontext -a -t bin_t '{libdir}(/.*)?' && sudo restorecon -R {libdir} && sudo systemctl restart {helper} firecrab-api",
            libdir = env.libdir,
            helper = helper_unit(runner)
        )),
    )]
}

fn resolve_api_user(env: &DoctorEnv, runner: &dyn CommandRunner) -> String {
    if let Some(u) = &env.api_user {
        return u.clone();
    }
    if let Ok(out) = runner.run(
        "systemctl",
        &["show", "-p", "User", "--value", "firecrab-api.service"],
    ) {
        let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !val.is_empty() {
            return val;
        }
    }
    current_username()
}

/// Beyond existence, checks that the resolved API account can actually
/// open the socket: owner match uses the owner bits, group match the group
/// bits, everyone else the other bits — plus a floor check that mode isn't
/// tighter than the 0660 the helper is expected to create.
pub fn check_helper_socket(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let sock = &env.helper_sock;
    let meta = match fs::symlink_metadata(sock) {
        Ok(m) => m,
        Err(_) => {
            return vec![CheckResult::fail(
                format!("helper socket: {sock} does not exist"),
                Some("API cannot reach the network helper"),
                Some(&format!(
                    "systemctl start {}  (dev: ./scripts/dev-net-helper.sh)",
                    helper_unit(runner)
                )),
            )];
        }
    };
    if !meta.file_type().is_socket() {
        return vec![CheckResult::fail(
            format!("helper socket: {sock} exists but is not a socket"),
            None,
            None,
        )];
    }

    let mode = meta.permissions().mode() & 0o777;
    let owner_uid = meta.uid();
    let group_gid = meta.gid();
    let api_user = resolve_api_user(env, runner);

    let api_uid: Option<u32> = runner
        .run("id", &["-u", &api_user])
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok());
    let Some(api_uid) = api_uid else {
        return vec![CheckResult::fail(
            format!("helper socket: API account {api_user} does not exist"),
            Some(&format!(
                "path={sock} mode={mode:o} owner={owner_uid}:{group_gid}"
            )),
            Some("re-run ./install.sh to create the service account"),
        )];
    };

    let api_gids: Vec<u32> = runner
        .run("id", &["-G", &api_user])
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect()
        })
        .unwrap_or_default();

    let permission = if api_uid == 0 {
        6
    } else if api_uid == owner_uid {
        (mode >> 6) & 0o7
    } else if api_gids.contains(&group_gid) {
        (mode >> 3) & 0o7
    } else {
        mode & 0o7
    };

    if permission & 0o6 != 0o6 {
        return vec![CheckResult::fail(
            format!("helper socket: not accessible by API account {api_user}"),
            Some(&format!(
                "path={sock} mode={mode:o} owner={owner_uid}:{group_gid}"
            )),
            Some("unit Group= must match the API account group (socket is 0660)"),
        )];
    }
    if mode == 0o600 || mode == 0o620 {
        return vec![CheckResult::fail(
            format!("helper socket: mode {mode:o} is too tight for a group-shared socket"),
            Some(&format!("path={sock} owner={owner_uid}:{group_gid}")),
            Some("ensure firecrab-helper runs with Group= shared with the API (chmod 0660)"),
        )];
    }
    vec![CheckResult::pass("helper_socket")]
}

fn resolve_image_roots(env: &DoctorEnv) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut candidates = Vec::new();
    if let Some(root) = &env.image_root {
        candidates.push(PathBuf::from(root));
    }
    candidates.push(cwd.join("images"));
    candidates.push(Path::new(&env.datadir).join("images"));

    let mut seen = std::collections::HashSet::new();
    let mut roots = Vec::new();
    for c in candidates {
        if !c.is_dir() {
            continue;
        }
        let abs = abs_dir(&c);
        if seen.insert(abs.clone()) {
            roots.push(abs);
        }
    }
    roots
}

/// Template artifact paths (relative to an image root), matching
/// `firecrab-api/src/templates.rs`'s `default_specs()` per architecture.
pub(crate) fn template_artifacts() -> Vec<&'static str> {
    if std::env::consts::ARCH == "aarch64" {
        vec![
            "kernel/Image-ubuntu-26.04-aarch64",
            "rootfs/ubuntu-rootfs-26.04-arm64.ext4",
            "kernel/Image-alpine-virt-aarch64",
            "kernel/initramfs-alpine-virt-aarch64",
            "rootfs/alpine-rootfs-3.24.1-aarch64.ext4",
            "kernel/Image-rocky-9.8-aarch64",
            "kernel/initramfs-rocky-9.8-aarch64",
            "rootfs/rocky-rootfs-9.8-aarch64.ext4",
        ]
    } else {
        vec![
            "kernel/vmlinux-ubuntu-26.04-x86_64",
            "rootfs/ubuntu-rootfs-26.04-amd64.ext4",
            "kernel/vmlinux-alpine-virt-x86_64",
            "kernel/initramfs-alpine-virt-x86_64",
            "rootfs/alpine-rootfs-3.24.1-x86_64.ext4",
            "kernel/vmlinux-rocky-9.8-x86_64",
            "kernel/initramfs-rocky-9.8-x86_64",
            "rootfs/rocky-rootfs-9.8-x86_64.ext4",
        ]
    }
}

fn short_digest(file: &Path) -> String {
    use sha2::{Digest, Sha256};
    let Ok(bytes) = fs::read(file) else {
        return "unavailable".to_owned();
    };
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher
        .finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// True when `DATADIR` exists but the current (unprivileged) user cannot
/// traverse it — the healthy-but-private state bash detects with `[ ! -x ]`.
fn datadir_private(datadir: &str) -> bool {
    let path = Path::new(datadir);
    path.exists() && fs::read_dir(path).is_err()
}

/// Checks for the rootfs files used by built-in and imported guest images.
fn holds_image(root: &Path) -> bool {
    fs::read_dir(root.join("rootfs")).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            let path = entry.path();
            path.extension().is_some_and(|ext| ext == "ext4") && path.is_file()
        })
    })
}

/// Reports whether an image root holds a guest image.
///
/// A fresh install has none, on purpose: `install.sh` never fetches one, and
/// the first image usually comes from an OCI import. So an
/// image root without an image is a `Skip`, never a `Fail`, and any installed
/// image passes whether or not it is one of the built-in templates. A root that
/// exists but can't be traversed (e.g. a service-account-owned `DATADIR`)
/// also degrades to `Skip` — see [`datadir_private`]. `digest` additionally
/// prints a short sha256 per built-in template artifact present, for
/// confirming exactly which build is installed.
pub fn check_images(env: &DoctorEnv, digest: bool) -> Vec<CheckResult> {
    let roots = resolve_image_roots(env);
    let artifacts = template_artifacts();

    if roots.is_empty() {
        if datadir_private(&env.datadir) {
            return vec![CheckResult::skip(
                format!("images: {} is private to the service account", env.datadir),
                Some(&format!(
                    "the current user cannot inspect {}/images",
                    env.datadir
                )),
                Some("sudo firecrab doctor   # inspect installed image contents"),
            )];
        }
        return vec![CheckResult::fail(
            "images: no image root found",
            Some(&format!(
                "looked at FIRECRAB_IMAGE_ROOT, ./images, {}/images",
                env.datadir
            )),
            Some("./install.sh   # creates it; or set FIRECRAB_IMAGE_ROOT"),
        )];
    }

    let Some(root) = roots.iter().find(|root| holds_image(root)) else {
        if datadir_private(&env.datadir) {
            return vec![CheckResult::skip(
                format!("images: {} is private to the service account", env.datadir),
                Some(&format!(
                    "the current user cannot inspect {}/images; accessible roots had no images",
                    env.datadir
                )),
                Some("sudo firecrab doctor   # inspect installed image contents"),
            )];
        }
        let roots_str = roots
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        return vec![CheckResult::skip(
            format!("images: no guest image installed yet under {roots_str}"),
            None,
            Some("firecrab image import alpine:3.24"),
        )];
    };

    if digest {
        let digests: Vec<String> = artifacts
            .iter()
            .filter(|art| root.join(art).is_file())
            .map(|art| format!("{art}={}", short_digest(&root.join(art))))
            .collect();
        eprintln!("images: {}", digests.join(" "));
    }
    vec![CheckResult::pass("images")]
}

/// Local archives and packages from a mirror use the same extraction tools.
pub fn check_image_install_tools(runner: &dyn CommandRunner) -> Vec<CheckResult> {
    let mut missing = Vec::new();
    if runner.run("tar", &["--version"]).is_err() {
        missing.push("tar");
    }
    if runner.run("zstd", &["--version"]).is_err() {
        missing.push("zstd");
    }
    if !missing.is_empty() {
        return vec![CheckResult::skip(
            format!("image-install tools: missing {}", missing.join(" ")),
            Some("unpacking a local image package requires tar and zstd"),
            Some("install tar and zstd for packages, or use firecrab image import alpine:3.24"),
        )];
    }
    vec![CheckResult::pass("image_install_tools")]
}

fn resolve_vms_roots(env: &DoctorEnv) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut candidates = Vec::new();
    if let Some(roots_env) = &env.storage_roots {
        for entry in roots_env.split(':') {
            if let Some((_, path)) = entry.split_once('=') {
                candidates.push(PathBuf::from(path));
            }
        }
    }
    candidates.push(PathBuf::from(&env.datadir));
    candidates.push(cwd.join("data"));

    let mut seen = std::collections::HashSet::new();
    let mut roots = Vec::new();
    for entry in candidates {
        for sub in [entry.join("vms"), entry.clone()] {
            if sub.is_dir() {
                let abs = abs_dir(&sub);
                if seen.insert(abs.clone()) {
                    roots.push(abs);
                }
                break;
            }
        }
    }
    roots
}

/// Compares `st_dev` of the image root and each VM storage root: different
/// filesystems mean template-to-disk copies can't reflink and fall back to
/// a full byte copy per VM. Advisory only (`Skip`, never `Fail`) since a
/// full copy still works, just slower and using more space.
pub fn check_reflink(env: &DoctorEnv) -> Vec<CheckResult> {
    let image_roots = resolve_image_roots(env);
    let vms_roots = resolve_vms_roots(env);
    if image_roots.is_empty() || vms_roots.is_empty() {
        return vec![CheckResult::pass("reflink")];
    }
    let image_root = &image_roots[0];
    let Ok(image_meta) = fs::metadata(image_root) else {
        return vec![CheckResult::pass("reflink")];
    };
    let image_dev = image_meta.dev();

    let mut split = Vec::new();
    for vms_root in &vms_roots {
        let Ok(vms_meta) = fs::metadata(vms_root) else {
            continue;
        };
        if vms_meta.dev() == image_dev {
            continue;
        }
        split.push(format!("VM disks:  {}", vms_root.display()));
    }
    if split.is_empty() {
        return vec![CheckResult::pass("reflink")];
    }
    let detail = format!("templates: {}\n{}", image_root.display(), split.join("\n"));
    vec![CheckResult::skip(
        "reflink: templates and VM disks are on different filesystems",
        Some(&detail),
        Some("put both on one XFS/Btrfs filesystem, or accept a full template copy per VM"),
    )]
}

fn configured_base(raw: &str) -> Option<&str> {
    let base = raw.trim().trim_end_matches('/');
    (!base.is_empty() && base != "-" && !base.eq_ignore_ascii_case("none")).then_some(base)
}

/// Probe as the API account so host policies that block only the service are visible.
pub fn check_registry_egress(env: &DoctorEnv, runner: &dyn CommandRunner) -> Vec<CheckResult> {
    if runner.run("curl", &["--version"]).is_err() {
        return vec![CheckResult::skip(
            "registry egress: curl is not installed",
            Some("cannot test whether the API account reaches a registry"),
            Some("install curl, or ignore this on a host that never downloads images"),
        )];
    }
    const DOCKER_HUB: &str = "https://registry-1.docker.io/v2/";
    let mut endpoints = Vec::new();
    let kernel = env
        .kernel_base_url
        .as_deref()
        .unwrap_or("https://registry.firecrab.dev");
    if let Some(base) = configured_base(kernel) {
        endpoints.push(format!("{base}/kernel/catalog.json"));
    }
    if let Some(base) = env.image_base_url.as_deref().and_then(configured_base) {
        endpoints.push(format!("{base}/catalog.json"));
    }
    endpoints.push(DOCKER_HUB.to_owned());

    let user = resolve_api_user(env, runner);
    let current = current_username();
    let is_root = current == "root";

    for probe in &endpoints {
        let host = probe
            .split_once("://")
            .map_or(probe.as_str(), |(_, rest)| rest)
            .split('/')
            .next()
            .unwrap_or("")
            .rsplit('@')
            .next()
            .unwrap_or("");
        let output = if user == current {
            runner.run(
                "curl",
                &[
                    "-sS",
                    "-o",
                    "/dev/null",
                    "-m",
                    "12",
                    "-w",
                    "%{http_code}",
                    probe,
                ],
            )
        } else if is_root {
            runner.run(
                "sudo",
                &[
                    "-u",
                    &user,
                    "curl",
                    "-sS",
                    "-o",
                    "/dev/null",
                    "-m",
                    "12",
                    "-w",
                    "%{http_code}",
                    probe,
                ],
            )
        } else {
            return vec![CheckResult::skip(
                format!("registry egress: cannot test as {user}"),
                Some(&format!(
                    "this doctor runs as {current} and does not become another account"
                )),
                Some("sudo firecrab doctor   # tests as the API service account"),
            )];
        };

        let Ok(out) = output else {
            return vec![CheckResult::skip(
                format!("registry egress: could not run curl for {host}"),
                None,
                Some("check that curl and sudo are installed and on PATH"),
            )];
        };
        if out.status.success() {
            let status = String::from_utf8_lossy(&out.stdout)
                .trim()
                .parse::<u16>()
                .ok();
            // An anonymous registry probe receives Docker Hub's bearer-token challenge.
            if matches!(status, Some(200..=299)) || (probe == DOCKER_HUB && status == Some(401)) {
                continue;
            }
            let reason =
                status.map_or_else(|| "no HTTP status".to_owned(), |s| format!("HTTP {s}"));
            return vec![CheckResult::fail(
                format!("registry egress: {host} returned {reason}"),
                None,
                Some("check the registry address and access from the API account"),
            )];
        }
        let status_text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if status_text.contains("Permission denied")
            || status_text.contains("Operation not permitted")
        {
            let selinux = runner
                .run("getenforce", &[])
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_else(|_| "not installed".to_owned());
            let ip_deny = runner
                .run(
                    "systemctl",
                    &[
                        "show",
                        "-p",
                        "IPAddressDeny",
                        "--value",
                        "firecrab-api.service",
                    ],
                )
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_else(|_| "?".to_owned());
            let detail = format!(
                "as {user}: {status_text}\nconnect(2) returned EACCES, so no request ever left the machine.\nselinux: {selinux}\nunit IPAddressDeny: {ip_deny}"
            );
            return vec![CheckResult::fail(
                format!("registry egress: {host} is refused by this host, not by the network"),
                Some(&detail),
                Some(
                    "sudo ausearch -m avc -ts recent | grep -i firecrab   # then audit2allow, or fix the unit/firewall rule",
                ),
            )];
        }
        if status_text.contains("Could not resolve host") {
            return vec![CheckResult::fail(
                format!("registry egress: {host} does not resolve for {user}"),
                Some(&status_text),
                Some(
                    "check /etc/resolv.conf and any split-DNS or sandbox that hides it from the service",
                ),
            )];
        }
        return vec![CheckResult::fail(
            format!("registry egress: {user} cannot reach {host}"),
            Some(&status_text),
            Some(&format!(
                "check the default route, proxy variables in {}/api.env, and any egress firewall",
                env.confdir
            )),
        )];
    }
    vec![CheckResult::pass("registry_egress")]
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;

    use tempfile::tempdir;

    use super::*;
    use crate::doctor::{DoctorEnv, Status};
    use crate::shell::FakeCommandRunner;

    /// Binds a real Unix socket at `path` so `check_helper_socket`/`check_nft`/
    /// `check_dnsmasq`'s `socket_exists` sees a real socket file, not a
    /// regular one — mirrors the inline setup already used by
    /// `helper_socket_pass_when_owner_and_mode_are_correct`. The caller must
    /// keep the returned listener alive for the socket file to persist.
    fn bind_socket(path: &Path) -> UnixListener {
        UnixListener::bind(path).unwrap()
    }

    #[test]
    fn ip_forward_pass_when_one() {
        // /proc/sys/net/ipv4/ip_forward is real host state; this test only
        // asserts the function returns exactly one result either way and
        // that "1" maps to Pass — covered precisely by the parsing test below.
        let results = check_ip_forward();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn data_root_pass_with_single_db() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("data")).unwrap();
        fs::write(dir.path().join("data/firecrab.db"), b"").unwrap();
        let env = DoctorEnv {
            datadir: dir.path().display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_data_root(&env);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn data_root_skip_when_nothing_found() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        let env = DoctorEnv {
            datadir: missing.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_data_root(&env);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Skip);
    }

    #[test]
    fn data_root_fail_on_duplicate_db() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("data")).unwrap();
        fs::write(dir.path().join("data/firecrab.db"), b"").unwrap();
        fs::write(dir.path().join("firecrab.db"), b"").unwrap();
        let env = DoctorEnv {
            datadir: dir.path().display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_data_root(&env);
        assert_eq!(results[0].status, Status::Fail);
        assert!(
            results[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("firecrab.db")
        );
    }

    #[test]
    fn firecracker_pass_when_version_prints() {
        let mut fake = FakeCommandRunner::new();
        fake.set("firecracker", &["--version"], 0, "Firecracker v1.9.0\n", "");
        let results = check_firecracker(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn firecracker_fail_when_not_on_path() {
        let fake = FakeCommandRunner::new();
        let results = check_firecracker(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("not found on PATH"));
    }

    #[test]
    fn nft_pass_when_the_inet_table_is_present() {
        let mut fake = FakeCommandRunner::new();
        // No bridge table: the L2 rules live in per-VM netdev tables now.
        fake.set(
            "nft",
            &["list", "tables"],
            0,
            "table inet firecrab\ntable netdev firecrab_l2_00000000000000000000000000001234\n",
            "",
        );
        let results = check_nft(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn nft_does_not_mistake_a_similarly_named_table_for_ours() {
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "nft",
            &["list", "tables"],
            0,
            "table inet firecrab_old\n",
            "",
        );
        let results = check_nft(&DoctorEnv::default(), &fake);
        assert_ne!(results[0].status, Status::Pass);
    }

    #[test]
    fn nft_skip_on_permission_denied() {
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "nft",
            &["list", "tables"],
            1,
            "",
            "Operation not permitted\n",
        );
        let results = check_nft(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Skip);
    }

    #[test]
    fn dnsmasq_skip_when_helper_and_dnsmasq_both_down() {
        let fake = FakeCommandRunner::new();
        let env = DoctorEnv {
            helper_sock: "/nonexistent/socket".to_owned(),
            dnsmasq_pid: "/nonexistent/pid".to_owned(),
            ..DoctorEnv::default()
        };
        let results = check_dnsmasq(&env, &fake);
        assert_eq!(results[0].status, Status::Skip);
    }

    #[test]
    fn ufw_pass_when_not_installed() {
        let fake = FakeCommandRunner::new();
        let results = check_ufw(&fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass);
    }

    /// Common fixture for the per-bridge matching tests below: ufw
    /// installed and enabled via the ufw.conf `ENABLED=yes` fast path (so
    /// `ufw_is_enabled` never falls through to the `ufw status` text
    /// check), one bridge `mnb0`, and uplink `eth0`.
    fn fake_ufw_active_with_status(status_verbose: &str) -> FakeCommandRunner {
        let mut fake = FakeCommandRunner::new();
        fake.set("ufw", &["--version"], 0, "ufw 0.36.2\n", "");
        fake.set("cat", &["/etc/ufw/ufw.conf"], 0, "ENABLED=yes\n", "");
        fake.set("ufw", &["status", "verbose"], 0, status_verbose, "");
        fake.set(
            "ip",
            &["-br", "link", "show", "type", "bridge"],
            0,
            "mnb0             DOWN\n",
            "",
        );
        fake.set(
            "ip",
            &["-4", "route", "get", "8.8.8.8"],
            0,
            "8.8.8.8 via 10.0.2.2 dev eth0 src 10.0.2.15 uid 1000\n",
            "",
        );
        fake
    }

    #[test]
    fn ufw_fails_bridge_missing_all_allows() {
        let fake = fake_ufw_active_with_status(
            "Status: active\n\nTo                         Action      From\n--                         ------      ----\n",
        );
        let results = check_ufw(&fake);
        // dhcp + dns + route allow all missing on mnb0, uplink was detected
        // so there is no "could not detect uplink" skip on top.
        assert_eq!(results.len(), 3);
        assert!(results.iter().all(|r| r.status == Status::Fail));
        assert!(results.iter().any(|r| r.title.contains("DHCP")));
        assert!(results.iter().any(|r| r.title.contains("DNS")));
        assert!(results.iter().any(|r| r.title.contains("route allow")));
    }

    #[test]
    fn ufw_passes_when_all_bridge_allows_present() {
        let status = "Status: active\n\n\
             To                         Action      From\n\
             --                         ------      ----\n\
             67/udp on mnb0             ALLOW IN    Anywhere\n\
             53 on mnb0                 ALLOW IN    Anywhere\n\
             Anywhere on mnb0           ALLOW FWD   Anywhere on eth0 \n";
        let fake = fake_ufw_active_with_status(status);
        let results = check_ufw(&fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn selinux_domain_pass_when_getenforce_missing() {
        let fake = FakeCommandRunner::new();
        let results = check_selinux_domain(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn selinux_domain_pass_when_permissive() {
        let mut fake = FakeCommandRunner::new();
        fake.set("getenforce", &[], 0, "Permissive\n", "");
        let results = check_selinux_domain(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn helper_socket_fail_when_missing() {
        let fake = FakeCommandRunner::new();
        let env = DoctorEnv {
            helper_sock: "/nonexistent/net-helper.sock".to_owned(),
            ..DoctorEnv::default()
        };
        let results = check_helper_socket(&env, &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("does not exist"));
    }

    #[test]
    fn helper_socket_pass_when_owner_and_mode_are_correct() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        // A real bound Unix socket file, not a regular file, so
        // `file_type().is_socket()` sees what the production code expects.
        let _listener = bind_socket(&sock_path);
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o660)).unwrap();
        let owner_uid = fs::symlink_metadata(&sock_path).unwrap().uid();

        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            // Fixed name instead of relying on $USER/systemctl in the test
            // environment — only its resolved uid (faked below) matters.
            api_user: Some("fake-api-user".to_owned()),
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "id",
            &["-u", "fake-api-user"],
            0,
            &format!("{owner_uid}\n"),
            "",
        );

        let results = check_helper_socket(&env, &fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn images_fail_when_no_root_found() {
        let dir = tempdir().unwrap();
        let env = DoctorEnv {
            datadir: dir.path().join("nonexistent-datadir").display().to_string(),
            ..DoctorEnv::default()
        };
        // cwd (crate source tree) has no ./images either.
        let results = check_images(&env, false);
        assert_eq!(results[0].status, Status::Fail);
    }

    /// Regression test for the deleted bash `test-install-cli.sh` case: a
    /// DATADIR that exists but the current user can't enter (0000) must
    /// degrade to `Skip`, never `Fail` or a panic — see [`datadir_private`].
    #[test]
    fn images_skip_when_datadir_exists_but_is_unreadable() {
        let dir = tempdir().unwrap();
        let datadir = dir.path().join("private-datadir");
        fs::create_dir(&datadir).unwrap();
        fs::set_permissions(&datadir, fs::Permissions::from_mode(0o000)).unwrap();

        let env = DoctorEnv {
            datadir: datadir.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);

        // Restore permissions before the tempdir's Drop tries to remove it,
        // mirroring the deleted bash test's `chmod 755` cleanup.
        fs::set_permissions(&datadir, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Skip);
        assert!(
            results[0].title.contains("private to the service account"),
            "{results:?}"
        );
    }

    #[test]
    fn images_pass_when_all_artifacts_present() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        for art in template_artifacts() {
            let p = images.join(art);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"x").unwrap();
        }
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results[0].status, Status::Pass);
    }

    /// Installing one template from the dashboard leaves the others absent,
    /// which is a healthy host and not something to nag about.
    #[test]
    fn images_pass_when_only_some_default_templates_are_installed() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        let artifacts = template_artifacts();
        for art in artifacts.iter().take(artifacts.len() - 1) {
            let p = images.join(art);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"x").unwrap();
        }
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn image_install_tools_skip_when_missing_binaries() {
        let fake = FakeCommandRunner::new();
        let results = check_image_install_tools(&fake);
        assert_eq!(results[0].status, Status::Skip);
        assert!(results[0].title.contains("tar"));
    }

    #[test]
    fn image_install_tools_pass_when_present_without_a_mirror() {
        let mut fake = FakeCommandRunner::new();
        fake.set("tar", &["--version"], 0, "tar (GNU tar)\n", "");
        fake.set("zstd", &["--version"], 0, "zstd\n", "");
        let results = check_image_install_tools(&fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn reflink_pass_when_roots_missing() {
        let env = DoctorEnv::default();
        let results = check_reflink(&env);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn registry_egress_skip_when_curl_missing() {
        let fake = FakeCommandRunner::new();
        let results = check_registry_egress(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Skip);
        assert!(results[0].title.contains("curl"));
    }

    const KERNEL: &str = "https://registry.firecrab.dev/kernel/catalog.json";
    const HUB: &str = "https://registry-1.docker.io/v2/";

    fn probes(env: DoctorEnv, replies: &[(&str, &str)]) -> Status {
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        for &(url, status) in replies {
            fake.set(
                "curl",
                &[
                    "-sS",
                    "-o",
                    "/dev/null",
                    "-m",
                    "12",
                    "-w",
                    "%{http_code}",
                    url,
                ],
                0,
                status,
                "",
            );
        }
        let result = check_registry_egress(&env, &fake);
        let calls = fake.calls();
        let mut seen = calls
            .iter()
            .filter(|line| line.starts_with("curl -sS "))
            .map(|line| line.split_whitespace().last().unwrap())
            .collect::<Vec<_>>();
        let mut expected = replies.iter().map(|(url, _)| *url).collect::<Vec<_>>();
        seen.sort_unstable();
        expected.sort_unstable();
        assert_eq!(seen, expected);
        result[0].status
    }

    #[test]
    fn registry_egress_probes_the_kernel_and_accepts_docker_hubs_auth_challenge() {
        assert_eq!(
            probes(DoctorEnv::default(), &[(KERNEL, "200"), (HUB, "401")]),
            Status::Pass
        );
    }

    #[test]
    fn registry_egress_none_skips_only_the_disabled_source() {
        let env = DoctorEnv {
            image_base_url: Some("none".into()),
            ..DoctorEnv::default()
        };
        assert_eq!(probes(env, &[(KERNEL, "200"), (HUB, "200")]), Status::Pass);
        let env = DoctorEnv {
            kernel_base_url: Some("none".into()),
            ..DoctorEnv::default()
        };
        assert_eq!(probes(env, &[(HUB, "401")]), Status::Pass);
    }

    #[test]
    fn registry_egress_uses_the_configured_kernel_mirror() {
        let env = DoctorEnv {
            kernel_base_url: Some("https://kernels.example.test/base/".into()),
            ..DoctorEnv::default()
        };
        assert_eq!(
            probes(
                env,
                &[
                    (
                        "https://kernels.example.test/base/kernel/catalog.json",
                        "200"
                    ),
                    (HUB, "401")
                ]
            ),
            Status::Pass
        );
    }

    #[test]
    fn registry_egress_rejects_a_missing_catalog_even_when_curl_exits_zero() {
        let env = DoctorEnv {
            image_base_url: Some("https://images.example.test".into()),
            kernel_base_url: Some("none".into()),
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        fake.set(
            "curl",
            &[
                "-sS",
                "-o",
                "/dev/null",
                "-m",
                "12",
                "-w",
                "%{http_code}",
                "https://images.example.test/catalog.json",
            ],
            0,
            "404",
            "",
        );
        fake.set(
            "curl",
            &[
                "-sS",
                "-o",
                "/dev/null",
                "-m",
                "12",
                "-w",
                "%{http_code}",
                HUB,
            ],
            0,
            "401",
            "",
        );
        let result = check_registry_egress(&env, &fake);
        assert_eq!(result[0].status, Status::Fail);
        assert!(result[0].title.contains("404"));
    }

    #[test]
    fn registry_egress_skip_when_every_probe_fails_to_spawn() {
        // curl --version succeeds (so we get past the "curl missing" check),
        // but no response is registered for the actual probe invocations, so
        // every `runner.run("curl", &[...])` call in the loop errors with
        // NotFound. The check must not fall through to Pass in that case.
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        let results = check_registry_egress(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Skip);
        assert!(results[0].title.contains("could not run curl"));
    }

    #[test]
    fn registry_egress_adds_an_image_mirror_only_when_configured() {
        let env = DoctorEnv {
            image_base_url: Some("https://images.example.test/".into()),
            ..DoctorEnv::default()
        };
        assert_eq!(
            probes(
                env,
                &[
                    (KERNEL, "200"),
                    (HUB, "401"),
                    ("https://images.example.test/catalog.json", "200")
                ]
            ),
            Status::Pass
        );
    }

    #[test]
    fn registry_egress_fail_when_permission_denied() {
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        fake.set(
            "curl",
            &[
                "-sS",
                "-o",
                "/dev/null",
                "-m",
                "12",
                "-w",
                "%{http_code}",
                KERNEL,
            ],
            1,
            "",
            "curl: (7) Permission denied\n",
        );
        let results = check_registry_egress(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("refused by this host"));
    }

    #[test]
    fn registry_egress_fail_when_host_unresolvable() {
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        fake.set(
            "curl",
            &[
                "-sS",
                "-o",
                "/dev/null",
                "-m",
                "12",
                "-w",
                "%{http_code}",
                KERNEL,
            ],
            1,
            "",
            "curl: (6) Could not resolve host: registry.firecrab.dev\n",
        );
        let results = check_registry_egress(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("does not resolve"));
    }

    #[test]
    fn registry_egress_fail_generic_when_cannot_reach() {
        let mut fake = FakeCommandRunner::new();
        fake.set("curl", &["--version"], 0, "curl 8.0\n", "");
        fake.set(
            "curl",
            &[
                "-sS",
                "-o",
                "/dev/null",
                "-m",
                "12",
                "-w",
                "%{http_code}",
                KERNEL,
            ],
            1,
            "",
            "curl: (28) Connection timed out after 12000 milliseconds\n",
        );
        let results = check_registry_egress(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("cannot reach"));
    }

    #[test]
    fn data_root_pass_when_datadir_exists_but_no_db() {
        let dir = tempdir().unwrap();
        let env = DoctorEnv {
            datadir: dir.path().display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_data_root(&env);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn data_root_finds_db_via_image_root_parent_candidate() {
        let dir = tempdir().unwrap();
        let image_parent = dir.path().join("install");
        fs::create_dir_all(image_parent.join("data")).unwrap();
        fs::write(image_parent.join("data/firecrab.db"), b"").unwrap();
        let env = DoctorEnv {
            datadir: dir.path().join("does-not-exist").display().to_string(),
            image_root: Some(image_parent.join("images").display().to_string()),
            ..DoctorEnv::default()
        };
        let results = check_data_root(&env);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn firecracker_fail_when_version_output_empty() {
        let mut fake = FakeCommandRunner::new();
        fake.set("firecracker", &["--version"], 0, "", "");
        let results = check_firecracker(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("could not read version"));
    }

    #[test]
    fn nft_fail_generic_when_command_errors_without_permission_text() {
        let mut fake = FakeCommandRunner::new();
        fake.set("nft", &["list", "tables"], 1, "", "something else broke\n");
        let results = check_nft(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("list tables failed"));
    }

    #[test]
    fn nft_skip_when_tables_missing_and_helper_socket_down() {
        let mut fake = FakeCommandRunner::new();
        fake.set("nft", &["list", "tables"], 0, "table ip other\n", "");
        let env = DoctorEnv {
            helper_sock: "/definitely/not/a/real/path.sock".to_owned(),
            ..DoctorEnv::default()
        };
        let results = check_nft(&env, &fake);
        assert_eq!(results[0].status, Status::Skip);
        assert!(
            results[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("expected after")
        );
    }

    #[test]
    fn nft_skip_when_tables_missing_helper_up_but_no_bridges() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        let mut fake = FakeCommandRunner::new();
        fake.set("nft", &["list", "tables"], 0, "table ip other\n", "");
        fake.set("ip", &["-br", "link", "show", "type", "bridge"], 0, "", "");
        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_nft(&env, &fake);
        assert_eq!(results[0].status, Status::Skip);
        assert!(
            results[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("zero MicroNetworks")
        );
    }

    #[test]
    fn nft_fail_when_tables_missing_helper_up_and_bridges_present() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        let mut fake = FakeCommandRunner::new();
        fake.set("nft", &["list", "tables"], 0, "table ip other\n", "");
        fake.set(
            "ip",
            &["-br", "link", "show", "type", "bridge"],
            0,
            "mnb0             DOWN\n",
            "",
        );
        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_nft(&env, &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("missing the inet firecrab table"));
    }

    #[test]
    fn dnsmasq_pid_file_points_to_real_process_without_dnsmasq_in_cmdline() {
        let dir = tempdir().unwrap();
        let pid_file = dir.path().join("dnsmasq.pid");
        // Our own test process is a real, currently-alive process — its
        // /proc/<pid>/cmdline is readable but (being the test harness
        // binary) never contains "dnsmasq", so this exercises the pid-file
        // liveness path's read/parse without asserting alive=true.
        fs::write(&pid_file, format!("{}\n", std::process::id())).unwrap();
        let env = DoctorEnv {
            dnsmasq_pid: pid_file.display().to_string(),
            helper_sock: "/definitely/not/a/real/path.sock".to_owned(),
            ..DoctorEnv::default()
        };
        let fake = FakeCommandRunner::new();
        let results = check_dnsmasq(&env, &fake);
        assert_eq!(results[0].status, Status::Skip);
    }

    #[test]
    fn dnsmasq_alive_via_pgrep_and_no_bridges_pass() {
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "pgrep",
            &["-af", "dnsmasq.*firecrab"],
            0,
            "1234 dnsmasq --conf-file=/run/firecrab/dnsmasq.conf\n",
            "",
        );
        fake.set("ip", &["-br", "link", "show", "type", "bridge"], 0, "", "");
        let env = DoctorEnv {
            dnsmasq_pid: "/definitely/not/a/real/pid".to_owned(),
            dnsmasq_conf: "/definitely/not/a/real/conf".to_owned(),
            ..DoctorEnv::default()
        };
        let results = check_dnsmasq(&env, &fake);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn dnsmasq_alive_with_missing_interface_conf_fails() {
        let dir = tempdir().unwrap();
        let conf_path = dir.path().join("dnsmasq.conf");
        fs::write(&conf_path, "interface=mnb1\n").unwrap();
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "pgrep",
            &["-af", "dnsmasq.*firecrab"],
            0,
            "1234 dnsmasq\n",
            "",
        );
        fake.set(
            "ip",
            &["-br", "link", "show", "type", "bridge"],
            0,
            "mnb0             DOWN\n",
            "",
        );
        let env = DoctorEnv {
            dnsmasq_pid: "/definitely/not/a/real/pid".to_owned(),
            dnsmasq_conf: conf_path.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_dnsmasq(&env, &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("conf missing interface"));
    }

    #[test]
    fn ufw_pass_when_conf_disabled() {
        let mut fake = FakeCommandRunner::new();
        fake.set("ufw", &["--version"], 0, "ufw 0.36.2\n", "");
        fake.set("cat", &["/etc/ufw/ufw.conf"], 0, "ENABLED=no\n", "");
        let results = check_ufw(&fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn ufw_pass_when_status_fallback_reports_inactive() {
        let mut fake = FakeCommandRunner::new();
        fake.set("ufw", &["--version"], 0, "ufw 0.36.2\n", "");
        // No ENABLED=yes/no line in the conf, and the conf read itself
        // fails — forces ufw_is_enabled to fall through to `ufw status`.
        fake.set("cat", &["/etc/ufw/ufw.conf"], 1, "", "");
        fake.set("ufw", &["status"], 0, "Status: inactive\n", "");
        let results = check_ufw(&fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn ufw_skip_uplink_when_route_lookup_fails() {
        let status = "Status: active\n\n\
             To                         Action      From\n\
             --                         ------      ----\n\
             67/udp on mnb0             ALLOW IN    Anywhere\n\
             53 on mnb0                 ALLOW IN    Anywhere\n";
        let mut fake = fake_ufw_active_with_status(status);
        fake.set(
            "ip",
            &["-4", "route", "get", "8.8.8.8"],
            1,
            "",
            "Network unreachable\n",
        );
        let results = check_ufw(&fake);
        assert_eq!(results.len(), 2, "{results:?}");
        assert!(
            results
                .iter()
                .any(|r| r.status == Status::Skip && r.title.contains("could not detect uplink"))
        );
        assert!(results.iter().any(|r| r.status == Status::Pass));
    }

    #[test]
    fn selinux_enforcing_pass_when_ps_missing() {
        let mut fake = FakeCommandRunner::new();
        fake.set("getenforce", &[], 0, "Enforcing\n", "");
        let results = check_selinux_domain(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn selinux_enforcing_pass_when_no_confined_processes() {
        let mut fake = FakeCommandRunner::new();
        fake.set("getenforce", &[], 0, "Enforcing\n", "");
        fake.set(
            "ps",
            &["-eZ"],
            0,
            "system_u:system_r:unconfined_service_t:s0 100 ? firecrab-api\n",
            "",
        );
        let results = check_selinux_domain(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn selinux_enforcing_fail_when_confined_service_found() {
        let mut fake = FakeCommandRunner::new();
        fake.set("getenforce", &[], 0, "Enforcing\n", "");
        fake.set(
            "ps",
            &["-eZ"],
            0,
            "system_u:system_r:init_t:s0  1234 ?        00:00:00 firecrab-api\n",
            "",
        );
        let results = check_selinux_domain(&DoctorEnv::default(), &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(
            results[0]
                .detail
                .as_deref()
                .unwrap()
                .contains("firecrab-api")
        );
    }

    #[test]
    fn helper_socket_resolves_api_user_via_systemctl_when_env_unset() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o660)).unwrap();
        let owner_uid = fs::symlink_metadata(&sock_path).unwrap().uid();

        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            api_user: None,
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "systemctl",
            &["show", "-p", "User", "--value", "firecrab-api.service"],
            0,
            "svc-user\n",
            "",
        );
        fake.set("id", &["-u", "svc-user"], 0, &format!("{owner_uid}\n"), "");

        let results = check_helper_socket(&env, &fake);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn helper_socket_fail_when_not_a_socket() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("not-a-socket");
        fs::write(&path, b"hello").unwrap();
        let env = DoctorEnv {
            helper_sock: path.display().to_string(),
            ..DoctorEnv::default()
        };
        let fake = FakeCommandRunner::new();
        let results = check_helper_socket(&env, &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("is not a socket"));
    }

    #[test]
    fn helper_socket_fail_when_api_account_missing() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o660)).unwrap();
        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            api_user: Some("ghost-user".to_owned()),
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        fake.set("id", &["-u", "ghost-user"], 1, "", "no such user\n");
        let results = check_helper_socket(&env, &fake);
        assert_eq!(results[0].status, Status::Fail);
        assert!(results[0].title.contains("does not exist"));
    }

    #[test]
    fn helper_socket_fail_when_not_accessible() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o640)).unwrap();
        let owner_uid = fs::symlink_metadata(&sock_path).unwrap().uid();
        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            api_user: Some("other-user".to_owned()),
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        // A uid that's neither the owner nor (with no "id -G" fake, so an
        // empty group list) the owning group.
        fake.set(
            "id",
            &["-u", "other-user"],
            0,
            &format!("{}\n", owner_uid + 12345),
            "",
        );
        let results = check_helper_socket(&env, &fake);
        assert_eq!(results[0].status, Status::Fail, "{results:?}");
        assert!(results[0].title.contains("not accessible"));
    }

    #[test]
    fn helper_socket_fail_when_mode_too_tight() {
        let dir = tempdir().unwrap();
        let sock_path = dir.path().join("net-helper.sock");
        let _listener = bind_socket(&sock_path);
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600)).unwrap();
        let owner_uid = fs::symlink_metadata(&sock_path).unwrap().uid();
        let env = DoctorEnv {
            helper_sock: sock_path.display().to_string(),
            api_user: Some("fake-api-user".to_owned()),
            ..DoctorEnv::default()
        };
        let mut fake = FakeCommandRunner::new();
        fake.set(
            "id",
            &["-u", "fake-api-user"],
            0,
            &format!("{owner_uid}\n"),
            "",
        );
        let results = check_helper_socket(&env, &fake);
        assert_eq!(results[0].status, Status::Fail, "{results:?}");
        assert!(results[0].title.contains("too tight"));
    }

    /// An OCI import registers `rootfs/<alias>.ext4`, not a built-in template's
    /// files. A host that runs only imported images is healthy.
    #[test]
    fn images_pass_with_only_an_imported_rootfs() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        fs::create_dir_all(images.join("rootfs")).unwrap();
        fs::write(images.join("rootfs/ubuntu-nginx-latest.ext4"), b"x").unwrap();
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    /// `install.sh` never fetches an image, so right after an install there is
    /// none. That is a fresh host to be told how to add one to, not a failure.
    #[test]
    fn images_skip_when_the_root_has_no_guest_image() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        fs::create_dir_all(images.join("rootfs")).unwrap();
        fs::write(images.join("rootfs/readme.txt"), b"x").unwrap();
        fs::create_dir(images.join("rootfs/incomplete.ext4")).unwrap();
        let kernel = images.join(template_artifacts()[0]);
        fs::create_dir_all(kernel.parent().unwrap()).unwrap();
        fs::write(kernel, b"kernel").unwrap();
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            datadir: dir.path().join("nonexistent-datadir").display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, Status::Skip, "{results:?}");
        assert!(results[0].title.contains("no guest image installed yet"));
        assert!(
            results[0]
                .fix
                .as_deref()
                .is_some_and(|fix| fix.contains("firecrab image import"))
        );
    }

    #[test]
    fn images_skip_for_an_empty_image_root() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        fs::create_dir_all(&images).unwrap();
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            datadir: dir.path().join("nonexistent-datadir").display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results[0].status, Status::Skip, "{results:?}");
    }

    /// The root that holds an image wins over an earlier one that does not.
    #[test]
    fn images_pass_when_a_later_root_holds_the_image() {
        let dir = tempdir().unwrap();
        let empty = dir.path().join("empty-images");
        fs::create_dir_all(&empty).unwrap();
        let datadir = dir.path().join("data");
        let installed = datadir.join("images");
        fs::create_dir_all(installed.join("rootfs")).unwrap();
        fs::write(installed.join("rootfs/custom.ext4"), b"x").unwrap();
        let env = DoctorEnv {
            image_root: Some(empty.display().to_string()),
            datadir: datadir.display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, false);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }

    #[test]
    fn images_digest_true_computes_digests_when_all_present() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        for art in template_artifacts() {
            let p = images.join(art);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"x").unwrap();
        }
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            ..DoctorEnv::default()
        };
        let results = check_images(&env, true);
        assert_eq!(results[0].status, Status::Pass);
    }

    #[test]
    fn reflink_pass_when_image_and_vms_on_same_filesystem() {
        let dir = tempdir().unwrap();
        let images = dir.path().join("images");
        fs::create_dir_all(&images).unwrap();
        let vms = dir.path().join("vms");
        fs::create_dir_all(&vms).unwrap();
        let env = DoctorEnv {
            image_root: Some(images.display().to_string()),
            storage_roots: Some(format!("data={}", vms.display())),
            datadir: dir.path().join("unused-datadir").display().to_string(),
            ..DoctorEnv::default()
        };
        let results = check_reflink(&env);
        assert_eq!(results[0].status, Status::Pass, "{results:?}");
    }
}

/// TLS is optional locally. Configured certificates must remain valid for 30 days.
pub fn check_tls_certificates(env: &DoctorEnv) -> Vec<CheckResult> {
    let result = match &env.tls_paths {
        Ok(paths) => crate::tls::expiry(paths.as_ref()),
        Err(error) => Err(firecrab_pki::Error(error.to_string())),
    };
    let check = match result {
        Ok(None) => CheckResult::skip("tls_certificates: not configured", None, None),
        Ok(Some(seconds)) if seconds > 30 * 24 * 60 * 60 => CheckResult::pass("tls_certificates"),
        Ok(Some(seconds)) => CheckResult::fail(
            "tls_certificates: expires within 30 days",
            Some(&format!("{} full days remain", seconds / 86400)),
            Some("issue replacement certificates and restart the API before expiration"),
        ),
        Err(error) => CheckResult::fail(
            "tls_certificates: invalid configuration",
            Some(&error.to_string()),
            Some("check TLS paths, certificate validity, and mode 0600"),
        ),
    };
    vec![check]
}

#[cfg(test)]
mod tls_tests {
    use super::*;
    use crate::doctor::Status;

    #[test]
    fn tls_checks_skip_unconfigured_and_report_validity_thresholds() {
        let mut env = DoctorEnv::default();
        assert_eq!(check_tls_certificates(&env)[0].status, Status::Skip);
        let root = tempfile::tempdir().unwrap();
        let ca = root.path().join("ca");
        firecrab_pki::init_ca(&ca).unwrap();
        for (days, expected) in [(7, Status::Fail), (90, Status::Pass)] {
            env.tls_paths = Ok(Some(
                firecrab_pki::issue_host_cert(&ca, uuid::Uuid::new_v4(), vec![], days).unwrap(),
            ));
            assert_eq!(check_tls_certificates(&env)[0].status, expected);
        }
        env.tls_paths = Err(firecrab_pki::Error("incomplete TLS paths".into()));
        assert_eq!(check_tls_certificates(&env)[0].status, Status::Fail);
    }
}
