//! Per-VM writable disk management: copies a verified template rootfs into a
//! generation-scoped file under `{vm}/disks/{generation}.ext4` on first
//! prepare, and grows it when capacity increases. Stop/start reuses the same
//! active generation file (`public-docs/guides/storage.md`).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
#[cfg(target_os = "linux")]
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use thiserror::Error;
use uuid::Uuid;

use crate::artifacts::VmArtifactPaths;

/// Default root directory for per-VM state (disk, config, console log).
const VMS_DIR: &str = "data/vms";

/// Failure modes for preparing or growing a VM's rootfs disk.
#[derive(Debug, Error)]
pub enum RootfsError {
    /// Couldn't create the VM's own directory.
    #[error("failed to create VM directory {path}: {source}")]
    CreateDirectory {
        /// The directory that couldn't be created.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't stat the rootfs file.
    #[error("failed to inspect rootfs at {path}: {source}")]
    Inspect {
        /// The rootfs path that couldn't be inspected.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't copy the template into the temporary file.
    #[error("failed to copy template rootfs into {path}: {source}")]
    Copy {
        /// The temporary file path the copy was writing to.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't rename the temporary file into its final location.
    #[error("failed to publish rootfs at {path}: {source}")]
    Publish {
        /// The final rootfs path that couldn't be published.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't `set_len` the rootfs file to the new target size.
    #[error("failed to extend rootfs file at {path}: {source}")]
    Extend {
        /// The rootfs path that couldn't be extended.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Couldn't spawn `e2fsck`/`resize2fs`.
    #[error("failed to run '{tool}' on rootfs at {path}: {source}")]
    ResizeTool {
        /// The rootfs path the tool was run against.
        path: PathBuf,
        /// Which tool failed to spawn (`e2fsck` or `resize2fs`).
        tool: &'static str,
        #[source]
        source: io::Error,
    },
    /// `e2fsck`/`resize2fs` ran but reported failure.
    #[error("'{tool}' reported a failure while resizing rootfs at {path}: {stderr}")]
    ResizeFailed {
        /// The rootfs path the tool was run against.
        path: PathBuf,
        /// Which tool failed (`e2fsck` or `resize2fs`).
        tool: &'static str,
        /// The tool's stderr output.
        stderr: String,
    },
    /// Couldn't spawn `e2fsck` to safely recover a guest filesystem before
    /// modifying it offline.
    #[error("failed to run e2fsck recovery on rootfs at {path}: {source}")]
    RecoveryTool {
        /// The rootfs path being recovered.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// `e2fsck` could not safely recover a guest filesystem. The disk is
    /// deliberately left untouched by specialization so the user's data can
    /// be recovered with an explicit manual repair.
    #[error("e2fsck could not safely recover rootfs at {path}: {detail}")]
    RecoveryFailed {
        /// The rootfs path that needs manual recovery.
        path: PathBuf,
        /// Combined diagnostic output from `e2fsck`.
        detail: String,
    },
    /// Couldn't store on the host whether the previous shutdown was clean.
    /// Recovery would erase the traces on the disk, so it must not run.
    #[error("failed to keep the shutdown evidence at {path}: {source}")]
    Evidence {
        /// The host file or directory that couldn't be written.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// `debugfs` didn't confirm writing a file into the guest's rootfs.
    #[error("failed to specialize guest rootfs at {path}: {detail}")]
    Specialize {
        /// The rootfs path being specialized.
        path: PathBuf,
        /// Human-readable detail (usually debugfs's own stderr).
        detail: String,
    },
}

/// The default per-VM state root (`data/vms`).
pub fn default_vms_dir() -> PathBuf {
    PathBuf::from(VMS_DIR)
}

/// Copies the verified template into `{paths.disks}/{generation}.ext4`
/// atomically (temp → rename). An existing generation file is reused so
/// stop/start keeps guest data; then grows to `target_bytes` when needed.
pub fn prepare_rootfs(
    paths: &VmArtifactPaths,
    generation: Uuid,
    template: &mut File,
    target_bytes: u64,
) -> Result<PathBuf, RootfsError> {
    paths
        .ensure_directories()
        .map_err(|error| RootfsError::CreateDirectory {
            path: paths.dir.clone(),
            source: io::Error::other(error.to_string()),
        })?;

    let rootfs = paths.rootfs(generation);
    let freshly_created = match fs::metadata(&rootfs) {
        Ok(_) => false,
        Err(source) if source.kind() == io::ErrorKind::NotFound => true,
        Err(source) => {
            return Err(RootfsError::Inspect {
                path: rootfs,
                source,
            });
        }
    };

    if freshly_created {
        let tmp = paths.rootfs_tmp(generation);
        // Drop any leftover temp from a prior crash before publishing.
        let _ = fs::remove_file(&tmp);
        if let Err(error) = publish(template, &tmp, &rootfs) {
            let _ = fs::remove_file(&tmp);
            let _ = fs::remove_file(&rootfs);
            return Err(error);
        }
    }

    if let Err(error) = grow(&rootfs, target_bytes) {
        // A fresh copy that fails to grow is safe to discard (a retry just
        // re-copies); an existing disk's prior contents must survive a
        // failed resize attempt, so it is left in place on that path.
        if freshly_created {
            let _ = fs::remove_file(&rootfs);
            let _ = fs::remove_file(paths.rootfs_tmp(generation));
        }
        return Err(error);
    }
    Ok(rootfs)
}

pub(crate) fn disk_length(rootfs: &Path) -> Result<u64, RootfsError> {
    match fs::metadata(rootfs) {
        Ok(metadata) => Ok(metadata.len()),
        Err(source) => Err(RootfsError::Inspect {
            path: rootfs.to_owned(),
            source,
        }),
    }
}

/// Extends the disk file to `target_bytes` (no-op if it's already at least
/// that size — ext4 shrink isn't supported here) and grows the filesystem
/// to fill it, via the host's `e2fsprogs` tools.
fn grow(rootfs: &Path, target_bytes: u64) -> Result<(), RootfsError> {
    let current = disk_length(rootfs)?;
    if target_bytes <= current {
        return Ok(());
    }

    let file = OpenOptions::new()
        .write(true)
        .open(rootfs)
        .map_err(|source| RootfsError::Extend {
            path: rootfs.to_owned(),
            source,
        })?;
    file.set_len(target_bytes)
        .map_err(|source| RootfsError::Extend {
            path: rootfs.to_owned(),
            source,
        })?;
    drop(file);

    let resized = run_resize_tool(rootfs, "e2fsck", &["-f", "-y"], |status| {
        // 0 = clean, 1 = errors corrected; anything higher is a real failure.
        status.code().is_some_and(|code| code <= 1)
    })
    .and_then(|()| run_resize_tool(rootfs, "resize2fs", &[], |status| status.success()));

    if resized.is_err() {
        // The filesystem inside wasn't actually grown, but the file's raw
        // length now is — restore it so a retry's no-op check above (which
        // only compares raw length) doesn't mistake this for an
        // already-grown disk and skip redoing e2fsck/resize2fs.
        if let Ok(file) = OpenOptions::new().write(true).open(rootfs) {
            let _ = file.set_len(current);
        }
    }
    resized
}

/// Runs `tool` against `rootfs` and maps its exit status through `accept`
/// (since a successful `e2fsck` run can still exit non-zero for "errors
/// corrected").
fn run_resize_tool(
    rootfs: &Path,
    tool: &'static str,
    args: &[&str],
    accept: impl Fn(&std::process::ExitStatus) -> bool,
) -> Result<(), RootfsError> {
    let output = Command::new(tool)
        .args(args)
        .arg(rootfs)
        .output()
        .map_err(|source| RootfsError::ResizeTool {
            path: rootfs.to_owned(),
            tool,
            source,
        })?;
    if accept(&output.status) {
        Ok(())
    } else {
        Err(RootfsError::ResizeFailed {
            path: rootfs.to_owned(),
            tool,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

pub(crate) mod cards;
pub(crate) const STATIC_CARDS: &str = include_str!("rootfs/static-cards.sh");

/// Paths this project always strips from a VM's own rootfs copy, best
/// effort — a distro that doesn't have a given path is a no-op, not a
/// failure. SSH host keys and the entropy seed would otherwise be
/// byte-identical across every VM cloned from the same template (a real
/// MITM risk for the host keys); any cached DHCP lease from the template
/// build is stale for this VM's own lease. Regenerating fresh versions on
/// first boot is the same thing cloud-init does for every AWS AMI clone.
const STRIP_PATHS: &[&str] = &[
    "/etc/ssh/ssh_host_rsa_key",
    "/etc/ssh/ssh_host_rsa_key.pub",
    "/etc/ssh/ssh_host_ecdsa_key",
    "/etc/ssh/ssh_host_ecdsa_key.pub",
    "/etc/ssh/ssh_host_ed25519_key",
    "/etc/ssh/ssh_host_ed25519_key.pub",
    "/var/lib/systemd/random-seed",
    "/var/lib/urandom/random-seed",
    "/var/lib/dhcp/dhclient.leases",
    "/var/lib/dhcpcd/dhcpcd-eth0.lease",
];

pub(crate) const FIRECRAB_MOTD: &str = include_str!("../../assets/firecrab-motd");
/// Interactive login hook for catalog guests (systemd/OpenRC getty).
/// `firecrab shell` sets `FIRECRAB_SANDBOX`, and a command runs in a login
/// shell that is not interactive; the welcome would end up in its output.
const FIRECRAB_WELCOME_PROFILE: &str = concat!(
    "# Firecrab console welcome. Printed after /etc/motd on interactive login.\n",
    "PATH=\"/usr/local/bin:/usr/local/sbin:$PATH\"\n",
    "export PATH\n",
    "case $- in\n",
    "  *i*)\n",
    "    if [ -z \"${FIRECRAB_SANDBOX:-}\" ]; then\n",
    "      [ -x /usr/bin/fastfetch ] && /usr/bin/fastfetch\n",
    "      [ -x /usr/bin/neofetch ] && [ ! -x /usr/bin/fastfetch ] && /usr/bin/neofetch\n",
    "    fi\n",
    "    ;;\n",
    "esac\n",
);

/// UTF-8 so Hangul/Kana/Han typed in the serial console are not stripped.
const FIRECRAB_LOCALE_PROFILE: &str = concat!(
    "# Firecrab: UTF-8 for multilingual console input.\n",
    "if [ -z \"${LANG:-}\" ] || [ \"$LANG\" = C ] || [ \"$LANG\" = POSIX ]; then\n",
    "  LANG=C.UTF-8\n",
    "fi\n",
    "export LANG\n",
    "export LC_ALL=\"$LANG\" LC_CTYPE=\"$LANG\"\n",
);
const FIRECRAB_LOCALE_CONF: &[u8] = b"LANG=C.UTF-8\nLC_ALL=C.UTF-8\n";

/// Per-VM guest specialization: writes this VM's deterministic hostname
/// (see `firecrab_helper_protocol::network::guest_hostname`) into
/// `/etc/hostname`, installs the Firecrab `/etc/motd`, then strips
/// [`STRIP_PATHS`] — all directly on the VM's own rootfs file via `debugfs -w`
/// (no mount, no root needed). Before those offline writes,
/// [`recover_before_specialization`] checks the disk and recovers the ext4
/// journal of an abruptly stopped guest.
///
/// After the OCI console rewrite, [`apply_vm_env`] rewrites a delimited
/// export block in `/etc/firecrab/services.d/app` when that path exists.
/// Idempotent: safe to call again against an already-specialized disk.
pub fn specialize_guest(
    rootfs: &Path,
    id: Uuid,
    env: &BTreeMap<String, String>,
) -> Result<(), RootfsError> {
    recover_before_specialization(rootfs)?;

    let hostname = firecrab_helper_protocol::network::guest_hostname(id);
    let written = write_into_image(
        rootfs,
        "/etc/hostname",
        format!("{hostname}\n").as_bytes(),
        GuestMode::Public,
    );
    warn_and_continue(rootfs, "/etc/hostname", written);
    let written = write_into_image(
        rootfs,
        "/etc/motd",
        FIRECRAB_MOTD.as_bytes(),
        GuestMode::Public,
    );
    warn_and_continue(rootfs, "/etc/motd", written);
    let _ = ensure_guest_dir(rootfs, "/etc/profile.d");
    let _ = ensure_guest_dir(rootfs, "/etc/default");
    let _ = write_into_image(
        rootfs,
        "/etc/profile.d/firecrab-welcome.sh",
        FIRECRAB_WELCOME_PROFILE.as_bytes(),
        GuestMode::Public,
    );
    let _ = write_into_image(
        rootfs,
        "/etc/profile.d/firecrab-locale.sh",
        FIRECRAB_LOCALE_PROFILE.as_bytes(),
        GuestMode::Public,
    );
    let _ = write_into_image(
        rootfs,
        "/etc/default/locale",
        FIRECRAB_LOCALE_CONF,
        GuestMode::Public,
    );
    let _ = write_into_image(
        rootfs,
        "/etc/locale.conf",
        FIRECRAB_LOCALE_CONF,
        GuestMode::Public,
    );
    // Already-imported OCI disks still have the old `respawn busybox sh`.
    // Rewrite the console wrapper on every start so MOTD/fastfetch appear
    // without requiring a re-import.
    patch_oci_console(rootfs);
    // Catalog templates bake a bare autologin getty into the image; hook the
    // session-ended marker (#303) in on every start instead of a repackage.
    patch_template_console(rootfs);
    patch_oci_dhcp_hook(rootfs);
    install_ipv6_sysctl(rootfs);
    install_guest_toolbox_commands(rootfs);
    remove_injected_systemctl(rootfs);
    apply_vm_env(rootfs, env)?;
    for path in STRIP_PATHS {
        remove_from_image(rootfs, path);
    }
    // Ubuntu templates historically enabled systemd-resolved's stub resolv.conf
    // without installing the package, so getent always failed while dig@gateway
    // worked. Rewrite the readiness script whenever the path already exists.
    patch_network_ready_script(rootfs)?;
    // Metrics Agent: guest OS CPU/mem samples for the dashboard (own module).
    warn_and_continue(rootfs, "metrics agent", crate::guest_agent::install(rootfs));
    Ok(())
}

/// For what a VM can start without. A user whose guest disk is full has to get
/// into the VM to delete files, so such a failure must not stop the start.
pub(crate) fn warn_and_continue(rootfs: &Path, what: &str, result: Result<(), RootfsError>) {
    if let Err(error) = result {
        tracing::warn!(
            path = %rootfs.display(),
            what,
            %error,
            "failed to update the guest disk, starting without the update"
        );
    }
}

/// Root-owned readiness input. A private resolver is tested with a DHCP-owned
/// local record; external resolution is deliberately unavailable there.
const PRIVATE_DNS_PROBE_PATH: &str = "/etc/firecrab/dns-probe";

/// Install the network's recorded DNS readiness target without changing image pins.
/// Called on the VM's owned disk on every native start, including retained disks.
pub fn apply_dns_posture(
    rootfs: &Path,
    id: Uuid,
    mode: firecrab_api_types::MicroNetworkDnsMode,
) -> Result<(), RootfsError> {
    remove_from_image(rootfs, PRIVATE_DNS_PROBE_PATH);
    if mode == firecrab_api_types::MicroNetworkDnsMode::LegacyForward {
        return Ok(());
    }
    ensure_guest_dir(rootfs, "/etc/firecrab")?;
    let hostname = firecrab_helper_protocol::network::guest_hostname(id);
    write_into_image(
        rootfs,
        PRIVATE_DNS_PROBE_PATH,
        format!("{hostname}.internal\n").as_bytes(),
        GuestMode::Public,
    )?;
    Ok(())
}

/// While this file exists, the guest's readiness check reports missing DNS as
/// `FIRECRAB_NETWORK_OFFLINE` and lets the boot go on.
pub(crate) const OFFLINE_OK_PATH: &str = "/etc/firecrab/offline-ok";

/// Allows or forbids this start to go on without working DNS. A permission from
/// an earlier start never stays. An error leaves the strict rule in place.
pub fn apply_offline_policy(rootfs: &Path, offline_ok: bool) -> Result<(), RootfsError> {
    remove_from_image(rootfs, OFFLINE_OK_PATH);
    if !offline_ok {
        return Ok(());
    }
    ensure_guest_dir(rootfs, "/etc/firecrab")?;
    write_into_image(rootfs, OFFLINE_OK_PATH, b"1\n", GuestMode::Public)
}

/// Tells a client which version of the files that every start rewrites (the
/// `/etc/hosts` line and the welcome profile) the API that last started this
/// VM knows. It does not prove that each of those writes succeeded.
const GUEST_FILES_PATH: &str = "/etc/firecrab/guest-files";
const GUEST_FILES_VERSION: &str = "1";

/// Written last on each start, so that it never takes the space the other
/// files need.
pub(crate) fn mark_guest_files(rootfs: &Path) {
    let written = ensure_guest_dir(rootfs, "/etc/firecrab").and_then(|()| {
        write_into_image(
            rootfs,
            GUEST_FILES_PATH,
            format!("{GUEST_FILES_VERSION}\n").as_bytes(),
            GuestMode::Public,
        )
    });
    warn_and_continue(rootfs, GUEST_FILES_PATH, written);
}

/// Guest path of the sysctl drop-in [`ipv6_sysctl_conf`] is written to.
const IPV6_SYSCTL_PATH: &str = "/etc/sysctl.d/99-firecrab-ipv6.conf";

/// The guest-side IPv6 settings a dual-stack MicroNetwork depends on.
///
/// The API computes and stores a VM's IPv6 address up front (EUI-64 of its
/// MAC under SLAAC) and the host firewall pins that exact address, the same
/// way it pins the IPv4 lease. So the guest must build the same one: modern
/// systemd defaults to `addr_gen_mode=2` (stable-privacy), and privacy
/// extensions would additionally source outbound traffic from a rotating
/// temporary address — either would be dropped by L2 anti-spoofing.
/// `accept_ra=2` keeps the router advertisement from the network's own
/// bridge accepted. Harmless on an IPv4-only VM, which never gets a prefix
/// to configure from in the first place.
fn ipv6_sysctl_conf() -> String {
    "# Managed by Firecrab. See public-docs/guides/networking.md.\n\
     net.ipv6.conf.default.addr_gen_mode = 0\n\
     net.ipv6.conf.eth0.addr_gen_mode = 0\n\
     net.ipv6.conf.default.use_tempaddr = 0\n\
     net.ipv6.conf.eth0.use_tempaddr = 0\n\
     net.ipv6.conf.eth0.accept_ra = 2\n"
        .to_owned()
}

/// Writes the drop-in above into the guest. Best-effort: an image without
/// `/etc/sysctl.d` simply keeps its own defaults. A failed write is
/// logged so an image that silently kept its own IPv6 defaults is visible.
fn install_ipv6_sysctl(rootfs: &Path) {
    let _ = ensure_guest_dir(rootfs, "/etc/sysctl.d");
    if let Err(error) = write_into_image(
        rootfs,
        IPV6_SYSCTL_PATH,
        ipv6_sysctl_conf().as_bytes(),
        GuestMode::Public,
    ) {
        tracing::warn!(
            path = %rootfs.display(),
            %error,
            "failed to install IPv6 sysctl drop-in"
        );
    }
}

/// Copies a host fastfetch into a glibc guest. Missing loader or a failed
/// `debugfs` write is ignored: the console still boots without a banner.
pub(crate) fn install_guest_fastfetch(rootfs: &Path, program: &Path) {
    if !crate::oci::fastfetch::GLIBC_LOADERS
        .iter()
        .any(|path| guest_path_exists(rootfs, path))
    {
        return;
    }
    let Ok(bytes) = fs::read(program) else {
        return;
    };
    let _ = write_into_image(
        rootfs,
        crate::oci::fastfetch::GUEST_PATH,
        &bytes,
        GuestMode::Executable,
    );
}

/// A package can bring its own `/sbin/init`, as `systemd-sysv` does, and then
/// nothing of Firecrab runs after the next start. Puts back the link that the
/// import chose when the entry leads to systemd or is gone. Any other init is a
/// person's own and stays, and so does the package's program.
fn restore_busybox_init(rootfs: &Path) -> Result<(), RootfsError> {
    use crate::oci::provision::GUEST_TOOLBOX;

    let failed = |detail: &str| RootfsError::Specialize {
        path: rootfs.to_owned(),
        detail: detail.to_owned(),
    };
    let (link, target) = resolve_init(rootfs).map_err(failed)?;
    if let Some(target) = target {
        match target.to_str() {
            Some(GUEST_TOOLBOX) => return Ok(()),
            Some("/lib/systemd/systemd" | "/usr/lib/systemd/systemd") => {}
            _ => {
                tracing::warn!("Leaving a custom /sbin/init unchanged on a BusyBox import");
                return Ok(());
            }
        }
    }
    let link = link.to_str().ok_or_else(|| failed("Invalid init path"))?;
    ensure_symlink(rootfs, link, GUEST_TOOLBOX)?;
    match resolve_init(rootfs).map_err(failed)?.1 {
        Some(target) if target == Path::new(GUEST_TOOLBOX) => Ok(()),
        _ => Err(failed("The new init link does not lead to BusyBox")),
    }
}

/// Returns the physical path of the init entry and the file it resolves to,
/// `None` when its folder has no such entry.
/// Interpret absolute and relative links in the image, never on the host.
fn resolve_init(rootfs: &Path) -> Result<(PathBuf, Option<PathBuf>), &'static str> {
    let mut pending = vec!["init".to_owned(), "sbin".to_owned()];
    let mut path = PathBuf::from("/");
    let mut entry = None;
    let mut hops = 0;
    while let Some(part) = pending.pop() {
        match part.as_str() {
            "" | "." => continue,
            ".." => {
                path.pop();
                continue;
            }
            _ => {}
        }
        // debugfs parses a command string. Do not interpolate guest syntax.
        if !part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
        {
            return Err("Unsupported component in the init path");
        }
        path.push(part);
        if pending.is_empty() && entry.is_none() {
            entry = Some(path.clone());
        }
        let output = run_debugfs(rootfs, &format!("stat {}", path.display()))
            .map_err(|_| "Cannot inspect the init path")?;
        let text = std::str::from_utf8(&output.stdout).map_err(|_| "Invalid init metadata")?;
        let Some(stat) = parse_guest_stat(text) else {
            // A link to a missing file is not a missing entry.
            if entry.as_ref() == Some(&path)
                && !guest_path_exists(rootfs, &path.display().to_string())
            {
                return Ok((path, None));
            }
            return Err("Cannot read the init path");
        };
        if stat.is_regular && pending.is_empty() {
            return Ok((entry.ok_or("Missing init entry")?, Some(path)));
        }
        if text.contains("Type: directory") {
            continue;
        }
        if !text.contains("Type: symlink") || stat.size > 4096 || hops >= 40 {
            return Err("Invalid or looping init link");
        }
        hops += 1;
        let target = if let Some(link) = text
            .lines()
            .find_map(|line| line.strip_prefix("Fast link dest: \"")?.strip_suffix('"'))
        {
            link.to_owned()
        } else {
            let output = run_debugfs(rootfs, &format!("cat {}", path.display()))
                .map_err(|_| "Cannot read a long init link")?;
            String::from_utf8(output.stdout).map_err(|_| "Invalid init link")?
        };
        if target.is_empty() || target.len() as u64 != stat.size {
            return Err("Incomplete init link");
        }
        path.pop();
        if target.starts_with('/') {
            path = PathBuf::from("/");
        }
        pending.extend(target.split('/').rev().map(str::to_owned));
    }
    Err("Init does not resolve to a regular file")
}

/// Rewrites the injected busybox console on an OCI-imported disk.
fn patch_oci_console(rootfs: &Path) {
    if guest_path_exists(rootfs, crate::oci::provision::INIT_SYSTEM_PATH) {
        let Ok(output) = run_debugfs(
            rootfs,
            &format!("cat {}", crate::oci::provision::INIT_SYSTEM_PATH),
        ) else {
            return;
        };
        if output.stdout != b"busybox\n" {
            refresh_native_serial_console(rootfs);
            // Native OCI images use this managed worker too. Refresh it on
            // the writable VM disk so pinned older images receive boot fixes.
            if guest_path_exists(rootfs, "/etc/firecrab/rc.boot") {
                let _ = write_into_image(
                    rootfs,
                    "/etc/firecrab/rc.boot",
                    crate::oci::provision::boot_script_for(false).as_bytes(),
                    GuestMode::Executable,
                );
            }
            return;
        }
    }
    // The toolbox, not `/etc/firecrab`, marks an OCI disk: every start's SSH
    // install creates `/etc/firecrab/services.d` on catalog templates too, and
    // the inittab below would point their init at a busybox they lack.
    if !is_oci_disk(rootfs) {
        return;
    }
    warn_and_continue(rootfs, "/sbin/init", restore_busybox_init(rootfs));
    let agetty = crate::oci::provision::first_present(
        crate::oci::provision::GUEST_AGETTY_CANDIDATES,
        |path| guest_path_exists(rootfs, path),
    );
    if let Some(shell) =
        crate::oci::provision::first_present(crate::oci::provision::GUEST_BASH_CANDIDATES, |path| {
            guest_path_exists(rootfs, path)
        })
    {
        set_image_root_shell(rootfs, shell);
    }
    let _ = write_into_image(
        rootfs,
        "/etc/inittab",
        crate::oci::provision::inittab(agetty).as_bytes(),
        GuestMode::Public,
    );
    let _ = write_into_image(
        rootfs,
        "/etc/firecrab/rc.boot",
        crate::oci::provision::boot_script().as_bytes(),
        GuestMode::Executable,
    );
    let _ = write_into_image(
        rootfs,
        "/etc/firecrab/rc.console",
        crate::oci::provision::console_script().as_bytes(),
        GuestMode::Executable,
    );
    if let Some(agetty) = agetty {
        let _ = write_into_image(
            rootfs,
            crate::oci::provision::GUEST_AGETTY_WRAPPER,
            crate::oci::provision::agetty_wrapper_script(agetty).as_bytes(),
            GuestMode::Executable,
        );
    }
}

/// Whether the disk came from an OCI import, which always installs the guest
/// toolbox its injected console runs on.
fn is_oci_disk(rootfs: &Path) -> bool {
    guest_path_exists(rootfs, crate::oci::provision::GUEST_TOOLBOX)
}

/// Guest path of the session-boundary helper a template's serial getty runs
/// before every start (#223, #303).
const TEMPLATE_CONSOLE_SESSION_PATH: &str = "/usr/local/sbin/firecrab-console-session";

/// Session-boundary helper for templates whose `ttyS0` is a plain respawned
/// `agetty --autologin` (the OCI consoles carry the same prelude inline).
/// Silent on the first getty start of a boot; after that, marks the ended
/// session for the host, then shows the banner to whoever attaches next.
/// With arguments it `exec`s them, so an inittab line can wrap the getty.
const TEMPLATE_CONSOLE_SESSION_SCRIPT: &str = concat!(
    r#"#!/bin/sh
# Firecrab serial-console session boundary (issues #223, #303).
# /run is tmpfs, so the flag only exists once a login session on this boot
# has ended and the getty is starting again.
if [ -f /run/firecrab-console-active ]; then
  printf '"#,
    crate::console_session::session_ended_marker_printf!(),
    r#"\n=== session ended — starting a new one ===\n\n' >/dev/ttyS0 2>/dev/null
fi
touch /run/firecrab-console-active 2>/dev/null
[ "$#" -eq 0 ] || exec "$@"
"#
);

/// systemd drop-in directory the ubuntu and rocky templates configure their
/// root autologin in.
const SERIAL_GETTY_DROPIN_DIR: &str = "/etc/systemd/system/serial-getty@ttyS0.service.d";

/// Drop-in that runs [`TEMPLATE_CONSOLE_SESSION_SCRIPT`] before every
/// `serial-getty@ttyS0` (re)start.
const SERIAL_GETTY_SESSION_DROPIN: &str = concat!(
    "# Firecrab serial-console session boundary (issues #223, #303).\n",
    "[Service]\n",
    "ExecStartPre=-/bin/sh /usr/local/sbin/firecrab-console-session\n",
);

/// Hooks the session-boundary helper into a catalog template's serial getty:
/// the busybox inittab line on alpine, the `serial-getty@ttyS0` drop-in on
/// systemd templates. OCI disks carry their own console.
fn patch_template_console(rootfs: &Path) {
    if is_oci_disk(rootfs) {
        return;
    }
    let wrapped_inittab = run_debugfs(rootfs, "cat /etc/inittab")
        .ok()
        .and_then(|output| wrap_inittab_serial_console(&String::from_utf8_lossy(&output.stdout)));
    let systemd_getty = guest_path_exists(rootfs, SERIAL_GETTY_DROPIN_DIR);
    let already_wrapped = guest_path_exists(rootfs, TEMPLATE_CONSOLE_SESSION_PATH);
    if wrapped_inittab.is_none() && !systemd_getty && !already_wrapped {
        return;
    }

    for dir in ["/usr", "/usr/local", "/usr/local/sbin"] {
        let _ = ensure_guest_dir(rootfs, dir);
    }
    if write_into_image(
        rootfs,
        TEMPLATE_CONSOLE_SESSION_PATH,
        TEMPLATE_CONSOLE_SESSION_SCRIPT.as_bytes(),
        GuestMode::Executable,
    )
    .is_err()
    {
        return;
    }
    if let Some(inittab) = wrapped_inittab {
        let _ = rewrite_in_image(
            rootfs,
            "/etc/inittab",
            inittab.as_bytes(),
            GuestMode::Public,
        );
    }
    if systemd_getty {
        let _ = write_into_image(
            rootfs,
            &format!("{SERIAL_GETTY_DROPIN_DIR}/firecrab-session.conf"),
            SERIAL_GETTY_SESSION_DROPIN.as_bytes(),
            GuestMode::Public,
        );
    }
}

/// Routes every active `ttyS0::respawn:` inittab entry through
/// [`TEMPLATE_CONSOLE_SESSION_PATH`]. `None` when nothing needs wrapping.
fn wrap_inittab_serial_console(inittab: &str) -> Option<String> {
    let wrapper = format!("/bin/sh {TEMPLATE_CONSOLE_SESSION_PATH} ");
    let mut changed = false;
    let lines: Vec<String> = inittab
        .split_inclusive('\n')
        .map(|line| match line.strip_prefix("ttyS0::respawn:") {
            Some(command) if !command.starts_with(&wrapper) => {
                changed = true;
                format!("ttyS0::respawn:{wrapper}{command}")
            }
            _ => line.to_owned(),
        })
        .collect();
    changed.then(|| lines.concat())
}

/// Rewrites the `rc.serial` console a systemd or OpenRC OCI disk got at import,
/// so existing disks pick up console changes such as the session-ended marker
/// (#303) without a re-import.
fn refresh_native_serial_console(rootfs: &Path) {
    let path = crate::oci::provision::GUEST_SERIAL_SCRIPT;
    if !guest_path_exists(rootfs, path) {
        return;
    }
    let script = crate::oci::provision::serial_console_script();
    let _ = write_into_image(rootfs, path, script.as_bytes(), GuestMode::Executable);
}

/// Installs the scripts for an orderly stop. A disk without the toolbox runs
/// them with its own shell and tools.
///
/// The worker goes first, and the entry never stays without it: the host would
/// wait for a stop that cannot begin. A guest without the entry gets a `sync`
/// before it is stopped.
///
/// Call it after every write that a start requires: on a nearly full disk the
/// scripts would take the last blocks.
pub(crate) fn install_guest_shutdown(rootfs: &Path) {
    use crate::oci::provision::{
        GUEST_SHUTDOWN_ENTRY, GUEST_SHUTDOWN_WORKER, SHUTDOWN_ENTRY, SHUTDOWN_WORKER,
    };
    let toolbox = is_oci_disk(rootfs);
    let install = |path: &str, script: &str| {
        let script = if toolbox {
            script.to_owned()
        } else {
            script.replacen("#!/etc/firecrab/busybox sh\n", "#!/bin/sh\n", 1)
        };
        write_into_image(rootfs, path, script.as_bytes(), GuestMode::Executable)
    };
    let installed = ensure_guest_dir(rootfs, "/etc/firecrab")
        .and_then(|()| install(GUEST_SHUTDOWN_WORKER, SHUTDOWN_WORKER))
        .and_then(|()| install(GUEST_SHUTDOWN_ENTRY, SHUTDOWN_ENTRY));
    if installed.is_err() && !guest_path_exists(rootfs, GUEST_SHUTDOWN_WORKER) {
        remove_from_image(rootfs, GUEST_SHUTDOWN_ENTRY);
    }
    warn_and_continue(rootfs, "shutdown scripts", installed);
}

/// Refresh the managed DHCP hook on existing OCI disks too, including those
/// whose native init runs rc.boot. Ordinary templates have no injected hook.
fn patch_oci_dhcp_hook(rootfs: &Path) {
    let path = crate::oci::provision::GUEST_DHCP_SCRIPT;
    if guest_path_exists(rootfs, path) {
        let _ = write_into_image(
            rootfs,
            path,
            crate::oci::provision::dhcp_script().as_bytes(),
            GuestMode::Executable,
        );
    }
}

/// Puts missing `ping`/`wget`/`vi` on PATH for an already-imported OCI disk.
fn install_guest_toolbox_commands(rootfs: &Path) {
    if !guest_path_exists(rootfs, crate::oci::provision::GUEST_TOOLBOX) {
        return;
    }
    let usr_bin = guest_path_exists(rootfs, "/usr/bin");
    if !usr_bin {
        let _ = ensure_guest_dir(rootfs, "/bin");
    }
    let exists = |path: &str| guest_path_exists(rootfs, path);
    for applet in crate::oci::provision::PATH_APPLETS {
        if crate::oci::provision::applet_on_path(exists, applet) {
            continue;
        }
        let dest = crate::oci::provision::applet_link_path(usr_bin, applet);
        let _ = run_debugfs(
            rootfs,
            &format!("symlink {dest} {}", crate::oci::provision::GUEST_TOOLBOX),
        );
    }
}

/// Drops the Firecrab `systemctl` shim from disks that already have it.
/// Leaves a real systemd binary alone.
fn remove_injected_systemctl(rootfs: &Path) {
    remove_from_image(rootfs, "/usr/local/bin/systemctl");
    for path in ["/bin/systemctl", "/usr/bin/systemctl"] {
        if guest_file_contains(rootfs, path, "Firecrab systemctl") {
            remove_from_image(rootfs, path);
        }
    }
}

fn guest_file_contains(rootfs: &Path, guest_path: &str, needle: &str) -> bool {
    if !guest_path_exists(rootfs, guest_path) {
        return false;
    }
    let staging = rootfs.with_extension("systemctl.tmp");
    let found = dump_from_image(rootfs, guest_path, &staging)
        .ok()
        .and_then(|_| fs::read_to_string(&staging).ok())
        .is_some_and(|text| text.contains(needle));
    let _ = fs::remove_file(&staging);
    found
}

const GUEST_VM_SERVICE: &str = "/etc/firecrab/services.d/app";

/// Keep generated credentials out of public VM records. Root starts the app before
/// its image's privilege drop, so the sourced file can remain owner-readable only.
pub(crate) fn apply_private_service_inputs(
    rootfs: &Path,
    public: &BTreeMap<String, String>,
    private: &BTreeMap<String, String>,
    files: &BTreeMap<String, String>,
) -> Result<(), RootfsError> {
    if private.is_empty() || !guest_path_exists(rootfs, GUEST_VM_SERVICE) {
        return Ok(());
    }
    let mut merged = public.clone();
    merged.extend(private.clone());
    apply_vm_env(rootfs, &merged)?;
    protect_vm_credentials(rootfs)?;
    for (path, value) in files {
        let is_broker_key = path == "/etc/firecrab/rabbitmq.key";
        // CA certificates are public trust anchors. Non-root drivers read them.
        let mode = if is_broker_key {
            GuestMode::Private
        } else {
            GuestMode::Public
        };
        write_into_image(rootfs, path, value.as_bytes(), mode)?;
        if is_broker_key {
            // The official image drops to its rabbitmq account. Only that UID
            // may read its TLS private key; certificates remain public.
            let staging = rootfs.with_extension("rabbitmq-passwd.tmp");
            dump_from_image(rootfs, "/etc/passwd", &staging)?;
            let passwd = fs::read_to_string(&staging).unwrap_or_default();
            let _ = fs::remove_file(&staging);
            let owner = passwd
                .lines()
                .filter_map(|line| {
                    let fields = line.split(':').collect::<Vec<_>>();
                    (fields.len() >= 4 && fields[0] == "rabbitmq")
                        .then(|| (fields[2].parse::<u32>().ok(), fields[3].parse::<u32>().ok()))
                })
                .find_map(|(uid, gid)| uid.zip(gid))
                .ok_or_else(|| RootfsError::Specialize {
                    path: rootfs.to_owned(),
                    detail: "RabbitMQ image has no broker account".into(),
                })?;
            set_guest_file_mode(rootfs, path, "0100400");
            run_debugfs(rootfs, &format!("set_inode_field {path} uid {}", owner.0))?;
            run_debugfs(rootfs, &format!("set_inode_field {path} gid {}", owner.1))?;
        }
    }
    Ok(())
}

/// Fail closed before booting a guest containing connection credentials.
pub(crate) fn protect_vm_credentials(rootfs: &Path) -> Result<(), RootfsError> {
    let path = crate::oci::service::GUEST_VM_ENV_FILE;
    for field in ["mode 0100600", "uid 0", "gid 0"] {
        run_debugfs(rootfs, &format!("set_inode_field {path} {field}"))?;
    }
    let output = run_debugfs(rootfs, &format!("stat {path}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<_> = text.split_ascii_whitespace().collect();
    if parts.windows(2).any(|w| w == ["Mode:", "0600"])
        && parts.windows(2).any(|w| w == ["User:", "0"])
        && parts.windows(2).any(|w| w == ["Group:", "0"])
    {
        return Ok(());
    }
    Err(RootfsError::Specialize {
        path: rootfs.to_owned(),
        detail: "could not verify private guest credential file permissions".into(),
    })
}

/// Rewrites the delimited Firecrab env block in `services.d/app`.
///
/// Missing path is a silent no-op. Image `export` lines stay; VM keys win
/// because they are appended after those lines and before `exec`.
fn apply_vm_env(rootfs: &Path, env: &BTreeMap<String, String>) -> Result<(), RootfsError> {
    if !guest_path_exists(rootfs, GUEST_VM_SERVICE) {
        return Ok(());
    }
    let file = crate::oci::service::render_vm_env_file(env);
    write_into_image(
        rootfs,
        crate::oci::service::GUEST_VM_ENV_FILE,
        file.as_bytes(),
        GuestMode::Private,
    )?;
    let guest_env = crate::oci::service::GUEST_VM_ENV_FILE;
    run_debugfs(rootfs, &format!("set_inode_field {guest_env} mode 0100600"))?;
    let mode = run_debugfs(rootfs, &format!("stat {guest_env}"))?;
    if !String::from_utf8_lossy(&mode.stdout).contains("Mode:  0600") {
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: "could not restrict guest environment permissions".into(),
        });
    }
    let staging = rootfs.with_extension("vm-env.tmp");
    let _ = fs::remove_file(&staging);
    let rewritten = (|| {
        dump_from_image(rootfs, GUEST_VM_SERVICE, &staging)?;
        let script = fs::read_to_string(&staging).map_err(|source| RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!("failed to read {GUEST_VM_SERVICE}: {source}"),
        })?;
        Ok(crate::oci::service::rewrite_vm_env_block(&script, env))
    })();
    let _ = fs::remove_file(&staging);
    rewrite_in_image(
        rootfs,
        GUEST_VM_SERVICE,
        rewritten?.as_bytes(),
        GuestMode::Executable,
    )?;
    Ok(())
}

/// Points root's login shell at `shell`. Only a complete `/etc/passwd` is
/// rewritten: starting from a partial or missing one would drop the guest's
/// users, and a symlink there means the image keeps the list somewhere else.
fn set_image_root_shell(rootfs: &Path, shell: &str) {
    let Ok(OldFile::Saved(passwd)) = read_guest_file(rootfs, "/etc/passwd") else {
        return;
    };
    let Ok(current) = String::from_utf8(passwd.content) else {
        return;
    };
    let _ = rewrite_in_image(
        rootfs,
        "/etc/passwd",
        crate::oci::provision::rewrite_root_shell(&current, shell).as_bytes(),
        GuestMode::Public,
    );
}

/// Guest path for the Ubuntu/Rocky network readiness oneshot.
const NETWORK_READY_SCRIPT_PATH: &str = "/usr/local/sbin/firecrab-network-ready.sh";
/// Alpine OpenRC network readiness service (template-provided).
const NETWORK_READY_OPENRC_PATH: &str = "/etc/init.d/firecrab-network-ready";

/// Hardened readiness probe body (IPv4 + DNS). Metrics Agent kick is
/// prepended from [`crate::guest_agent`] so agent paths stay single-sourced.
///
/// Unlike the check of an OCI guest, this one and the OpenRC one report
/// `OFFLINE` without looking for a listener on port 22: the release templates
/// (Ubuntu, Rocky, Alpine) ship an enabled sshd, and every start installs its
/// keys and settings ([`crate::guest_ssh::install_on_guest`]).
const NETWORK_READY_PROBE: &str = r#"
ipv4=""
for _ in $(seq 1 15); do
  ipv4=$(ip -4 -o addr show dev eth0 scope global 2>/dev/null | \
    awk '$2 != "lo" { split($4, a, "/"); print a[1]; exit }')
  [ -n "$ipv4" ] && break
  sleep 1
done

if [ -z "$ipv4" ]; then
  echo "FIRECRAB_NETWORK_FAILED no-ipv4-address"
  exit 0
fi

gw=$(ip -4 route show default 2>/dev/null | awk '{print $3; exit}')

# Some images symlink resolv.conf to systemd-resolved's stub without shipping
# the package — /run/systemd/resolve/stub-resolv.conf never appears.
if [ -n "$gw" ] && [ ! -e /run/systemd/resolve/stub-resolv.conf ]; then
  if [ -L /etc/resolv.conf ] || [ ! -s /etc/resolv.conf ]; then
    rm -f /etc/resolv.conf
    printf 'nameserver %s\n' "$gw" > /etc/resolv.conf
  fi
fi

dns_probe=example.com
private_dns=0
if [ -r /etc/firecrab/dns-probe ]; then
  dns_probe=$(cat /etc/firecrab/dns-probe)
  private_dns=1
fi

attempts=15
limit=""
if [ -f /etc/firecrab/offline-ok ]; then
  attempts=3
  limit="timeout 2"
fi

dns_ok() {
  if [ "$private_dns" -eq 1 ]; then
    [ -n "$gw" ] || return 1
    if command -v nslookup >/dev/null 2>&1; then
      nslookup "$dns_probe" "$gw" >/dev/null 2>&1 && return 0
    fi
  else
    $limit getent hosts "$dns_probe" >/dev/null 2>&1 && return 0
  fi
  # An offline start has to be short, and dig asks the same resolver again.
  if [ -z "$limit" ] && [ -n "$gw" ] && command -v dig >/dev/null 2>&1; then
    ans=$(dig +short +time=2 +tries=1 @"$gw" "$dns_probe" A 2>/dev/null || true)
    [ -n "$ans" ] && return 0
  fi
  return 1
}

for attempt in $(seq 1 "$attempts"); do
  if dns_ok; then
    echo "FIRECRAB_NETWORK_READY $ipv4"
    exit 0
  fi
  [ -n "$limit" ] && [ "$attempt" -eq "$attempts" ] || sleep 1
done
if [ -n "$limit" ]; then
  echo "FIRECRAB_NETWORK_OFFLINE $ipv4 dns-unreachable"
else
  echo "FIRECRAB_NETWORK_FAILED dns-unreachable"
fi
"#;

/// Alpine OpenRC network-ready probe body (kick injected separately).
const NETWORK_READY_OPENRC_PROBE: &str = r#"
	ipv4=""
	for _ in $(seq 1 10); do
		ipv4=$(ip -4 -o addr show eth0 2>/dev/null | awk '{print $4}' | cut -d/ -f1)
		[ -n "$ipv4" ] && break
		sleep 1
	done
	dns_probe=example.com
	if [ -r /etc/firecrab/dns-probe ]; then
		dns_probe=$(cat /etc/firecrab/dns-probe)
	fi
	attempts=1
	limit=""
	if [ -f /etc/firecrab/offline-ok ]; then
		attempts=3
		limit="timeout 2"
	fi
	dns_ok=0
	while [ -n "$ipv4" ] && [ "$attempts" -gt 0 ]; do
		if { [ -r /etc/firecrab/dns-probe ] && nslookup "$dns_probe" >/dev/null 2>&1; } || { [ ! -r /etc/firecrab/dns-probe ] && $limit getent hosts "$dns_probe" >/dev/null 2>&1; }; then
			dns_ok=1
			break
		fi
		attempts=$((attempts - 1))
		[ "$attempts" -eq 0 ] || sleep 1
	done
	if [ -z "$ipv4" ]; then
		echo "FIRECRAB_NETWORK_FAILED no-ipv4-address" >/dev/console
	elif [ "$dns_ok" -eq 1 ]; then
		echo "FIRECRAB_NETWORK_READY $ipv4" >/dev/console
	elif [ -n "$limit" ]; then
		echo "FIRECRAB_NETWORK_OFFLINE $ipv4 dns-unreachable" >/dev/console
	else
		echo "FIRECRAB_NETWORK_FAILED dns-unreachable" >/dev/console
	fi
"#;

fn network_ready_script() -> String {
    format!(
        "#!/bin/sh\nset -eu\n\n{}{}{}",
        crate::guest_agent::network_ready_kick_systemd(),
        STATIC_CARDS,
        NETWORK_READY_PROBE
    )
}

fn network_ready_openrc() -> String {
    format!(
        r#"#!/sbin/openrc-run
description="Firecrab network readiness sentinel"

depend() {{
	need net
	after dhcpcd
}}

start() {{
{}{}{}}}
"#,
        crate::guest_agent::network_ready_kick_openrc(),
        STATIC_CARDS,
        NETWORK_READY_OPENRC_PROBE
    )
}

/// Systemd unit for the readiness oneshot, installed by
/// [`install_network_ready_fallback`] on an image that never baked one in.
/// Content matches `install_network_ready_sentinel` in
/// `scripts/firecracker-menual/install-ubuntu-roofs.sh` so an image ends up
/// wired the same regardless of which path installed it.
const NETWORK_READY_UNIT_PATH: &str = "/etc/systemd/system/firecrab-network-ready.service";
/// `multi-user.target.wants` symlink that actually enables
/// [`NETWORK_READY_UNIT_PATH`] — systemd ignores a unit file that isn't also
/// linked here.
const NETWORK_READY_UNIT_WANTS_PATH: &str =
    "/etc/systemd/system/multi-user.target.wants/firecrab-network-ready.service";
/// Content for [`NETWORK_READY_UNIT_PATH`].
const NETWORK_READY_UNIT: &str = r#"[Unit]
Description=Firecrab network readiness sentinel
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
StandardOutput=tty
TTYPath=/dev/console
ExecStart=/usr/local/sbin/firecrab-network-ready.sh

[Install]
WantedBy=multi-user.target
"#;
/// OpenRC default-runlevel symlink [`install_network_ready_fallback`] creates
/// to actually enable [`NETWORK_READY_OPENRC_PATH`] — writing the script
/// alone does not start it at boot.
const NETWORK_READY_OPENRC_RUNLEVEL_PATH: &str = "/etc/runlevels/default/firecrab-network-ready";

/// Replaces the guest readiness script when the template already has one,
/// otherwise installs one from scratch (issue #220: an image built outside
/// `install-*-rootfs.sh`, such as `nginx-1.27`, can reach the host with
/// neither path present — the guest then never attempts DHCP or prints a
/// sentinel, and the host silently burns the full `network_ready_timeout`
/// before marking the VM `error`).
/// Ubuntu/Rocky: systemd oneshot script. Alpine: OpenRC init script.
fn patch_network_ready_script(rootfs: &Path) -> Result<(), RootfsError> {
    // New OCI imports already own DHCP/readiness through their chosen init.
    if guest_path_exists(rootfs, crate::oci::provision::INIT_SYSTEM_PATH) {
        return Ok(());
    }
    let has_systemd_script = guest_path_exists(rootfs, NETWORK_READY_SCRIPT_PATH);
    if has_systemd_script {
        refresh_network_ready(rootfs, NETWORK_READY_SCRIPT_PATH, &network_ready_script())?;
        ensure_network_ready_unit_enabled(rootfs)?;
    }
    let has_openrc_script = guest_path_exists(rootfs, NETWORK_READY_OPENRC_PATH);
    if has_openrc_script {
        refresh_network_ready(rootfs, NETWORK_READY_OPENRC_PATH, &network_ready_openrc())?;
        ensure_network_ready_openrc_enabled(rootfs)?;
    }
    if !has_systemd_script && !has_openrc_script {
        install_network_ready_fallback(rootfs)?;
    }
    Ok(())
}

/// Replaces a readiness script. An older one does its job too, so a failure
/// only counts when no script is left at `path`.
fn refresh_network_ready(rootfs: &Path, path: &str, script: &str) -> Result<(), RootfsError> {
    let written = write_into_image(rootfs, path, script.as_bytes(), GuestMode::Executable);
    if written.is_err() && !guest_path_exists(rootfs, path) {
        return written;
    }
    warn_and_continue(rootfs, path, written);
    Ok(())
}

/// Repairs a disk whose readiness script survived on disk (e.g. from an
/// earlier, partial provisioning pass) while its systemd unit and
/// `multi-user.target.wants` symlink never landed — issue #224, found on two
/// live `debian-latest` VMs where the guest never attempted DHCP because
/// systemd had nothing telling it to run the script at all. A no-op once the
/// unit is already there, so an image with its own pre-baked, correctly
/// enabled unit is left untouched.
fn ensure_network_ready_unit_enabled(rootfs: &Path) -> Result<(), RootfsError> {
    if !guest_path_exists(rootfs, "/etc/systemd/system") {
        return Ok(());
    }
    if !guest_path_exists(rootfs, NETWORK_READY_UNIT_PATH) {
        write_into_image(
            rootfs,
            NETWORK_READY_UNIT_PATH,
            NETWORK_READY_UNIT.as_bytes(),
            GuestMode::Public,
        )?;
    }
    if guest_path_exists(rootfs, "/etc/systemd/system/multi-user.target.wants")
        && !guest_path_exists(rootfs, NETWORK_READY_UNIT_WANTS_PATH)
    {
        ensure_symlink(
            rootfs,
            NETWORK_READY_UNIT_WANTS_PATH,
            NETWORK_READY_UNIT_PATH,
        )?;
    }
    Ok(())
}

/// OpenRC counterpart of [`ensure_network_ready_unit_enabled`].
fn ensure_network_ready_openrc_enabled(rootfs: &Path) -> Result<(), RootfsError> {
    if guest_path_exists(rootfs, "/etc/runlevels/default")
        && !guest_path_exists(rootfs, NETWORK_READY_OPENRC_RUNLEVEL_PATH)
    {
        ensure_symlink(
            rootfs,
            NETWORK_READY_OPENRC_RUNLEVEL_PATH,
            NETWORK_READY_OPENRC_PATH,
        )?;
    }
    Ok(())
}

/// Installs the readiness oneshot on an image that shipped with neither the
/// systemd script nor the OpenRC one — mirrors
/// [`crate::guest_agent::install`]'s systemd-or-OpenRC branching and its
/// "nothing we can write into offline" no-op when `/usr/local` itself is
/// missing.
fn install_network_ready_fallback(rootfs: &Path) -> Result<(), RootfsError> {
    if !ensure_bin_dir(rootfs)? {
        return Ok(());
    }
    write_into_image(
        rootfs,
        NETWORK_READY_SCRIPT_PATH,
        network_ready_script().as_bytes(),
        GuestMode::Executable,
    )?;

    if guest_path_exists(rootfs, "/etc/systemd/system") {
        write_into_image(
            rootfs,
            NETWORK_READY_UNIT_PATH,
            NETWORK_READY_UNIT.as_bytes(),
            GuestMode::Public,
        )?;
        // systemd only honors *symlinks* under multi-user.target.wants.
        if guest_path_exists(rootfs, "/etc/systemd/system/multi-user.target.wants") {
            ensure_symlink(
                rootfs,
                NETWORK_READY_UNIT_WANTS_PATH,
                NETWORK_READY_UNIT_PATH,
            )?;
        }
    }
    if guest_path_exists(rootfs, "/etc/init.d") {
        write_into_image(
            rootfs,
            NETWORK_READY_OPENRC_PATH,
            network_ready_openrc().as_bytes(),
            GuestMode::Executable,
        )?;
        if guest_path_exists(rootfs, "/etc/runlevels/default") {
            ensure_symlink(
                rootfs,
                NETWORK_READY_OPENRC_RUNLEVEL_PATH,
                NETWORK_READY_OPENRC_PATH,
            )?;
        }
    }
    Ok(())
}

/// Ensures `/usr/local/sbin` exists so the readiness script can be
/// installed. Alpine templates ship `/usr/local` without `sbin`.
fn ensure_bin_dir(rootfs: &Path) -> Result<bool, RootfsError> {
    if guest_path_exists(rootfs, "/usr/local/sbin") {
        return Ok(true);
    }
    if !guest_path_exists(rootfs, "/usr/local") {
        return Ok(false);
    }
    ensure_guest_dir(rootfs, "/usr/local/sbin")?;
    Ok(true)
}

/// Creates `link` → `target` inside the image and verifies the link exists.
/// debugfs may exit 0 even when the command failed, so we check positively.
fn ensure_symlink(rootfs: &Path, link: &str, target: &str) -> Result<(), RootfsError> {
    remove_from_image(rootfs, link);
    let _ = run_debugfs(rootfs, &format!("symlink {link} {target}"));
    if !guest_path_exists(rootfs, link) {
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!("debugfs failed to create symlink {link} → {target}"),
        });
    }
    Ok(())
}

/// Best-effort `chmod` inside the image. debugfs does not fail the host
/// process when the field write is refused, so callers treat this as soft.
pub(crate) fn set_guest_file_mode(rootfs: &Path, guest_path: &str, mode: &str) {
    let _ = run_debugfs(rootfs, &format!("set_inode_field {guest_path} mode {mode}"));
}

pub(crate) fn guest_path_exists(rootfs: &Path, guest_path: &str) -> bool {
    match run_debugfs(rootfs, &format!("stat {guest_path}")) {
        Ok(output) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            !text.contains("File not found") && !text.to_ascii_lowercase().contains("doesn't exist")
        }
        Err(_) => false,
    }
}

/// Checks a disk before a start writes to it with `debugfs -w`, and recovers
/// its ext4 journal. `-p` deliberately limits e2fsck to its automatic safe
/// repairs; unlike `-y`, it does not make a destructive or ambiguous repair
/// decision on behalf of the VM owner. `-f -p`, the same repairs after a check
/// of the whole disk, runs only when debugfs cannot read the disk or a path on
/// it.
///
/// Returns whether e2fsck had to repair something. A replayed journal alone does
/// not count: e2fsck reports it like a clean disk.
pub(crate) fn recover_before_specialization(rootfs: &Path) -> Result<bool, RootfsError> {
    let preen = check_file_system(rootfs, &["-p"]);
    check_and_look(rootfs, preen, look_for_signs)?.repaired()
}

/// [`recover_before_specialization`] for the first step of a start, which also
/// decides, once, whether an older version of Firecrab damaged the disk.
///
/// `writes_were_cut_off` says that an earlier start did not finish its writes
/// and that no guest has run since. `another_version_ran` reads whether an older
/// version started the disk since this one did.
pub(crate) fn recover_before_start(
    rootfs: &Path,
    writes_were_cut_off: bool,
    another_version_ran: impl Fn(&Lookup) -> Result<bool, RootfsError>,
) -> Result<bool, RootfsError> {
    let preen = if writes_were_cut_off {
        Ok(check_whole_disk(rootfs)?)
    } else {
        check_file_system(rootfs, &["-p"])
    };
    let checked = check_and_look(rootfs, preen, |look_up| {
        look_for_damage(look_up, &another_version_ran)
    })?;
    if let Some(folders) = &checked.seen {
        let corrected = repair_damage_of_older_version(rootfs, folders)?;
        // A disk that `-p` refused is whole now, but it needed a repair.
        return Ok(corrected || checked.repaired().unwrap_or(true));
    }
    checked.repaired()
}

/// Finds the damage that `-p` does not, because it does not look into a disk
/// that says "clean". `-y` repairs what `-f -p` refuses, so this is only for two
/// disks: one with writes of a start that did not finish, where no guest has run
/// since, and one that [`grow`] would repair with `-y` anyway.
///
/// The mark `writing` must stand before: `-f -p` marks a disk that it refuses as
/// damaged, and `-p` then refuses it too. Should this start end here, only a
/// check of the whole disk helps the next one.
///
/// Returns whether something was corrected. The damage can be older than this
/// start and the one before: `-f -p` can then remove names of a person's files,
/// and `-y` can move the files to `lost+found`.
pub(crate) fn check_whole_disk(rootfs: &Path) -> Result<bool, RootfsError> {
    match check_file_system(rootfs, &["-f", "-p"]) {
        Err(RootfsError::RecoveryFailed { .. }) => {}
        result => return result,
    }
    // `-y` keeps whichever of two names of a folder it reads first. Should an
    // older version have run since, Firecrab's names go before. `-n`: a disk
    // that `-f -p` refuses can have wrong checksums, which stop debugfs.
    //
    // A path that cannot be looked up even so does not stop the repair. One of
    // its folders is damaged, and `-y` empties a block that it cannot read, so
    // a name in that block does not survive to take a person's folder. A name in
    // a block behind it can: at worst that folder ends there, with its files.
    let shows = |path: &str, wanted: Entry| match look_up_with(rootfs, &["-n"], path) {
        Ok(entry) => Ok(entry == wanted),
        Err(error @ RootfsError::RecoveryFailed { .. }) => {
            tracing::warn!(
                path = %rootfs.display(),
                %error,
                "cannot look up a name of Firecrab before the repair"
            );
            Ok(false)
        }
        Err(error) => Err(error),
    };
    if shows("/usr/local/sbin", Entry::Link)? {
        let mut folders = Vec::new();
        for path in FILES_AN_OLDER_VERSION_REMOVED {
            if shows(path, Entry::Folder)? {
                folders.push(path);
            }
        }
        unlink_folder_names(rootfs, &["-n"], &folders)?;
    }
    check_file_system(rootfs, &["-f", "-y"]).map(|_| true)
}

/// What a start found on a disk before it wrote to it.
struct Checked<T> {
    seen: T,
    /// The look failed until `e2fsck -f -p` had run, or that check corrected
    /// something.
    forced: bool,
    preen: Result<bool, RootfsError>,
}

impl<T> Checked<T> {
    fn repaired(self) -> Result<bool, RootfsError> {
        if self.forced { Ok(true) } else { self.preen }
    }
}

/// [`look_up`] on the disk that is being checked.
pub(crate) type Lookup<'a> = dyn Fn(&str) -> Result<Entry, RootfsError> + 'a;

/// `look` at a disk after its first check, `preen`. That check may have refused
/// a disk that `look` still reads, and the caller decides what that means.
///
/// One `e2fsck -f -p` runs, and `look` reads again, when `look` fails or when a
/// path it asked for is [`Entry::NoPath`]: a start that was cut off in a write
/// can leave such damage on a disk that `-p` calls clean.
fn check_and_look<T>(
    rootfs: &Path,
    preen: Result<bool, RootfsError>,
    look: impl Fn(&Lookup) -> Result<T, RootfsError>,
) -> Result<Checked<T>, RootfsError> {
    let no_path = Cell::new(false);
    let lookup = |path: &str| {
        let entry = look_up(rootfs, path);
        if matches!(entry, Ok(Entry::NoPath)) {
            no_path.set(true);
        }
        entry
    };
    let first = look(&lookup);
    let failed = first.is_err();
    match first {
        Ok(seen) if !no_path.get() => {
            return Ok(Checked {
                seen,
                forced: false,
                preen,
            });
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(
            path = %rootfs.display(),
            %error,
            "cannot read the guest disk, checking all of it"
        ),
    }
    let corrected = check_file_system(rootfs, &["-f", "-p"])?;
    Ok(Checked {
        seen: look(&lookup)?,
        // A path that the guest made stays, with nothing to repair.
        forced: failed || corrected,
        preen,
    })
}

/// Whether `/usr/local/sbin` is a link, and whether the disk lacks the mark
/// that a start of this version leaves ([`GUEST_FILES_PATH`]).
fn look_for_signs(look_up: &Lookup) -> Result<(bool, bool), RootfsError> {
    let linked = look_up("/usr/local/sbin")? == Entry::Link;
    let unmarked = look_up(GUEST_FILES_PATH)? == Entry::Missing;
    Ok((linked, unmarked))
}

/// What each start of an older version removed under `/usr/local/sbin`.
const FILES_AN_OLDER_VERSION_REMOVED: [&str; 5] = [
    crate::guest_agent::BIN_PATH,
    crate::guest_console::GUEST_PATH,
    crate::shells::RUNNER_PATH,
    TEMPLATE_CONSOLE_SESSION_PATH,
    NETWORK_READY_SCRIPT_PATH,
];

/// Fedora links `/usr/local/sbin` to `bin`, and the `rm` of an older version
/// did not follow that link: it freed the file's inode and left its name. Such
/// damage is assumed on a disk with the link that this version did not mark, or
/// that an older version started since.
///
/// `None` for no damage, otherwise Firecrab's names that show a folder.
fn look_for_damage(
    look_up: &Lookup,
    another_version_ran: impl Fn(&Lookup) -> Result<bool, RootfsError>,
) -> Result<Option<Vec<&'static str>>, RootfsError> {
    let (linked, unmarked) = look_for_signs(look_up)?;
    if !(linked && (unmarked || another_version_ran(look_up)?)) {
        return Ok(None);
    }
    names_that_show_folders(look_up).map(Some)
}

fn names_that_show_folders(look_up: &Lookup) -> Result<Vec<&'static str>, RootfsError> {
    let mut folders = Vec::new();
    for path in FILES_AN_OLDER_VERSION_REMOVED {
        if look_up(path)? == Entry::Folder {
            folders.push(path);
        }
    }
    Ok(folders)
}

/// The guest may have given a freed inode to a file of its own. Without this
/// repair, Firecrab's next `rm` of the old name would destroy that file.
///
/// A folder can have got the inode too, and `e2fsck` keeps whichever of its two
/// names it reads first. So Firecrab's names in `folders` go before.
///
/// Returns whether `e2fsck` corrected something. That can be other damage too,
/// and then files of a person can be in `lost+found`.
fn repair_damage_of_older_version(rootfs: &Path, folders: &[&str]) -> Result<bool, RootfsError> {
    tracing::info!(
        path = %rootfs.display(),
        "checking a disk that an older version of Firecrab may have damaged"
    );
    unlink_folder_names(rootfs, &[], folders)?;
    // `-y`: `-p` refuses the damage that the older version leaves.
    check_file_system(rootfs, &["-f", "-y"])
}

/// Removes Firecrab's names in `folders`, which show folders, with debugfs run
/// with `options`. `unlink` frees nothing, and `e2fsck` moves a folder that has
/// no other name to `lost+found`.
fn unlink_folder_names(
    rootfs: &Path,
    options: &[&str],
    folders: &[&str],
) -> Result<(), RootfsError> {
    let writing = [options, &["-w"]].concat();
    for path in folders {
        let name = through_linked_parent(path);
        let output = run_debugfs_commands(rootfs, &writing, &[format!("unlink {name}")])?;
        // debugfs exits with 0 when a command fails.
        let complaints = debugfs_complaints(&String::from_utf8_lossy(&output.stderr));
        let gone = match look_up_with(rootfs, options, path) {
            Ok(entry) => entry == Entry::Missing,
            // Without the name, the search goes on to a damaged block behind it.
            Err(RootfsError::RecoveryFailed { .. }) => complaints.is_empty(),
            Err(error) => return Err(error),
        };
        if !gone {
            return Err(RootfsError::RecoveryFailed {
                path: rootfs.to_owned(),
                detail: format!("could not remove the name {path}: {complaints}"),
            });
        }
    }
    Ok(())
}

/// What a path of the guest shows. A link at its end is not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Folder,
    Link,
    /// A file, a socket or a device.
    Other,
    Missing,
    /// The path goes through something that is not a folder, or through links
    /// without end. A guest can make such a path. A folder whose inode was never
    /// written gives it too.
    NoPath,
}

/// Looks `guest_path` up with a read-only debugfs. A lookup that fails is an
/// error: it must never pass for one of the answers.
pub(crate) fn look_up(rootfs: &Path, guest_path: &str) -> Result<Entry, RootfsError> {
    look_up_with(rootfs, &[], guest_path)
}

fn look_up_with(rootfs: &Path, options: &[&str], guest_path: &str) -> Result<Entry, RootfsError> {
    let output = run_debugfs_commands(rootfs, options, &[format!("stat {guest_path}")])?;
    let kind = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with("Inode: "))
        .find_map(|line| line.split_once("Type: "))
        .map(|(_, rest)| match rest.split_whitespace().next() {
            Some("directory") => Entry::Folder,
            Some("symlink") => Entry::Link,
            _ => Entry::Other,
        });
    if let Some(entry) = kind {
        return Ok(entry);
    }
    let complaints = debugfs_complaints(&String::from_utf8_lossy(&output.stderr));
    if complaints.contains("File not found") {
        Ok(Entry::Missing)
    } else if complaints.contains("Ext2 inode is not a directory")
        || complaints.contains("Too many symbolic links")
    {
        Ok(Entry::NoPath)
    } else {
        Err(RootfsError::RecoveryFailed {
            path: rootfs.to_owned(),
            detail: format!("could not look up {guest_path}: {complaints}"),
        })
    }
}

/// How much of what `e2fsck` says about a repair goes to the log.
const REPAIR_REPORT_LIMIT: usize = 4096;

/// Runs `e2fsck` and returns whether it corrected something.
fn check_file_system(rootfs: &Path, options: &[&str]) -> Result<bool, RootfsError> {
    let output = Command::new("e2fsck")
        .args(options)
        .arg(rootfs)
        .output()
        .map_err(|source| RootfsError::RecoveryTool {
            path: rootfs.to_owned(),
            source,
        })?;

    // e2fsck uses 1 to report that it corrected errors. Any other non-zero
    // status needs operator attention, so refuse to write further into the
    // image and leave its existing contents available for recovery.
    if let Some(code @ (0 | 1)) = output.status.code() {
        // A forced check can remove names or move files to `lost+found`.
        if code == 1 && options.contains(&"-f") {
            let report = String::from_utf8_lossy(&output.stdout);
            tracing::warn!(
                path = %rootfs.display(),
                report = &report[..report.floor_char_boundary(REPAIR_REPORT_LIMIT)],
                "e2fsck corrected the guest disk"
            );
        }
        return Ok(code == 1);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let detail = match (stdout.is_empty(), stderr.is_empty()) {
        (false, false) => format!("{stdout}\n{stderr}"),
        (false, true) => stdout,
        (true, false) => stderr,
        (true, true) => format!("e2fsck exited with status {}", output.status),
    };
    Err(RootfsError::RecoveryFailed {
        path: rootfs.to_owned(),
        detail,
    })
}

/// Who may read or run a file Firecrab writes into a guest. The files belong
/// to root, so anything but [`GuestMode::Private`] is for ordinary users too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuestMode {
    /// Settings every guest user may read (`0644`).
    Public,
    /// Keys and credentials only root may read (`0600`).
    Private,
    /// Scripts and programs (`0755`).
    Executable,
}

impl GuestMode {
    fn bits(self) -> u32 {
        match self {
            Self::Public => 0o644,
            Self::Private => 0o600,
            Self::Executable => 0o755,
        }
    }
}

/// Writes `content` as `guest_path` inside `rootfs`'s ext4 image, owned by
/// root with `mode`. `debugfs`'s own `write` command refuses to overwrite an
/// existing file, so any prior version is removed first — making this safe to
/// call again against an already-specialized disk.
///
/// A prior regular file is read first and put back when the write fails: a
/// guest that lost its boot script or user list would not start again. A
/// symlink at `guest_path` is replaced, not followed, and is not put back.
/// Neither is a file above [`OLD_FILE_LIMIT`].
///
/// For files Firecrab generates in full: a prior file that cannot be read is
/// replaced, because nothing in it is worth stopping every later start.
/// Anything built from the guest's own content goes through
/// [`rewrite_in_image`].
///
/// `pub(crate)` (rather than private) so `handlers::bootstrap`'s own tests
/// can seed a fixture disk with the exact guest-side output paths a real
/// bootstrap script run would have left behind, the same reuse Task 3 gave
/// other single-file-scoped helpers.
pub(crate) fn write_into_image(
    rootfs: &Path,
    guest_path: &str,
    content: &[u8],
    mode: GuestMode,
) -> Result<(), RootfsError> {
    let previous = read_guest_file(rootfs, guest_path).unwrap_or_else(|error| {
        tracing::warn!(
            path = %rootfs.display(),
            guest_path,
            %error,
            "replacing a guest file that cannot be read"
        );
        OldFile::Unreadable
    });
    replace_in_image(rootfs, guest_path, content, mode, previous)
}

/// [`write_into_image`] for a file that also holds the guest's own content,
/// such as `/etc/fstab`. Fails before anything is removed when the prior file
/// cannot be read, so the damaged original stays for the VM owner to rescue.
pub(crate) fn rewrite_in_image(
    rootfs: &Path,
    guest_path: &str,
    content: &[u8],
    mode: GuestMode,
) -> Result<(), RootfsError> {
    let previous = read_guest_file(rootfs, guest_path)?;
    replace_in_image(rootfs, guest_path, content, mode, previous)
}

fn replace_in_image(
    rootfs: &Path,
    guest_path: &str,
    content: &[u8],
    mode: GuestMode,
    previous: OldFile,
) -> Result<(), RootfsError> {
    if let OldFile::TooLarge { size } = previous {
        tracing::warn!(
            path = %rootfs.display(),
            guest_path,
            size,
            "replacing a guest file that is too large to be kept for a failed write"
        );
    }

    let staging = stage_content(rootfs, guest_path, content, mode)?;
    let remove = (!matches!(previous, OldFile::Missing))
        .then(|| format!("rm {}", through_linked_parent(guest_path)));
    let written = copy_staged(
        rootfs,
        guest_path,
        &staging,
        content.len() as u64,
        remove.as_slice(),
        &[],
    );
    let _ = fs::remove_file(&staging);

    if written.is_err()
        && let OldFile::Saved(previous) = previous
        // It is still there when debugfs could not remove it.
        && !guest_path_exists(rootfs, guest_path)
        && let Err(error) = restore_guest_file(rootfs, guest_path, &previous)
    {
        tracing::warn!(
            path = %rootfs.display(),
            guest_path,
            %error,
            "failed to put back the previous guest file after a failed write"
        );
    }
    written
}

/// Puts `content` in a host file next to `rootfs` for `debugfs write`, which
/// copies the host file's permission bits into the guest.
fn stage_content(
    rootfs: &Path,
    guest_path: &str,
    content: &[u8],
    mode: GuestMode,
) -> Result<PathBuf, RootfsError> {
    let staging = rootfs.with_extension("specialize.tmp");
    // The content can contain service credentials. Never stage it with the process umask.
    let _ = fs::remove_file(&staging);
    let staged = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&staging)?;
        file.write_all(content)?;
        // Unlike the mode given to `open`, this one ignores the umask.
        file.set_permissions(fs::Permissions::from_mode(mode.bits()))
    })();
    if let Err(source) = staged {
        let _ = fs::remove_file(&staging);
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!("failed to stage content for {guest_path}: {source}"),
        });
    }
    Ok(staging)
}

/// Runs `before`, copies `staging` to `guest_path`, then runs `after`, all in
/// one debugfs process because a start writes about 30 files. Removes whatever
/// a failed copy left at `guest_path`.
fn copy_staged(
    rootfs: &Path,
    guest_path: &str,
    staging: &Path,
    length: u64,
    before: &[String],
    after: &[String],
) -> Result<(), RootfsError> {
    let mut commands = before.to_vec();
    commands.push(format!(
        "write {} {}",
        staging.display(),
        through_linked_parent(guest_path)
    ));
    commands.extend_from_slice(after);
    commands.push(format!("stat {guest_path}"));
    let output = run_debugfs_commands(rootfs, &["-w"], &commands)?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let Some(problem) = write_problem(&stdout, &stderr, length) else {
        return Ok(());
    };
    // Asked before the cleanup below frees blocks again.
    let reason = if disk_is_full(rootfs) {
        "the guest disk is full, "
    } else {
        ""
    };
    // Without a new inode this write created nothing, so a file at that path
    // is an old one that could not be removed.
    if stdout.contains(ALLOCATED_INODE) {
        remove_from_image(rootfs, guest_path);
    }
    Err(RootfsError::Specialize {
        path: rootfs.to_owned(),
        detail: format!("{reason}debugfs did not confirm writing {guest_path}: {problem}"),
    })
}

/// What debugfs prints once a `write` has created its file.
const ALLOCATED_INODE: &str = "Allocated inode";

/// Why a `write` followed by a `stat` did not produce a file of `length`
/// bytes. debugfs always exits with 0, and on a full disk it also prints
/// `Allocated inode` and records the full size; only stderr tells that blocks
/// are missing. So all three have to agree.
fn write_problem(stdout: &str, stderr: &str, length: u64) -> Option<String> {
    let complaints = debugfs_complaints(stderr);
    if !complaints.is_empty() {
        return Some(complaints);
    }
    if !stdout.contains(ALLOCATED_INODE) {
        return Some("no inode was allocated".to_owned());
    }
    let found = match parse_guest_stat(stdout) {
        Some(stat) if stat.is_regular && stat.size == length => return None,
        Some(stat) if stat.is_regular => format!("{} bytes", stat.size),
        Some(_) => "something that is not a regular file".to_owned(),
        None => "nothing".to_owned(),
    };
    Some(format!("expected a file of {length} bytes, found {found}"))
}

/// What debugfs wrote to stderr besides its version line.
fn debugfs_complaints(stderr: &str) -> String {
    let lines: Vec<_> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("debugfs "))
        .collect();
    lines.join("; ")
}

/// Whether the image has no free block or no free inode left.
fn disk_is_full(rootfs: &Path) -> bool {
    run_debugfs(rootfs, "show_super_stats -h").is_ok_and(|output| {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                line.strip_prefix("Free blocks:")
                    .or_else(|| line.strip_prefix("Free inodes:"))
            })
            .any(|count| count.trim() == "0")
    })
}

/// The `debugfs stat` fields needed to check a file and to put it back.
struct GuestFileStat {
    is_regular: bool,
    /// Permission bits, without the file type.
    mode: u32,
    uid: u32,
    gid: u32,
    size: u64,
}

/// Reads the first `stat` in debugfs's output, `None` when there is none.
fn parse_guest_stat(stdout: &str) -> Option<GuestFileStat> {
    let fields: Vec<_> = stdout.split_ascii_whitespace().collect();
    // The first match is the inode's own; `Size:` appears again for fragments.
    let field = |name: &str| {
        fields
            .windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1])
    };
    // debugfs prints owner ids as signed numbers: 2^32 - 2 becomes -2.
    let owner = |name: &str| {
        let id = field(name)?;
        id.parse::<u32>()
            .or_else(|_| id.parse::<i32>().map(i32::cast_unsigned))
            .ok()
    };
    Some(GuestFileStat {
        is_regular: field("Type:")? == "regular",
        mode: u32::from_str_radix(field("Mode:")?, 8).ok()?,
        uid: owner("User:")?,
        gid: owner("Group:")?,
        size: field("Size:")?.parse().ok()?,
    })
}

/// Largest old file [`write_into_image`] keeps in memory. The guest's root user
/// controls these files, and a sparse one can claim terabytes without using
/// any disk space.
const OLD_FILE_LIMIT: u64 = 8 * 1024 * 1024;

/// A complete regular file, with what it takes to put it back.
pub(crate) struct GuestFile {
    stat: GuestFileStat,
    pub(crate) content: Vec<u8>,
}

/// What [`read_guest_file`] found. Not `Debug`, because it can hold a secret.
pub(crate) enum OldFile {
    Missing,
    /// Only [`write_into_image`] uses this, for a file it may replace anyway.
    Unreadable,
    /// A symlink, a directory or a device.
    NotRegular,
    /// Above [`OLD_FILE_LIMIT`], so its content was not read.
    TooLarge {
        size: u64,
    },
    Saved(GuestFile),
}

/// Reads what is at `guest_path` without following a symlink there. An error
/// means that debugfs could not look the path up, or could not read a regular
/// file within the limit completely.
pub(crate) fn read_guest_file(rootfs: &Path, guest_path: &str) -> Result<OldFile, RootfsError> {
    /// Covers the `stat` fields, which come first, and little else.
    const HEAD_LIMIT: u64 = 4096;
    /// Room for the rest of `stat`, which lists every extent and attribute.
    const STAT_LIMIT: u64 = 1024 * 1024;
    const STDERR_LIMIT: u64 = 64 * 1024;

    let cat = format!("cat {guest_path}");
    let commands = [format!("stat {guest_path}"), cat.clone()];
    let tool_error = |source| RootfsError::ResizeTool {
        path: rootfs.to_owned(),
        tool: "debugfs",
        source,
    };
    let mut child = spawn_debugfs(rootfs, &[], &commands).map_err(tool_error)?;
    // Read beside stdout, because debugfs would block on a full pipe.
    let stderr = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.take(STDERR_LIMIT).read_to_end(&mut text);
            text
        })
    });
    let mut stdout = child.stdout.take();
    let mut output = Vec::new();
    let mut read_up_to = |limit: u64, output: &mut Vec<u8>| match stdout.as_mut() {
        Some(pipe) => pipe.take(limit).read_to_end(output),
        None => Ok(0),
    };

    // The size decides before any more output is accepted.
    let mut read = read_up_to(HEAD_LIMIT, &mut output);
    let stat = parse_guest_stat(&String::from_utf8_lossy(&output));
    if read.is_ok()
        && let Some(stat) = &stat
        && stat.is_regular
        && stat.size <= OLD_FILE_LIMIT
    {
        read = read_up_to(stat.size + STAT_LIMIT, &mut output);
    }
    // The image is open read-only, so debugfs can be stopped in the middle of
    // a file. It has usually exited by now, and then this does nothing.
    let _ = child.kill();
    let _ = child.wait();
    let stderr = stderr
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    let complaints = debugfs_complaints(&String::from_utf8_lossy(&stderr));
    read.map_err(tool_error)?;

    let Some(stat) = stat else {
        // Any other reason must not pass for a missing file: the caller would
        // not remove the old one, and the write would fail at every start.
        if complaints.contains("File not found") {
            return Ok(OldFile::Missing);
        }
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!("could not look up {guest_path}: {complaints}"),
        });
    };
    if !stat.is_regular {
        return Ok(OldFile::NotRegular);
    }
    if stat.size > OLD_FILE_LIMIT {
        return Ok(OldFile::TooLarge { size: stat.size });
    }
    // debugfs echoes each command, so a complete file is the last `size` bytes
    // and directly follows the echo of `cat`. Searching for the echo instead
    // could match the guest's own data.
    let echo = format!("debugfs: {cat}\n");
    let start = output.len().saturating_sub(stat.size as usize);
    if !output[..start].ends_with(echo.as_bytes()) {
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!(
                "could not read all {} bytes of {guest_path}: {complaints}",
                stat.size
            ),
        });
    }
    let content = output.split_off(start);
    Ok(OldFile::Saved(GuestFile { stat, content }))
}

/// Writes back a file [`write_into_image`] removed, private until its own
/// owner and mode are set again.
fn restore_guest_file(
    rootfs: &Path,
    guest_path: &str,
    file: &GuestFile,
) -> Result<(), RootfsError> {
    let staging = stage_content(rootfs, guest_path, &file.content, GuestMode::Private)?;
    let set = |field: String| format!("set_inode_field {guest_path} {field}");
    let written = copy_staged(
        rootfs,
        guest_path,
        &staging,
        file.stat.size,
        &[],
        &[
            set(format!("uid {}", file.stat.uid)),
            set(format!("gid {}", file.stat.gid)),
            // debugfs sets the type bits too, so they have to say "regular file".
            set(format!("mode 0{:o}", 0o100_000 | file.stat.mode)),
        ],
    );
    let _ = fs::remove_file(&staging);
    written
}

/// Creates the directory `path` unless it exists. Its parent must exist.
///
/// Every `mkdir` of a start goes through here: `debugfs mkdir` of a name that
/// exists still writes an inode and a block, without marking them as used, and
/// the guest later gives both to another file.
pub(crate) fn ensure_guest_dir(rootfs: &Path, path: &str) -> Result<(), RootfsError> {
    if guest_path_exists(rootfs, path) {
        return Ok(());
    }
    let _ = run_debugfs(rootfs, &format!("mkdir {}", through_linked_parent(path)));
    if !guest_path_exists(rootfs, path) {
        return Err(RootfsError::Specialize {
            path: rootfs.to_owned(),
            detail: format!("debugfs failed to create {path}"),
        });
    }
    Ok(())
}

/// Extracts `guest_path` from `rootfs`'s ext4 image to `dest` on the host,
/// without mounting — the read counterpart to [`write_into_image`]. Used to
/// pull a bootstrap builder's freshly-assembled target rootfs/kernel/initrd
/// files out of its own disk once the guest-side script has finished
/// building them (`handlers::bootstrap::package_bootstrap`). Works for
/// files of any size `debugfs`'s `dump` command supports — the filesystem
/// itself is the only real limit, unlike `write_into_image`'s small
/// identity files.
pub fn dump_from_image(rootfs: &Path, guest_path: &str, dest: &Path) -> Result<(), RootfsError> {
    let output = run_debugfs(rootfs, &format!("dump {guest_path} {}", dest.display()))?;

    // debugfs's own exit code doesn't reliably reflect whether `dump` found
    // the path (same caveat as `write_into_image`), so success is confirmed
    // positively: a real dump produces a non-empty file at `dest`.
    match fs::metadata(dest) {
        Ok(metadata) if metadata.len() > 0 => Ok(()),
        _ => {
            let _ = fs::remove_file(dest);
            Err(RootfsError::Specialize {
                path: rootfs.to_owned(),
                detail: format!(
                    "debugfs did not produce a non-empty {} for {guest_path}: {}",
                    dest.display(),
                    String::from_utf8_lossy(&output.stderr)
                ),
            })
        }
    }
}

/// `guest_path` as `rm`, `symlink`, `write` and `mkdir` need it. debugfs does
/// not follow a link at the end of the folder part, and distributions link
/// `/sbin`, `/bin` and `/usr/local/sbin`: `rm` would then damage the file
/// system, and the others would fail. The `/.` makes it follow.
fn through_linked_parent(guest_path: &str) -> String {
    match guest_path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/./{name}"),
        None => guest_path.to_owned(),
    }
}

/// Best-effort removal of `guest_path` from `rootfs`'s image. Whether the
/// path exists on this particular distro's template varies, and debugfs's
/// exit code can't distinguish "removed" from "wasn't there" from "failed"
/// regardless — so the outcome is deliberately never inspected.
pub(crate) fn remove_from_image(rootfs: &Path, guest_path: &str) {
    let _ = run_debugfs(rootfs, &format!("rm {}", through_linked_parent(guest_path)));
}

/// Runs one `debugfs -w -R <command>` invocation against `rootfs`.
pub(crate) fn run_debugfs(
    rootfs: &Path,
    command: &str,
) -> Result<std::process::Output, RootfsError> {
    Command::new("debugfs")
        .arg("-w")
        .arg("-R")
        .arg(command)
        .arg(rootfs)
        .output()
        .map_err(|source| RootfsError::ResizeTool {
            path: rootfs.to_owned(),
            tool: "debugfs",
            source,
        })
}

/// Runs several commands in one `debugfs` process and collects its output.
fn run_debugfs_commands(
    rootfs: &Path,
    options: &[&str],
    commands: &[String],
) -> Result<std::process::Output, RootfsError> {
    spawn_debugfs(rootfs, options, commands)
        .and_then(Child::wait_with_output)
        .map_err(|source| RootfsError::ResizeTool {
            path: rootfs.to_owned(),
            tool: "debugfs",
            source,
        })
}

/// Starts one `debugfs` process for several commands. Each command is echoed
/// on stdout as `debugfs: <command>` before its own output, and a failed
/// command does not stop the ones after it.
fn spawn_debugfs(rootfs: &Path, options: &[&str], commands: &[String]) -> io::Result<Child> {
    let mut script = commands.join("\n");
    script.push('\n');
    let mut child = Command::new("debugfs")
        .args(options)
        .args(["-f", "-"])
        .arg(rootfs)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // The script fits the pipe, so this cannot block. debugfs may have exited
    // already, and then its own message says more than a broken pipe.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes());
    }
    Ok(child)
}

/// Which mechanism produced a VM disk from its template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyMode {
    /// The host filesystem shared the template's blocks copy-on-write.
    Cloned,
    /// The template's bytes were copied one by one.
    Copied,
}

/// Asks the host filesystem to share `source`'s blocks with `destination`
/// copy-on-write, replacing whatever `destination` held.
///
/// Only reflink-capable host filesystems (XFS, Btrfs, bcachefs) implement
/// this, and both files must live on the *same* one — the filesystem the
/// `.ext4` files sit on, which has nothing to do with the ext4 filesystem
/// inside them. A template under `FIRECRAB_IMAGE_ROOT` and a disk under
/// `data/vms` on separate mounts fail here with `EXDEV`.
fn ficlone(source: &File, destination: &File) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: both descriptors stay open across the call, and FICLONE takes
        // the source descriptor by value rather than writing through a pointer.
        let result =
            unsafe { libc::ioctl(destination.as_raw_fd(), libc::FICLONE, source.as_raw_fd()) };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        // macOS has no FICLONE. Callers already fall back to a byte copy.
        let _ = (source, destination);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reflink is unavailable",
        ))
    }
}

/// Fills `destination` with `source`'s contents, sharing blocks copy-on-write
/// when the host filesystem supports it and copying the bytes when it does not.
pub(crate) fn clone_or_copy(source: &mut File, destination: &mut File) -> io::Result<CopyMode> {
    clone_or_copy_with(source, destination, ficlone)
}

/// The testable half of [`clone_or_copy`], with the clone attempt injected so
/// the fallback can be exercised on a filesystem that does support reflinks.
fn clone_or_copy_with<F>(
    source: &mut File,
    destination: &mut File,
    clone: F,
) -> io::Result<CopyMode>
where
    F: FnOnce(&File, &File) -> io::Result<()>,
{
    if clone(source, destination).is_ok() {
        return Ok(CopyMode::Cloned);
    }
    // A refused FICLONE leaves the destination untouched, so every reason it
    // can fail — an unsupported filesystem, a cross-device pair, a kernel
    // without the ioctl — is answered the same way, with a plain byte copy.
    // Probing the filesystem type up front would only duplicate this answer.
    source.seek(SeekFrom::Start(0))?;
    io::copy(source, destination)?;
    Ok(CopyMode::Copied)
}

/// Copies `template` into `tmp` and atomically renames it to `rootfs`.
fn publish(template: &mut File, tmp: &Path, rootfs: &Path) -> Result<(), RootfsError> {
    let copy_error = |source| RootfsError::Copy {
        path: tmp.to_owned(),
        source,
    };

    let mut out = File::create(tmp).map_err(copy_error)?;
    // The registry's hash verification shares the descriptor offset, so the
    // template handle arrives at EOF; the byte-copy path rewinds it itself.
    clone_or_copy(template, &mut out).map_err(copy_error)?;
    out.sync_all().map_err(copy_error)?;

    fs::rename(tmp, rootfs).map_err(|source| RootfsError::Publish {
        path: rootfs.to_owned(),
        source,
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// The block size is fixed because distributions choose different ones for
    /// small images, and it decides what still fits on a nearly full disk.
    pub(crate) fn make_ext4(path: &Path, size: &str) {
        let status = Command::new("mkfs.ext4")
            .args(["-q", "-F", "-b", "1024"])
            .arg(path)
            .arg(size)
            .status()
            .expect("mkfs.ext4 must be installed for this test");
        assert!(status.success(), "mkfs.ext4 failed");
    }

    /// A real small ext4 image with the directories a specialization run
    /// needs to already exist (a blank `mkfs.ext4` image has no `/etc`).
    pub(crate) fn real_rootfs_with_guest_dirs(path: &Path) {
        make_ext4(path, "8M");
        for dir in ["/etc", "/etc/ssh", "/var", "/var/lib", "/var/lib/systemd"] {
            let output = run_debugfs(path, &format!("mkdir {dir}")).unwrap();
            assert!(
                output.stderr.is_empty()
                    || !String::from_utf8_lossy(&output.stderr).contains("File not found"),
                "mkdir {dir} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    pub(crate) fn debugfs_cat(path: &Path, guest_path: &str) -> String {
        let output = Command::new("debugfs")
            .arg("-R")
            .arg(format!("cat {guest_path}"))
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub(crate) fn stat(rootfs: &Path, guest_path: &str) -> String {
        let output = run_debugfs(rootfs, &format!("stat {guest_path}")).unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub(crate) fn free_blocks(rootfs: &Path) -> u64 {
        let stats = run_debugfs(rootfs, "show_super_stats -h").unwrap();
        String::from_utf8_lossy(&stats.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("Free blocks:"))
            .and_then(|count| count.trim().parse().ok())
            .expect("debugfs prints the free blocks")
    }

    /// A partly written filler keeps every block debugfs could still get.
    pub(crate) fn fill_the_whole_disk(rootfs: &Path) {
        let filler = rootfs.with_extension("filler");
        fs::write(&filler, vec![1; 16 << 20]).unwrap();
        run_debugfs(rootfs, &format!("write {} /fill", filler.display())).unwrap();
        assert_eq!(free_blocks(rootfs), 0);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::{Seek, SeekFrom, Write};
    use std::os::unix::fs::PermissionsExt;

    use tempfile::tempdir;

    use super::test_support::{
        debugfs_cat, fill_the_whole_disk, real_rootfs_with_guest_dirs, stat,
    };
    use super::*;
    use crate::boot_record::{DiskHistory, finish_writes, record_boot};
    use crate::oci::provision::{
        GUEST_SHUTDOWN_ENTRY, GUEST_SHUTDOWN_WORKER, GUEST_TOOLBOX, INIT_SYSTEM_PATH,
        SHUTDOWN_ENTRY, SHUTDOWN_WORKER,
    };
    use crate::shells::ShellScript;
    use core::assert_matches;
    use firecrab_api_types::VmShutdownVerdict;
    use firecrab_api_types::{MicroBlockStorageResponse, MicroNetworkDnsMode};

    #[test]
    fn a_busybox_import_keeps_its_init_after_a_systemd_install() {
        for (marker, target, expected) in [
            ("busybox", "/usr/lib/systemd/systemd", GUEST_TOOLBOX),
            ("", "/lib/systemd/systemd", GUEST_TOOLBOX),
            ("busybox", "../lib/systemd/systemd", GUEST_TOOLBOX),
            ("busybox", "/usr/bin/next", GUEST_TOOLBOX),
            ("busybox", GUEST_TOOLBOX, GUEST_TOOLBOX),
            ("busybox", "/custom", "/custom"),
            ("busybox", "/missing", "/missing"),
            ("busybox", "/sbin/init", "/sbin/init"),
            ("systemd", "/lib/systemd/systemd", "/lib/systemd/systemd"),
            ("openrc", "/lib/systemd/systemd", "/lib/systemd/systemd"),
        ] {
            let directory = tempdir().unwrap();
            let disk = directory.path().join("rootfs");
            real_rootfs_with_guest_dirs(&disk);
            for dir in [
                "/etc/firecrab",
                "/usr",
                "/usr/bin",
                "/usr/lib",
                "/usr/lib/systemd",
            ] {
                run_debugfs(&disk, &format!("mkdir {dir}")).unwrap();
            }
            for path in [GUEST_TOOLBOX, "/usr/lib/systemd/systemd", "/custom"] {
                write_into_image(&disk, path, b"init", GuestMode::Executable).unwrap();
            }
            if !marker.is_empty() {
                write_into_image(
                    &disk,
                    INIT_SYSTEM_PATH,
                    format!("{marker}\n").as_bytes(),
                    GuestMode::Public,
                )
                .unwrap();
            }
            for (link, dest) in [
                ("/sbin", "usr/sbin"),
                ("/usr/sbin", "bin"),
                ("/lib", "usr/lib"),
                ("/usr/bin/next", "/usr/lib/systemd/systemd"),
                ("/usr/bin/init", target),
            ] {
                run_debugfs(&disk, &format!("symlink {link} {dest}")).unwrap();
            }
            let before = stat(&disk, "/usr/bin/init");
            assert!(before.contains(target));
            patch_oci_console(&disk);
            let after = stat(&disk, "/usr/bin/init");
            assert!(
                after.contains(&format!("Fast link dest: \"{expected}\"")),
                "{marker} {target}: {after}"
            );
            if expected == target {
                assert_eq!(before, after);
            }
            assert!(stat(&disk, "/sbin").contains("Fast link dest: \"usr/sbin\""));
            assert!(stat(&disk, "/usr/sbin").contains("Fast link dest: \"bin\""));
            assert!(stat(&disk, "/usr/bin/next").contains("/usr/lib/systemd/systemd"));
            assert_eq!(debugfs_cat(&disk, "/usr/lib/systemd/systemd"), "init");
        }
    }

    #[test]
    fn a_regular_init_is_preserved_on_a_legacy_import() {
        let directory = tempdir().unwrap();
        let disk = directory.path().join("rootfs");
        real_rootfs_with_guest_dirs(&disk);
        for dir in ["/etc/firecrab", "/sbin"] {
            run_debugfs(&disk, &format!("mkdir {dir}")).unwrap();
        }
        for path in [GUEST_TOOLBOX, "/sbin/init"] {
            write_into_image(&disk, path, b"local", GuestMode::Executable).unwrap();
        }
        patch_oci_console(&disk);
        assert_eq!(debugfs_cat(&disk, "/sbin/init"), "local");
    }

    #[test]
    fn the_guest_ipv6_sysctl_pins_the_address_the_api_stored() {
        let conf = ipv6_sysctl_conf();
        // EUI-64 (addr_gen_mode 0), not systemd's stable-privacy default:
        // anything else produces an address the firewall never pinned, and
        // the guest's IPv6 traffic would be dropped at L2.
        assert!(conf.contains("net.ipv6.conf.default.addr_gen_mode = 0"));
        assert!(conf.contains("net.ipv6.conf.eth0.addr_gen_mode = 0"));
        // Privacy extensions would source outbound traffic from a rotating
        // temporary address, which is likewise not the leased one.
        assert!(conf.contains("net.ipv6.conf.eth0.use_tempaddr = 0"));
        // The gateway advertises the prefix and the default route.
        assert!(conf.contains("net.ipv6.conf.eth0.accept_ra = 2"));
    }

    fn template_file(directory: &Path, content: &[u8]) -> File {
        let path = directory.join("template.ext4");
        fs::write(&path, content).unwrap();
        let mut file = File::open(&path).unwrap();
        // Match open_verified's post-hash cursor position.
        file.seek(SeekFrom::End(0)).unwrap();
        file
    }

    #[test]
    fn copies_template_into_place() {
        let directory = tempdir().unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let mut template = template_file(directory.path(), b"template-bytes");
        let generation = Uuid::new_v4();

        let rootfs = prepare_rootfs(
            &paths,
            generation,
            &mut template,
            "template-bytes".len() as u64,
        )
        .unwrap();

        assert_eq!(rootfs, paths.rootfs(generation));
        assert_eq!(fs::read(&rootfs).unwrap(), b"template-bytes");
        assert!(!paths.rootfs_tmp(generation).exists());
    }

    #[test]
    fn prepare_reports_an_unusable_artifact_directory() {
        let directory = tempdir().unwrap();
        let blocker = directory.path().join("vms");
        fs::write(&blocker, b"not a directory").unwrap();
        let paths = VmArtifactPaths::for_vm(&blocker, Uuid::new_v4());
        let mut template = template_file(directory.path(), b"template-bytes");

        let error = prepare_rootfs(&paths, Uuid::new_v4(), &mut template, 16).unwrap_err();
        assert_matches!(error, RootfsError::CreateDirectory { ref path, .. } if *path == paths.dir, "{error}");
    }

    /// A brand-new copy that can't be grown is discarded entirely — no
    /// half-sized disk and no temp file left for the next attempt.
    #[test]
    fn a_fresh_copy_that_fails_to_grow_is_removed() {
        let directory = tempdir().unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        // Not an ext4 image, so the grow step's e2fsck fails.
        let mut template = template_file(directory.path(), b"not an ext4 filesystem");
        let generation = Uuid::new_v4();

        let error = prepare_rootfs(&paths, generation, &mut template, 8 * 1024 * 1024).unwrap_err();
        assert_matches!(error, RootfsError::ResizeFailed { .. }, "{error}");
        assert!(!paths.rootfs(generation).exists());
        assert!(!paths.rootfs_tmp(generation).exists());
    }

    #[test]
    fn reuses_an_existing_rootfs_without_recopying() {
        let directory = tempdir().unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let mut template = template_file(directory.path(), b"fresh-template");
        let generation = Uuid::new_v4();
        paths.ensure_directories().unwrap();
        fs::write(paths.rootfs(generation), b"existing-disk").unwrap();

        let rootfs = prepare_rootfs(
            &paths,
            generation,
            &mut template,
            "existing-disk".len() as u64,
        )
        .unwrap();

        assert_eq!(fs::read(&rootfs).unwrap(), b"existing-disk");
    }

    #[test]
    fn failed_copy_leaves_no_tmp_file() {
        let directory = tempdir().unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let template_path = directory.path().join("template.ext4");
        let mut unreadable = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&template_path)
            .unwrap();
        unreadable.write_all(b"template-bytes").unwrap();
        let generation = Uuid::new_v4();

        let error = prepare_rootfs(&paths, generation, &mut unreadable, 0).unwrap_err();

        assert_matches!(error, RootfsError::Copy { .. });
        assert!(!paths.rootfs_tmp(generation).exists());
        assert!(!paths.rootfs(generation).exists());
    }

    #[test]
    fn falls_back_to_a_byte_copy_when_the_filesystem_cannot_clone() {
        let directory = tempdir().unwrap();
        let mut source = template_file(directory.path(), b"template-bytes");
        let destination_path = directory.path().join("destination.ext4");
        let mut destination = File::create(&destination_path).unwrap();

        let mode = clone_or_copy_with(&mut source, &mut destination, |_, _| {
            Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP))
        })
        .unwrap();

        assert_eq!(mode, CopyMode::Copied);
        assert_eq!(fs::read(&destination_path).unwrap(), b"template-bytes");
    }

    #[test]
    fn skips_the_byte_copy_when_the_clone_succeeds() {
        let directory = tempdir().unwrap();
        let mut source = template_file(directory.path(), b"template-bytes");
        let destination_path = directory.path().join("destination.ext4");
        let mut destination = File::create(&destination_path).unwrap();

        let mode = clone_or_copy_with(&mut source, &mut destination, |_, _| Ok(())).unwrap();

        // A real FICLONE populates the destination itself. This stub does not,
        // so an empty destination is what proves the byte copy was skipped.
        assert_eq!(mode, CopyMode::Cloned);
        assert_eq!(fs::read(&destination_path).unwrap(), b"");
    }

    #[test]
    fn clone_or_copy_reproduces_the_source_on_the_hosts_own_filesystem() {
        let directory = tempdir().unwrap();
        let mut source = template_file(directory.path(), b"template-bytes");
        let destination_path = directory.path().join("destination.ext4");
        let mut destination = File::create(&destination_path).unwrap();

        // Exercises the real ioctl: clones on XFS/Btrfs, falls back elsewhere.
        // Either outcome must leave the same bytes behind.
        clone_or_copy(&mut source, &mut destination).unwrap();

        assert_eq!(fs::read(&destination_path).unwrap(), b"template-bytes");
    }

    #[test]
    fn stop_start_reuses_same_generation_file_and_inode() {
        use std::os::unix::fs::MetadataExt;

        let directory = tempdir().unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let mut template = template_file(directory.path(), b"guest-data-v1");
        let generation = Uuid::new_v4();
        let first = prepare_rootfs(
            &paths,
            generation,
            &mut template,
            b"guest-data-v1".len() as u64,
        )
        .unwrap();
        let ino = fs::metadata(&first).unwrap().ino();

        let mut template2 = template_file(directory.path(), b"should-not-overwrite");
        let second = prepare_rootfs(
            &paths,
            generation,
            &mut template2,
            b"guest-data-v1".len() as u64,
        )
        .unwrap();
        assert_eq!(first, second);
        assert_eq!(fs::metadata(&second).unwrap().ino(), ino);
        assert_eq!(fs::read(&second).unwrap(), b"guest-data-v1");

        let rt1 = paths.create_runtime(Uuid::new_v4()).unwrap();
        let rt2 = paths.create_runtime(Uuid::new_v4()).unwrap();
        assert_ne!(rt1.dir, rt2.dir);
    }

    /// End-to-end proof that `grow` actually works against a real
    /// filesystem, not just a `set_len`'d blob of bytes: builds a genuine
    /// small ext4 image with `mkfs.ext4`, copies it through `prepare_rootfs`
    /// with a larger target size, and checks the resulting filesystem
    /// actually reports the grown capacity.
    fn ext4_capacity_bytes(path: &Path) -> u64 {
        let dumpe2fs = Command::new("dumpe2fs")
            .args(["-h"])
            .arg(path)
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&dumpe2fs.stdout);
        let block_count: u64 = info
            .lines()
            .find_map(|line| line.strip_prefix("Block count:"))
            .expect("dumpe2fs must report a block count")
            .trim()
            .parse()
            .unwrap();
        let block_size: u64 = info
            .lines()
            .find_map(|line| line.strip_prefix("Block size:"))
            .expect("dumpe2fs must report a block size")
            .trim()
            .parse()
            .unwrap();
        block_count * block_size
    }

    #[test]
    fn grows_a_real_ext4_filesystem_to_the_requested_size() {
        let directory = tempdir().unwrap();
        let template_path = directory.path().join("template.ext4");
        let status = Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(&template_path)
            .arg("8M")
            .status()
            .expect("mkfs.ext4 must be installed for this test");
        assert!(status.success(), "mkfs.ext4 failed");

        let mut template = File::open(&template_path).unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let target_bytes = 32 * 1024 * 1024;

        let rootfs = prepare_rootfs(&paths, Uuid::new_v4(), &mut template, target_bytes).unwrap();

        assert_eq!(fs::metadata(&rootfs).unwrap().len(), target_bytes);
        assert_eq!(ext4_capacity_bytes(&rootfs), target_bytes);
    }

    /// A VM whose `diskGb` was edited upward after it already had a disk
    /// (`public-docs/guides/storage.md`) needs the *next* `prepare_rootfs` call
    /// — the "reuse existing disk" path, not the "fresh copy" one — to
    /// actually grow it.
    #[test]
    fn growing_an_already_existing_disk_is_applied_on_the_next_call() {
        let directory = tempdir().unwrap();
        let template_path = directory.path().join("template.ext4");
        let status = Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(&template_path)
            .arg("8M")
            .status()
            .expect("mkfs.ext4 must be installed for this test");
        assert!(status.success(), "mkfs.ext4 failed");

        let mut template = File::open(&template_path).unwrap();
        let paths = VmArtifactPaths::for_vm(&directory.path().join("vms"), Uuid::new_v4());
        let generation = Uuid::new_v4();
        let initial_bytes = 8 * 1024 * 1024;
        let grown_bytes = 24 * 1024 * 1024;

        let first = prepare_rootfs(&paths, generation, &mut template, initial_bytes).unwrap();
        assert_eq!(fs::metadata(&first).unwrap().len(), initial_bytes);

        let second = prepare_rootfs(&paths, generation, &mut template, grown_bytes).unwrap();
        assert_eq!(second, first);
        assert_eq!(fs::metadata(&second).unwrap().len(), grown_bytes);
        assert_eq!(ext4_capacity_bytes(&second), grown_bytes);
    }

    /// If e2fsck/resize2fs fail after `set_len` has already extended the raw
    /// file, `grow`'s own no-op check (`target_bytes <= current`) must not
    /// be fooled by that larger raw length on a later retry — otherwise the
    /// retry silently skips resizing a filesystem that was never actually
    /// grown.
    #[test]
    fn failed_resize_restores_the_original_file_length_so_a_retry_redoes_it() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        // Not a real ext4 filesystem, so e2fsck fails outright (verified:
        // exit code 8) instead of silently "fixing" it into something
        // resize2fs would then accept.
        fs::write(&rootfs, b"not an ext4 filesystem, just some bytes").unwrap();
        let original_len = fs::metadata(&rootfs).unwrap().len();

        let error = grow(&rootfs, original_len + 8 * 1024 * 1024).unwrap_err();
        assert_matches!(error, RootfsError::ResizeFailed { tool: "e2fsck", .. });
        assert_eq!(
            fs::metadata(&rootfs).unwrap().len(),
            original_len,
            "a failed resize must not leave the file permanently enlarged"
        );
    }

    fn filesystem_state(path: &Path) -> String {
        let output = Command::new("debugfs")
            .arg("-R")
            .arg("show_super_stats")
            .arg(path)
            .output()
            .expect("debugfs must be installed for this test");
        assert!(
            output.status.success(),
            "debugfs could not inspect superblock: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.trim().strip_prefix("Filesystem state:"))
            .expect("debugfs must report the filesystem state")
            .trim()
            .to_owned()
    }

    #[test]
    fn private_dns_readiness_uses_the_owned_local_name_and_legacy_removes_the_marker() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("private-dns.ext4");
        assert!(
            Command::new("mkfs.ext4")
                .args(["-q", "-F"])
                .arg(&rootfs)
                .arg("8M")
                .status()
                .unwrap()
                .success()
        );
        run_debugfs(&rootfs, "mkdir /etc").unwrap();
        let id = Uuid::from_u128(414);
        apply_dns_posture(
            &rootfs,
            id,
            firecrab_api_types::MicroNetworkDnsMode::PrivateOnly,
        )
        .unwrap();
        assert_eq!(
            debugfs_cat(&rootfs, PRIVATE_DNS_PROBE_PATH),
            format!(
                "{}.internal\n",
                firecrab_helper_protocol::network::guest_hostname(id)
            )
        );
        apply_dns_posture(
            &rootfs,
            id,
            firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
        )
        .unwrap();
        assert!(!guest_path_exists(&rootfs, PRIVATE_DNS_PROBE_PATH));
        assert!(network_ready_script().contains("nslookup \"$dns_probe\" \"$gw\""));
        assert!(network_ready_openrc().contains("nslookup \"$dns_probe\""));
    }

    #[test]
    fn the_offline_marker_is_removed_unless_this_start_allows_it() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        apply_offline_policy(&rootfs, true).unwrap();
        assert_eq!(debugfs_cat(&rootfs, OFFLINE_OK_PATH), "1\n");
        assert!(stat(&rootfs, OFFLINE_OK_PATH).contains("Mode:  0644"));

        apply_offline_policy(&rootfs, false).unwrap();
        assert!(!guest_path_exists(&rootfs, OFFLINE_OK_PATH));
    }

    #[test]
    fn an_offline_marker_that_does_not_fit_leaves_the_strict_rule() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        fill_the_whole_disk(&rootfs);

        assert!(apply_offline_policy(&rootfs, true).is_err());

        assert!(!guest_path_exists(&rootfs, OFFLINE_OK_PATH));
    }

    /// Runs a readiness probe in a guest that has an address and whose every
    /// lookup fails. Returns the console and how often it ran `getent`, `dig`
    /// and `sleep`.
    fn probe_without_dns(probe: &str, offline_ok: bool) -> (String, [usize; 3]) {
        let directory = tempdir().unwrap();
        let root = directory.path();
        let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
        let bin = root.join("bin");
        fs::create_dir(&bin).unwrap();
        for (name, body) in [
            (
                "ip",
                r#"case "$*" in *route*) echo "default via 172.30.0.1 dev eth0" ;; *) echo "2: eth0 inet 172.30.0.5/24 scope global eth0" ;; esac"#,
            ),
            ("getent", r#"echo getent >> "$QA_CALLS"; exit 2"#),
            ("dig", r#"echo dig >> "$QA_CALLS""#),
            ("nslookup", "exit 1"),
            ("timeout", r#"[ "$1" = 2 ] || exit 99; shift; exec "$@""#),
            ("sleep", r#"echo sleep >> "$QA_CALLS""#),
        ] {
            let program = bin.join(name);
            fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        if offline_ok {
            fs::write(path("offline-ok"), "1\n").unwrap();
        }
        let script = probe
            .replace(OFFLINE_OK_PATH, &path("offline-ok"))
            .replace(PRIVATE_DNS_PROBE_PATH, &path("dns-probe"))
            .replace("/etc/resolv.conf", &path("resolv.conf"))
            .replace("/dev/console", "/dev/stdout");
        let output = Command::new("sh")
            .args(["-c", &format!("set -eu\n{script}\necho continued\n")])
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .env("QA_CALLS", path("calls"))
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        let calls = fs::read_to_string(path("calls")).unwrap();
        (
            String::from_utf8(output.stdout).unwrap(),
            ["getent", "dig", "sleep"]
                .map(|name| calls.lines().filter(|call| *call == name).count()),
        )
    }

    #[test]
    fn catalog_probes_report_offline_only_with_the_marker() {
        for (probe, strict_calls) in [
            (NETWORK_READY_PROBE, [15, 15, 15]),
            (NETWORK_READY_OPENRC_PROBE, [1, 0, 0]),
        ] {
            assert_eq!(
                probe_without_dns(probe, true),
                (
                    "FIRECRAB_NETWORK_OFFLINE 172.30.0.5 dns-unreachable\ncontinued\n".to_owned(),
                    [3, 0, 2]
                )
            );
            assert_eq!(
                probe_without_dns(probe, false),
                (
                    "FIRECRAB_NETWORK_FAILED dns-unreachable\ncontinued\n".to_owned(),
                    strict_calls
                )
            );
        }
    }

    #[test]
    fn specialize_guest_writes_the_deterministic_hostname() {
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();

        let hostname = firecrab_helper_protocol::network::guest_hostname(id);
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/hostname"),
            format!("{hostname}\n")
        );
    }

    #[test]
    fn specialize_guest_installs_the_firecrab_motd() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_eq!(debugfs_cat(&rootfs, "/etc/motd"), FIRECRAB_MOTD);
    }

    #[test]
    fn specialize_guest_rewrites_an_oci_console_wrapper() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        write_into_image(
            &rootfs,
            crate::oci::provision::GUEST_TOOLBOX,
            b"busybox",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let inittab = debugfs_cat(&rootfs, "/etc/inittab");
        assert!(
            inittab.contains("rc.console"),
            "without agetty the disk keeps the ash wrapper: {inittab}"
        );
        let console = debugfs_cat(&rootfs, "/etc/firecrab/rc.console");
        assert!(console.contains("cat /etc/motd"), "{console}");
        assert!(console.contains("fastfetch"), "{console}");
    }

    const ALPINE_INITTAB: &str = "::sysinit:/sbin/openrc sysinit\n\
        # Put a getty on the serial port\n\
        #ttyS0::respawn:/sbin/getty -L 115200 ttyS0 vt100\n\
        ttyS0::respawn:/sbin/agetty --autologin root --noclear ttyS0 vt100\n\
        ::shutdown:/sbin/openrc shutdown\n";

    #[test]
    fn wrap_inittab_routes_the_serial_getty_through_the_session_helper() {
        let wrapped = wrap_inittab_serial_console(ALPINE_INITTAB).unwrap();

        assert!(
            wrapped.contains(&format!(
                "\nttyS0::respawn:/bin/sh {TEMPLATE_CONSOLE_SESSION_PATH} \
                 /sbin/agetty --autologin root --noclear ttyS0 vt100\n"
            )),
            "{wrapped}"
        );
        assert!(
            wrapped.contains("\n#ttyS0::respawn:/sbin/getty -L 115200 ttyS0 vt100\n"),
            "comments stay as they are: {wrapped}"
        );
        assert!(wrapped.starts_with("::sysinit:/sbin/openrc sysinit\n"));
        assert!(wrapped.ends_with("::shutdown:/sbin/openrc shutdown\n"));
    }

    #[test]
    fn wrap_inittab_leaves_an_already_wrapped_or_getty_less_table_alone() {
        let wrapped = wrap_inittab_serial_console(ALPINE_INITTAB).unwrap();

        assert_eq!(wrap_inittab_serial_console(&wrapped), None);
        assert_eq!(
            wrap_inittab_serial_console("::sysinit:/sbin/openrc sysinit\n"),
            None
        );
    }

    /// Runs the helper with its guest paths pointed into `dir`.
    fn run_console_session_helper(dir: &Path, args: &[&str]) -> std::process::Output {
        let flag = dir.join("console-active");
        let tty = dir.join("tty");
        let script = TEMPLATE_CONSOLE_SESSION_SCRIPT
            .replace("/run/firecrab-console-active", flag.to_str().unwrap())
            .replace("/dev/ttyS0", tty.to_str().unwrap());
        Command::new("sh")
            .arg("-c")
            .arg(script)
            .arg("firecrab-console-session")
            .args(args)
            .output()
            .unwrap()
    }

    #[test]
    fn the_console_session_helper_marks_only_a_respawned_session() {
        let directory = tempdir().unwrap();
        let tty = directory.path().join("tty");

        run_console_session_helper(directory.path(), &[]);
        assert!(!tty.exists(), "the first getty start of a boot is silent");

        run_console_session_helper(directory.path(), &[]);
        let written = fs::read(&tty).unwrap();
        assert!(
            written.starts_with(crate::console_session::SESSION_ENDED_MARKER),
            "{written:?}"
        );
        assert!(String::from_utf8_lossy(&written).contains("session ended"));
    }

    #[test]
    fn the_console_session_helper_execs_the_getty_it_wraps() {
        let directory = tempdir().unwrap();

        let output = run_console_session_helper(directory.path(), &["echo", "getty started"]);

        assert_eq!(output.stdout, b"getty started\n");
    }

    #[test]
    fn specialize_guest_wraps_a_busybox_template_serial_getty() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(
            &rootfs,
            "/etc/inittab",
            ALPINE_INITTAB.as_bytes(),
            GuestMode::Public,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();
        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_eq!(
            debugfs_cat(&rootfs, "/etc/inittab"),
            wrap_inittab_serial_console(ALPINE_INITTAB).unwrap(),
            "wrapped once, however many times the VM starts"
        );
        assert_eq!(
            debugfs_cat(&rootfs, TEMPLATE_CONSOLE_SESSION_PATH),
            TEMPLATE_CONSOLE_SESSION_SCRIPT
        );
    }

    /// Every start's SSH install leaves `/etc/firecrab/services.d` on catalog
    /// disks too. The next start must still treat the disk as a template: an
    /// OCI inittab points init at `/etc/firecrab/busybox`, which a template
    /// does not have, so the guest never boots.
    #[test]
    fn specialize_guest_keeps_a_template_inittab_once_ssh_created_etc_firecrab() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(
            &rootfs,
            "/etc/inittab",
            ALPINE_INITTAB.as_bytes(),
            GuestMode::Public,
        )
        .unwrap();
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/firecrab/services.d").unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let inittab = debugfs_cat(&rootfs, "/etc/inittab");
        assert!(
            !inittab.contains(crate::oci::provision::GUEST_TOOLBOX),
            "a template must not get the OCI console: {inittab}"
        );
        assert_eq!(
            inittab,
            wrap_inittab_serial_console(ALPINE_INITTAB).unwrap()
        );
    }

    #[test]
    fn specialize_guest_hooks_a_systemd_template_serial_getty() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        for dir in [
            "/etc/systemd",
            "/etc/systemd/system",
            SERIAL_GETTY_DROPIN_DIR,
        ] {
            run_debugfs(&rootfs, &format!("mkdir {dir}")).unwrap();
        }

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let dropin = debugfs_cat(
            &rootfs,
            &format!("{SERIAL_GETTY_DROPIN_DIR}/firecrab-session.conf"),
        );
        assert!(
            dropin.contains(&format!(
                "ExecStartPre=-/bin/sh {TEMPLATE_CONSOLE_SESSION_PATH}\n"
            )),
            "{dropin}"
        );
        assert_eq!(
            debugfs_cat(&rootfs, TEMPLATE_CONSOLE_SESSION_PATH),
            TEMPLATE_CONSOLE_SESSION_SCRIPT
        );
    }

    #[test]
    fn specialize_guest_skips_the_session_helper_without_a_serial_getty() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(!guest_path_exists(&rootfs, TEMPLATE_CONSOLE_SESSION_PATH));
    }

    /// #303: import writes a native init's `rc.serial` once, so an existing
    /// disk only gets the session-ended marker if every start rewrites it.
    #[test]
    fn specialize_guest_refreshes_a_native_init_serial_console() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        write_into_image(
            &rootfs,
            crate::oci::provision::INIT_SYSTEM_PATH,
            b"systemd\n",
            GuestMode::Public,
        )
        .unwrap();
        write_into_image(
            &rootfs,
            crate::oci::provision::GUEST_SERIAL_SCRIPT,
            b"#!/bin/sh\nold console\n",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_eq!(
            debugfs_cat(&rootfs, crate::oci::provision::GUEST_SERIAL_SCRIPT),
            crate::oci::provision::serial_console_script()
        );
        assert!(
            !guest_path_exists(&rootfs, "/etc/inittab"),
            "a native init keeps its own console, never a Firecrab inittab"
        );
    }

    #[test]
    fn specialize_guest_puts_busybox_applets_on_path() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        write_into_image(
            &rootfs,
            "/etc/firecrab/busybox",
            b"busybox",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(guest_path_exists(&rootfs, "/bin/ping"));
        assert!(!guest_path_exists(&rootfs, "/bin/sudo"));
        assert!(!guest_path_exists(&rootfs, "/usr/local/bin/systemctl"));
        assert!(debugfs_cat(&rootfs, "/etc/profile.d/firecrab-locale.sh").contains("C.UTF-8"));
        assert!(debugfs_cat(&rootfs, "/etc/default/locale").contains("C.UTF-8"));
    }

    #[test]
    fn specialize_guest_removes_an_injected_systemctl_shim() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/bin").unwrap();
        write_into_image(
            &rootfs,
            "/usr/local/bin/systemctl",
            b"#!/bin/sh\n# Firecrab systemctl (public-docs/guides/oci.md). Not systemd.\n",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(!guest_path_exists(&rootfs, "/usr/local/bin/systemctl"));
    }

    /// A name, the folders to create, then (link, target) pairs.
    type Layout = (
        &'static str,
        &'static [&'static str],
        &'static [(&'static str, &'static str)],
    );

    /// Where distributions put `/sbin`.
    const SBIN_LAYOUTS: [Layout; 3] = [
        ("a real /sbin", &["/sbin"], &[("/lib", "usr/lib")]),
        ("Ubuntu", &["/usr/sbin"], &[("/sbin", "usr/sbin")]),
        (
            "Fedora",
            &["/usr/bin", "/usr/local/bin"],
            &[
                ("/usr/sbin", "bin"),
                ("/sbin", "usr/sbin"),
                ("/usr/local/sbin", "bin"),
            ],
        ),
    ];

    const SYSTEMD_INIT: &str = "symlink /sbin/./init ../lib/systemd/systemd";

    /// An imported disk with one of [`SBIN_LAYOUTS`] and a package's systemd.
    fn imported_disk(
        rootfs: &Path,
        marker: Option<&str>,
        folders: &[&str],
        links: &[(&str, &str)],
    ) {
        real_rootfs_with_guest_dirs(rootfs);
        for dir in [
            "/etc/firecrab",
            "/usr",
            "/usr/local",
            "/usr/lib",
            "/usr/lib/systemd",
        ] {
            run_debugfs(rootfs, &format!("mkdir {dir}")).unwrap();
        }
        for dir in folders {
            run_debugfs(rootfs, &format!("mkdir {dir}")).unwrap();
        }
        for (link, target) in links {
            run_debugfs(rootfs, &format!("symlink {link} {target}")).unwrap();
        }
        write_into_image(
            rootfs,
            "/usr/lib/systemd/systemd",
            b"systemd",
            GuestMode::Executable,
        )
        .unwrap();
        write_into_image(rootfs, GUEST_TOOLBOX, b"busybox", GuestMode::Executable).unwrap();
        if let Some(marker) = marker {
            write_into_image(
                rootfs,
                INIT_SYSTEM_PATH,
                format!("{marker}\n").as_bytes(),
                GuestMode::Public,
            )
            .unwrap();
        }
    }

    fn assert_init_is_the_toolbox(rootfs: &Path, case: &str) {
        let init = stat(rootfs, "/sbin/init");
        assert!(
            init.contains(&format!("Fast link dest: \"{GUEST_TOOLBOX}\"")),
            "{case}: {init}"
        );
        let folder = run_debugfs(rootfs, "ls -p /sbin/.").unwrap();
        let entries = String::from_utf8_lossy(&folder.stdout)
            .lines()
            .filter(|line| line.split('/').nth(5) == Some("init"))
            .count();
        assert_eq!(entries, 1, "{case}");
    }

    /// `e2fsck -p` skips a disk that looks clean, so only a full check sees
    /// what a wrong debugfs command left behind.
    fn assert_file_system_is_whole(rootfs: &Path, case: &str) {
        let check = Command::new("e2fsck")
            .arg("-fn")
            .arg(rootfs)
            .output()
            .unwrap();
        assert!(
            check.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&check.stdout)
        );
    }

    #[test]
    fn every_start_puts_back_the_init_that_a_package_replaced() {
        for (layout, folders, links) in SBIN_LAYOUTS {
            for marker in [Some("busybox"), None] {
                for init in ["a link to systemd", "nothing"] {
                    let case = format!("{layout}, marker {marker:?}, {init}");
                    let directory = tempdir().unwrap();
                    let rootfs = directory.path().join("rootfs.ext4");
                    imported_disk(&rootfs, marker, folders, links);
                    if init == "a link to systemd" {
                        run_debugfs(&rootfs, SYSTEMD_INIT).unwrap();
                    }

                    specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

                    assert_init_is_the_toolbox(&rootfs, &case);
                    assert_eq!(
                        debugfs_cat(&rootfs, "/usr/lib/systemd/systemd"),
                        "systemd",
                        "{case}: the package's program stays"
                    );
                    assert_file_system_is_whole(&rootfs, &case);
                }
            }
        }
    }

    #[test]
    fn a_full_disk_still_gets_the_init_back() {
        let (layout, folders, links) = SBIN_LAYOUTS[1];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, Some("busybox"), folders, links);
        run_debugfs(&rootfs, SYSTEMD_INIT).unwrap();
        fill_the_whole_disk(&rootfs);

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_init_is_the_toolbox(&rootfs, layout);
        assert_file_system_is_whole(&rootfs, layout);
    }

    #[test]
    fn a_folder_at_sbin_init_stays() {
        let (layout, folders, links) = SBIN_LAYOUTS[1];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, Some("busybox"), folders, links);
        run_debugfs(&rootfs, "mkdir /sbin/./init").unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(stat(&rootfs, "/sbin/init").contains("Type: directory"));
        assert_file_system_is_whole(&rootfs, layout);
    }

    #[test]
    fn a_start_leaves_the_init_of_native_images_alone() {
        let (_, folders, links) = SBIN_LAYOUTS[1];
        for marker in [Some("systemd"), Some("openrc"), None] {
            let case = format!("marker {marker:?}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            imported_disk(&rootfs, marker, folders, links);
            if marker.is_none() {
                // A catalog template: no import, so no toolbox either.
                remove_from_image(&rootfs, GUEST_TOOLBOX);
            }
            run_debugfs(&rootfs, SYSTEMD_INIT).unwrap();

            specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

            let init = stat(&rootfs, "/sbin/init");
            assert!(
                init.contains("Fast link dest: \"../lib/systemd/systemd\""),
                "{case}: {init}"
            );
            assert_file_system_is_whole(&rootfs, &case);
        }
    }

    #[test]
    fn a_start_with_the_right_init_writes_nothing_there() {
        let (layout, folders, links) = SBIN_LAYOUTS[1];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, Some("busybox"), folders, links);
        run_debugfs(&rootfs, &format!("symlink /sbin/./init {GUEST_TOOLBOX}")).unwrap();
        // An old time, because a new link can get the same inode within a second.
        run_debugfs(&rootfs, "set_inode_field /sbin/init ctime 20000101000000").unwrap();
        let identity = || {
            stat(&rootfs, "/sbin/init")
                .lines()
                .filter(|line| line.starts_with("Inode:") || line.contains("ctime:"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let before = identity();
        assert!(before.contains("2000"), "{before}");

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();
        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_eq!(identity(), before);
        assert_file_system_is_whole(&rootfs, layout);
    }

    #[test]
    fn specialize_guest_removes_an_old_systemctl_shim_behind_a_linked_bin() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/bin").unwrap();
        run_debugfs(&rootfs, "symlink /bin usr/bin").unwrap();
        write_into_image(
            &rootfs,
            "/usr/bin/systemctl",
            b"#!/bin/sh\n# Firecrab systemctl. Not systemd.\n",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(!guest_path_exists(&rootfs, "/usr/bin/systemctl"));
        assert_file_system_is_whole(&rootfs, "/bin -> usr/bin");
    }

    /// Fedora links `/usr/local/sbin` to `bin`, and each start rewrites the
    /// metrics agent there.
    #[test]
    fn a_start_rewrites_a_file_whose_folder_is_a_link() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, Some("busybox"), folders, links);
        write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert_file_system_is_whole(&rootfs, "/usr/local/sbin -> bin");
        let written = debugfs_cat(&rootfs, AGENT);
        assert!(written.contains("FIRECRAB_USAGE"), "{written}");
    }

    /// Where the agent is on a disk with Fedora's `/usr/local/sbin`.
    const AGENT: &str = "/usr/local/bin/firecrab-guest-agent";

    /// A disk from the image catalog: its own init and getty, no toolbox.
    fn catalog_disk(rootfs: &Path) {
        real_rootfs_with_guest_dirs(rootfs);
        for dir in [
            "/usr",
            "/usr/bin",
            "/usr/local",
            "/etc/init.d",
            "/etc/runlevels",
            "/etc/runlevels/default",
            "/etc/systemd",
            "/etc/systemd/system",
            "/etc/systemd/system/multi-user.target.wants",
            "/etc/systemd/system/serial-getty@ttyS0.service.d",
        ] {
            run_debugfs(rootfs, &format!("mkdir {dir}")).unwrap();
        }
        write_into_image(
            rootfs,
            "/etc/inittab",
            b"ttyS0::respawn:/sbin/agetty ttyS0\n",
            GuestMode::Public,
        )
        .unwrap();
    }

    fn start(rootfs: &Path) {
        start_after(rootfs, None);
    }

    /// What a start does to a disk, in the order of `handlers::vms`. Returns
    /// the ID of the run.
    fn start_after(rootfs: &Path, last_run: Option<Uuid>) -> Uuid {
        let id = Uuid::new_v4();
        let history = DiskHistory::Existing {
            last_run,
            grows: false,
        };
        record_boot(rootfs, id, history).unwrap();
        specialize_guest(rootfs, id, &BTreeMap::new()).unwrap();
        apply_dns_posture(rootfs, id, MicroNetworkDnsMode::PrivateOnly).unwrap();
        let volume = MicroBlockStorageResponse {
            id,
            name: "data".to_owned(),
            size_gib: 1,
            storage_root: "default".to_owned(),
            state: "attached".to_owned(),
            attached_vm_id: Some(id),
            mount_path: Some("/mnt/data".to_owned()),
        };
        crate::block_storage::install_guest(rootfs, &[volume]).unwrap();
        let paths = VmArtifactPaths::for_vm(rootfs.parent().unwrap(), id);
        paths.ensure_directories().unwrap();
        crate::guest_ssh::install_on_guest(rootfs, &paths).unwrap();
        let script = ShellScript {
            revision_id: id,
            content: "#!/bin/sh\ntrue\n".to_owned(),
        };
        crate::shells::install(rootfs, &[script]).unwrap();
        install_guest_shutdown(rootfs);
        apply_offline_policy(rootfs, true).unwrap();
        mark_guest_files(rootfs);
        finish_writes(rootfs).unwrap();
        id
    }

    /// Only the part of a start that checks the disk.
    fn check_at_a_start(
        rootfs: &Path,
        last_run: Option<Uuid>,
    ) -> Result<VmShutdownVerdict, RootfsError> {
        let history = DiskHistory::Existing {
            last_run,
            grows: false,
        };
        record_boot(rootfs, Uuid::new_v4(), history)
    }

    /// [`check_at_a_start`] of a start that then makes the disk larger.
    fn check_before_growing(rootfs: &Path) -> Result<VmShutdownVerdict, RootfsError> {
        let history = DiskHistory::Existing {
            last_run: None,
            grows: true,
        };
        record_boot(rootfs, Uuid::new_v4(), history)
    }

    /// What a write that was cut off can leave behind: the disk says that it is
    /// clean, `e2fsck -p` agrees, and debugfs does not open it.
    fn break_a_bitmap_checksum(rootfs: &Path) {
        let commands = [
            "set_block_group 0 block_bitmap_csum_lo 1".to_owned(),
            "set_block_group 0 checksum calc".to_owned(),
        ];
        run_debugfs_commands(rootfs, &["-w"], &commands).unwrap();
        assert!(!stat(rootfs, "/etc").contains("Type:"), "the disk opens");
    }

    fn block(rootfs: &Path, folder: &str, index: usize) -> u64 {
        let blocks = run_debugfs(rootfs, &format!("blocks {folder}")).unwrap();
        String::from_utf8_lossy(&blocks.stdout)
            .split_ascii_whitespace()
            .nth(index)
            .and_then(|block| block.parse().ok())
            .expect("the folder has a block")
    }

    /// Two wrong bytes in a folder's first block: at 1020 they spoil only its
    /// checksum, at 1016 also the record that holds it, which `e2fsck -p` and
    /// `-f -p` do not repair.
    fn damage_folder(rootfs: &Path, folder: &str, offset: u64) {
        let block = block(rootfs, folder, 0);
        let mut disk = OpenOptions::new().write(true).open(rootfs).unwrap();
        disk.seek(SeekFrom::Start(block * 1024 + offset)).unwrap();
        disk.write_all(&[0x5a, 0x5a]).unwrap();
    }

    /// Reads a damaged disk, which debugfs otherwise refuses.
    fn without_checksums(rootfs: &Path, command: &str) -> String {
        let output = Command::new("debugfs")
            .args(["-n", "-R", command])
            .arg(rootfs)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn names_in_lost_and_found(rootfs: &Path) -> usize {
        without_checksums(rootfs, "ls -p /lost+found")
            .lines()
            .filter_map(|line| line.split('/').nth(5))
            .filter(|name| !matches!(*name, "" | "." | ".."))
            .count()
    }

    fn last_boot(rootfs: &Path) -> String {
        debugfs_cat(rootfs, crate::boot_record::BOOTS_PATH)
            .lines()
            .last()
            .expect("the list has this start")
            .to_owned()
    }

    #[test]
    fn a_disk_that_debugfs_cannot_open_is_repaired() {
        let imported = SBIN_LAYOUTS.map(Some);
        for disk in imported.into_iter().chain([None]) {
            for started_before in [false, true] {
                let directory = tempdir().unwrap();
                let rootfs = directory.path().join("rootfs.ext4");
                let name = match disk {
                    Some((name, folders, links)) => {
                        imported_disk(&rootfs, Some("busybox"), folders, links);
                        name
                    }
                    None => {
                        catalog_disk(&rootfs);
                        "a catalog template"
                    }
                };
                let case = format!("{name}, started before: {started_before}");
                if started_before {
                    start(&rootfs);
                }
                break_a_bitmap_checksum(&rootfs);

                start(&rootfs);

                assert_file_system_is_whole(&rootfs, &case);
                assert!(last_boot(&rootfs).ends_with(" unclean"), "{case}");
            }
        }
    }

    #[test]
    fn specialize_guest_alone_repairs_a_disk_that_debugfs_cannot_open() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        break_a_bitmap_checksum(&rootfs);

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        assert!(debugfs_cat(&rootfs, "/etc/hostname").starts_with("fc-"));
        assert_file_system_is_whole(&rootfs, "specialize_guest alone");
    }

    /// What has the agent's name cannot be looked up, so nothing may choose
    /// between the two names of the person's folder.
    #[test]
    fn a_name_that_cannot_be_looked_up_keeps_the_persons_folder() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for unreadable in ["the whole disk", "the folder of the agent"] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            let mut all = folders.to_vec();
            all.push("/root");
            imported_disk(&rootfs, None, &all, links);
            write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
            let freed = inode(&rootfs, AGENT);
            damage_as_an_older_version_did(&rootfs);
            run_debugfs(&rootfs, "mkdir /root/.ssh").unwrap();
            assert_eq!(inode(&rootfs, "/root/.ssh"), freed, "{unreadable}");
            write_into_image(
                &rootfs,
                "/root/.ssh/known_hosts",
                b"a person's hosts",
                GuestMode::Private,
            )
            .unwrap();
            if unreadable == "the whole disk" {
                record_a_file_system_error(&rootfs);
                break_a_bitmap_checksum(&rootfs);
            } else {
                damage_folder(&rootfs, "/usr/local/bin", 1020);
            }

            let result = check_at_a_start(&rootfs, None);

            assert_matches!(
                result,
                Err(RootfsError::RecoveryFailed { .. }),
                "{unreadable}"
            );
            let folder = without_checksums(&rootfs, "stat /root/.ssh");
            assert!(folder.contains("Type: directory"), "{unreadable}: {folder}");
            assert_eq!(
                without_checksums(&rootfs, "cat /root/.ssh/known_hosts"),
                "a person's hosts",
                "{unreadable}"
            );
        }
    }

    #[test]
    fn a_folder_that_cannot_be_read_does_not_start_the_repair() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        mark_guest_files(&rootfs);
        // The repair would take this name away, so it shows whether it ran.
        run_debugfs(&rootfs, &format!("mkdir {AGENT}")).unwrap();
        let folder = inode(&rootfs, AGENT);
        damage_folder(&rootfs, "/etc/firecrab", 1020);

        check_at_a_start(&rootfs, None).unwrap();

        assert_eq!(inode(&rootfs, AGENT), folder);
        assert_eq!(names_in_lost_and_found(&rootfs), 0);
        assert_file_system_is_whole(&rootfs, "the folder of the mark");
    }

    #[test]
    fn folders_that_the_checks_refuse_stay_for_a_repair_by_hand() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        mark_guest_files(&rootfs);
        run_debugfs(&rootfs, "mkdir /root").unwrap();
        write_into_image(&rootfs, "/root/keep", b"keep", GuestMode::Public).unwrap();
        for folder in ["/etc/firecrab", "/root"] {
            damage_folder(&rootfs, folder, 1016);
        }
        record_a_file_system_error(&rootfs);

        for check in [
            |disk: &Path| check_at_a_start(disk, None),
            check_before_growing,
        ] {
            let result = check(&rootfs);

            assert_matches!(result, Err(RootfsError::RecoveryFailed { .. }));
            assert_eq!(names_in_lost_and_found(&rootfs), 0);
        }
    }

    /// An older version keeps no list of boots, so the list lacks its run.
    #[test]
    fn a_disk_that_an_older_version_started_again_is_repaired() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, Some("busybox"), folders, links);
        let first = start_after(&rootfs, None);

        // This version twice in a row: no check of the whole disk.
        run_debugfs(&rootfs, "set_super_value lastcheck 20000101120000").unwrap();
        start_after(&rootfs, Some(first));
        let stats = run_debugfs(&rootfs, "show_super_stats -h").unwrap();
        let stats = String::from_utf8_lossy(&stats.stdout);
        let last_checked = stats.lines().find(|line| line.starts_with("Last checked:"));
        assert!(last_checked.unwrap().contains("2000"), "{last_checked:?}");

        let freed = inode(&rootfs, AGENT);
        run_debugfs(&rootfs, "rm /usr/local/sbin/firecrab-guest-agent").unwrap();
        let content = directory.path().join("content");
        fs::write(&content, "a person's work").unwrap();
        let notes = (0..100)
            .map(|number| format!("/etc/notes-{number}"))
            .find(|notes| {
                let write = format!("write {} {notes}", content.display());
                run_debugfs(&rootfs, &write).unwrap();
                inode(&rootfs, notes) == freed
            })
            .expect("a new file takes the freed inode");

        start_after(&rootfs, Some(Uuid::new_v4()));

        assert_eq!(debugfs_cat(&rootfs, &notes), "a person's work");
        assert!(stat(&rootfs, &notes).contains("Links: 1 "));
        assert_file_system_is_whole(&rootfs, "after an older version");
    }

    /// A read-only disk file is the one way to make `unlink` fail without a
    /// fake. Root can write to it all the same.
    #[test]
    fn a_name_that_cannot_be_removed_stops_before_the_repair() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        run_debugfs(&rootfs, &format!("mkdir {AGENT}")).unwrap();
        fs::set_permissions(&rootfs, fs::Permissions::from_mode(0o400)).unwrap();
        if OpenOptions::new().write(true).open(&rootfs).is_ok() {
            return;
        }
        let before = fs::read(&rootfs).unwrap();

        let result = check_at_a_start(&rootfs, None);

        assert_matches!(result, Err(RootfsError::RecoveryFailed { detail, .. })
            if detail.contains("could not remove the name"));
        assert!(fs::read(&rootfs).unwrap() == before);
    }

    #[test]
    fn a_damaged_folder_is_repaired_before_its_names_are_taken() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
        damage_as_an_older_version_did(&rootfs);
        damage_folder(&rootfs, "/usr/local/bin", 1020);

        assert_eq!(
            check_at_a_start(&rootfs, None).unwrap(),
            VmShutdownVerdict::Unclean
        );

        assert_file_system_is_whole(&rootfs, "a damaged folder");
    }

    #[test]
    fn a_lookup_that_fails_is_not_an_answer() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        write_into_image(&rootfs, AGENT, b"agent\n", GuestMode::Executable).unwrap();
        run_debugfs(&rootfs, "symlink /loop /loop").unwrap();
        let through_a_file = format!("{AGENT}/name");

        for (path, entry) in [
            ("/usr/local/bin", Entry::Folder),
            ("/usr/local/sbin", Entry::Link),
            (AGENT, Entry::Other),
            ("/usr/local/bin/nothing", Entry::Missing),
            (through_a_file.as_str(), Entry::NoPath),
            ("/loop/name", Entry::NoPath),
        ] {
            assert_eq!(look_up(&rootfs, path).unwrap(), entry, "{path}");
        }

        damage_folder(&rootfs, "/usr/local/bin", 1020);
        assert_matches!(
            look_up(&rootfs, AGENT),
            Err(RootfsError::RecoveryFailed { detail, .. }) if detail.contains("checksum")
        );
    }

    /// What a cut-off start can leave behind without a word to `e2fsck -p`.
    /// `-f -p` refuses the first three.
    const UNFINISHED: [&str; 4] = [
        "the inode of a folder",
        "the block of a folder",
        "the name of a folder",
        "the inode of a file",
    ];

    fn leave_a_write_unfinished(rootfs: &Path, what: &str) {
        let folder = "/etc/firecrab";
        let command = match what {
            "the inode of a folder" => format!("clri <{}>", inode(rootfs, folder)),
            "the name of a folder" => format!("unlink {folder}"),
            "the inode of a file" => format!("clri <{}>", inode(rootfs, "/etc/firecrab/rc.boot")),
            _ => return clear_block(rootfs, folder, 0),
        };
        run_debugfs(rootfs, &command).unwrap();
    }

    fn clear_block(rootfs: &Path, folder: &str, index: usize) {
        let block = block(rootfs, folder, index);
        let mut disk = OpenOptions::new().write(true).open(rootfs).unwrap();
        disk.seek(SeekFrom::Start(block * 1024)).unwrap();
        disk.write_all(&[0; 1024]).unwrap();
    }

    /// A disk that started once, with files of a person, and then a start that
    /// was cut off in its writes. Returns the run of the first start.
    fn cut_off_start(rootfs: &Path, layout: Layout, what: &str) -> Uuid {
        let (_, folders, links) = layout;
        let mut all = folders.to_vec();
        all.extend(["/root", "/root/.ssh"]);
        imported_disk(rootfs, Some("busybox"), &all, links);
        for path in ["/root/.ssh/known_hosts", "/etc/notes"] {
            write_into_image(rootfs, path, b"a person's", GuestMode::Private).unwrap();
        }
        let first = start_after(rootfs, None);
        check_at_a_start(rootfs, Some(first)).unwrap();
        let rc_boot = "/etc/firecrab/rc.boot";
        write_into_image(rootfs, rc_boot, b"boot", GuestMode::Public).unwrap();
        leave_a_write_unfinished(rootfs, what);
        first
    }

    #[test]
    fn a_start_after_one_that_was_cut_off_repairs_the_disk() {
        for layout in [SBIN_LAYOUTS[1], SBIN_LAYOUTS[2]] {
            for what in UNFINISHED {
                let case = format!("{}, {what}", layout.0);
                let directory = tempdir().unwrap();
                let rootfs = directory.path().join("rootfs.ext4");
                let first = cut_off_start(&rootfs, layout, what);
                assert!(rootfs.with_extension("writing").exists(), "{case}");

                let verdict = check_at_a_start(&rootfs, Some(first));

                assert_eq!(verdict.expect(&case), VmShutdownVerdict::Unclean, "{case}");
                specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).expect(&case);
                assert_file_system_is_whole(&rootfs, &case);
                for path in ["/root/.ssh/known_hosts", "/etc/notes"] {
                    assert_eq!(debugfs_cat(&rootfs, path), "a person's", "{case}: {path}");
                }
            }
        }
    }

    /// The content of a mark that applies to a disk that no guest has used.
    const NEVER_MOUNTED: &str = "0000000000\n";

    /// A disk with the folder `/home/me`, whose names are lost while its two
    /// files are still there. Returns the inodes of the files.
    fn disk_with_a_damaged_folder_of_a_person(rootfs: &Path) -> [String; 2] {
        let (_, folders, links) = SBIN_LAYOUTS[1];
        let mut all = folders.to_vec();
        all.extend(["/home", "/home/me"]);
        imported_disk(rootfs, Some("busybox"), &all, links);
        let files = ["/home/me/one", "/home/me/two"].map(|path| {
            write_into_image(rootfs, path, b"a person's", GuestMode::Private).unwrap();
            inode(rootfs, path)
        });
        clear_block(rootfs, "/home/me", 0);
        files
    }

    #[test]
    fn damage_that_is_older_than_the_mark_is_reported_as_unclean() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        let files = disk_with_a_damaged_folder_of_a_person(&rootfs);
        // This start does not see the damage, and it ends before its last step.
        assert_eq!(
            check_at_a_start(&rootfs, None).unwrap(),
            VmShutdownVerdict::Clean
        );
        assert!(rootfs.with_extension("writing").exists());

        let verdict = check_at_a_start(&rootfs, None).unwrap();

        for file in files {
            let found = format!("/lost+found/#{file}");
            assert_eq!(debugfs_cat(&rootfs, &found), "a person's", "{found}");
        }
        assert_eq!(verdict, VmShutdownVerdict::Unclean);
        assert!(last_boot(&rootfs).ends_with(" unclean"));
        assert_file_system_is_whole(&rootfs, "damage that is older than the mark");
    }

    /// `-f -p` repairs this one, by removing the name of the file.
    #[test]
    fn a_lost_file_that_is_older_than_the_mark_is_reported_as_unclean() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/notes", b"a person's", GuestMode::Private).unwrap();
        run_debugfs(&rootfs, &format!("clri <{}>", inode(&rootfs, "/etc/notes"))).unwrap();
        let mut verdicts = Vec::new();
        for _ in 0..2 {
            verdicts.push(check_at_a_start(&rootfs, None).unwrap());
        }

        assert_eq!(look_up(&rootfs, "/etc/notes").unwrap(), Entry::Missing);
        assert_eq!(
            verdicts,
            [VmShutdownVerdict::Clean, VmShutdownVerdict::Unclean]
        );
        assert!(last_boot(&rootfs).ends_with(" unclean"));
    }

    /// Writes begin only after the whole mark is on the host's disk.
    #[test]
    fn a_mark_that_is_not_whole_starts_no_check_of_the_whole_disk() {
        let unfinished = ["", &NEVER_MOUNTED[..4], NEVER_MOUNTED.trim_end(), "later\n"];
        for (content, applies) in unfinished
            .map(|content| (content, false))
            .into_iter()
            .chain([(NEVER_MOUNTED, true)])
        {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            disk_with_a_damaged_folder_of_a_person(&rootfs);
            fs::write(rootfs.with_extension("writing"), content).unwrap();

            check_at_a_start(&rootfs, None).unwrap();

            let found = if applies { 2 } else { 0 };
            assert_eq!(names_in_lost_and_found(&rootfs), found, "{content:?}");
        }
    }

    #[test]
    fn a_damaged_disk_without_the_mark_is_not_repaired_by_force() {
        for layout in [SBIN_LAYOUTS[1], SBIN_LAYOUTS[2]] {
            for what in UNFINISHED {
                // The mark of the files went with the folder's name, and then
                // Fedora's disk counts as one that an older version damaged.
                if layout.0 == "Fedora" && what == "the name of a folder" {
                    continue;
                }
                let case = format!("{}, {what}", layout.0);
                let directory = tempdir().unwrap();
                let rootfs = directory.path().join("rootfs.ext4");
                let first = cut_off_start(&rootfs, layout, what);
                let _ = fs::remove_file(rootfs.with_extension("writing"));

                let result = check_at_a_start(&rootfs, Some(first));

                if what.ends_with("of a folder") && what != "the name of a folder" {
                    assert_matches!(result, Err(RootfsError::RecoveryFailed { .. }), "{case}");
                } else {
                    result.expect(&case);
                }
                assert_eq!(names_in_lost_and_found(&rootfs), 0, "{case}");
            }
        }
    }

    #[test]
    fn a_cut_off_start_does_not_cost_a_person_the_folder_on_a_freed_inode() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for (grows, debugfs_opens_it) in [(false, true), (false, false), (true, true)] {
            let case = format!("grows: {grows}, debugfs opens it: {debugfs_opens_it}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            let mut all = folders.to_vec();
            all.push("/root");
            imported_disk(&rootfs, None, &all, links);
            write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
            let freed = inode(&rootfs, AGENT);
            damage_as_an_older_version_did(&rootfs);
            run_debugfs(&rootfs, "mkdir /root/.ssh").unwrap();
            assert_eq!(inode(&rootfs, "/root/.ssh"), freed, "{case}");
            let hosts = "/root/.ssh/known_hosts";
            write_into_image(&rootfs, hosts, b"a person's", GuestMode::Private).unwrap();
            if !debugfs_opens_it {
                break_a_bitmap_checksum(&rootfs);
            }
            if grows {
                // Nothing else shows now that an older version ran.
                mark_guest_files(&rootfs);
                check_before_growing(&rootfs).expect(&case);
            } else {
                fs::write(rootfs.with_extension("writing"), NEVER_MOUNTED).unwrap();
                check_at_a_start(&rootfs, None).expect(&case);
            }

            assert!(
                stat(&rootfs, "/root/.ssh").contains("Type: directory"),
                "{case}"
            );
            assert_eq!(debugfs_cat(&rootfs, hosts), "a person's", "{case}");
            assert_file_system_is_whole(&rootfs, &case);
        }
    }

    /// debugfs does not make a name that exists, so the second one is changed
    /// into it on the disk. Both show `/root`.
    fn put_the_agents_name_there_twice(rootfs: &Path) {
        const OTHER: &str = "firecrab-guest-agenT";
        for name in [AGENT, &format!("/usr/local/bin/{OTHER}")] {
            run_debugfs(rootfs, &format!("ln /root {name}")).unwrap();
        }
        let start = usize::try_from(block(rootfs, "/usr/local/bin", 0) * 1024).unwrap();
        let mut disk = fs::read(rootfs).unwrap();
        let at = disk[start..start + 1024]
            .windows(OTHER.len())
            .position(|name| name == OTHER.as_bytes())
            .expect("the block has the other name");
        disk[start + at + OTHER.len() - 1] = b't';
        fs::write(rootfs, disk).unwrap();
    }

    /// The first start ends between `-f -p`, which refuses the disk and marks it
    /// as damaged, and `-f -y`: Firecrab's name is there twice, and `unlink`
    /// removes only one.
    #[test]
    fn a_growing_start_that_ends_in_the_full_check_is_followed_by_one_that_works() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for next_start in [
            |disk: &Path| check_at_a_start(disk, None),
            check_before_growing,
        ] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            let mut all = folders.to_vec();
            all.extend(["/root", "/home", "/home/me"]);
            imported_disk(&rootfs, None, &all, links);
            mark_guest_files(&rootfs);
            for path in ["/home/me/one", "/home/me/two"] {
                write_into_image(&rootfs, path, b"a person's", GuestMode::Private).unwrap();
            }
            clear_block(&rootfs, "/home/me", 0);
            put_the_agents_name_there_twice(&rootfs);

            assert_matches!(
                check_before_growing(&rootfs),
                Err(RootfsError::RecoveryFailed { detail, .. })
                    if detail.contains("could not remove the name")
            );
            assert_eq!(names_in_lost_and_found(&rootfs), 0);

            assert_eq!(next_start(&rootfs).unwrap(), VmShutdownVerdict::Unclean);
            assert_eq!(names_in_lost_and_found(&rootfs), 2);
            assert!(last_boot(&rootfs).ends_with(" unclean"));
            assert_file_system_is_whole(&rootfs, "after the second start");
        }
    }

    #[test]
    fn a_damaged_folder_of_firecrabs_names_does_not_end_a_start() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for case in ["it grows", "it grows later", "the start before was cut off"] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            imported_disk(&rootfs, Some("busybox"), folders, links);
            mark_guest_files(&rootfs);
            write_into_image(&rootfs, AGENT, b"agent\n", GuestMode::Executable).unwrap();
            clear_block(&rootfs, "/usr/local/bin", 0);
            if case == "it grows later" {
                for _ in 0..2 {
                    let verdict = check_at_a_start(&rootfs, None).unwrap();
                    assert_eq!(verdict, VmShutdownVerdict::Clean);
                    finish_writes(&rootfs).unwrap();
                }
            }

            let verdict = if case == "the start before was cut off" {
                fs::write(rootfs.with_extension("writing"), NEVER_MOUNTED).unwrap();
                check_at_a_start(&rootfs, None)
            } else {
                check_before_growing(&rootfs)
            };

            assert_eq!(verdict.expect(case), VmShutdownVerdict::Unclean, "{case}");
            assert_file_system_is_whole(&rootfs, case);
            start(&rootfs);
            assert!(stat(&rootfs, AGENT).contains("Type: regular"), "{case}");
            assert_file_system_is_whole(&rootfs, case);
        }
    }

    /// The agent's name is in the first block of its folder, and the second one
    /// is damaged, so the other names cannot be looked up.
    #[test]
    fn a_name_that_shows_a_folder_goes_although_another_cannot_be_looked_up() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for grows in [false, true] {
            let case = format!("grows: {grows}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            let mut all = folders.to_vec();
            all.push("/root");
            imported_disk(&rootfs, None, &all, links);
            mark_guest_files(&rootfs);
            run_debugfs(&rootfs, "mkdir /root/.ssh").unwrap();
            let hosts = "/root/.ssh/known_hosts";
            write_into_image(&rootfs, hosts, b"a person's", GuestMode::Private).unwrap();
            run_debugfs(&rootfs, &format!("ln /root/.ssh {AGENT}")).unwrap();
            let programs: Vec<_> = (0..60)
                .map(|number| format!("symlink /usr/local/bin/a-program-{number} busybox"))
                .collect();
            run_debugfs_commands(&rootfs, &["-w"], &programs).unwrap();
            clear_block(&rootfs, "/usr/local/bin", 1);
            assert_eq!(look_up(&rootfs, AGENT).ok(), Some(Entry::Folder), "{case}");
            look_up(&rootfs, NETWORK_READY_SCRIPT_PATH).unwrap_err();

            let verdict = if grows {
                check_before_growing(&rootfs)
            } else {
                fs::write(rootfs.with_extension("writing"), NEVER_MOUNTED).unwrap();
                check_at_a_start(&rootfs, None)
            };

            assert_eq!(verdict.expect(&case), VmShutdownVerdict::Unclean, "{case}");
            assert_eq!(look_up(&rootfs, AGENT).unwrap(), Entry::Missing, "{case}");
            assert_eq!(debugfs_cat(&rootfs, hosts), "a person's", "{case}");
            assert_file_system_is_whole(&rootfs, &case);
        }
    }

    #[test]
    fn a_folder_that_was_never_written_is_told_from_a_path_that_the_guest_made() {
        for made_by_the_guest in [false, true] {
            let case = format!("made by the guest: {made_by_the_guest}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            real_rootfs_with_guest_dirs(&rootfs);
            let (path, expected) = if made_by_the_guest {
                let path = "/etc/firecrab";
                write_into_image(&rootfs, path, b"a file", GuestMode::Public).unwrap();
                (path, VmShutdownVerdict::Clean)
            } else {
                run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
                let folder = inode(&rootfs, "/etc/firecrab");
                run_debugfs(&rootfs, &format!("clri <{folder}>")).unwrap();
                ("/etc", VmShutdownVerdict::Unclean)
            };

            assert_eq!(check_at_a_start(&rootfs, None).expect(&case), expected);

            assert!(stat(&rootfs, path).contains("Type: "), "{case}");
            assert_file_system_is_whole(&rootfs, &case);
        }
    }

    #[test]
    fn every_start_leaves_the_file_system_whole() {
        let imported = SBIN_LAYOUTS.map(Some);
        for disk in imported.into_iter().chain([None]) {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            let name = match disk {
                Some((name, folders, links)) => {
                    imported_disk(&rootfs, Some("busybox"), folders, links);
                    name
                }
                None => {
                    catalog_disk(&rootfs);
                    "a catalog template"
                }
            };

            for count in 1..=3 {
                start(&rootfs);
                assert_file_system_is_whole(&rootfs, &format!("{name}, start {count}"));
            }
        }
    }

    fn inode(rootfs: &Path, guest_path: &str) -> String {
        stat(rootfs, guest_path)
            .split_ascii_whitespace()
            .nth(1)
            .unwrap_or_else(|| panic!("{guest_path} is missing"))
            .to_owned()
    }

    /// What an older version did at each start: it freed the agent's inode and
    /// left the name, because `/usr/local/sbin` is a link.
    fn damage_as_an_older_version_did(rootfs: &Path) {
        write_into_image(rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
        run_debugfs(rootfs, "rm /usr/local/sbin/firecrab-guest-agent").unwrap();
    }

    /// The state that the kernel leaves once it has read a damaged entry.
    fn record_a_file_system_error(rootfs: &Path) {
        run_debugfs(rootfs, "set_super_value state 2").unwrap();
    }

    #[test]
    fn a_file_that_got_the_inode_of_the_agent_survives_the_next_start() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for kernel_saw_it in [false, true] {
            let case = format!("the kernel saw it: {kernel_saw_it}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            imported_disk(&rootfs, None, folders, links);
            let freed = {
                write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
                inode(&rootfs, AGENT)
            };
            damage_as_an_older_version_did(&rootfs);
            let content = directory.path().join("content");
            fs::write(&content, "a person's work").unwrap();
            run_debugfs(&rootfs, &format!("write {} /etc/notes", content.display())).unwrap();
            assert_eq!(inode(&rootfs, "/etc/notes"), freed, "{case}");
            if kernel_saw_it {
                record_a_file_system_error(&rootfs);
            }

            start(&rootfs);

            assert_eq!(
                debugfs_cat(&rootfs, "/etc/notes"),
                "a person's work",
                "{case}"
            );
            assert!(stat(&rootfs, "/etc/notes").contains("Links: 1 "), "{case}");
            assert_ne!(inode(&rootfs, AGENT), freed, "{case}");
            assert!(debugfs_cat(&rootfs, AGENT).contains("FIRECRAB_USAGE"));
            assert_file_system_is_whole(&rootfs, &case);
        }
    }

    /// `e2fsck` keeps the name that it reads first, and that depends on which of
    /// the two parent folders is older.
    #[test]
    fn a_name_that_points_to_a_folder_is_cleared() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for root_is_older in [true, false] {
            for kernel_saw_it in [false, true] {
                let case =
                    format!("/root is older: {root_is_older}, the kernel saw it: {kernel_saw_it}");
                let directory = tempdir().unwrap();
                let rootfs = directory.path().join("rootfs.ext4");
                let mut all = folders.to_vec();
                all.insert(if root_is_older { 0 } else { all.len() }, "/root");
                imported_disk(&rootfs, None, &all, links);
                write_into_image(&rootfs, AGENT, b"old agent\n", GuestMode::Executable).unwrap();
                let freed = inode(&rootfs, AGENT);
                damage_as_an_older_version_did(&rootfs);
                run_debugfs(&rootfs, "mkdir /root/.ssh").unwrap();
                assert_eq!(inode(&rootfs, "/root/.ssh"), freed, "{case}");
                write_into_image(
                    &rootfs,
                    "/root/.ssh/known_hosts",
                    b"a person's hosts",
                    GuestMode::Private,
                )
                .unwrap();
                if kernel_saw_it {
                    record_a_file_system_error(&rootfs);
                }

                start(&rootfs);

                assert_eq!(inode(&rootfs, "/root/.ssh"), freed, "{case}");
                assert_eq!(
                    debugfs_cat(&rootfs, "/root/.ssh/known_hosts"),
                    "a person's hosts",
                    "{case}"
                );
                assert!(stat(&rootfs, AGENT).contains("Type: regular"), "{case}");
                assert_file_system_is_whole(&rootfs, &case);
            }
        }
    }

    #[test]
    fn the_repair_runs_only_after_an_older_version() {
        let fedora = SBIN_LAYOUTS[2];
        let ubuntu = SBIN_LAYOUTS[1];
        let known = Uuid::new_v4();
        let unknown = Uuid::new_v4();
        for (layout, marked, list, last_run, expected) in [
            (fedora, false, false, None, true),
            (fedora, true, false, None, false),
            (fedora, true, false, Some(unknown), false),
            (fedora, true, true, Some(known), false),
            (fedora, true, true, None, false),
            (fedora, true, true, Some(unknown), true),
            (ubuntu, false, false, None, false),
            (ubuntu, true, true, Some(unknown), false),
        ] {
            let (name, folders, links) = layout;
            let case = format!("{name}, mark: {marked}, list: {list}, {last_run:?}");
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            imported_disk(&rootfs, Some("busybox"), folders, links);
            if marked {
                mark_guest_files(&rootfs);
            }
            if list {
                ensure_guest_dir(&rootfs, "/var/lib/firecrab").unwrap();
                let line = format!("{known} clean\n");
                let path = crate::boot_record::BOOTS_PATH;
                write_into_image(&rootfs, path, line.as_bytes(), GuestMode::Public).unwrap();
            }
            // A full check sets this time, and `e2fsck -p` of a clean disk does not.
            run_debugfs(&rootfs, "set_super_value lastcheck 20000101120000").unwrap();
            let last_checked = || {
                let stats = run_debugfs(&rootfs, "show_super_stats -h").unwrap();
                String::from_utf8_lossy(&stats.stdout)
                    .lines()
                    .find(|line| line.starts_with("Last checked:"))
                    .expect("debugfs prints the last check")
                    .to_owned()
            };
            let before = last_checked();

            check_at_a_start(&rootfs, last_run).unwrap();

            assert_eq!(last_checked() != before, expected, "{case}");
        }
    }

    #[test]
    fn the_repair_after_an_older_version_is_unclean_when_a_check_corrected_something() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        for (damage, expected) in [
            ("none", VmShutdownVerdict::Clean),
            ("of the older version", VmShutdownVerdict::Unclean),
            ("that `-p` repairs", VmShutdownVerdict::Unclean),
        ] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            imported_disk(&rootfs, None, folders, links);
            match damage {
                "none" => {}
                "of the older version" => damage_as_an_older_version_did(&rootfs),
                _ => {
                    for value in ["max_mnt_count 1", "mnt_count 5", "free_inodes_count 7"] {
                        run_debugfs(&rootfs, &format!("set_super_value {value}")).unwrap();
                    }
                }
            }

            let verdict = check_at_a_start(&rootfs, None).unwrap();

            assert_eq!(verdict, expected, "damage: {damage}");
            assert_file_system_is_whole(&rootfs, damage);
        }
    }

    #[test]
    fn a_disk_that_cannot_be_repaired_is_not_written() {
        let (_, folders, links) = SBIN_LAYOUTS[2];
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        imported_disk(&rootfs, None, folders, links);
        // Cut off: smaller than its file system says.
        OpenOptions::new()
            .write(true)
            .open(&rootfs)
            .unwrap()
            .set_len(5 << 20)
            .unwrap();
        let before = fs::read(&rootfs).unwrap();

        let result = check_at_a_start(&rootfs, None);

        assert_matches!(result, Err(RootfsError::RecoveryFailed { .. }));
        // `e2fsck` itself marks the superblock, which ends at byte 2048.
        let after = fs::read(&rootfs).unwrap();
        assert!(after[2048..] == before[2048..]);
    }

    #[test]
    fn specialize_guest_upgrades_old_oci_dhcp_hooks_and_preserves_native_init() {
        for init in ["busybox", "systemd", "openrc"] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            real_rootfs_with_guest_dirs(&rootfs);
            run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
            write_into_image(
                &rootfs,
                crate::oci::provision::INIT_SYSTEM_PATH,
                format!("{init}\n").as_bytes(),
                GuestMode::Public,
            )
            .unwrap();
            write_into_image(
                &rootfs,
                "/etc/firecrab/rc.boot",
                b"native boot runtime\n",
                GuestMode::Executable,
            )
            .unwrap();
            let hook = crate::oci::provision::GUEST_DHCP_SCRIPT;
            write_into_image(
                &rootfs,
                hook,
                b"#!/bin/sh\nip addr flush dev eth0\n",
                GuestMode::Executable,
            )
            .unwrap();

            specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

            let updated = debugfs_cat(&rootfs, hook);
            assert!(updated.contains("ip -4 addr flush"), "{init}: {updated}");
            assert!(!updated.contains("ip addr flush"), "{init}: {updated}");
            let metadata = run_debugfs(&rootfs, &format!("stat {hook}")).unwrap();
            assert!(String::from_utf8_lossy(&metadata.stdout).contains("0755"));
            if init != "busybox" {
                assert_eq!(
                    debugfs_cat(&rootfs, "/etc/firecrab/rc.boot"),
                    crate::oci::provision::boot_script_for(false)
                );
                assert!(
                    !guest_path_exists(&rootfs, "/etc/inittab"),
                    "native init must not receive a BusyBox inittab"
                );
            }
        }
    }

    #[test]
    fn every_start_installs_the_shutdown_scripts() {
        for init in [Some("busybox"), Some("systemd"), Some("openrc"), None] {
            let directory = tempdir().unwrap();
            let rootfs = directory.path().join("rootfs.ext4");
            real_rootfs_with_guest_dirs(&rootfs);
            if let Some(init) = init {
                run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
                for (path, content, mode) in [
                    (INIT_SYSTEM_PATH, format!("{init}\n"), GuestMode::Public),
                    (GUEST_TOOLBOX, "busybox".to_owned(), GuestMode::Executable),
                    // What an older Firecrab left behind is replaced.
                    (GUEST_SHUTDOWN_WORKER, "old\n".to_owned(), GuestMode::Public),
                ] {
                    write_into_image(&rootfs, path, content.as_bytes(), mode).unwrap();
                }
            }
            let shebang = match init {
                Some(_) => "#!/etc/firecrab/busybox sh\n",
                None => "#!/bin/sh\n",
            };

            install_guest_shutdown(&rootfs);

            for (path, script) in [
                (GUEST_SHUTDOWN_ENTRY, SHUTDOWN_ENTRY),
                (GUEST_SHUTDOWN_WORKER, SHUTDOWN_WORKER),
            ] {
                assert!(
                    stat(&rootfs, path).contains("Mode:  0755"),
                    "{init:?} {path}"
                );
                let installed = debugfs_cat(&rootfs, path);
                assert!(installed.starts_with(shebang), "{init:?} {path}");
                assert_eq!(
                    installed.split_once('\n').unwrap().1,
                    script.split_once('\n').unwrap().1,
                    "{init:?} {path}: only the first line depends on the disk"
                );
            }
        }
    }

    /// The host sends `go` to any guest that has the entry script and then
    /// waits. Without the worker nothing would happen in that time.
    #[test]
    fn a_full_disk_never_keeps_the_shutdown_entry_without_its_worker() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        write_into_image(
            &rootfs,
            GUEST_SHUTDOWN_ENTRY,
            SHUTDOWN_ENTRY.as_bytes(),
            GuestMode::Executable,
        )
        .unwrap();
        fill_the_whole_disk(&rootfs);

        install_guest_shutdown(&rootfs);

        assert!(!guest_path_exists(&rootfs, GUEST_SHUTDOWN_WORKER));
        assert!(!guest_path_exists(&rootfs, GUEST_SHUTDOWN_ENTRY));
    }

    #[test]
    fn a_full_disk_keeps_the_shutdown_scripts_of_an_earlier_start() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        // One block each. The current worker needs two, and removing the old
        // one frees only one.
        assert!(SHUTDOWN_WORKER.len() > 1024);
        let earlier = [
            (GUEST_SHUTDOWN_WORKER, "#!/bin/sh\n# earlier worker\n"),
            (GUEST_SHUTDOWN_ENTRY, "#!/bin/sh\n# earlier entry\n"),
        ];
        for (path, script) in earlier {
            write_into_image(&rootfs, path, script.as_bytes(), GuestMode::Executable).unwrap();
        }
        fill_the_whole_disk(&rootfs);

        install_guest_shutdown(&rootfs);

        // The earlier text also proves that the new worker was not written.
        for (path, script) in earlier {
            assert_eq!(debugfs_cat(&rootfs, path), script, "{path}");
            assert!(stat(&rootfs, path).contains("Mode:  0755"), "{path}");
        }
    }

    #[test]
    fn install_guest_fastfetch_copies_the_program_into_a_glibc_disk() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /lib64").unwrap();
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/bin").unwrap();
        write_into_image(
            &rootfs,
            "/lib64/ld-linux-x86-64.so.2",
            b"ldso",
            GuestMode::Executable,
        )
        .unwrap();
        let program = directory.path().join("fastfetch");
        std::fs::write(&program, b"fastfetch-bytes").unwrap();

        install_guest_fastfetch(&rootfs, &program);

        assert_eq!(
            debugfs_cat(&rootfs, crate::oci::fastfetch::GUEST_PATH),
            "fastfetch-bytes"
        );
    }

    #[test]
    fn install_guest_fastfetch_skips_a_disk_without_glibc() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/bin").unwrap();
        let program = directory.path().join("fastfetch");
        std::fs::write(&program, b"fastfetch-bytes").unwrap();

        install_guest_fastfetch(&rootfs, &program);

        assert!(!guest_path_exists(
            &rootfs,
            crate::oci::fastfetch::GUEST_PATH
        ));
    }

    /// Runs the welcome profile in a bash login with `args`, the last one
    /// being the command. A stand-in for fastfetch prints `WELCOME`.
    fn login(args: &[&str], sandbox: Option<&str>) -> String {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempdir().unwrap();
        let fastfetch = directory.path().join("fastfetch");
        fs::write(&fastfetch, "#!/bin/sh\necho WELCOME\n").unwrap();
        fs::set_permissions(&fastfetch, fs::Permissions::from_mode(0o755)).unwrap();
        let profile = directory.path().join("firecrab-welcome.sh");
        fs::write(
            &profile,
            FIRECRAB_WELCOME_PROFILE.replace("/usr/bin/fastfetch", fastfetch.to_str().unwrap()),
        )
        .unwrap();
        let (command, options) = args.split_last().unwrap();
        let mut bash = Command::new("bash");
        bash.args(["--noprofile", "--norc"])
            .args(options)
            .arg(format!(". '{}'; {command}", profile.display()))
            .stdin(std::process::Stdio::null());
        match sandbox {
            Some(name) => bash.env("FIRECRAB_SANDBOX", name),
            None => bash.env_remove("FIRECRAB_SANDBOX"),
        };
        let output = bash.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn the_welcome_appears_only_in_an_interactive_login_that_is_not_firecrab_shell() {
        assert_eq!(login(&["-lc", "printf x"], None), "x");
        assert!(login(&["-lic", "true"], None).contains("WELCOME"));
        assert!(!login(&["-lic", "true"], Some("ubuntu")).contains("WELCOME"));
    }

    #[test]
    fn a_start_marks_which_guest_files_the_disk_has() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        mark_guest_files(&rootfs);

        assert_eq!(debugfs_cat(&rootfs, "/etc/firecrab/guest-files"), "1\n");
        let stat = stat(&rootfs, "/etc/firecrab/guest-files");
        assert!(stat.contains("Mode:  0644"), "{stat}");
    }

    #[test]
    fn specialize_guest_points_serial_console_at_agetty() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        write_into_image(
            &rootfs,
            crate::oci::provision::GUEST_TOOLBOX,
            b"busybox",
            GuestMode::Executable,
        )
        .unwrap();
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/sbin").unwrap();
        run_debugfs(&rootfs, "mkdir /bin").unwrap();
        write_into_image(
            &rootfs,
            "/usr/sbin/agetty",
            b"agetty",
            GuestMode::Executable,
        )
        .unwrap();
        write_into_image(&rootfs, "/bin/bash", b"bash", GuestMode::Executable).unwrap();
        write_into_image(
            &rootfs,
            "/etc/passwd",
            b"root:x:0:0:root:/root:/bin/sh\n",
            GuestMode::Public,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let inittab = debugfs_cat(&rootfs, "/etc/inittab");
        // #223: routed through the agetty wrapper (session-ended banner on
        // respawn), not a bare `respawn:/usr/sbin/agetty` line.
        assert!(
            inittab.contains(&format!(
                "ttyS0::respawn:{} sh {}",
                crate::oci::provision::GUEST_TOOLBOX,
                crate::oci::provision::GUEST_AGETTY_WRAPPER
            )),
            "{inittab}"
        );
        let wrapper = debugfs_cat(&rootfs, crate::oci::provision::GUEST_AGETTY_WRAPPER);
        assert!(
            wrapper.contains("exec /usr/sbin/agetty --autologin root"),
            "{wrapper}"
        );
        assert!(
            wrapper.contains("session ended"),
            "wrapper must print a session-boundary banner on respawn: {wrapper}"
        );
        let passwd = debugfs_cat(&rootfs, "/etc/passwd");
        assert!(
            passwd.contains("root:x:0:0:root:/root:/bin/bash"),
            "{passwd}"
        );
    }

    /// A Firecracker process can be killed before the guest has cleanly
    /// unmounted ext4. The next start must recover that state before its
    /// direct debugfs writes, rather than leaving the filesystem dirty (or
    /// relying on debugfs to handle journal recovery itself).
    #[test]
    fn specialize_guest_recovers_an_unclean_ext4_before_offline_writes() {
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        let output = run_debugfs(&rootfs, "set_super_value state 0").unwrap();
        assert!(
            output.status.success(),
            "failed to mark test rootfs unclean"
        );
        assert_eq!(filesystem_state(&rootfs), "not clean");

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();

        let hostname = firecrab_helper_protocol::network::guest_hostname(id);
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/hostname"),
            format!("{hostname}\n")
        );
        assert_eq!(
            filesystem_state(&rootfs),
            "clean",
            "e2fsck -p must finish recovery before debugfs writes"
        );
    }

    #[test]
    fn specialize_guest_strips_ssh_host_keys_and_random_seed() {
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        let seeded = fs::write(directory.path().join("key.tmp"), b"not-a-real-key").is_ok();
        assert!(seeded);
        for path in ["/etc/ssh/ssh_host_rsa_key", "/var/lib/systemd/random-seed"] {
            let staging = directory.path().join("seed.tmp");
            fs::write(&staging, b"template-shared-secret").unwrap();
            run_debugfs(&rootfs, &format!("write {} {path}", staging.display())).unwrap();
        }

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();

        for path in ["/etc/ssh/ssh_host_rsa_key", "/var/lib/systemd/random-seed"] {
            // debugfs's "cat" prints nothing to stdout for a missing file
            // (the "File not found" message goes to stderr instead), so an
            // empty read confirms the strip actually removed it.
            assert_eq!(
                debugfs_cat(&rootfs, path),
                "",
                "{path} should have been stripped"
            );
        }
    }

    #[test]
    fn specialize_guest_is_idempotent() {
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();
        // debugfs's `write` refuses to overwrite an existing file — this
        // must still succeed the second time (e.g. a VM restarted against
        // an already-specialized disk).
        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();

        let hostname = firecrab_helper_protocol::network::guest_hostname(id);
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/hostname"),
            format!("{hostname}\n")
        );
    }

    #[test]
    fn specialize_guest_tolerates_a_distro_missing_some_strip_paths() {
        // Alpine has no /etc/machine-id or systemd random-seed — none of
        // STRIP_PATHS existing on a given template must not be an error.
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        let status = Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(&rootfs)
            .arg("8M")
            .status()
            .expect("mkfs.ext4 must be installed for this test");
        assert!(status.success());
        run_debugfs(&rootfs, "mkdir /etc").unwrap();

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();
    }

    /// Mirrors the OpenRC seed-and-rewrite coverage below (Ubuntu templates
    /// historically enabled systemd-resolved's stub without installing the
    /// package — this rewrite is how an already-baked image picks up the
    /// `getent`-then-`dig@gateway` fallback without a re-import).
    #[test]
    fn specialize_guest_patches_an_existing_systemd_network_ready_script() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/sbin").unwrap();
        write_into_image(
            &rootfs,
            NETWORK_READY_SCRIPT_PATH,
            b"#!/bin/sh\necho stale placeholder\n",
            GuestMode::Executable,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let script = debugfs_cat(&rootfs, NETWORK_READY_SCRIPT_PATH);
        assert!(
            script.contains("FIRECRAB_NETWORK_READY"),
            "stale script must be rewritten, not left in place: {script}"
        );
        assert!(!script.contains("stale placeholder"), "{script}");
        // Patching an existing script must not also install the fallback
        // unit — the image's own pre-baked unit is the one that runs it.
        assert!(!guest_path_exists(&rootfs, NETWORK_READY_UNIT_PATH));
    }

    /// #224: two live `debian-latest` VM disks had the readiness script on
    /// disk (from an earlier, partial provisioning pass) but no
    /// `multi-user.target.wants` symlink — systemd never started it, so the
    /// guest never attempted DHCP. `patch_network_ready_script` must repair
    /// a missing unit/symlink even when the script already exists, not just
    /// rewrite the script's content.
    #[test]
    fn specialize_guest_repairs_a_stale_disks_missing_network_ready_unit() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/sbin").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system/multi-user.target.wants").unwrap();
        write_into_image(
            &rootfs,
            NETWORK_READY_SCRIPT_PATH,
            b"#!/bin/sh\necho stale placeholder\n",
            GuestMode::Executable,
        )
        .unwrap();
        // The unit file and its enablement symlink are both absent — the
        // exact state found on the two affected VM disks.

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let unit = debugfs_cat(&rootfs, NETWORK_READY_UNIT_PATH);
        assert!(
            unit.contains("ExecStart=/usr/local/sbin/firecrab-network-ready.sh"),
            "{unit}"
        );
        assert!(
            guest_path_exists(&rootfs, NETWORK_READY_UNIT_WANTS_PATH),
            "unit must be (re)enabled, not just (re)written"
        );
    }

    /// Repairing must stay a no-op once the unit is already correctly
    /// enabled — it must not, say, replace a real image's own unit content.
    #[test]
    fn specialize_guest_does_not_disturb_an_already_enabled_network_ready_unit() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/sbin").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system/multi-user.target.wants").unwrap();
        write_into_image(
            &rootfs,
            NETWORK_READY_SCRIPT_PATH,
            b"#!/bin/sh\necho stale placeholder\n",
            GuestMode::Executable,
        )
        .unwrap();
        write_into_image(
            &rootfs,
            NETWORK_READY_UNIT_PATH,
            b"[Unit]\nDescription=the image's own unit\n",
            GuestMode::Public,
        )
        .unwrap();
        ensure_symlink(
            &rootfs,
            NETWORK_READY_UNIT_WANTS_PATH,
            NETWORK_READY_UNIT_PATH,
        )
        .unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let unit = debugfs_cat(&rootfs, NETWORK_READY_UNIT_PATH);
        assert!(
            unit.contains("the image's own unit"),
            "an already-enabled unit must not be overwritten: {unit}"
        );
    }

    /// #220: `nginx-1.27` was never built through `install-*-rootfs.sh`, so
    /// it shipped with neither the readiness script nor its systemd unit —
    /// the host then burned the full `network_ready_timeout` (180s) waiting
    /// for a sentinel the guest had no way to print. An image that has
    /// `/usr/local/sbin` and `/etc/systemd/system` but never baked in either
    /// readiness path must get one installed from scratch.
    #[test]
    fn specialize_guest_installs_a_systemd_network_ready_fallback_when_the_image_shipped_none() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/sbin").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/systemd/system/multi-user.target.wants").unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let script = debugfs_cat(&rootfs, NETWORK_READY_SCRIPT_PATH);
        assert!(script.contains("FIRECRAB_NETWORK_READY"), "{script}");
        assert!(script.contains("FIRECRAB_NETWORK_FAILED"), "{script}");
        let unit = debugfs_cat(&rootfs, NETWORK_READY_UNIT_PATH);
        assert!(
            unit.contains("ExecStart=/usr/local/sbin/firecrab-network-ready.sh"),
            "{unit}"
        );
        assert!(unit.contains("WantedBy=multi-user.target"), "{unit}");
        assert!(
            guest_path_exists(&rootfs, NETWORK_READY_UNIT_WANTS_PATH),
            "unit must be enabled, not just written"
        );
    }

    /// Same gap on an OpenRC (Alpine-style) image: no `/etc/init.d` script,
    /// no runlevel symlink.
    #[test]
    fn specialize_guest_installs_an_openrc_network_ready_fallback_when_the_image_shipped_none() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local").unwrap();
        run_debugfs(&rootfs, "mkdir /usr/local/sbin").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/init.d").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/runlevels").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/runlevels/default").unwrap();

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let script = debugfs_cat(&rootfs, NETWORK_READY_OPENRC_PATH);
        assert!(script.contains("openrc-run"), "{script}");
        assert!(
            guest_path_exists(&rootfs, NETWORK_READY_OPENRC_RUNLEVEL_PATH),
            "service must be enabled in the default runlevel, not just written"
        );
    }

    fn sample_app_service() -> String {
        "#!/bin/sh\n\
         # Firecrab service for the imported image entrypoint (public-docs/guides/oci.md).\n\
         export PATH='/usr/bin'\n\
         export APP_ENV='prod'\n\
         exec '/bin/app'\n"
            .to_owned()
    }

    fn seed_services_d_app(rootfs: &Path, script: &str) {
        run_debugfs(rootfs, "mkdir /etc/firecrab").unwrap();
        run_debugfs(rootfs, "mkdir /etc/firecrab/services.d").unwrap();
        write_into_image(
            rootfs,
            "/etc/firecrab/services.d/app",
            script.as_bytes(),
            GuestMode::Executable,
        )
        .unwrap();
    }

    #[test]
    fn specialize_guest_writes_vm_env_when_services_d_app_exists() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());

        let env = BTreeMap::from([
            ("APP_NAME".to_owned(), "web".to_owned()),
            ("FOO".to_owned(), "bar".to_owned()),
        ]);
        specialize_guest(&rootfs, Uuid::new_v4(), &env).unwrap();

        let script = debugfs_cat(&rootfs, "/etc/firecrab/services.d/app");
        assert!(script.contains("export PATH='/usr/bin'"), "{script}");
        assert!(script.contains("export APP_ENV='prod'"), "{script}");
        assert!(
            script.contains(
                "# >>> firecrab vm env\n\
                 . /etc/firecrab/vm.env\n\
                 # <<< firecrab vm env\n\
                 exec '/bin/app'\n"
            ),
            "{script}"
        );
        let sidecar = debugfs_cat(&rootfs, "/etc/firecrab/vm.env");
        assert!(sidecar.contains("export APP_NAME='web'"), "{sidecar}");
        assert!(sidecar.contains("export FOO='bar'"), "{sidecar}");
        let stat = run_debugfs(&rootfs, "stat /etc/firecrab/vm.env").unwrap();
        assert!(String::from_utf8_lossy(&stat.stdout).contains("Mode:  0600"));
        assert!(!rootfs.with_extension("specialize.tmp").exists());
    }

    #[test]
    fn guest_secret_values_are_literal_shell_data_in_a_private_file() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        let value = "empty='';\n$(printf should-not-run) `printf literal` \\\"한글";
        let env = BTreeMap::from([
            ("PASSWORD".into(), value.into()),
            ("EMPTY".into(), String::new()),
        ]);
        specialize_guest(&rootfs, Uuid::new_v4(), &env).unwrap();
        let sidecar = debugfs_cat(&rootfs, "/etc/firecrab/vm.env");
        let script = debugfs_cat(&rootfs, GUEST_VM_SERVICE);
        assert!(!script.contains("should-not-run"));
        let file = directory.path().join("test.env");
        fs::write(&file, sidecar).unwrap();
        let output = Command::new("/bin/sh")
            .args([
                "-c",
                ". \"$1\"; test -z \"$EMPTY\" || exit 1; printf '%s' \"$PASSWORD\"",
                "test",
            ])
            .arg(&file)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, value.as_bytes());
        assert!(!rootfs.with_extension("specialize.tmp").exists());
    }

    #[test]
    fn s3_guest_credentials_are_private_replaced_on_restart_and_absent_from_launcher() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        assert!(protect_vm_credentials(&rootfs).is_err());
        seed_services_d_app(&rootfs, &sample_app_service());
        let id = Uuid::new_v4();
        for secret in ["first-secret", "replacement-secret"] {
            specialize_guest(
                &rootfs,
                id,
                &BTreeMap::from([
                    ("AWS_SECRET_ACCESS_KEY".into(), secret.into()),
                    ("AWS_SESSION_TOKEN".into(), "session-token".into()),
                    ("FIRECRAB_S3_BUCKET".into(), "test-bucket".into()),
                ]),
            )
            .unwrap();
            protect_vm_credentials(&rootfs).unwrap();
            let launcher = debugfs_cat(&rootfs, GUEST_VM_SERVICE);
            assert!(launcher.contains(". /etc/firecrab/vm.env"));
            assert!(!launcher.contains(secret));
            assert!(debugfs_cat(&rootfs, crate::oci::service::GUEST_VM_ENV_FILE).contains(secret));
        }
        assert!(
            !debugfs_cat(&rootfs, crate::oci::service::GUEST_VM_ENV_FILE).contains("first-secret")
        );
        assert!(!rootfs.with_extension("specialize.tmp").exists());
    }

    #[test]
    fn database_credentials_are_private_and_ca_is_readable_in_real_ext4() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        let private = BTreeMap::from([(
            "DATABASE_URL".into(),
            "postgres://app:private-test-secret@db/app".into(),
        )]);
        let public = BTreeMap::from([("APP_NAME".into(), "web".into())]);
        let files = BTreeMap::from([(
            "/etc/firecrab/database-ca.pem".into(),
            "public-ca-test".into(),
        )]);
        apply_private_service_inputs(&rootfs, &public, &private, &files).unwrap();
        let script = debugfs_cat(&rootfs, GUEST_VM_SERVICE);
        assert!(!script.contains("private-test-secret"));
        assert!(
            debugfs_cat(&rootfs, crate::oci::service::GUEST_VM_ENV_FILE)
                .contains("private-test-secret")
        );
        for (path, mode) in [
            (crate::oci::service::GUEST_VM_ENV_FILE, "0600"),
            ("/etc/firecrab/database-ca.pem", "0644"),
        ] {
            let result = Command::new("debugfs")
                .arg("-R")
                .arg(format!("stat {path}"))
                .arg(&rootfs)
                .output()
                .unwrap();
            let metadata = String::from_utf8_lossy(&result.stdout);
            assert!(metadata.contains(&format!("Mode:  {mode}")), "{metadata}");
        }
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/firecrab/database-ca.pem"),
            "public-ca-test"
        );
    }

    #[test]
    fn rabbitmq_tls_key_is_readable_only_by_the_guest_broker_account() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        write_into_image(
            &rootfs,
            "/etc/passwd",
            b"rabbitmq:x:999:998::/var/lib/rabbitmq:/bin/sh\n",
            GuestMode::Public,
        )
        .unwrap();
        apply_private_service_inputs(
            &rootfs,
            &BTreeMap::new(),
            &BTreeMap::from([("RABBITMQ_NODENAME".into(), "rabbit@10.0.0.2".into())]),
            &BTreeMap::from([(
                "/etc/firecrab/rabbitmq.key".into(),
                "private-broker-key".into(),
            )]),
        )
        .unwrap();
        let output = Command::new("debugfs")
            .arg("-R")
            .arg("stat /etc/firecrab/rabbitmq.key")
            .arg(&rootfs)
            .output()
            .unwrap();
        let metadata = String::from_utf8_lossy(&output.stdout);
        assert!(metadata.contains("Mode:  0400"), "{metadata}");
        assert!(
            metadata.contains("User:   999") && metadata.contains("Group:   998"),
            "{metadata}"
        );
    }

    #[test]
    fn specialize_guest_is_a_noop_when_services_d_app_is_missing() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        let env = BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]);

        specialize_guest(&rootfs, Uuid::new_v4(), &env).unwrap();

        apply_private_service_inputs(
            &rootfs,
            &env,
            &BTreeMap::from([("FIRECRAB_EVENT_SECRET".into(), "unused-secret".into())]),
            &BTreeMap::from([("/etc/firecrab/database-ca.pem".into(), "unused-ca".into())]),
        )
        .unwrap();
        for path in [
            GUEST_VM_SERVICE,
            crate::oci::service::GUEST_VM_ENV_FILE,
            "/etc/firecrab/database-ca.pem",
        ] {
            assert!(!guest_path_exists(&rootfs, path), "{path}");
        }
    }

    #[test]
    fn specialize_guest_vm_env_apply_three_times_is_identical() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        let env = BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]);
        let id = Uuid::new_v4();

        specialize_guest(&rootfs, id, &env).unwrap();
        let first = debugfs_cat(&rootfs, "/etc/firecrab/services.d/app");
        specialize_guest(&rootfs, id, &env).unwrap();
        let second = debugfs_cat(&rootfs, "/etc/firecrab/services.d/app");
        specialize_guest(&rootfs, id, &env).unwrap();
        let third = debugfs_cat(&rootfs, "/etc/firecrab/services.d/app");

        assert_eq!(first, second);
        assert_eq!(second, third);
        assert!(first.contains(". /etc/firecrab/vm.env"), "{first}");
        assert!(first.contains("exec '/bin/app'"), "{first}");
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/firecrab/vm.env"),
            crate::oci::service::render_vm_env_file(&env)
        );
    }

    #[test]
    fn specialize_guest_empty_env_keeps_image_exports_and_exec() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        let script = debugfs_cat(&rootfs, "/etc/firecrab/services.d/app");
        assert!(!script.contains("firecrab vm env"), "{script}");
        assert!(script.contains("export PATH='/usr/bin'"), "{script}");
        assert!(script.contains("exec '/bin/app'"), "{script}");
    }

    #[test]
    fn specialize_guest_rejects_non_utf8_services_d_app() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /etc/firecrab").unwrap();
        run_debugfs(&rootfs, "mkdir /etc/firecrab/services.d").unwrap();
        write_into_image(
            &rootfs,
            "/etc/firecrab/services.d/app",
            b"\xff\xfe not utf-8",
            GuestMode::Executable,
        )
        .unwrap();

        let error = specialize_guest(
            &rootfs,
            Uuid::new_v4(),
            &BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]),
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("failed to read /etc/firecrab/services.d/app"),
            "{message}"
        );
    }

    #[test]
    fn guest_files_get_the_mode_their_caller_chose() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        for (path, mode, want) in [
            ("/etc/a", GuestMode::Public, "Mode:  0644"),
            ("/etc/b", GuestMode::Private, "Mode:  0600"),
            ("/etc/c", GuestMode::Executable, "Mode:  0755"),
        ] {
            write_into_image(&rootfs, path, b"x", mode).unwrap();
            assert!(stat(&rootfs, path).contains(want));
            assert!(stat(&rootfs, path).contains("User:     0"));
        }
    }

    #[test]
    fn ordinary_users_can_read_the_files_a_start_writes() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        specialize_guest(&rootfs, Uuid::new_v4(), &BTreeMap::new()).unwrap();

        for path in [
            "/etc/hostname",
            "/etc/motd",
            "/etc/profile.d/firecrab-locale.sh",
            "/etc/locale.conf",
        ] {
            assert!(stat(&rootfs, path).contains("Mode:  0644"), "{path}");
        }
    }

    #[test]
    fn a_write_that_did_not_fit_is_an_error_and_leaves_no_fragment() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);

        assert!(
            write_into_image(&rootfs, "/etc/big", &vec![7; 16 << 20], GuestMode::Public).is_err()
        );
        assert!(!guest_path_exists(&rootfs, "/etc/big"));
    }

    /// A Firecrab update may ship larger scripts. A user whose disk is full
    /// still has to get into the VM to delete files.
    #[test]
    fn a_full_disk_still_starts_with_the_old_scripts() {
        let directory = tempdir().unwrap();
        let id = Uuid::new_v4();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        for dir in [
            "/usr",
            "/usr/local",
            "/usr/local/sbin",
            "/etc/systemd",
            "/etc/systemd/system",
            "/etc/systemd/system/multi-user.target.wants",
        ] {
            run_debugfs(&rootfs, &format!("mkdir {dir}")).unwrap();
        }
        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();
        let old_agent = "#!/bin/sh\n# old agent\n";
        let old_ready = "#!/bin/sh\n# old readiness\n";
        for (path, script) in [
            (crate::guest_agent::BIN_PATH, old_agent),
            (NETWORK_READY_SCRIPT_PATH, old_ready),
        ] {
            write_into_image(&rootfs, path, script.as_bytes(), GuestMode::Executable).unwrap();
        }
        fill_the_whole_disk(&rootfs);

        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();

        for (path, script) in [
            (crate::guest_agent::BIN_PATH, old_agent),
            (NETWORK_READY_SCRIPT_PATH, old_ready),
        ] {
            assert_eq!(debugfs_cat(&rootfs, path), script, "{path}");
            assert!(stat(&rootfs, path).contains("Mode:  0755"), "{path}");
        }
        let hostname = firecrab_helper_protocol::network::guest_hostname(id);
        assert_eq!(
            debugfs_cat(&rootfs, "/etc/hostname"),
            format!("{hostname}\n"),
            "a file that still fits is refreshed as usual"
        );
    }

    #[test]
    fn credentials_that_do_not_fit_stop_the_start_and_name_the_full_disk() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        let id = Uuid::new_v4();
        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();
        fill_the_whole_disk(&rootfs);

        let env = BTreeMap::from([("TOKEN".to_owned(), "x".repeat(4096))]);
        let error = specialize_guest(&rootfs, id, &env).unwrap_err().to_string();

        assert!(error.contains("guest disk is full"), "{error}");
        assert!(error.contains("/etc/firecrab/vm.env"), "{error}");
    }

    /// Leaves about 1.4 MiB free on the 8 MiB image. The filler is not zero
    /// because debugfs stores zero blocks as holes.
    fn fill_most_of_the_disk(rootfs: &Path) {
        write_into_image(rootfs, "/etc/fill", &vec![1; 5 << 20], GuestMode::Public).unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/a", b"old", GuestMode::Public).unwrap();
        fill_most_of_the_disk(&rootfs);

        assert!(write_into_image(&rootfs, "/etc/a", &vec![7; 2 << 20], GuestMode::Public).is_err());
        assert_eq!(debugfs_cat(&rootfs, "/etc/a"), "old");
    }

    /// The allocation bitmap is damaged and has no free block left, while the
    /// superblock still promises megabytes.
    #[test]
    fn a_write_that_fails_despite_free_space_keeps_the_old_file() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/a", b"old", GuestMode::Public).unwrap();
        run_debugfs(&rootfs, "setb 1 8191").unwrap();
        let stats = run_debugfs(&rootfs, "show_super_stats -h").unwrap();
        let stats = String::from_utf8_lossy(&stats.stdout).into_owned();
        let free_blocks: u64 = stats
            .lines()
            .find_map(|line| line.strip_prefix("Free blocks:"))
            .and_then(|count| count.trim().parse().ok())
            .unwrap();
        assert!(free_blocks > 4096, "{stats}");

        let error = write_into_image(&rootfs, "/etc/a", &[7; 8192], GuestMode::Public)
            .unwrap_err()
            .to_string();

        assert_eq!(debugfs_cat(&rootfs, "/etc/a"), "old");
        assert!(!error.contains("guest disk is full"), "{error}");
    }

    /// Claims 1 TiB without using a block, as a guest's root user could.
    fn make_huge(rootfs: &Path, guest_path: &str) {
        run_debugfs(
            rootfs,
            &format!("set_inode_field {guest_path} size {}", 1_u64 << 40),
        )
        .unwrap();
        assert!(stat(rootfs, guest_path).contains("Size: 1099511627776"));
    }

    #[test]
    fn an_old_file_above_the_limit_is_replaced_without_being_saved() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/motd", b"old", GuestMode::Public).unwrap();
        make_huge(&rootfs, "/etc/motd");

        assert!(matches!(
            read_guest_file(&rootfs, "/etc/motd").unwrap(),
            OldFile::TooLarge {
                size: 0x100_0000_0000
            }
        ));
        write_into_image(&rootfs, "/etc/motd", b"new", GuestMode::Public).unwrap();

        assert_eq!(debugfs_cat(&rootfs, "/etc/motd"), "new");
    }

    #[test]
    fn an_old_file_is_saved_up_to_exactly_the_limit() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        // Zeros become holes, so these fit on the 8 MiB image.
        let mut content = vec![0; OLD_FILE_LIMIT as usize];
        write_into_image(&rootfs, "/etc/a", &content, GuestMode::Public).unwrap();
        assert!(
            matches!(read_guest_file(&rootfs, "/etc/a").unwrap(), OldFile::Saved(file) if file.content == content)
        );

        content.push(0);
        write_into_image(&rootfs, "/etc/a", &content, GuestMode::Public).unwrap();
        assert!(matches!(
            read_guest_file(&rootfs, "/etc/a").unwrap(),
            OldFile::TooLarge { .. }
        ));
    }

    #[test]
    fn a_passwd_above_the_limit_is_left_alone() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(
            &rootfs,
            "/etc/passwd",
            b"root:x:0:0::/root:/bin/sh\n",
            GuestMode::Public,
        )
        .unwrap();
        make_huge(&rootfs, "/etc/passwd");

        set_image_root_shell(&rootfs, "/bin/bash");

        assert!(stat(&rootfs, "/etc/passwd").contains("Size: 1099511627776"));
    }

    #[test]
    fn a_wrong_size_alone_is_reported_with_both_sizes() {
        let stat = "Inode: 14   Type: regular    Mode:  0644   Flags: 0x80000\n\
                    User:     0   Group:     0   Project:     0   Size: 3\n";
        let stdout = format!("Allocated inode: 14\n{stat}");

        assert_eq!(
            write_problem(&stdout, "debugfs 1.47.4 (6-Mar-2025)\n", 3),
            None
        );
        let problem = write_problem(&stdout, "debugfs 1.47.4 (6-Mar-2025)\n", 5).unwrap();

        assert!(problem.contains("5 bytes"), "{problem}");
        assert!(problem.contains("3 bytes"), "{problem}");
    }

    /// A broker key belongs to the broker's account. Putting it back as a
    /// root file, or as a public one, would be a second failure.
    #[test]
    fn a_failed_write_keeps_the_old_mode_and_owner() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/key", b"secret", GuestMode::Private).unwrap();
        for field in ["mode 0100400", "uid 999", "gid 998"] {
            run_debugfs(&rootfs, &format!("set_inode_field /etc/key {field}")).unwrap();
        }
        fill_most_of_the_disk(&rootfs);

        assert!(
            write_into_image(&rootfs, "/etc/key", &vec![7; 2 << 20], GuestMode::Public).is_err()
        );

        assert_eq!(debugfs_cat(&rootfs, "/etc/key"), "secret");
        let stat = stat(&rootfs, "/etc/key");
        assert!(stat.contains("Mode:  0400"), "{stat}");
        assert!(stat.contains("User:   999"), "{stat}");
        assert!(stat.contains("Group:   998"), "{stat}");
        assert!(!rootfs.with_extension("specialize.tmp").exists());
    }

    /// debugfs prints an owner id of 2^31 or more as a negative number.
    #[test]
    fn a_file_with_a_very_large_owner_id_is_replaced_and_put_back() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(&rootfs, "/etc/a", b"old", GuestMode::Public).unwrap();
        for field in ["uid 4294967294", "gid 2147483648"] {
            run_debugfs(&rootfs, &format!("set_inode_field /etc/a {field}")).unwrap();
        }
        assert!(stat(&rootfs, "/etc/a").contains("Group: -2147483648"));

        assert!(write_into_image(&rootfs, "/etc/a", &vec![7; 9 << 20], GuestMode::Public).is_err());
        let Ok(OldFile::Saved(kept)) = read_guest_file(&rootfs, "/etc/a") else {
            panic!("the old file must be put back");
        };
        assert_eq!(kept.content, b"old");
        assert_eq!((kept.stat.uid, kept.stat.gid), (4294967294, 2147483648));

        write_into_image(&rootfs, "/etc/a", b"new", GuestMode::Public).unwrap();
        assert_eq!(debugfs_cat(&rootfs, "/etc/a"), "new");
    }

    #[test]
    fn a_file_is_missing_only_when_debugfs_says_so() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        for path in ["/etc/none", "/none/none"] {
            assert!(matches!(
                read_guest_file(&rootfs, path),
                Ok(OldFile::Missing)
            ));
        }
        fs::write(&rootfs, vec![0; 1 << 20]).unwrap();
        assert!(read_guest_file(&rootfs, "/etc/none").is_err());
    }

    /// A generated file is worth nothing by itself, so damage to the old one
    /// must not stop every later start. The guest's own content must stay.
    #[test]
    fn an_unreadable_old_file_is_replaced_only_when_firecrab_generates_it() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        for path in ["/etc/generated", "/etc/fstab"] {
            write_into_image(&rootfs, path, b"old", GuestMode::Public).unwrap();
            run_debugfs(&rootfs, &format!("set_inode_field {path} block[0] 0x1234")).unwrap();
            assert!(read_guest_file(&rootfs, path).is_err());
        }

        write_into_image(&rootfs, "/etc/generated", b"new", GuestMode::Public).unwrap();
        assert_eq!(debugfs_cat(&rootfs, "/etc/generated"), "new");

        let error = rewrite_in_image(&rootfs, "/etc/fstab", b"new", GuestMode::Public)
            .unwrap_err()
            .to_string();
        assert!(error.contains("could not read all 3 bytes"), "{error}");
        assert!(stat(&rootfs, "/etc/fstab").contains("Size: 3"));
        assert_ne!(debugfs_cat(&rootfs, "/etc/fstab"), "new");
    }

    #[test]
    fn a_damaged_env_file_is_replaced_at_the_next_start() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        seed_services_d_app(&rootfs, &sample_app_service());
        let id = Uuid::new_v4();
        specialize_guest(&rootfs, id, &BTreeMap::new()).unwrap();
        let path = crate::oci::service::GUEST_VM_ENV_FILE;
        run_debugfs(&rootfs, &format!("set_inode_field {path} block[0] 0x1234")).unwrap();
        assert!(read_guest_file(&rootfs, path).is_err());

        let env = BTreeMap::from([("TOKEN".to_owned(), "new".to_owned())]);
        specialize_guest(&rootfs, id, &env).unwrap();

        assert!(debugfs_cat(&rootfs, path).contains("TOKEN"));
        assert!(stat(&rootfs, path).contains("Mode:  0600"));
    }

    #[test]
    fn a_symlinked_passwd_is_left_alone() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        run_debugfs(&rootfs, "mkdir /usr").unwrap();
        write_into_image(
            &rootfs,
            "/usr/passwd",
            b"root:x:0:0::/root:/bin/sh\nme:x:1000:1000::/home/me:/bin/sh\n",
            GuestMode::Public,
        )
        .unwrap();
        run_debugfs(&rootfs, "symlink /etc/passwd ../usr/passwd").unwrap();

        set_image_root_shell(&rootfs, "/bin/bash");

        assert!(stat(&rootfs, "/etc/passwd").contains("Type: symlink"));
        assert!(debugfs_cat(&rootfs, "/usr/passwd").contains("me:x:1000"));
    }

    #[test]
    fn dump_from_image_extracts_a_file_written_earlier() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        write_into_image(
            &rootfs,
            "/etc/payload",
            b"hello from the guest disk\n",
            GuestMode::Public,
        )
        .unwrap();

        let dest_dir = tempdir().unwrap();
        let dest = dest_dir.path().join("payload.out");
        dump_from_image(&rootfs, "/etc/payload", &dest).unwrap();

        assert_eq!(fs::read(&dest).unwrap(), b"hello from the guest disk\n");
    }

    #[test]
    fn dump_from_image_fails_clearly_for_a_missing_guest_path() {
        let directory = tempdir().unwrap();
        let rootfs = directory.path().join("rootfs.ext4");
        real_rootfs_with_guest_dirs(&rootfs);
        let dest_dir = tempdir().unwrap();
        let dest = dest_dir.path().join("missing.out");

        let error = dump_from_image(&rootfs, "/etc/does-not-exist", &dest);

        assert!(error.is_err());
    }
}
