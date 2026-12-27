//! Guest `sshd` service script and config drop-in.

/// Guest service that runs `sshd -D` after first-boot packages.
pub const GUEST_SSHD_SERVICE: &str = "/etc/firecrab/services.d/sshd";

/// Drop-in loaded by OpenSSH 8+; the service also passes `-o` flags.
pub const GUEST_SSHD_DROPIN: &str = "/etc/ssh/sshd_config.d/50-firecrab.conf";

/// The operator's public key for logins as any guest user. Users can read this
/// folder, so no private key may ever go there.
pub const GUEST_SHARED_AUTHORIZED_KEYS: &str = "/etc/firecrab/ssh/authorized_keys";

/// Guest `services.d/sshd` body. Host keys are already on disk; `-A` fills
/// any extra types. Distroless images without a binary exit 0.
///
/// An OCI import extracts the image tree unprivileged, so guest paths keep
/// the host user's uid. sshd rejects both of the directories that matters
/// for: it exits at startup when the privilege-separation directory is not
/// root-owned, and StrictModes refuses the key when `/root` is not.
pub fn sshd_service_script() -> String {
    r#"#!/etc/firecrab/busybox sh
# Firecrab: start sshd with key-only root login (issue #181).
BB=/etc/firecrab/busybox
$BB mkdir -p /run/sshd /root/.ssh
if [ ! -x /usr/sbin/sshd ]; then
  echo "FIRECRAB_SSHD skipped: no /usr/sbin/sshd" >/dev/console
  exit 0
fi
# An unprivileged import left these owned by the host user; sshd refuses to
# start on a privsep directory it does not own, and refuses the key under a
# home directory it does not own.
for dir in /var/lib/empty /var/empty /run/sshd; do
  [ -d "$dir" ] || continue
  $BB chown 0:0 "$dir" 2>/dev/null
  $BB chmod go-w "$dir" 2>/dev/null
done
$BB chown 0:0 /root /root/.ssh /root/.ssh/authorized_keys 2>/dev/null
$BB chmod 700 /root/.ssh
$BB chmod 600 /root/.ssh/authorized_keys 2>/dev/null
# For the shared key, sshd checks every folder above it too.
$BB chown 0:0 /etc/firecrab /etc/firecrab/ssh /etc/firecrab/ssh/authorized_keys 2>/dev/null
$BB chmod 755 /etc/firecrab /etc/firecrab/ssh 2>/dev/null
$BB chmod 644 /etc/firecrab/ssh/authorized_keys 2>/dev/null
/usr/bin/ssh-keygen -A >/dev/null 2>&1
# Keep authentication records out of the interactive serial console.
previous_umask=$(umask)
umask 077
log_dir=/var/log/firecrab
log_file="$log_dir/sshd.log"
if ! $BB mkdir -p "$log_dir" || ! $BB touch "$log_file"; then
  echo "FIRECRAB_SSHD failed: cannot create authentication log" >&2
  exit 1
fi
$BB chown 0:0 "$log_dir" "$log_file" || exit 1
$BB chmod 700 "$log_dir" || exit 1
$BB chmod 600 "$log_file" || exit 1
umask "$previous_umask"
# With -f, sshd skips the distribution's PAM defaults. A locked root account
# on Fedora and Rocky needs PAM's account checks even for public keys.
set --
if [ -r /etc/os-release ]; then
  while IFS= read -r field; do
    case "$field" in
      ID=fedora|ID='"fedora"'|ID="'fedora'"|ID=rocky|ID='"rocky"'|ID="'rocky'")
        set -- -o UsePAM=yes -o AuthenticationMethods=publickey -o KbdInteractiveAuthentication=no
        break ;;
    esac
  done < /etc/os-release
fi
exec /usr/sbin/sshd -D -E "$log_file" \
  -f /etc/ssh/sshd_config.d/50-firecrab.conf \
  -o PermitRootLogin=prohibit-password \
  -o PasswordAuthentication=no \
  -o PubkeyAuthentication=yes \
  -o 'AuthorizedKeysFile=/etc/firecrab/ssh/authorized_keys /root/.ssh/authorized_keys' \
  -o 'Subsystem=sftp internal-sftp' \
  -o AcceptEnv=COLORTERM "$@"
"#
    .to_owned()
}

/// sshd_config.d contents matching the `-o` flags, except `Subsystem`: the
/// default sshd of a catalog disk reads this file beside its own settings, and
/// an older one may refuse to start when `Subsystem` appears twice.
pub fn sshd_dropin() -> &'static [u8] {
    b"PermitRootLogin prohibit-password\n\
PasswordAuthentication no\n\
PubkeyAuthentication yes\n\
AuthorizedKeysFile /etc/firecrab/ssh/authorized_keys /root/.ssh/authorized_keys\n\
AcceptEnv COLORTERM\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// sshd refuses to start when its privilege-separation directory is
    /// not root-owned, and refuses the key when `/root` is not either —
    /// both are uid 1000 on a tree an unprivileged OCI import extracted.
    #[test]
    fn sshd_service_script_repairs_ownership_an_unprivileged_import_left_behind() {
        let script = sshd_service_script();
        assert!(script.contains("/var/lib/empty"), "{script}");
        assert!(script.contains("/var/empty"), "{script}");
        assert!(script.contains("chown 0:0 /root /root/.ssh"), "{script}");
        assert!(
            script.find("chown").unwrap() < script.find("exec /usr/sbin/sshd").unwrap(),
            "ownership has to be fixed before sshd starts"
        );
    }

    #[test]
    fn sshd_service_script_is_key_only_and_skips_without_binary() {
        let script = sshd_service_script();
        assert!(script.contains("PermitRootLogin=prohibit-password"));
        assert!(script.contains("PasswordAuthentication=no"));
        assert!(script.contains("no /usr/sbin/sshd"));
        assert!(script.contains("ssh-keygen -A"));
        assert!(script.contains("exec /usr/sbin/sshd -D"));
        assert!(script.contains("-f /etc/ssh/sshd_config.d/50-firecrab.conf"));
        assert!(script.starts_with("#!/etc/firecrab/busybox sh\n"));
    }

    #[cfg(unix)]
    #[test]
    fn authentication_records_go_to_a_private_file_instead_of_the_terminal() {
        use std::{
            fs,
            os::unix::fs::PermissionsExt,
            process::Command,
            time::{SystemTime, UNIX_EPOCH},
        };
        let root = std::env::temp_dir().join(format!(
            "firecrab-sshd-log-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let executable = |name: &str, body: &str| {
            let path = root.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            path.to_string_lossy().into_owned()
        };
        // Ownership repair is exercised separately; this fixture must never chown host paths.
        let busybox = executable(
            "busybox",
            "#!/bin/sh\ncommand=$1; shift\n[ \"$command\" != chown ] || exit 0\nexec \"$command\" \"$@\"\n",
        );
        let keygen = executable("keygen", "#!/bin/sh\nexit 0\n");
        let daemon = executable(
            "sshd",
            "#!/bin/sh\n[ \"$(umask)\" = 0027 ] || exit 22\nwhile [ $# -gt 0 ]; do\n case \"$1\" in -e) exit 20;; -E) shift; log=$1;; esac\n shift\ndone\n[ -n \"${log-}\" ] || exit 21\nprintf 'Accepted publickey\\nFailed publickey\\nReceived disconnect\\n' >> \"$log\"\n",
        );
        let script = sshd_service_script()
            .replace("/etc/firecrab/busybox", &busybox)
            .replace("/usr/bin/ssh-keygen", &keygen)
            .replace("/usr/sbin/sshd", &daemon);
        let script = [
            "/root",
            "/run/sshd",
            "/var/lib/empty",
            "/var/empty",
            "/var/log/firecrab",
            "/etc/firecrab",
            "/dev/console",
        ]
        .into_iter()
        .fold(script, |s, path| {
            s.replace(
                path,
                root.join(path.trim_start_matches('/')).to_str().unwrap(),
            )
        });
        let service = root.join("service");
        fs::write(&service, script).unwrap();
        let result = Command::new("/bin/sh")
            .args(["-c", "umask 027; exec /bin/sh \"$1\"", "qa"])
            .arg(service)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
        let log = root.join("var/log/firecrab/sshd.log");
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            "Accepted publickey\nFailed publickey\nReceived disconnect\n"
        );
        assert_eq!(
            fs::metadata(&log).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(log.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn sshd_gets_each_option_as_one_argument() {
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};
        let directory = tempfile::tempdir().unwrap();
        let executable = |name: &str, body: &str| {
            let path = directory.path().join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            path.to_string_lossy().into_owned()
        };
        // The key paths stay real because they are what is tested, so this
        // busybox must do nothing: CI runs as root and has a real /root/.ssh.
        let nothing = executable("nothing", "#!/bin/sh\nexit 0\n");
        let daemon = executable("sshd", "#!/bin/sh\nprintf '%s\\n' \"$@\"\n");
        let release = directory.path().join("os-release");
        let script = sshd_service_script()
            .replace("/etc/os-release", release.to_str().unwrap())
            .replace("/etc/firecrab/busybox", &nothing)
            .replace("/usr/bin/ssh-keygen", &nothing)
            .replace("/usr/sbin/sshd", &daemon);

        let options = |id: &str| {
            fs::write(&release, format!("ID={id}\nID_LIKE=fedora\n")).unwrap();
            let output = Command::new("/bin/sh")
                .args(["-c", &script])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let stdout = options("debian");
        for id in ["ubuntu", "alpine", "opensuse-leap"] {
            assert_eq!(options(id), stdout);
        }
        assert!(!stdout.contains("UsePAM="));
        for id in ["fedora", "\"fedora\"", "rocky", "\"rocky\""] {
            let args = options(id);
            for option in [
                "UsePAM=yes",
                "AuthenticationMethods=publickey",
                "PasswordAuthentication=no",
                "KbdInteractiveAuthentication=no",
                "PermitRootLogin=prohibit-password",
            ] {
                assert!(args.lines().any(|arg| arg == option), "{id}: {option}");
            }
        }
        let argv: Vec<_> = stdout.lines().collect();
        assert!(
            argv.contains(
                &"AuthorizedKeysFile=/etc/firecrab/ssh/authorized_keys /root/.ssh/authorized_keys"
            ),
            "{argv:?}"
        );
        assert!(
            argv.contains(&"Subsystem=sftp internal-sftp") && argv.contains(&"AcceptEnv=COLORTERM"),
            "{argv:?}"
        );
    }

    #[test]
    fn the_dropin_keeps_passwords_off_and_defines_no_subsystem() {
        let text = std::str::from_utf8(sshd_dropin()).unwrap();
        assert!(text.contains("PasswordAuthentication no") && !text.contains("Subsystem"));
        assert!(
            text.contains(
                "AuthorizedKeysFile /etc/firecrab/ssh/authorized_keys /root/.ssh/authorized_keys\n"
            ) && text.contains("AcceptEnv COLORTERM\n"),
            "{text}"
        );
    }

    /// StrictModes also checks the folders above the shared key.
    #[test]
    fn the_shared_key_and_its_folders_belong_to_root_before_sshd_starts() {
        let script = sshd_service_script();
        let start = script.find("exec /usr/sbin/sshd").unwrap();
        for line in [
            format!(
                "$BB chown 0:0 /etc/firecrab /etc/firecrab/ssh {GUEST_SHARED_AUTHORIZED_KEYS} 2>/dev/null\n"
            ),
            // The user who logs in has to open both folders and read the key.
            "$BB chmod 755 /etc/firecrab /etc/firecrab/ssh 2>/dev/null\n".to_owned(),
            format!("$BB chmod 644 {GUEST_SHARED_AUTHORIZED_KEYS} 2>/dev/null\n"),
        ] {
            assert!(script.find(&line).is_some_and(|at| at < start), "{script}");
        }
    }
}
