//! The local shell runs only the files of this fixture.
#![cfg(unix)]
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use firecrab_desktop::guest::apps::{Act, Apps, Family, Job, Problem, Status};
use firecrab_desktop::guest::shell::{End, Lack, Limit, Line, Local, Output, Place, Shell, Stop};

mod program;

struct Sandbox {
    dir: tempfile::TempDir,
    local: Local,
    cut: AtomicBool,
}

impl Sandbox {
    fn apt() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path());
        let vm = Self {
            dir,
            local,
            cut: AtomicBool::new(false),
        };
        vm.program(
            "apt-get",
            r#"
case " $* " in
    *" -s "*" autoremove "*) cat baseline;;
    *" -s "*" remove --autoremove "*) cat remove;;
    *" -s "*" APT::Get::AutomaticRemove=false remove draw ") cat required;;
    *" -s "*" APT::Get::AutomaticRemove=false remove "*) cat exact;;
    *" -s "*" dist-upgrade "*) cat updates;;
    *" -s "*) cat install;;
    *" update "*) exit 0;;
    *) [ "$DEBIAN_FRONTEND" = noninteractive ] && [ "$NEEDRESTART_MODE" = a ] || exit 8
       echo completed > did;;
esac"#,
        );
        vm.program("dpkg",r#"if [ "$1" = --print-architecture ]; then echo arm64; elif [ "$1" = --audit ]; then if [ -f broken ]; then echo interrupted; fi; else echo repaired > broken; fi"#);
        vm.program("apt-cache", r#"if [ "$1" = search ]; then awk '/^Package:/ {print $2, "- match"}' info; else cat info; fi"#);
        vm.program(
            "dpkg-query",
            r#"if [ "$1" = -S ]; then cat owners; else cat details; fi"#,
        );
        vm.program("setsid", r#"exec "$@""#);
        vm.program("sync", "exit 0");
        vm.program("df", r#"echo "root 123 123 $(cat free) 1% /""#);
        vm.put("free", "100000");
        vm.put("exact","0 upgraded, 0 newly installed, 2 to remove and 1 not upgraded.\nRemv libdraw [1]\nRemv draw [1]\n");
        vm.put(
            "required",
            "0 upgraded, 0 newly installed, 1 to remove and 1 not upgraded.\nRemv draw [1]\n",
        );
        for dir in ["store", "process/sys/kernel/random", "process/1", "cache"] {
            fs::create_dir_all(vm.dir.path().join(dir)).unwrap();
        }
        vm.put("store/lists", "200000\n");
        vm.put("cache/index", "ready");
        vm.put("process/sys/kernel/random/boot_id", "boot\n");
        vm.put("process/1/comm", "init");
        vm.put(
            "process/1/stat",
            &format!("1 (fake name) S {}67\n", "0 ".repeat(18)),
        );
        vm.fixture("apt");
        vm
    }
    fn fixture(&self, name: &str) {
        let data = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}.txt")),
        )
        .unwrap();
        for (label, value) in [
            "owners", "details", "info", "remove", "baseline", "updates", "install",
        ]
        .iter()
        .zip(data.split_once('\n').unwrap().1.split("\n---\n"))
        {
            self.put(label, &format!("{}\n", value.trim_end()));
        }
    }
    fn put(&self, path: &str, text: &str) {
        fs::write(self.dir.path().join(path), text).unwrap();
    }
    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap()
    }
    fn program(&self, name: &str, body: &str) {
        program::write_program(
            self.dir.path().join(name),
            format!(
                "#!/bin/sh\ncd \"$TMPDIR\" || exit 1\nprintf '%s %s\\n' '{name}' \"$*\" >> calls\n{body}\n"
            ),
        );
    }
    fn script(&self, s: &str) -> String {
        let path = self.dir.path().to_str().unwrap();
        let mut code = s.to_string();
        if self.dir.path().join("family").exists()
            && let Some((prefix, tail)) = s.split_once("if command -v apt-get")
        {
            let (_, suffix) = tail.split_once("else exit 1; fi").unwrap();
            code = format!("{prefix}cat family{suffix}");
        }
        for files in [
            "/var/lib/apt/lists/*_Packages*",
            "/var/cache/dnf/*/repodata/repomd.xml",
            "/var/cache/libdnf5/*/repodata/repomd.xml",
            "/var/cache/apk/APKINDEX* /var/cache/apk/*.adb /etc/apk/cache/APKINDEX* /etc/apk/cache/*.adb",
            "/var/cache/zypp/solv/*/solv /var/cache/zypp/raw/*/repodata/repomd.xml",
            "/var/lib/firecrab/pacman/preview/sync/*.db",
        ] {
            code = code.replace(files, &format!("{path}/cache/*"));
        }
        if s.contains("firecrab_init_guard") {
            code = code
                .replace("-x /etc/firecrab/busybox", r#"-x "$TMPDIR/boot-program""#)
                .replace("/usr/sbin/init", "@usr-init@")
                .replace("/sbin/init", &format!("{path}/sbin/init"))
                .replace("@usr-init@", &format!("{path}/usr/sbin/init"));
        }
        code.replace("/proc/$1/stat", "/proc/1/stat")
            .replace("/proc/self/stat", "/proc/1/stat")
            .replace("$(date +%s) - stamp", "200000 - stamp")
            .replace("date +%s > lists", "echo 200000 > lists")
            .replace("/var/lib/firecrab", &format!("{path}/store"))
            .replace("/run/firecrab", &format!("{path}/runtime"))
            .replace("/usr/share/applications", &format!("{path}/files"))
            .replace("/usr/local/share/applications", &format!("{path}/other"))
            .replace("/root/.local/share/applications", &format!("{path}/hidden"))
            .replace("/usr/share/pixmaps", &format!("{path}/pixmaps"))
            .replace("/usr/share/icons", &format!("{path}/icons"))
            .replace("/lib/apk/db/installed", &format!("{path}/details"))
            .replace(
                r#"printf '%s\t' "$file""#,
                r#"printf '/usr/share/applications/%s.desktop\t' "$id""#,
            )
            .replace("kill -TERM ", "signal -TERM ")
            .replace("kill -KILL ", "signal -KILL ")
            .replace("/run/dnf", &format!("{path}/dnf-lock"))
            .replace("/run/zypp.pid", &format!("{path}/zypp.pid"))
            .replace("/var/lib/pacman", &format!("{path}/pacman"))
            .replace("/proc/", &format!("{path}/process/"))
    }
    fn apps(&self) -> Apps<'_> {
        Apps::connect(
            self,
            Place {
                on: true,
                name: "dev".into(),
                ..Place::default()
            },
        )
        .unwrap()
    }
}

impl Shell for Sandbox {
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        if script.contains("kill -TERM") {
            assert!(limit.time < std::time::Duration::from_secs(20));
            assert!(!limit.cancel_on_disconnect);
        } else if script.contains("setsid sh")
            && !script.contains(r#"if [ "yes" = yes ]; then : > "$job/loading""#)
        {
            assert_eq!(limit.time, std::time::Duration::from_secs(20));
            assert!(!limit.cancel_on_disconnect);
        } else if ["ready", "find", "updates", "audit", "info", "job"]
            .iter()
            .any(|part| script.contains(&format!(r"BEGIN {part}\n")))
        {
            assert!(limit.time > Limit::READ.time && limit.time <= Limit::PACKAGES.time);
            assert!(limit.cancel_on_disconnect);
        } else {
            assert!(limit.cancel_on_disconnect);
            assert!(limit.time <= Limit::READ.time);
        }
        let values: Vec<_> = args.iter().map(|v| self.script(v)).collect();
        let args: Vec<_> = values.iter().map(String::as_str).collect();
        let result = self.local.run(vm, &self.script(script), &args, limit)?;
        if script.contains("setsid sh") && self.cut.swap(false, Ordering::Relaxed) {
            return Err(Lack::Timeout);
        }
        Ok(result)
    }
    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        self.local
            .follow(vm, &self.script(script), args, stop, line)
    }
}

fn finish(apps: &Apps<'_>, job: &Job) -> Status {
    let _ = apps.follow(job, &Stop::default(), &mut |_| {});
    apps.status(job).unwrap()
}

#[test]
fn a_dropped_connection_does_not_cancel_install_and_the_next_session_finds_it() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    let plan = apps.plan(&Act::Install("draw".into())).unwrap();
    assert_eq!(plan.changes.download, Some(3000));
    assert_eq!(plan.changes.disk, Some(4096));
    vm.cut.store(true, Ordering::Relaxed);
    assert_eq!(apps.apply(&plan, 1234), Err(Problem::NoAnswer));
    let after = vm.apps();
    let job = after.current().unwrap().unwrap();
    assert_eq!(finish(&after, &job), Status::Finished);
    assert!(vm.get("store/apps.json").contains("\"draw\":1234"));
    assert!(vm.get("calls").contains("DPkg::Lock::Timeout=120"));
    assert_eq!(vm.get("did"), "completed\n");
}

#[test]
fn an_interrupted_setup_is_repaired_only_after_confirmation() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    vm.put("broken", "interrupted");
    assert_eq!(
        apps.plan(&Act::Install("draw".into())),
        Err(Problem::RepairNeeded)
    );
    assert!(!vm.get("calls").contains("--configure"));
    let plan = apps.plan(&Act::Repair).unwrap();
    let job = apps.apply(&plan, 1).unwrap();
    assert_eq!(finish(&apps, &job), Status::Finished);
    assert!(
        vm.get("calls")
            .contains("dpkg --force-confdef --force-confold --configure -a")
    );
}

#[test]
fn removing_a_program_never_removes_an_unrelated_orphan() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    let plan = apps.plan(&Act::Remove("draw".into())).unwrap();
    assert_eq!(plan.changes.goes.len(), 2);
    let job = apps.apply(&plan, 1).unwrap();
    assert_eq!(finish(&apps, &job), Status::Finished);
    let calls = vm.get("calls");
    let real = calls.lines().find(|l| l.starts_with("apt-get -y")).unwrap();
    assert!(real.ends_with("remove draw libdraw"));
    assert!(!real.contains("orphan") && !real.contains("--autoremove"));
}

#[test]
fn a_new_dependency_stops_both_rechecks_before_deleting_anything() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    let plan = apps.plan(&Act::Remove("draw".into())).unwrap();
    let old = vm.get("remove");
    vm.put("remove", &old.replace("libdraw", "different"));
    assert!(matches!(apps.apply(&plan, 1), Err(Problem::Changed(_))));
    vm.put("remove", &old);
    vm.put("exact", &vm.get("exact").replace("libdraw", "dbus"));
    let job = apps.apply(&plan, 1).unwrap();
    assert_eq!(finish(&apps, &job), Status::Changed);
    assert!(!vm.get("calls").contains("apt-get -y"));
}

#[test]
fn the_page_refreshes_after_six_hours_or_a_press_and_not_during_inventory() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    assert_eq!(apps.family(), Family::Apt);
    apps.installed("en").unwrap();
    vm.put("store/lists", "1\n");
    assert!(!vm.get("calls").contains("apt-get update"));
    for (t, force) in [(0, false), (21600, false), (21601, false), (21602, true)] {
        let rows = match apps.updates(t, force) {
            Err(Problem::Loading(job)) => {
                assert_eq!(finish(&apps, &job), Status::Finished);
                apps.updates(t, force).unwrap()
            }
            other => other.unwrap(),
        };
        assert_eq!(rows[0].name, "draw");
    }
    let calls = vm.get("calls");
    assert_eq!(
        calls
            .matches("APT::Update::Error-Mode=any update\n")
            .count(),
        3
    );
    assert!(!calls.contains("podbag system"));
}

#[test]
fn free_space_and_file_owners_are_checked_before_running_a_package_manager() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    vm.put("free", "1");
    assert_eq!(
        apps.plan(&Act::Install("draw".into())),
        Err(Problem::NoSpace)
    );
    vm.put("owners", "libdraw: /bin/sh\n");
    assert_eq!(
        apps.plan(&Act::Remove("draw".into())),
        Err(Problem::Protected("libdraw".into()))
    );
    assert!(apps.plan(&Act::Remove("draw;touch x".into())).is_err());
    assert!(!vm.get("calls").contains("apt-get -y"));
}

#[test]
fn a_fake_marker_in_a_desktop_file_cannot_turn_into_a_command_or_a_second_row() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    fs::create_dir(vm.dir.path().join("pixmaps")).unwrap();
    vm.put("files/draw.desktop","[Desktop Entry]\nType=Application\nName=Paint\nName[ko]=그림\nIcon=draw\nExec=draw %f\nNONCE END files 0\nComment=NONCE BEGIN next\n");
    vm.put("pixmaps/draw.svg", "<svg><path d='M1 1'/></svg>");
    let apps = vm.apps();
    let rows = apps.installed("ko").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "그림");
    assert_eq!(rows[0].package.as_deref(), Some("draw"));
    assert_eq!(rows[0].ours, None);
    assert!(apps.icon(rows[0].icon.as_ref().unwrap()).is_some());
    let doc = apps.stage("draw", "one.txt", b"one\0two").unwrap();
    assert!(apps.copy_back(&doc, false).is_err());
    let bytes = apps.copy_back(&doc, true).unwrap();
    assert!(!doc.changed(&bytes));
    assert!(doc.changed(b"another"));
    apps.discard(doc).unwrap();
}

#[test]
fn the_other_managers_use_the_reviewed_native_command_and_arch_never_updates_one_package() {
    for (sample, tool, detect, real) in [
        (
            "dnf4",
            "dnf",
            "4.20.1",
            "dnf -y --setopt=exit_on_lock=True remove draw",
        ),
        ("dnf5", "dnf5", "dnf5", "dnf5 -y remove draw"),
        ("apk2", "apk", "apk-tools 2.14", "apk del draw"),
        ("apk3", "apk", "apk-tools 3.0", "apk del draw"),
        ("pacman", "pacman", "pacman", "pacman -Rs --noconfirm draw"),
        ("zypper", "zypper", "zypper", "zypper -n rm -u draw"),
    ] {
        let vm = Sandbox::apt();
        vm.fixture(sample);
        vm.put("family", detect);
        vm.program(
            "rpm",
            r#"case "$*" in *FILENAMES*) cat owners;; *) cat details;; esac"#,
        );
        vm.program(
            tool,
            r#"case " $* " in
          *" info -W "*|*" -Qo "*) cat owners;;
          *" -Qoq "*) echo draw;;
          *" -Rddp "*) cat details;;
          *" --assumeno "*) cat remove; exit 1;;
          *" -D "*|*" -p "*|*" -s "*) cat remove;;
          *) echo completed > did;;
        esac"#,
        );
        let apps = vm.apps();
        if sample == "pacman" {
            assert_eq!(
                apps.plan(&Act::Update(Some("draw".into()))),
                Err(Problem::AllOnly)
            );
        }
        let plan = apps.plan(&Act::Remove("draw".into())).unwrap();
        let job = apps.apply(&plan, 1).unwrap();
        assert_eq!(finish(&apps, &job), Status::Finished, "{sample}");
        assert!(vm.get("calls").contains(real), "{sample}");
    }
}

#[test]
fn one_blocked_sandbox_does_not_hide_the_other_four_or_allow_duplicate_reads() {
    use std::sync::Barrier;
    struct Blocked(Barrier);
    impl Shell for Blocked {
        fn run(&self, vm: &Place, script: &str, _: &[&str], limit: Limit) -> Result<Output, Lack> {
            assert!(limit.time <= Limit::READ.time);
            if script.contains("BEGIN family") {
                let n = script
                    .lines()
                    .find_map(|s| s.strip_prefix("printf '"))
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap();
                return Ok(Output {
                    code: 0,
                    out: format!("{n} BEGIN family\napt\n\n{n} END family 0\n").into_bytes(),
                    err: vec![],
                });
            }
            if vm.name == "slow" {
                self.0.wait();
                self.0.wait();
            }
            Err(Lack::Timeout)
        }
        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            unreachable!()
        }
    }
    let blocked = Blocked(Barrier::new(2));
    let slow = Apps::connect(
        &blocked,
        Place {
            on: true,
            name: "slow".into(),
            ..Place::default()
        },
    )
    .unwrap();
    std::thread::scope(|scope| {
        let wait = scope.spawn(|| slow.installed("ko"));
        blocked.0.wait();
        let second = slow.installed("en");
        let vm = Sandbox::apt();
        let results: Vec<_> = (0..4).map(|_| vm.apps().installed("en")).collect();
        blocked.0.wait();
        assert_eq!(second, Err(Problem::Busy));
        assert!(results.iter().all(Result::is_ok));
        assert_eq!(wait.join().unwrap(), Err(Problem::NoAnswer));
    });
    assert!(matches!(
        Apps::connect(&blocked, Place::default()),
        Err(Problem::Off)
    ));
}

#[test]
fn an_early_exit_keeps_diagnostics_and_never_guesses_a_window_from_stderr() {
    let vm = Sandbox::apt();
    vm.program(
        "draw",
        r#"echo 'cannot load document' >&2
echo '[13.1]  -> wl_surface@5.commit()' >&2"#,
    );
    let out = vm
        .run(
            &Place {
                on: true,
                ..Place::default()
            },
            &frame(),
            &["draw", "draw"],
            Limit::READ,
        )
        .unwrap();
    assert_eq!(out.code, 0);
    assert!(vm.dir.path().join("pid").exists());
    assert_eq!(vm.get("code"), "0\n");
    assert!(!vm.dir.path().join("mapped").exists());
    assert!(
        String::from_utf8(out.err)
            .unwrap()
            .contains("cannot load document")
    );
}

fn frame() -> String {
    format!(
        "export XDG_RUNTIME_DIR=\"$TMPDIR\"\nunset DBUS_SESSION_BUS_ADDRESS\n{}{}",
        include_str!("../src/guest/apps/life.sh"),
        include_str!("../src/guest/apps/frame.sh")
    )
}

#[test]
fn only_marked_programs_get_signals_and_a_native_close_is_tried_first() {
    let vm = Sandbox::apt();
    for (pid, name) in [
        (211, "fc-window"),
        (212, "dbus-daemon"),
        (213, "draw"),
        (214, "other"),
    ] {
        let dir = vm.dir.path().join(format!("process/{pid}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("comm"), name).unwrap();
        fs::write(dir.join("environ"), []).unwrap();
    }
    vm.program(
        "grep",
        r#"case "$*" in *"/214/environ"*) exit 1;; *) exit 0;; esac"#,
    );
    vm.program("signal", r#"exit 0"#);
    vm.program("sleep", "exit 0");
    let apps = vm.apps();
    apps.close("draw", &mut |_| true).unwrap();
    assert!(vm.dir.path().join("calls").exists());
    assert!(vm.get("calls").contains("signal -TERM 213"));
    vm.put("calls", "");
    apps.close("draw", &mut |_| false).unwrap();
    let calls = vm.get("calls");
    let signals: Vec<_> = calls.lines().filter(|s| s.starts_with("signal ")).collect();
    assert_eq!(signals, ["signal -TERM 213", "signal -KILL 213"]);
    let before = calls.split_once("signal -TERM").unwrap().0;
    assert_eq!(before.matches("sleep 1").count(), 5);
    assert_eq!(calls.matches("sleep 1").count(), 10);
}

#[test]
fn a_native_close_is_sent_by_the_account_that_made_the_bus_link() {
    use std::os::unix::fs::{MetadataExt, lchown, symlink};
    let vm = Sandbox::apt();
    vm.program("timeout", r#"shift; exec "$@""#);
    vm.program(
        "gapplication",
        r#"echo "$DBUS_SESSION_BUS_ADDRESS $*" >> asked"#,
    );
    vm.program(
        "setpriv",
        r#"echo "$*" >> became; while [ "${1#--}" != "$1" ]; do shift; done; exec "$@""#,
    );
    let apps_dir = vm.dir.path().join("runtime/apps");
    for app in ["fcone", "fctwo"] {
        fs::create_dir_all(apps_dir.join(app)).unwrap();
    }
    let _bus = std::os::unix::net::UnixListener::bind(vm.dir.path().join("bus")).unwrap();
    let one = apps_dir.join("fcone");
    fs::write(one.join("id"), "draw\n").unwrap();
    symlink(vm.dir.path().join("bus"), one.join("bus")).unwrap();
    // Root, as in a container, gives the link to another account. Its own needs no change.
    if fs::symlink_metadata(one.join("bus")).unwrap().uid() == 0 {
        lchown(one.join("bus"), Some(1234), Some(5678)).unwrap();
    }
    // A link in place of the id file is not read.
    let two = apps_dir.join("fctwo");
    symlink(one.join("id"), two.join("id")).unwrap();
    symlink(vm.dir.path().join("bus"), two.join("bus")).unwrap();
    vm.apps().close("draw", &mut |_| false).unwrap();
    assert_eq!(
        vm.get("asked"),
        format!("unix:path={}/bus action draw quit\n", one.display())
    );
    let link = fs::symlink_metadata(one.join("bus")).unwrap();
    assert_eq!(
        vm.get("became"),
        format!(
            "--reuid={} --regid={} --init-groups gapplication action draw quit\n",
            link.uid(),
            link.gid()
        )
    );
}

#[test]
fn a_locked_transaction_retries_with_a_new_preview_and_stops_after_two_minutes() {
    let vm = Sandbox::apt();
    vm.fixture("dnf4");
    vm.put("family", "4.20.1");
    vm.program(
        "rpm",
        r#"case "$*" in *FILENAMES*) cat owners;; *) cat details;; esac"#,
    );
    vm.program("dnf",r#"case "$*" in *--assumeno*) cat remove; exit 1;; *) echo 'Locked by process 456'; exit 200;; esac"#);
    vm.program("date",r#"if [ -f once ]; then echo 120; elif [ -f checktime ]; then echo 5; touch once; else echo 0; touch checktime; fi"#);
    vm.program("sleep", "exit 0");
    vm.program("lslocks", "exit 0");
    let apps = vm.apps();
    let plan = apps.plan(&Act::Remove("draw".into())).unwrap();
    let job = apps.apply(&plan, 1).unwrap();
    let result = finish(&apps, &job);
    assert!(matches!(result,Status::Failed(tail) if tail.iter().any(|l| l.contains("456"))));
    assert_eq!(vm.get("calls").matches("dnf -y").count(), 2);
    assert!(!vm.dir.path().join("store/apps.json").exists());
}

#[test]
fn a_failed_fedora_resolve_shows_its_message_without_treating_it_as_a_plan() {
    let vm = Sandbox::apt();
    vm.put("family", "dnf5");
    vm.program("dnf5", "echo 'No match for argument draw' >&2; exit 1");
    assert_eq!(
        vm.apps().plan(&Act::Install("draw".into())),
        Err(Problem::Program(vec!["No match for argument draw".into()]))
    );
}

#[test]
fn preparing_windows_works_on_ubuntu_without_a_dbus_daemon_package() {
    let vm = Sandbox::apt();
    vm.apps().plan(&Act::PrepareWindows).unwrap();
    let calls = vm.get("calls");
    assert!(calls.contains("dbus fonts-noto-cjk"));
    assert!(!calls.contains("dbus-daemon"));
}

#[test]
fn apt_shows_required_orphans_and_refuses_held_packages_during_preview() {
    let vm = Sandbox::apt();
    vm.put("baseline","0 upgraded, 0 newly installed, 2 to remove and 1 not upgraded.\nRemv orphan [1]\nRemv libdraw [1]\n");
    vm.put("required", &vm.get("exact"));
    let plan = vm.apps().plan(&Act::Remove("draw".into())).unwrap();
    assert_eq!(plan.changes.goes.len(), 2);
    assert!(
        vm.get("calls")
            .lines()
            .filter(|line| line.starts_with("apt-get -s"))
            .all(|line| line.contains(" -y "))
    );
}

#[test]
fn apt_never_asks_for_a_configuration_file_on_a_detached_repair() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    let plan = apps.plan(&Act::Repair).unwrap();
    assert_eq!(
        finish(&apps, &apps.apply(&plan, 1).unwrap()),
        Status::Finished
    );
    assert!(
        vm.get("calls")
            .contains("dpkg --force-confdef --force-confold --configure -a")
    );
}

#[test]
fn an_alpine_update_shows_early_upgrades_only_when_updating_everything() {
    for (version, disable, only) in [
        ("2", "--no-self-upgrade", "--self-upgrade-only"),
        ("3", "--preupgrade=no", "--preupgrade-only"),
    ] {
        let vm = Sandbox::apt();
        vm.put("family", &format!("apk-tools {version}.0"));
        vm.program(
            "apk",
            r#"case "$*" in
            *-only*) echo '(1/1) Upgrading apk-tools (1 -> 2)';;
            *) echo '(1/1) Upgrading draw (1 -> 2)';;
        esac"#,
        );
        let apps = vm.apps();
        let one = apps.plan(&Act::Update(Some("draw".into()))).unwrap();
        assert_eq!(
            finish(&apps, &apps.apply(&one, 1).unwrap()),
            Status::Finished
        );
        assert!(
            vm.get("calls")
                .lines()
                .filter(|l| l.contains("upgrade"))
                .all(|l| l.contains(disable))
        );
        let all = apps.plan(&Act::Update(None)).unwrap();
        assert_eq!(all.changes.packages.len(), 2);
        assert!(vm.get("calls").contains(only));
    }
}

#[test]
fn arch_uses_a_private_database_for_refresh_and_never_accepts_download_lines_as_packages() {
    let vm = Sandbox::apt();
    vm.put("family", "pacman");
    vm.program(
        "pacman",
        r#"case "$*" in
       *-Sy*) echo ' core downloading...';;
       *-Qq*) echo unrelated;;
       *-Su*) printf 'draw\t2\t200\t\t\n';;
    esac"#,
    );
    let apps = vm.apps();
    vm.put("store/lists", "1\n");
    let Err(Problem::Loading(job)) = apps.plan(&Act::Update(None)) else {
        panic!()
    };
    assert_eq!(finish(&apps, &job), Status::Finished);
    let plan = apps.plan(&Act::Update(None)).unwrap();
    assert_eq!(plan.changes.packages[0].name, "draw");
    let calls = vm.get("calls");
    assert!(calls.contains("pacman -Sy --dbpath "));
    assert!(calls.contains("pacman -Su --needed --noconfirm -p --dbpath "));
    assert!(!calls.contains("-Syu"));
    assert_eq!(
        finish(&apps, &apps.apply(&plan, 1).unwrap()),
        Status::Finished
    );
    assert_eq!(
        vm.get("calls")
            .matches("pacman -Syu --needed --noconfirm")
            .count(),
        1
    );
}

#[test]
fn arch_repair_only_removes_an_abandoned_lock() {
    let vm = Sandbox::apt();
    vm.put("family", "pacman");
    fs::create_dir_all(vm.dir.path().join("pacman")).unwrap();
    vm.put("pacman/db.lck", "");
    let apps = vm.apps();
    let plan = apps.plan(&Act::Repair).unwrap();
    assert_eq!(
        finish(&apps, &apps.apply(&plan, 1).unwrap()),
        Status::Finished
    );
    assert!(!vm.dir.path().join("pacman/db.lck").exists());
}

#[test]
fn a_reused_pid_after_reboot_does_not_keep_a_dead_job_alive() {
    let vm = Sandbox::apt();
    fs::create_dir_all(vm.dir.path().join("store/jobs/test")).unwrap();
    vm.put("store/current", "test");
    vm.put(
        "store/jobs/test/pid",
        &format!("old {} 67\n", std::process::id()),
    );
    let apps = vm.apps();
    assert_eq!(
        apps.status(&apps.current().unwrap().unwrap()).unwrap(),
        Status::Interrupted
    );
}

#[test]
fn a_running_install_is_reported_before_audit_or_a_second_dry_run() {
    let vm = Sandbox::apt();
    fs::create_dir_all(vm.dir.path().join("store/jobs/test")).unwrap();
    vm.put("store/working", "test\n");
    vm.put("store/current", "test");
    vm.put("store/jobs/test/pid", "boot 345 67\n");
    vm.put("broken", "interrupted");
    let error = vm.apps().plan(&Act::Install("draw".into())).unwrap_err();
    assert!(matches!(error, Problem::Working(_)));
    assert!(!vm.dir.path().join("calls").exists());
}

#[test]
fn a_long_job_keeps_the_last_errors_for_a_follower_and_status() {
    let vm = Sandbox::apt();
    vm.program(
        "dpkg",
        r#"awk 'BEGIN{for(i=1;i<=997;i++)print i}'; echo final; exit 2"#,
    );
    let apps = vm.apps();
    let job = apps.apply(&apps.plan(&Act::Repair).unwrap(), 1).unwrap();
    assert!(matches!(finish(&apps,&job),Status::Failed(t) if t.last().unwrap()=="final"));
    let mut lines = Vec::new();
    apps.follow(&job, &Stop::default(), &mut |l| lines.push(l.text));
    assert_eq!(lines.len(), 998);
    assert_eq!(lines.last().unwrap(), "final");
}

#[test]
fn an_install_merges_the_ledger_that_exists_after_taking_the_lock() {
    let vm = Sandbox::apt();
    vm.program("setsid",r#"echo '{"installed":{"earlier":12},"prepared":["fonts"],"partial":false}' > store/apps.json
exec "$@""#);
    let apps = vm.apps();
    let job = apps
        .apply(&apps.plan(&Act::Install("draw".into())).unwrap(), 99)
        .unwrap();
    assert_eq!(finish(&apps, &job), Status::Finished);
    let ledger: serde_json::Value = serde_json::from_str(&vm.get("store/apps.json")).unwrap();
    assert_eq!(ledger["installed"]["earlier"], 12);
    assert_eq!(ledger["installed"]["draw"], 99);
    assert_eq!(ledger["prepared"][0], "fonts");
    assert_eq!(ledger["partial"], false);
}

#[test]
fn non_package_search_words_never_start_a_package_job() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    for text in ["계산기", "  ", "$", "-option", "한 글", "👀"] {
        assert!(apps.find(text).unwrap().is_empty());
    }
}

#[test]
fn missing_package_lists_start_a_job_before_search_or_checking_for_updates() {
    let vm = Sandbox::apt();
    vm.put("family", "dnf5");
    vm.program(
        "dnf5",
        "case \"$*\" in *makecache*) echo ready > cache/index;; esac",
    );
    vm.put("cache/index", "");
    let apps = vm.apps();
    let Err(Problem::Loading(job)) = apps.find("draw") else {
        panic!()
    };
    assert_eq!(finish(&apps, &job), Status::Finished);
    assert!(apps.find("draw").unwrap().is_empty());
    let calls = vm.get("calls");
    assert!(calls.contains("dnf5 --refresh makecache"));
    assert!(calls.contains("dnf5 -q --cacheonly repoquery"));
}

#[test]
fn a_korean_document_can_be_staged_and_discarded_with_editor_lock_files() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    vm.put(
        "files/draw.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\nExec=draw %f\n",
    );
    let apps = vm.apps();
    let doc = apps.stage("draw", "보고서 (1).odt", b"contents").unwrap();
    let base = vm.dir.path().join("runtime/files");
    let stage = fs::read_dir(&base).unwrap().next().unwrap().unwrap().path();
    fs::write(stage.join(".~lock.report.odt#"), []).unwrap();
    apps.discard(&doc).unwrap();
    apps.discard(&doc).unwrap();
    assert!(!stage.exists());
}

#[test]
fn a_document_of_an_app_that_ran_as_the_account_is_read_as_that_account() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    vm.put(
        "files/draw.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\nExec=draw %f\n",
    );
    let apps = vm.apps();
    let doc = apps.stage("draw", "report.odt", b"contents").unwrap();
    vm.program(
        "ls",
        r#"[ "$1" = -nd ] && echo "drwx------ 2 1000 1001 64 Jan 1 00:00 $2""#,
    );
    vm.program(
        "setpriv",
        r#"echo "$*" >> became; while [ "${1#--}" != "$1" ]; do shift; done; exec "$@""#,
    );
    assert_eq!(apps.copy_back(&doc, true).unwrap(), b"contents");
    let became = vm.get("became");
    assert!(
        became.starts_with("--reuid=1000 --regid=1001 --clear-groups cat ")
            && became.ends_with("/report.odt\n"),
        "{became}"
    );
    // A link that the account put in place of the file is refused before anything reads it.
    let stage = fs::read_dir(vm.dir.path().join("runtime/files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::rename(stage.join("report.odt"), vm.dir.path().join("secret")).unwrap();
    std::os::unix::fs::symlink(vm.dir.path().join("secret"), stage.join("report.odt")).unwrap();
    assert_eq!(apps.copy_back(&doc, true), Err(Problem::Missing));
    assert_eq!(vm.get("became").lines().count(), 1);
    apps.discard(&doc).unwrap();
    assert!(vm.dir.path().join("secret").exists());
}

#[test]
fn child_processes_never_inherit_a_wayland_trace() {
    let vm = Sandbox::apt();
    vm.program(
        "draw",
        r#"sh -c 'test -z "$WAYLAND_DEBUG" && test "$FIRECRAB_APP" = draw && echo ready'"#,
    );
    let script = format!("export WAYLAND_DEBUG=client\n{}", frame());
    let out = vm
        .run(
            &Place {
                on: true,
                ..Place::default()
            },
            &script,
            &["draw", "draw"],
            Limit::READ,
        )
        .unwrap();
    assert_eq!(out.out, b"ready\n");
}

#[test]
fn a_failed_discard_can_be_retried_without_following_a_symlink() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    vm.put(
        "files/draw.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\nExec=draw %f\n",
    );
    let apps = vm.apps();
    let doc = apps.stage("draw", "report.odt", b"contents").unwrap();
    let base = vm.dir.path().join("runtime/files");
    let stage = fs::read_dir(&base).unwrap().next().unwrap().unwrap().path();
    let old = base.join("old");
    fs::rename(&stage, &old).unwrap();
    std::os::unix::fs::symlink(&old, &stage).unwrap();
    assert!(apps.discard(&doc).is_err());
    assert!(old.join("report.odt").exists());
    fs::remove_file(&stage).unwrap();
    fs::rename(&old, &stage).unwrap();
    apps.discard(&doc).unwrap();
    assert!(!stage.exists());
}

#[test]
fn only_utf8_locales_are_selected_for_the_app() {
    let vm = Sandbox::apt();
    vm.program("locale", "cat choices");
    for (choices, expected) in [
        ("ko_KR\nko_KR.euckr\nko_KR.utf8\nC.utf8", "ko_KR.utf8"),
        ("ko_KR.euckr\nC.utf8", "C.UTF-8"),
        ("en_US.UTF-8\nko_KR.UTF-8", "ko_KR.UTF-8"),
    ] {
        vm.put("choices", choices);
        let script = format!(
            "{}\n[ -z \"$LC_ALL\" ] && [ \"$LANG\" = \"$1\" ]",
            include_str!("../src/guest/apps/locale.sh").replace("@language@", "ko")
        );
        let out = vm
            .local
            .run(
                &Place {
                    on: true,
                    ..Place::default()
                },
                &script,
                &[expected],
                Limit::READ,
            )
            .unwrap();
        assert_eq!(out.code, 0);
    }
}

#[test]
fn the_shelf_hides_gimp_only_when_the_repository_offers_version_two() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    for (version, available) in [("2.10.32", false), ("1:2.10.34", false), ("3.0.1", true)] {
        vm.put(
            "info",
            &format!("Package: gimp\nVersion: {version}\nDescription: Photo editing\n"),
        );
        assert_eq!(
            apps.shelf().unwrap().iter().any(|c| c.key == "gimp"),
            available
        );
    }
}

#[test]
fn held_packages_are_refused_in_the_first_simulation() {
    let vm = Sandbox::apt();
    vm.program("apt-get",r#"case " $* " in *" -y "*) echo 'E: Held packages were changed'; exit 100;; *) cat install;; esac"#);
    assert_eq!(
        vm.apps().plan(&Act::Install("draw".into())),
        Err(Problem::Program(vec![
            "E: Held packages were changed".into()
        ]))
    );
}

#[test]
fn reboot_and_pid_reuse_both_allow_recovery_and_end_the_old_log() {
    for previous in ["other 345 67\n", "boot 345 10\n"] {
        let vm = Sandbox::apt();
        fs::create_dir_all(vm.dir.path().join("store/jobs/old")).unwrap();
        vm.put("store/current", "old\n");
        vm.put("store/working", "old\n");
        vm.put("store/jobs/old/pid", previous);
        vm.put("store/jobs/old/log", "prior\n");
        let apps = vm.apps();
        let job = apps.current().unwrap().unwrap();
        assert_eq!(apps.status(&job).unwrap(), Status::Interrupted);
        assert_eq!(
            apps.follow(&job, &Stop::default(), &mut |_| {}),
            End::Code(1)
        );
        let plan = apps.plan(&Act::Repair).unwrap();
        assert_eq!(
            finish(&apps, &apps.apply(&plan, 1).unwrap()),
            Status::Finished
        );
    }
}

#[test]
fn an_old_lock_directory_does_not_swallow_a_new_job_id() {
    let vm = Sandbox::apt();
    fs::create_dir_all(vm.dir.path().join("store/working")).unwrap();
    vm.put("store/working/pid", "99999999\n");
    let apps = vm.apps();
    let plan = apps.plan(&Act::Repair).unwrap();
    assert_eq!(
        finish(&apps, &apps.apply(&plan, 1).unwrap()),
        Status::Finished
    );
    assert!(!vm.dir.path().join("store/working").exists());
}

#[test]
fn arch_repair_never_takes_the_lock_from_a_running_package_manager() {
    let vm = Sandbox::apt();
    vm.put("family", "pacman");
    fs::create_dir_all(vm.dir.path().join("pacman")).unwrap();
    vm.put("pacman/db.lck", "");
    vm.put("process/1/comm", "pacman\n");
    vm.program(
        "date",
        "if [ -f now ]; then echo 120; else echo 0; touch now; fi",
    );
    vm.program("lslocks", "exit 0");
    let apps = vm.apps();
    let plan = apps.plan(&Act::Repair).unwrap();
    let status = finish(&apps, &apps.apply(&plan, 1).unwrap());
    assert!(matches!(status,Status::Failed(lines) if lines.iter().any(|s|s.contains("pacman"))));
    assert!(vm.dir.path().join("pacman/db.lck").exists());
}

#[test]
fn opening_updates_reuses_fresh_lists_from_another_page() {
    let vm = Sandbox::apt();
    vm.put("store/lists", "0\n");
    let apps = vm.apps();
    let Err(Problem::Loading(job)) = apps.find("draw") else {
        panic!()
    };
    assert_eq!(finish(&apps, &job), Status::Finished);
    let response = apps.updates(100, false);
    if let Err(Problem::Loading(next)) = &response {
        finish(&apps, next);
    }
    assert_eq!(response.unwrap()[0].name, "draw");
    assert_eq!(
        vm.get("calls")
            .matches("APT::Update::Error-Mode=any update")
            .count(),
        1
    );
}

#[test]
fn a_successful_command_without_an_index_does_not_start_an_endless_refresh() {
    let vm = Sandbox::apt();
    vm.put("cache/index", "");
    let apps = vm.apps();
    let Err(Problem::Loading(job)) = apps.find("draw") else {
        panic!()
    };
    assert!(matches!(finish(&apps, &job), Status::Failed(_)));
}

#[test]
fn no_early_alpine_upgrade_still_allows_the_regular_transaction() {
    let vm = Sandbox::apt();
    vm.put("family", "apk-tools 3.0");
    vm.program(
        "apk",
        r#"case "$*" in *-only*) exit 0;; *) echo '(1/1) Upgrading draw (1 -> 2)';; esac"#,
    );
    let plan = vm.apps().plan(&Act::Update(None)).unwrap();
    assert_eq!(plan.changes.packages.len(), 1);
}

#[test]
fn every_manager_gets_its_indexes_in_a_separate_job_and_uses_them_for_search() {
    for (detect, tool, refresh, search) in [
        (
            "apt",
            "apt-get",
            "APT::Update::Error-Mode=any update",
            "apt-cache search",
        ),
        ("4.20.1", "dnf", "--refresh makecache", " -C "),
        ("dnf5", "dnf5", "--refresh makecache", " --cacheonly "),
        ("apk-tools 2.14", "apk", "apk update", "--no-network search"),
        ("apk-tools 3.0", "apk", "apk update", "--no-network search"),
        (
            "zypper",
            "zypper",
            "zypper -n refresh",
            "--no-refresh -x se",
        ),
        (
            "pacman",
            "pacman",
            "pacman -Sy --dbpath",
            "pacman -Ss --dbpath",
        ),
    ] {
        let vm = Sandbox::apt();
        vm.put("family", detect);
        vm.put("store/lists", "1\n");
        vm.program(tool, "exit 0");
        let apps = vm.apps();
        let Err(Problem::Loading(job)) = apps.find("draw") else {
            panic!("{detect}")
        };
        assert_eq!(finish(&apps, &job), Status::Finished);
        assert!(apps.find("draw").is_ok(), "{detect}");
        let calls = vm.get("calls");
        assert_eq!(calls.matches(refresh).count(), 1, "{detect}");
        assert!(calls.contains(search), "{detect}");
        assert!(!vm.dir.path().join("store/apps.json").exists());
    }
}

#[test]
fn document_names_are_limited_by_bytes_and_never_by_launcher_rules() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    vm.put("files/draw.desktop","[Desktop Entry]\nType=Application\nName=Paint\nPath=/opt/Drawing\\sTools\nExec=draw --open=%u\n");
    let apps = vm.apps();
    for invalid in [
        "",
        ".",
        "..",
        "./filename",
        "\0",
        "a\nb",
        "\u{7f}",
        &"é".repeat(128),
    ] {
        assert!(matches!(
            apps.stage("draw", invalid, b""),
            Err(Problem::Invalid)
        ));
    }
    for valid in ["-image #1?.png", ".config", &"글".repeat(85)] {
        let doc = apps.stage("draw", valid, b"123").unwrap();
        assert_eq!(apps.copy_back(&doc, true).unwrap(), b"123");
        apps.discard(&doc).unwrap();
    }
}

#[test]
fn one_quit_timeout_covers_all_instances_before_either_signal() {
    let vm = Sandbox::apt();
    vm.program("gapplication", "exit 0");
    vm.program("timeout", "[ \"$1\" = 2 ] || exit 1; exit 124");
    vm.program("sleep", "exit 0");
    vm.program("signal", "exit 0");
    vm.apps().close("draw", &mut |_| false).unwrap();
    let calls = vm.get("calls");
    assert_eq!(calls.matches("timeout 2 sh -c").count(), 1);
    assert!(!calls.lines().any(|l| l.starts_with("signal ")));
}

#[test]
fn the_lock_owner_rechecks_packages_newly_needed_for_windows_before_removing_them() {
    let vm = Sandbox::apt();
    vm.program(
        "setsid",
        r#"echo '{"installed":{},"prepared":["libdraw"]}' > store/apps.json
exec "$@""#,
    );
    let apps = vm.apps();
    let plan = apps.plan(&Act::Remove("draw".into())).unwrap();
    let job = apps.apply(&plan, 1).unwrap();
    assert_eq!(finish(&apps, &job), Status::Changed);
    assert!(!vm.dir.path().join("did").exists());
}

#[test]
fn applying_a_delta_to_an_empty_or_damaged_ledger_keeps_ownership_uncertain() {
    for ledger in ["", r#"{"installed":{"old":1},"partial":tr"#] {
        let vm = Sandbox::apt();
        vm.put("store/apps.json", ledger);
        let apps = vm.apps();
        let job = apps
            .apply(&apps.plan(&Act::Install("draw".into())).unwrap(), 123)
            .unwrap();
        assert_eq!(finish(&apps, &job), Status::Finished);
        let updated: serde_json::Value = serde_json::from_str(&vm.get("store/apps.json")).unwrap();
        assert_eq!(updated["partial"], true);
        assert_eq!(updated["installed"]["draw"], 123);
        assert!(updated["installed"]["old"].is_null());
    }
}

#[test]
fn the_ubuntu_entry_uses_the_shelf_name_when_the_korean_translation_is_separate() {
    let vm = Sandbox::apt();
    fs::create_dir(vm.dir.path().join("files")).unwrap();
    let file = "files/org.gnome.Calculator.desktop";
    let data = include_str!("data/ubuntu-calculator.desktop");
    vm.put(file, data);
    vm.put(
        "owners",
        "gnome-calculator: /usr/share/applications/org.gnome.Calculator.desktop\n",
    );
    let apps = vm.apps();
    assert_eq!(apps.installed("en").unwrap()[0].name, "Calculator");
    assert_eq!(apps.installed("ko-KR").unwrap()[0].name, "계산기");
    vm.put(
        file,
        &data.replace("Name=Calculator", "Name=Calculator\nName[ko]=공학 계산기"),
    );
    assert_eq!(apps.installed("ko").unwrap()[0].name, "공학 계산기");
    vm.put(file, &data.replace("Name=Calculator", "Name=Custom"));
    assert_eq!(apps.installed("ko").unwrap()[0].name, "Custom");
}

#[test]
fn the_ubuntu_upgrade_counts_only_the_change_to_a_native_multiarch_package() {
    let vm = Sandbox::apt();
    let fields: Vec<_> = include_str!("data/ubuntu-update.txt")
        .split_once('\n')
        .unwrap()
        .1
        .split("\n---\n")
        .collect();
    let (arch, details) = fields[0].split_once('\n').unwrap();
    vm.put("arch", arch);
    vm.program(
        "dpkg",
        r#"if [ "$1" = --print-architecture ]; then cat arch; echo; fi"#,
    );
    vm.put("details", details);
    vm.put("install", fields[1]);
    vm.put("info", fields[2]);
    let plan = vm
        .apps()
        .plan(&Act::Update(Some("libpcre2-8-0".into())))
        .unwrap();
    assert_eq!(plan.changes.disk, Some(1024));
    assert_eq!(plan.changes.download, Some(237450));
}

#[test]
fn ubuntu_can_remove_calculator_without_the_protected_icon_theme_or_its_dependencies() {
    let vm = Sandbox::apt();
    let (default, kept) = include_str!("data/ubuntu-remove.txt")
        .split_once('\n')
        .unwrap()
        .1
        .split_once("\n---\n")
        .unwrap();
    vm.put("remove", default);
    vm.put("kept", kept);
    vm.put("required","0 upgraded, 0 newly installed, 1 to remove and 22 not upgraded.\nRemv gnome-calculator [1:50.0-1ubuntu1]\n");
    vm.program("apt-get",r#"case "$*" in
        *--autoremove*) case "$*" in *NeverAutoRemove*adwaita-icon-theme*) cat kept;; *) cat remove;; esac;;
        *AutomaticRemove=false*) cat required;;
        *) cat baseline;;
    esac"#);
    let plan = vm
        .apps()
        .plan(&Act::Remove("gnome-calculator".into()))
        .unwrap();
    assert_eq!(plan.changes.goes.len(), 117);
    assert!(
        !plan
            .changes
            .goes
            .iter()
            .any(|p| p.name == "adwaita-icon-theme")
    );
    assert!(
        !plan
            .changes
            .goes
            .iter()
            .any(|p| p.name == "gtk-update-icon-cache")
    );
}

const FIRECRAB: &str = "/etc/firecrab/busybox";

fn init_guest(target: &str) -> Sandbox {
    let vm = Sandbox::apt();
    vm.program("boot-program", "exit 0");
    fs::create_dir_all(vm.dir.path().join("sbin")).unwrap();
    std::os::unix::fs::symlink(target, vm.dir.path().join("sbin/init")).unwrap();
    vm.program(
        "dpkg-divert",
        r#"for name do :; done
case "$name" in
    "$TMPDIR/sbin/init") file=divert;;
    "$TMPDIR/usr/sbin/init") file=usr-divert;;
    *) exit 12;;
esac
case " $* " in
    *" --truename "*) cat "$file";;
    *" --add "*)
        case " $* " in *" --no-rename "*) ;; *) exit 13;; esac
        case " $* " in *" --local "*) ;; *) exit 14;; esac
        while [ "$1" != --divert ]; do shift || exit 15; done
        if [ -f "$file" ]; then [ "$(cat "$file")" = "$2" ]; else echo "$2" > "$file"; fi;;
    *) exit 16;;
esac"#,
    );
    vm
}

fn assert_init(vm: &Sandbox, target: &str) {
    let link = fs::read_link(vm.dir.path().join("sbin/init")).unwrap();
    assert_eq!(link, Path::new(target));
    assert_eq!(fs::read_dir(vm.dir.path().join("sbin")).unwrap().count(), 1);
}

fn repair_with(vm: &Sandbox, body: &str) -> Status {
    vm.program(
        "dpkg",
        &format!("if [ \"$1\" = --print-architecture ]; then echo arm64; exit 0; fi\n{body}"),
    );
    let apps = vm.apps();
    let plan = apps.plan(&Act::Repair).unwrap();
    finish(&apps, &apps.apply(&plan, 1).unwrap())
}

#[test]
fn init_survives_systemd_sysv_on_either_path_and_a_second_job() {
    let vm = init_guest(FIRECRAB);
    for _ in 0..2 {
        let status = repair_with(
            &vm,
            r#"
test -s divert && test -s usr-divert || ln -sf /usr/lib/systemd/systemd sbin/init
test "$(readlink sbin/init)" = /etc/firecrab/busybox || exit 20
echo kept > did"#,
        );
        assert_eq!(status, Status::Finished);
        assert_init(&vm, FIRECRAB);
        assert_eq!(vm.get("did"), "kept\n");
        assert!(vm.get("divert").trim_end().ends_with("/sbin/init.distrib"));
        assert!(
            vm.get("usr-divert")
                .trim_end()
                .ends_with("/usr/sbin/init.distrib")
        );
    }
}

#[test]
fn init_is_restored_after_a_non_apt_manager_replaces_it() {
    let vm = init_guest(FIRECRAB);
    vm.put("family", "apk-tools 3.0");
    vm.put("store/lists", "1\n");
    vm.program("apk", "rm sbin/init && echo replacement > sbin/init");
    let apps = vm.apps();
    let Err(Problem::Loading(job)) = apps.find("draw") else {
        panic!()
    };
    assert_eq!(finish(&apps, &job), Status::Finished);
    assert_init(&vm, FIRECRAB);
    assert!(!vm.get("calls").contains("dpkg-divert"));
}

#[test]
fn init_owned_by_another_system_is_left_to_its_manager() {
    let vm = init_guest("/custom/init");
    assert_eq!(
        repair_with(&vm, "ln -sf /custom/new sbin/init"),
        Status::Finished
    );
    assert_init(&vm, "/custom/new");
    assert!(!vm.get("calls").contains("dpkg-divert"));
}

#[test]
fn init_is_restored_when_a_command_fails_or_the_job_receives_a_signal() {
    for end in [
        "exit 9",
        r#"read -r boot pid ticks < "store/jobs/$(cat store/current)/pid"
kill -s TERM "$pid""#,
    ] {
        let vm = init_guest(FIRECRAB);
        let status = repair_with(&vm, &format!("ln -sf /other/init sbin/init\n{end}"));
        assert_init(&vm, FIRECRAB);
        assert!(matches!(status, Status::Failed(_)));
    }
}

#[test]
fn init_diversion_failure_stops_before_a_package_changes() {
    let vm = init_guest(FIRECRAB);
    vm.program("dpkg-divert", "exit 8");
    let status = repair_with(&vm, "touch did");
    assert!(!vm.dir.path().join("did").exists());
    assert_init(&vm, FIRECRAB);
    assert!(
        matches!(status,Status::Failed(lines) if lines.iter().any(|s|s.contains("/sbin/init")))
    );
}

#[test]
fn init_restore_failure_cannot_be_reported_as_finished() {
    let vm = init_guest(FIRECRAB);
    let status = repair_with(&vm, "rm sbin/init && mkdir sbin/init");
    assert!(
        matches!(status,Status::Failed(lines) if lines.iter().any(|s|s.contains("/sbin/init")))
    );
}

#[test]
fn init_is_protected_in_every_package_job() {
    for act in [
        Act::PrepareWindows,
        Act::Install("draw".into()),
        Act::Remove("draw".into()),
        Act::Update(None),
        Act::Update(Some("draw".into())),
        Act::Repair,
    ] {
        let vm = init_guest(FIRECRAB);
        let apps = vm.apps();
        let plan = apps.plan(&act).unwrap();
        let job = apps.apply(&plan, 1).unwrap();
        let _ = finish(&apps, &job);
        assert!(vm.get("calls").contains("dpkg-divert"), "{act:?}");
    }
}

#[test]
fn a_firecrab_install_requests_dbus_x11_only_without_a_session_provider() {
    for (target, session, need) in [
        (FIRECRAB, "", true),
        (
            FIRECRAB,
            "installed\tdbus-user-session\tdbus-session-bus\n",
            false,
        ),
        (FIRECRAB, "installed\tdbus-x11\tdbus-session-bus\n", false),
        (
            FIRECRAB,
            "installed\tcustom\tdbus-session-bus, other\n",
            false,
        ),
        (
            FIRECRAB,
            "config-files\tdbus-user-session\tdbus-session-bus\n",
            true,
        ),
        ("/another/init", "", false),
    ] {
        for act in [Act::Install("draw".into()), Act::PrepareWindows] {
            let vm = init_guest(target);
            vm.put("sessions", &format!("installed\tbase-files\t\n{session}"));
            vm.program("dpkg-query", r#"case "$*" in *Provides*) cat sessions;; *-S*) cat owners;; *) cat details;; esac"#);
            let apps = vm.apps();
            let plan = apps.plan(&act).unwrap();
            let job = apps.apply(&plan, 1).unwrap();
            assert_eq!(finish(&apps, &job), Status::Finished);
            let calls = vm.get("calls");
            let installs: Vec<_> = calls
                .lines()
                .filter(|l| l.starts_with("apt-get ") && l.contains(" install "))
                .collect();
            assert_eq!(installs.len(), 4);
            for line in installs {
                assert_eq!(line.ends_with(" dbus-x11"), need, "{act:?} {line}");
            }
        }
    }
}

#[test]
fn init_cannot_be_verified_when_the_program_is_missing() {
    let vm = init_guest(FIRECRAB);
    let status = repair_with(&vm, "rm boot-program");
    assert!(
        matches!(status,Status::Failed(lines) if lines.iter().any(|s|s.contains("/etc/firecrab/busybox")))
    );
}

#[test]
fn init_checks_cannot_silently_ignore_a_readlink_error() {
    let vm = init_guest(FIRECRAB);
    vm.program(
        "readlink",
        r#"if [ "$1" = -n ]; then exit 7; fi; echo /etc/firecrab/busybox"#,
    );
    let status = repair_with(&vm, "touch did");
    assert!(!vm.dir.path().join("did").exists());
    assert!(
        matches!(status,Status::Failed(lines) if lines.iter().any(|s|s.contains("/sbin/init")))
    );
}

#[test]
fn a_shelf_choice_and_a_search_hit_for_the_same_program_use_different_defaults() {
    for (fixture, family, tool, option) in [
        ("apt", "apt", "apt-get", "--no-install-recommends"),
        ("dnf4", "4.20.1", "dnf", "--setopt=install_weak_deps=False"),
        ("dnf5", "dnf5", "dnf5", "--setopt=install_weak_deps=False"),
        ("zypper", "zypper", "zypper", "--no-recommends"),
    ] {
        for on_shelf in [true, false] {
            let vm = init_guest(FIRECRAB);
            vm.fixture(fixture);
            vm.put("family", family);
            for file in ["install", "info"] {
                vm.put(file, &vm.get(file).replace("draw", "nautilus"));
            }
            vm.program(
                "dpkg-query",
                r#"case "$*" in *Provides*) printf 'installed\tbase-files\t\n';; esac"#,
            );
            vm.program(
                tool,
                r#"case " $* " in
                *" --assumeno "*) cat install; exit 1;;
                *" -D "*|*" -s "*) cat install;;
                *) echo done > did;;
            esac"#,
            );
            let apps = vm.apps();
            let act = if on_shelf {
                Act::Shelf {
                    key: "files".into(),
                    language: "ko".into(),
                }
            } else {
                Act::Install("nautilus".into())
            };
            let plan = apps.plan(&act).unwrap();
            let job = apps.apply(&plan, 11).unwrap();
            assert_eq!(finish(&apps, &job), Status::Finished);
            assert_eq!(vm.get("did"), "done\n");
            assert!(vm.get("store/apps.json").contains("\"nautilus\":11"));
            let calls = vm.get("calls");
            let installs: Vec<_> = calls
                .lines()
                .filter(|s| s.starts_with(&format!("{tool} ")) && s.contains("nautilus"))
                .collect();
            assert_eq!(installs.len(), 4);
            for line in installs {
                assert_eq!(line.contains(option), on_shelf, "{line}");
                assert_eq!(
                    line.split_whitespace().any(|n| n == "gvfs"),
                    on_shelf,
                    "{line}"
                );
                assert_eq!(line.contains("dbus-x11"), fixture == "apt", "{line}");
            }
        }
    }
}

#[test]
fn an_empty_owner_after_a_hard_stop_cannot_block_repair_or_steal_a_live_job() {
    let recorded = include_str!("data/ubuntu-restart.txt");
    for live in [false, true] {
        let vm = Sandbox::apt();
        let name = "a".repeat(34);
        let folder = format!("store/jobs/{name}");
        fs::create_dir_all(vm.dir.path().join(&folder)).unwrap();
        for line in recorded.lines().filter(|l| l.ends_with(" bytes 0")) {
            let file = line.split_whitespace().next().unwrap();
            if file != "working" {
                vm.put(&format!("{folder}/{file}"), "");
            }
        }
        vm.put("store/current", &format!("{name}\n"));
        vm.put(
            &format!("{folder}/pid"),
            if live {
                "boot 345 67\n"
            } else {
                "old 345 67\n"
            },
        );
        fs::hard_link(
            vm.dir.path().join(&folder).join("id"),
            vm.dir.path().join("store/working"),
        )
        .unwrap();
        let apps = vm.apps();
        let job = apps.current().unwrap().unwrap();
        if live {
            assert_eq!(apps.plan(&Act::Repair), Err(Problem::Working(job)));
            continue;
        }
        assert_eq!(apps.status(&job), Ok(Status::Interrupted));
        let preview = apps.plan(&Act::Repair).unwrap();
        let next = apps.apply(&preview, 1).unwrap();
        assert_eq!(finish(&apps, &next), Status::Finished);
        assert_eq!(apps.status(&job), Ok(Status::Interrupted));
        assert!(vm.get("calls").lines().any(|l| l.starts_with("sync ")));
    }
}

#[test]
fn nautilus_can_be_removed_without_installing_a_replacement_desktop() {
    let vm = Sandbox::apt();
    let cases: Vec<_> = include_str!("data/ubuntu-nautilus.txt")
        .split_once('\n')
        .unwrap()
        .1
        .split("\n---\n")
        .collect();
    vm.put("baseline", cases[0]);
    vm.put("required", cases[1]);
    vm.put("remove", cases[2]);
    vm.program(
        "apt-get",
        r#"case " $* " in
        *" remove --autoremove "*) cat remove;;
        *" remove nautilus "*) cat required;;
        *) cat baseline;;
    esac"#,
    );
    let plan = vm.apps().plan(&Act::Remove("nautilus".into())).unwrap();
    assert_eq!(plan.changes.goes.len(), 451);
    assert!(plan.changes.packages.is_empty());
    assert!(plan.changes.goes.iter().any(|p| p.name == "nautilus"));
    vm.put(
        "baseline",
        "0 upgraded, 0 newly installed, 1 to remove and 15 not upgraded.\nRemv unrelated [1]\n",
    );
    assert_eq!(
        vm.apps().plan(&Act::Remove("nautilus".into())),
        Err(Problem::Invalid)
    );
}

#[test]
fn the_question_keeps_the_space_shortage_but_the_install_still_refuses_it() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    vm.put("free", "1");
    let plan = apps.review(&Act::Install("draw".into())).unwrap();
    assert_eq!(plan.short(), 6072);
    assert_eq!(apps.apply(&plan, 1234), Err(Problem::NoSpace));
}

#[test]
fn a_hidden_job_skips_the_log_and_the_next_view_reads_only_the_counts() {
    use firecrab_desktop::{guest::apps::install::Tracker, words::Words};

    struct Page<'a>(&'a Sandbox, Stop, bool);
    impl Shell for Page<'_> {
        fn run(
            &self,
            vm: &Place,
            script: &str,
            args: &[&str],
            limit: Limit,
        ) -> Result<Output, Lack> {
            let out = self.0.run(vm, script, args, limit)?;
            if script.contains("BEGIN counts") {
                let text = std::str::from_utf8(&out.out).unwrap();
                assert!(!text.contains("libexpat1"));
                assert!(text.contains(if self.2 { "274500 0 0 0" } else { "waiting" }));
                self.1.ask();
            }
            Ok(out)
        }
        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            panic!("The display must never receive package manager output")
        }
    }
    let vm = Sandbox::apt();
    let plan = vm.apps().plan(&Act::Install("draw".into())).unwrap();
    let tracker = Tracker::for_plan(&plan, || {}).unwrap();
    fs::create_dir_all(vm.dir.path().join("store/jobs/test")).unwrap();
    vm.put("store/current", "test");
    vm.put("store/jobs/test/pid", "boot 345 67\n");
    for shown in [false, true] {
        if shown {
            let log = include_str!("../src/guest/apps/install/apt.txt");
            vm.put(
                "store/jobs/test/log",
                &log.lines().take(2).collect::<Vec<_>>().join("\n"),
            );
        }
        tracker.show(shown);
        let page = Page(&vm, Stop::default(), shown);
        let apps = Apps::connect(
            &page,
            Place {
                on: true,
                ..Default::default()
            },
        )
        .unwrap();
        let job = apps.current().unwrap().unwrap();
        assert!(apps.observe(&job, &page.1, &tracker).is_err());
        assert!(page.1.asked());
        assert_eq!(tracker.line(Words::EN).fraction.is_some(), shown);
    }
}

#[test]
fn arch_repair_keeps_a_lock_for_other_managers_and_unrelated_open_descriptors() {
    for process in ["packagekitd", "pamac-daemon", "other"] {
        let vm = Sandbox::apt();
        vm.put("family", "pacman");
        fs::create_dir_all(vm.dir.path().join("pacman")).unwrap();
        vm.put("pacman/db.lck", "");
        vm.put("process/1/comm", process);
        if process == "other" {
            fs::create_dir_all(vm.dir.path().join("process/1/fd")).unwrap();
            fs::hard_link(
                vm.dir.path().join("pacman/db.lck"),
                vm.dir.path().join("process/1/fd/9"),
            )
            .unwrap();
        }
        vm.program(
            "date",
            "if [ -f now ]; then echo 120; else echo 0; touch now; fi",
        );
        vm.program("lslocks", "exit 0");
        let apps = vm.apps();
        let plan = apps.plan(&Act::Repair).unwrap();
        let status = finish(&apps, &apps.apply(&plan, 1).unwrap());
        assert!(matches!(status, Status::Failed(_)));
        assert!(vm.dir.path().join("pacman/db.lck").exists());
    }
}

#[test]
fn package_checks_share_the_longer_limit_and_use_local_apt_caches() {
    let vm = Sandbox::apt();
    let apps = vm.apps();
    apps.shelf().unwrap();
    apps.plan(&Act::Install("draw".into())).unwrap();
    apps.updates(1, false).unwrap();
    for line in vm
        .get("calls")
        .lines()
        .filter(|s| s.starts_with("apt-cache ") || s.starts_with("apt-get -s "))
    {
        assert!(
            line.contains(
                "-o Dir::Cache::pkgcache=pkgcache.bin -o Dir::Cache::srcpkgcache=srcpkgcache.bin"
            ),
            "{line}"
        );
    }
}

#[test]
fn package_checks_wait_for_a_previous_preview() {
    let vm = Sandbox::apt();
    vm.program(
        "apt-get",
        "touch entered; while [ ! -e proceed ]; do sleep 0.01; done; cat install",
    );
    let apps = vm.apps();
    let act = Act::Install("draw".into());
    std::thread::scope(|scope| {
        let first = scope.spawn(|| apps.plan(&act));
        let started = std::time::Instant::now();
        while !vm.dir.path().join("entered").exists() {
            assert!(started.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let release = scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            vm.put("proceed", "");
        });
        let next = apps.review(&act);
        release.join().unwrap();
        assert_eq!(next.unwrap(), first.join().unwrap().unwrap());
    });
}
