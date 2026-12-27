use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown, symlink};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use rustix::mount::{MountFlags, MountPropagationFlags, mount, mount_bind, mount_change};
use rustix::runtime_5edd8d90a46b646a::{
    How, KernelSigSet, Signal, kernel_sigpending, kernel_sigprocmask,
};
use rustix::thread::{UnshareFlags, unshare_unsafe};

pub const DIR: &str = "/run/fc-screen-user";
pub const PROFILE: &str = "/run/fc-screen-user/profile";
const HOME: &str = "/var/lib/fc-screen";
const BUS: &str = "unix:path=/run/fc-screen-user/bus";
const POLICY: &str = "/run/fc-screen-policy";
const POLICIES: &str = r#"{"policies":{
    "PasswordManagerEnabled":false,
    "OfferToSaveLogins":false,
    "DisablePasswordReveal":true,
    "DisableDeveloperTools":true,
    "BlockAboutConfig":true,
    "BlockAboutAddons":true,
    "DisableFirefoxAccounts":true,
    "DisableTelemetry":true,
    "SearchSuggestEnabled":false,
    "DisableFirefoxStudies":true,
    "DontCheckDefaultBrowser":true,
    "OverrideFirstRunPage":"",
    "OverridePostUpdatePage":""
}}"#;

#[derive(Clone, Copy)]
pub struct User {
    pub uid: u32,
    gid: u32,
}

pub fn user() -> Option<User> {
    let home = fs::symlink_metadata(HOME).ok()?;
    if !home.is_dir() || home.mode() & 0o777 != 0o700 {
        return None;
    }
    let accounts = fs::read_to_string("/etc/passwd").ok()?;
    let line = accounts.lines().find(|l| l.starts_with("fc-screen:"))?;
    let [_, _, uid, gid, _, directory, shell] = line.split(':').collect::<Vec<_>>()[..] else {
        return None;
    };
    let uid = uid.parse().ok()?;
    let gid = gid.parse().ok()?;
    (uid > 0
        && gid > 0
        && uid == home.uid()
        && directory == HOME
        && matches!(shell.rsplit('/').next(), Some("false" | "nologin")))
    .then_some(User { uid, gid })
}

const STOP: [Signal; 3] = [Signal::TERM, Signal::INT, Signal::HUP];

pub fn stopping() -> bool {
    let pending = kernel_sigpending();
    STOP.into_iter().any(|sig| pending.contains(sig))
}

fn stop_signals() -> KernelSigSet {
    let mut set = KernelSigSet::empty();
    for sig in STOP {
        set.insert(sig);
    }
    set
}

impl User {
    pub fn command(self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.uid(self.uid)
            .gid(self.gid)
            .current_dir(HOME)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", HOME)
            .env("USER", "fc-screen")
            .env("LOGNAME", "fc-screen")
            .env("XDG_RUNTIME_DIR", DIR)
            .env("DBUS_SESSION_BUS_ADDRESS", BUS)
            .env("LC_ALL", "C.UTF-8")
            .env("MOZ_ENABLE_WAYLAND", "1")
            .env("GDK_BACKEND", "wayland")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let parent = rustix::process::getpid();
        let signals = stop_signals();
        // SAFETY: In this single child only, restore the default termination signals.
        // sigprocmask, prctl and getppid here are direct Linux syscalls.
        unsafe {
            cmd.pre_exec(move || {
                kernel_sigprocmask(How::UNBLOCK, Some(&signals))?;
                rustix::process::set_parent_process_death_signal(Some(
                    rustix::process::Signal::KILL,
                ))?;
                if rustix::process::getppid() != Some(parent) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(())
            });
        }
        cmd
    }
}

// A minimal image may not even have /etc/firefox. Build mount points in /run
// and attach the finished tree only inside this process's mount namespace.
fn policies(user: User) -> io::Result<()> {
    // SAFETY: Only the mount namespace changes, before we start other threads.
    unsafe {
        unshare_unsafe(UnshareFlags::NEWNS)?;
    }
    mount_change(
        "/",
        MountPropagationFlags::PRIVATE | MountPropagationFlags::REC,
    )?;
    let base = Path::new(POLICY);
    if !base.exists() {
        DirBuilder::new().mode(0o700).create(base)?;
    }
    let meta = fs::symlink_metadata(base)?;
    if !meta.is_dir() || meta.uid() != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    mount(
        "tmpfs",
        base,
        "tmpfs",
        MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC,
        c"size=2m,mode=700",
    )?;
    // Some sandbox boots leave the public account list readable by root only.
    // D-Bus needs a name for its own uid. Expose just that record in this namespace.
    if fs::metadata("/etc/passwd")?.mode() & 4 == 0 {
        let entry = base.join("account");
        fs::write(
            &entry,
            format!(
                "fc-screen:x:{}:{}:Screen:{HOME}:/bin/false\n",
                user.uid, user.gid
            ),
        )?;
        fs::set_permissions(&entry, fs::Permissions::from_mode(0o644))?;
        mount_bind(entry, "/etc/passwd")?;
    }
    let policies = base.join("policies");
    fs::create_dir(&policies)?;
    let file = policies.join("policies.json");
    fs::write(&file, POLICIES)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    fs::set_permissions(&policies, fs::Permissions::from_mode(0o755))?;
    let missing_hosts =
        matches!(fs::symlink_metadata("/etc/hosts"), Err(e) if e.kind() == io::ErrorKind::NotFound);
    if missing_hosts || !Path::new("/etc/firefox/policies").is_dir() {
        let tree = base.join("etc");
        fs::create_dir_all(tree.join("firefox/policies"))?;
        if missing_hosts {
            File::create(tree.join("hosts"))?;
        }
        for path in [&tree, &tree.join("firefox")] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        for entry in fs::read_dir("/etc")? {
            let entry = entry?;
            let dst = tree.join(entry.file_name());
            if entry.file_name() == "firefox" {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                symlink(fs::read_link(entry.path())?, dst)?;
            } else {
                if kind.is_dir() {
                    fs::create_dir(&dst)?;
                } else {
                    File::create(&dst)?;
                }
                mount_bind(entry.path(), dst)?;
            }
        }
        rustix::mount::mount_bind_recursive(tree, "/etc")?;
    }
    mount_bind(policies, "/etc/firefox/policies")?;
    Ok(())
}

fn local_hosts() -> io::Result<()> {
    const LIMIT: u64 = 1024 * 1024;
    let hosts = Path::new("/etc/hosts");
    let meta = fs::symlink_metadata(hosts)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Ok(());
    }
    let mut original = Vec::new();
    File::open(hosts)?
        .take(LIMIT + 1)
        .read_to_end(&mut original)?;
    if original.len() as u64 > LIMIT {
        return Ok(());
    }
    let name = fs::read_to_string("/proc/sys/kernel/hostname")?;
    let local = Path::new(POLICY).join("hosts");
    fs::write(&local, crate::profile::hosts(original, name.trim()))?;
    fs::set_permissions(&local, fs::Permissions::from_mode(0o644))?;
    mount_bind(local, hosts)?;
    Ok(())
}

pub struct Session {
    pub user: User,
    bus: Option<Child>,
    pub policies: bool,
}

impl Session {
    pub fn start(size: crate::Point) -> io::Result<Self> {
        let user = user().ok_or_else(|| io::Error::other("Set up the fc-screen user first."))?;
        // SAFETY: serve is still single threaded. It handles only TERM, INT and HUP
        // by checking pending signals and runs no other handlers for them.
        unsafe {
            kernel_sigprocmask(How::BLOCK, Some(&stop_signals()))?;
        }
        if let Ok(m) = fs::symlink_metadata(DIR) {
            if !m.is_dir() || (m.uid() != user.uid && m.uid() != 0) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            fs::remove_dir_all(DIR)?;
        }
        DirBuilder::new().mode(0o700).create(DIR)?;
        let mut s = Session {
            user,
            bus: None,
            policies: crate::profile::configure(|| policies(user), local_hosts),
        };
        crate::profile::create(Path::new(PROFILE), user.uid, user.gid)?;
        let (w, h) = size;
        fs::write(
            crate::CONFIG,
            format!(
                "output HEADLESS-1 mode --custom {w}x{h}\noutput HEADLESS-1 bg #F7F6F3 solid_color\nxwayland disable\ndefault_border none\nworkspace_layout tabbed\nfor_window [app_id=\".*\"] fullscreen enable\n"
            ),
        )?;
        for p in [crate::CONFIG, DIR] {
            chown(p, Some(user.uid), Some(user.gid))?;
        }
        let mut bus = user
            .command("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--nopidfile",
                &format!("--address={BUS}"),
            ])
            .spawn()?;
        for _ in 0..100 {
            if bus.try_wait()?.is_some() {
                return Err(io::Error::other("Could not start the screen session bus."));
            }
            if Path::new("/run/fc-screen-user/bus").exists() {
                s.bus = Some(bus);
                return Ok(s);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = bus.kill();
        let _ = bus.wait();
        Err(io::Error::other("The screen session bus did not start."))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(bus) = &mut self.bus {
            let _ = bus.kill();
            let _ = bus.wait();
        }
        let _ = fs::remove_dir_all(DIR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::PREFS;
    #[test]
    fn the_browser_does_not_offer_to_keep_sign_ins_or_open_developer_tools() {
        let value: serde_json::Value = serde_json::from_str(POLICIES).unwrap();
        for name in [
            "BlockAboutConfig",
            "BlockAboutAddons",
            "DisableDeveloperTools",
            "DisablePasswordReveal",
        ] {
            assert_eq!(value["policies"][name], true);
        }
        assert_eq!(value["policies"]["PasswordManagerEnabled"], false);
        for name in ["signon.rememberSignons", "signon.autofillForms"] {
            assert!(PREFS.contains(&format!("user_pref(\"{name}\", false);")));
        }
        assert!(PREFS.contains("user_pref(\"devtools.policy.disabled\", true);"));
    }
}
