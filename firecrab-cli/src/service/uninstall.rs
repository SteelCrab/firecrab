//! install.sh `do_uninstall`: remove only what this installation created. Delete data only with `--purge`.

use super::Error;
use super::env::{LEGACY_HELPER_UNIT, ServiceEnv, UNITS, VMS_STOP_UNIT};
use super::host_state;
use super::output;
use super::privileged::Privileged;
use super::selinux;

const STEP: &str = "uninstall";

/// Transient units started by the helper for each VM. VMs are designed to survive
/// API shutdown, so their shims and Firecracker remain after uninstall unless stopped explicitly.
const VM_UNIT_PATTERN: &str = "firecrab-vm-*.service";

/// Stop running or failed `firecrab-vm-*` units.
///
/// Do this while the helper and API are still running so TAP cleanup and exit
/// recording use their normal paths. Warn if stopping fails and continue uninstalling.
fn stop_vm_units(privileged: &Privileged<'_>) {
    let listing = privileged.runner().run(
        "systemctl",
        &[
            "list-units",
            "--all",
            "--plain",
            "--no-legend",
            "--no-pager",
            VM_UNIT_PATTERN,
        ],
    );
    let units = match listing {
        Ok(out) if out.status.success() => vm_units_in(&String::from_utf8_lossy(&out.stdout)),
        // Hosts without systemd have no units to stop.
        _ => return,
    };
    if units.is_empty() {
        return;
    }
    output::step(&format!("stopping {} MicroVM unit(s)", units.len()));
    let mut stop = vec!["stop"];
    stop.extend(units.iter().map(String::as_str));
    let stopped = privileged
        .run("systemctl", &stop)
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !stopped {
        output::warn(
            "some MicroVM units did not stop — their firecracker processes may keep running",
        );
    }
    // `--collect` cannot remove failed transient units.
    let mut reset = vec!["reset-failed"];
    reset.extend(units.iter().map(String::as_str));
    let _ = privileged.run("systemctl", &reset);
}

/// Extract only VM unit names from `systemctl list-units --plain --no-legend` output.
fn vm_units_in(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|unit| unit.starts_with("firecrab-vm-") && unit.ends_with(".service"))
        .map(str::to_owned)
        .collect()
}

/// Remove units and binaries. With `purge`, also delete data and configuration.
///
/// Keep the account because it owns the data directory. Removing it would leave
/// any remaining files without an owner account.
pub fn uninstall(privileged: &Privileged<'_>, env: &ServiceEnv, purge: bool) -> Result<(), Error> {
    // Stopping it lets the guests shut themselves down, which stopping the
    // units of their VMs does not. A host without it has nothing to disable.
    let _ = privileged.run("systemctl", &["disable", "--now", VMS_STOP_UNIT]);
    let vms_stop = env.unit_path(VMS_STOP_UNIT).to_string_lossy().into_owned();
    privileged.run_ok(STEP, "rm", &["-f", &vms_stop])?;
    stop_vm_units(privileged);
    // Stop the independently owned traffic path only during explicit removal.
    for unit in [crate::pipe::TUNNEL_UNIT, crate::pipe::INGRESS_UNIT]
        .into_iter()
        .chain(UNITS.into_iter().rev())
        .chain([LEGACY_HELPER_UNIT])
    {
        // Ignore failures because absent or inactive units are expected.
        let _ = privileged.run("systemctl", &["disable", "--now", unit]);
        let path = env.unit_path(unit).to_string_lossy().into_owned();
        privileged.run_ok(STEP, "rm", &["-f", &path])?;
    }
    privileged.run_ok(STEP, "systemctl", &["daemon-reload"])?;
    output::log("units removed");
    // Only the binaries installed by pipe install; external executables stay.
    privileged.run_ok(
        STEP,
        "rm",
        &["-rf", &env.libdir.join("pipe").to_string_lossy()],
    )?;
    privileged.run_ok(
        STEP,
        "rm",
        &["-f", &env.libdir.join("firecrab-ingress").to_string_lossy()],
    )?;
    privileged.run_ok(
        STEP,
        "rm",
        &["-rf", &env.libdir.join("ingress").to_string_lossy()],
    )?;

    privileged.run_ok(
        STEP,
        "rm",
        &["-rf", &env.libdir.join("guest-console").to_string_lossy()],
    )?;
    privileged.run_ok(
        STEP,
        "rm",
        &[
            "-f",
            &env.libdir.join("firecrab-guest-console").to_string_lossy(),
        ],
    )?;

    // SIGTERM stops only the helper's socket loop. Its bridges, TAP devices,
    // and nftables tables remain until reboot. Run the helper's teardown while
    // its binary is still on disk.
    if let Some(teardown) = ["firecrab-helper", "firecrab-net-helper"]
        .map(|name| env.libdir.join(name))
        .into_iter()
        .find(|path| path.is_file())
    {
        let helper_s = teardown.to_string_lossy().into_owned();
        let ok = privileged
            .run(&helper_s, &["--teardown"])
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            output::warn(
                "network teardown failed — bridges/nftables tables may remain until reboot",
            );
        }
    }

    let mut doomed: Vec<String> = [
        "firecrab-api",
        "firecrab-helper",
        "firecrab-net-helper",
        "extract-vmlinux",
        "extract-arm64-image",
        "firecrab-ui",
        "firecrab-ui.sh",
    ]
    .iter()
    .map(|name| env.libdir.join(name).to_string_lossy().into_owned())
    .collect();
    let ui = env.bindir.join("firecrab-ui");
    if std::fs::read_link(&ui)
        .is_ok_and(|target| target == std::path::Path::new("../lib/firecrab/firecrab-ui.sh"))
    {
        doomed.push(ui.to_string_lossy().into_owned());
    }
    doomed.push(env.bindir.join("firecrab").to_string_lossy().into_owned());
    let mut rm = vec!["-f"];
    rm.extend(doomed.iter().map(String::as_str));
    privileged.run_ok(STEP, "rm", &rm)?;

    let dashboard = env
        .sharedir
        .join("dashboard")
        .to_string_lossy()
        .into_owned();
    let licenses = env.sharedir.join("licenses").to_string_lossy().into_owned();
    privileged.run_ok(STEP, "rm", &["-rf", &dashboard, &licenses])?;

    let license = env.sharedir.join("LICENSE").to_string_lossy().into_owned();
    let notices = env
        .sharedir
        .join("THIRD_PARTY_NOTICES.txt")
        .to_string_lossy()
        .into_owned();
    let inventory = env
        .sharedir
        .join("release-license-inventory.json")
        .to_string_lossy()
        .into_owned();
    privileged.run_ok(STEP, "rm", &["-f", &license, &notices, &inventory])?;

    // Keep Firecracker because it is installed separately. Also keep the upstream
    // notices next to its binary.
    let libdir = env.libdir.to_string_lossy().into_owned();
    let sharedir = env.sharedir.to_string_lossy().into_owned();
    let _ = privileged.run("rmdir", &["--ignore-fail-on-non-empty", &libdir, &sharedir]);

    selinux::unlabel_binaries(privileged, env);
    output::log("binaries removed");

    // Restore before purging because the baseline file is under `$CONFDIR`.
    host_state::restore(privileged, env);

    if purge {
        output::warn(&format!(
            "purging {} and {} (all VM disks and the database)",
            env.datadir.display(),
            env.confdir.display()
        ));
        let (data, conf) = (
            env.datadir.to_string_lossy().into_owned(),
            env.confdir.to_string_lossy().into_owned(),
        );
        privileged.run_ok(STEP, "rm", &["-rf", &data, &conf])?;
    } else {
        output::log(&format!(
            "kept {} and {} — pass --purge to delete them too",
            env.datadir.display(),
            env.confdir.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::FakeCommandRunner;
    use std::path::Path;

    fn env_for(root: &Path) -> ServiceEnv {
        ServiceEnv::from_values(
            "firecrab",
            "firecrab",
            &root.join("usr/local"),
            &root.join("var/lib/firecrab"),
            &root.join("etc/firecrab"),
            &root.join("etc/systemd/system"),
        )
    }

    fn seeded_env(root: &Path) -> ServiceEnv {
        let env = env_for(root);
        std::fs::create_dir_all(&env.libdir).unwrap();
        std::fs::create_dir_all(&env.unitdir).unwrap();
        std::fs::write(env.libdir.join("firecrab-helper"), b"x").unwrap();
        for unit in UNITS {
            std::fs::write(env.unit_path(unit), b"[Unit]\n").unwrap();
        }
        env
    }

    #[test]
    fn units_are_disabled_removed_and_reloaded_before_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        let reload = calls
            .iter()
            .position(|c| c == "sudo systemctl daemon-reload")
            .unwrap();
        for unit in UNITS {
            let disable = calls
                .iter()
                .position(|c| c == &format!("sudo systemctl disable --now {unit}"))
                .unwrap();
            let remove = calls
                .iter()
                .position(|c| c == &format!("sudo rm -f {}", env.unit_path(unit).display()))
                .unwrap();
            assert!(disable < remove && remove < reload, "{calls:?}");
        }
    }

    #[test]
    fn network_teardown_runs_while_the_helper_binary_is_still_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        let teardown = calls
            .iter()
            .position(|c| {
                c == &format!(
                    "sudo {} --teardown",
                    env.libdir.join("firecrab-helper").display()
                )
            })
            .expect("teardown call");
        // `rposition`, not `position`: the unit-file removal loop earlier in
        // the run also matches "starts with sudo rm -f and contains
        // firecrab-helper" (it deletes firecrab-helper.service). The
        // binary removal this test cares about is the later, combined call.
        let removal = calls
            .iter()
            .rposition(|c| c.starts_with("sudo rm -f ") && c.contains("firecrab-helper"))
            .unwrap();
        assert!(teardown < removal, "{calls:?}");
    }

    #[test]
    fn a_failing_teardown_is_only_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let mut fake = FakeCommandRunner::permissive();
        let helper = env.libdir.join("firecrab-helper").display().to_string();
        fake.set("sudo", &[&helper, "--teardown"], 1, "", "rtnetlink error\n");
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
    }

    #[test]
    fn data_and_config_survive_without_purge() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        assert!(
            !calls
                .iter()
                .any(|c| c.contains(&env.datadir.display().to_string())
                    && c.starts_with("sudo rm -rf")),
            "{calls:?}"
        );
    }

    #[test]
    fn purge_removes_data_and_config() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, true).unwrap();
        assert!(
            fake.calls().iter().any(|c| c
                == &format!(
                    "sudo rm -rf {} {}",
                    env.datadir.display(),
                    env.confdir.display()
                )),
            "{:?}",
            fake.calls()
        );
    }

    /// `systemctl list-units` for the helper's transient per-VM units.
    const VM_LISTING: [&str; 6] = [
        "list-units",
        "--all",
        "--plain",
        "--no-legend",
        "--no-pager",
        "firecrab-vm-*.service",
    ];

    #[test]
    fn running_vms_are_stopped_before_the_services_they_depend_on_go() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let mut fake = FakeCommandRunner::permissive();
        fake.set(
            "systemctl",
            &VM_LISTING,
            0,
            "firecrab-vm-aaaa.service loaded active running firecrab MicroVM aaaa\n\
             firecrab-vm-bbbb.service loaded failed failed firecrab MicroVM bbbb\n",
            "",
        );
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        let stop = calls
            .iter()
            .position(|c| {
                c == "sudo systemctl stop firecrab-vm-aaaa.service firecrab-vm-bbbb.service"
            })
            .unwrap_or_else(|| panic!("{calls:?}"));
        let first_unit_removed = calls
            .iter()
            .position(|c| {
                c.starts_with("sudo systemctl disable --now") && !c.contains(VMS_STOP_UNIT)
            })
            .unwrap();
        assert!(stop < first_unit_removed, "{calls:?}");
        assert!(
            calls.contains(
                &"sudo systemctl reset-failed firecrab-vm-aaaa.service firecrab-vm-bbbb.service"
                    .to_owned()
            ),
            "{calls:?}"
        );
    }

    /// Stopping a VM's unit cuts its guest off; `VMS_STOP_UNIT` asks it first.
    #[test]
    fn uninstall_stops_guests_in_order_before_their_units() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let mut fake = FakeCommandRunner::permissive();
        fake.set(
            "systemctl",
            &VM_LISTING,
            0,
            "firecrab-vm-aaaa.service loaded active running firecrab MicroVM aaaa\n",
            "",
        );
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        let at = |part: &str| {
            calls
                .iter()
                .position(|c| c.contains(part))
                .unwrap_or_else(|| panic!("no {part}: {calls:?}"))
        };
        assert!(
            at("disable --now firecrab-vms-stop.service") < at("systemctl stop firecrab-vm-"),
            "{calls:?}"
        );
        let unit_file = env.unit_path(VMS_STOP_UNIT).display().to_string();
        assert!(
            at(&format!("rm -f {unit_file}")) < at("daemon-reload"),
            "{calls:?}"
        );
    }

    #[test]
    fn nothing_is_stopped_when_there_is_no_vm_unit() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let mut fake = FakeCommandRunner::permissive();
        fake.set("systemctl", &VM_LISTING, 0, "", "");
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with("sudo systemctl stop") || c.contains("reset-failed")),
            "{calls:?}"
        );
    }

    #[test]
    fn a_host_without_systemd_has_no_vm_units_to_stop() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let mut fake = FakeCommandRunner::permissive();
        fake.set(
            "systemctl",
            &VM_LISTING,
            1,
            "",
            "System has not been booted with systemd",
        );
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        assert!(
            !fake
                .calls()
                .iter()
                .any(|c| c.starts_with("sudo systemctl stop")),
            "{:?}",
            fake.calls()
        );
    }

    #[test]
    fn every_file_the_installer_puts_in_libdir_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls();
        let removal = calls
            .iter()
            .rfind(|c| c.starts_with("sudo rm -f ") && c.contains("firecrab-helper"))
            .unwrap_or_else(|| panic!("{calls:?}"));
        let installed = [
            "firecrab-api",
            "firecrab-helper",
            "firecrab-net-helper",
            "extract-vmlinux",
            "extract-arm64-image",
            "firecrab-ui",
            "firecrab-ui.sh",
        ];
        for name in installed {
            let path = env.libdir.join(name).display().to_string();
            assert!(removal.contains(&path), "{path} is not removed: {removal}");
        }
    }

    #[test]
    fn uninstall_removes_only_the_ui_link_created_by_the_host_installer() {
        for owned in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let env = seeded_env(dir.path());
            std::fs::create_dir_all(&env.bindir).unwrap();
            let ui = env.bindir.join("firecrab-ui");
            let target = if owned {
                "../lib/firecrab/firecrab-ui.sh"
            } else {
                "packaged"
            };
            std::os::unix::fs::symlink(target, &ui).unwrap();
            let fake = FakeCommandRunner::permissive();
            uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
            assert_eq!(
                fake.calls()
                    .iter()
                    .any(|call| call.contains(&ui.display().to_string())),
                owned
            );
        }
    }

    #[test]
    fn binaries_legacy_assets_and_licenses_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let env = seeded_env(dir.path());
        let fake = FakeCommandRunner::permissive();
        uninstall(&Privileged::with_sudo(&fake, true), &env, false).unwrap();
        let calls = fake.calls().join("\n");
        assert!(
            calls.contains(&env.libdir.join("firecrab-api").display().to_string()),
            "{calls}"
        );
        assert!(
            calls.contains(&env.bindir.join("firecrab").display().to_string()),
            "{calls}"
        );
        assert!(
            calls.contains(&env.sharedir.join("dashboard").display().to_string()),
            "{calls}"
        );
        assert!(
            calls.contains(&env.sharedir.join("licenses").display().to_string()),
            "{calls}"
        );
        assert!(
            calls.contains("rmdir --ignore-fail-on-non-empty"),
            "{calls}"
        );
    }
}
