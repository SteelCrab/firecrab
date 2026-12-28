use super::{Command, Failure, Path};

#[cfg(any(windows, test))]
pub fn msi(tool: &Path, installer: &Path) -> Result<(), Failure> {
    match Command::new(tool)
        .arg("/i")
        .arg(installer)
        .args(["/passive", "/norestart"])
        .status()
        .ok()
        .and_then(|s| s.code())
    {
        Some(0 | 3010) => Ok(()),
        Some(1602 | 1223) => Err("denied"),
        _ => Err("package"),
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
const LINUX: &str = include_str!("install-linux.sh");

#[cfg(any(target_os = "linux", all(test, unix)))]
fn installer(
    process: &mut Command,
    script: &str,
    kind: &str,
    (package, digest): (&Path, &str),
    (bundle, hash): (&Path, &str),
    cli: &Path,
) {
    process
        .args(["/bin/sh", "-c", script, "firecrab", kind])
        .arg(package)
        .arg(digest)
        .arg(bundle)
        .arg(hash)
        .arg(cli);
}

#[cfg(any(target_os = "linux", test))]
fn result(code: Option<i32>, pkexec: bool) -> Result<(), Failure> {
    match code {
        Some(0) => Ok(()),
        Some(10) => Err("service"),
        Some(11) => Err("package"),
        Some(12) => Err("invalid"),
        Some(13) => Err("folder"),
        Some(126) if pkexec => Err("denied"),
        _ => Err("terminal"),
    }
}

#[cfg(target_os = "linux")]
pub fn package() -> Option<&'static str> {
    for (manager, args, kind) in [
        (
            "dpkg-query",
            &["-S", "/usr/bin/firecrab-desktop"][..],
            "deb",
        ),
        ("rpm", &["-qf", "/usr/bin/firecrab-desktop"][..], "rpm"),
    ] {
        if Command::new(manager)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"firecrab-desktop"))
        {
            return Some(kind);
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub fn filename(version: &str, arch: &str) -> Result<String, Failure> {
    match package() {
        Some("rpm") => Ok(format!("firecrab-desktop-{version}-1.{arch}.rpm")),
        Some("deb") => Ok(format!(
            "firecrab-desktop_{version}_{}.deb",
            if arch == "aarch64" { "arm64" } else { "amd64" }
        )),
        _ => Err("download"),
    }
}

#[cfg(target_os = "linux")]
pub fn linux(plan: &super::Plan, dir: &Path, sums: &str) -> Result<(), Failure> {
    use std::io::IsTerminal;
    use std::process::Stdio;
    let file = |name: Option<&String>| match name {
        Some(n) => Ok::<_, Failure>((
            dir.join(n),
            super::release::digest(sums, n).map_err(|_| "invalid")?,
        )),
        None => Ok((std::path::PathBuf::new(), String::new())),
    };
    let (asset, digest) = file(plan.app.as_ref())?;
    let (bundle, hash) = file(plan.host.as_ref())?;
    let kind = asset.extension().and_then(|e| e.to_str()).unwrap_or("none");
    let cli = super::command::installed().ok_or("folder")?;
    let command = |tool: &str| {
        let mut cmd = Command::new(tool);
        installer(
            &mut cmd,
            LINUX,
            kind,
            (&asset, &digest),
            (&bundle, &hash),
            &cli,
        );
        cmd.stdout(Stdio::null());
        cmd
    };
    let graphical = std::env::var_os("DISPLAY")
        .or_else(|| std::env::var_os("WAYLAND_DISPLAY"))
        .is_some();
    if graphical
        && let Ok(status) = command("/usr/bin/pkexec").status()
        && status.code() != Some(127)
    {
        return result(status.code(), true);
    }
    if std::io::stdin().is_terminal() {
        return result(command("sudo").status().ok().and_then(|s| s.code()), false);
    }
    if !graphical && plan.app.is_none() {
        // A browser or TUI has a pipe for cancellation, not a password prompt.
        let code = Command::new("sudo")
            .args(["-n", "--"])
            .args(command("sudo").get_args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .ok()
            .and_then(|s| s.code());
        return result(code, false);
    }
    let status = tempfile::tempdir_in(dir).map_err(|_| "folder")?;
    let receipt = status.path().join("exit");
    for (tool, flag) in [
        ("xdg-terminal-exec", ""),
        ("x-terminal-emulator", "-e"),
        ("gnome-terminal", "--"),
        ("konsole", "-e"),
        ("xterm", "-e"),
    ] {
        let mut term = Command::new(tool);
        if !flag.is_empty() {
            term.arg(flag);
        }
        term.args([
            "/bin/sh",
            "-c",
            r#"file=$1; shift; sudo "$@"; printf '%s' "$?" > "$file""#,
            "firecrab",
        ])
        .arg(&receipt)
        .args(command("sudo").get_args())
        .stdout(Stdio::null());
        let Ok(mut child) = term.spawn() else {
            continue;
        };
        let began = std::time::Instant::now();
        loop {
            if let Ok(line) = std::fs::read_to_string(&receipt)
                && let Ok(code) = line.parse()
            {
                return result(Some(code), false);
            }
            if began.elapsed().as_secs() > 900
                || child
                    .try_wait()
                    .ok()
                    .flatten()
                    .is_some_and(|s| !s.success())
            {
                return Err("terminal");
            }
            std::thread::sleep(std::time::Duration::from_millis(200))
        }
    }
    Err("terminal")
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_program::write_program;
    use std::fs;

    #[test]
    fn windows_waits_for_the_passive_installer_and_detects_a_refusal() {
        let root = tempfile::tempdir().unwrap();
        let fake = root.path().join("msiexec");
        let installer = root.path().join("file with spaces.msi");
        for code in [0, 1] {
            write_program(
                &fake,
                format!(
                    "#!/bin/sh\n[ \"$1\" = /i ] && [ \"$2\" = '{}' ] && [ \"$3\" = /passive ] && [ \"$4\" = /norestart ] || exit 3\nexit {code}\n",
                    installer.display()
                ),
            );
            assert_eq!(msi(&fake, &installer).is_ok(), code == 0);
        }
    }

    #[test]
    fn one_permission_covers_service_and_package_and_failure_stops_before_the_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let pk = root.join("pkexec");
        write_program(&pk, "#!/bin/sh\necho permission >> \"$LOG\"\nexec \"$@\"\n");
        for name in ["apt-get", "dnf"] {
            write_program(
                root.join(name),
                format!("#!/bin/sh\necho '{name}' \"$@\" >> \"$LOG\"\n"),
            );
        }
        let prefix = root.join("other prefix");
        let cli = prefix.join("bin/firecrab");
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        write_program(&cli, "#!/bin/sh\nexit 99\n");
        write_program(
            root.join("firecrab"),
            "#!/bin/sh\n[ \"$PREFIX\" = \"$EXPECTED\" ] || exit 9\necho service >> \"$LOG\"\nexit \"$STATUS\"\n",
        );
        let bundle = root.join("host.tar.gz");
        assert!(
            Command::new("/usr/bin/tar")
                .arg("-czf")
                .arg(&bundle)
                .arg("-C")
                .arg(root)
                .arg("firecrab")
                .status()
                .unwrap()
                .success()
        );
        write_program(
            root.join("sha256sum"),
            "#!/bin/sh\ncat >/dev/null\nexit \"$CHECK\"\n",
        );
        let asset = root.join("name $(exit 1) with spaces");
        fs::write(&asset, b"package").unwrap();
        let log = root.join("log");
        let script = LINUX.replace("/var/lib/firecrab/updates", root.to_str().unwrap());
        for (kind, tool) in [("deb", "apt-get"), ("rpm", "dnf")] {
            for (status, check) in [(0, 0), (1, 0), (0, 1)] {
                fs::write(&log, "").unwrap();
                let mut command = Command::new(&pk);
                command
                    .env("PATH", format!("{}:/bin:/usr/bin", root.display()))
                    .env("LOG", &log)
                    .env("CHECK", check.to_string())
                    .env("EXPECTED", &prefix)
                    .env("STATUS", status.to_string());
                installer(
                    &mut command,
                    &script,
                    kind,
                    (&asset, "digest"),
                    (&bundle, "digest"),
                    &cli,
                );
                let code = command.status().unwrap().code();
                if check != 0 {
                    assert_eq!(code, Some(12));
                    assert_eq!(fs::read_to_string(&log).unwrap(), "permission\n");
                    continue;
                }
                assert_eq!(code, Some(if status == 0 { 0 } else { 10 }));
                let calls = fs::read_to_string(&log).unwrap();
                assert!(calls.starts_with("permission\nservice\n"));
                assert_eq!(
                    calls.contains(&format!("{tool} install -y ./x.{kind}")),
                    status == 0
                );
            }
        }
    }
}

#[cfg(test)]
#[test]
fn linux_only_maps_cancelled_pkexec_to_denied() {
    for (status, pkexec, reason) in [
        (126, true, "denied"),
        (126, false, "terminal"),
        (1, true, "terminal"),
        (10, true, "service"),
        (11, false, "package"),
        (12, true, "invalid"),
        (13, true, "folder"),
    ] {
        assert_eq!(result(Some(status), pkexec), Err(reason));
    }
}
