use std::fs;
use std::path::Path;
use std::process::Command;

use firecrab_desktop::guest::podbag::*;
use firecrab_desktop::guest::shell::*;
use tempfile::TempDir;

struct StandIn(Local);

impl Shell for StandIn {
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        if script == include_str!("../src/guest/podbag/kernel.sh")
            || script == include_str!("../src/guest/podbag/features.sh")
        {
            return self.0.run(
                vm,
                "if [ -f missing ]; then printf 'bridge\\nveth\\n'; fi\n",
                &[],
                limit,
            );
        }
        assert!(!script.contains("mount -t "));
        assert!(args.iter().all(|s| !s.contains("do-not-print")));
        let script = script
            .replace("/usr/local/bin/podbag", "$base/target")
            .replace("/etc/podbag", "$base/etc")
            .replace("/etc/firecrab", "$base/etc")
            .replace("/var/lib/firecrab/podbag", "$base/ledger")
            .replace("/var/lib/podbag/volumes", "$base/volumes-dir")
            .replace("/var/lib/podbag", "$base")
            .replace("/proc/net/", "$base/proc/")
            .replace("/root/work/", "$base/work/")
            .replace("/run/podbag/docker.sock.standby", "$base/standby")
            .replace("$sock.standby", "$base/standby");
        self.0.run(vm, &format!("base=$PWD\n{script}"), args, limit)
    }
    fn command(&self, vm: &Place, args: &[&str], terminal: bool) -> Result<Command, Lack> {
        self.0.command(vm, args, terminal)
    }
    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        self.0.follow(vm, script, args, stop, line)
    }
}

fn executable(dir: &Path, file: &str, script: &str) {
    let path = dir.join(file);
    fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

struct Test {
    dir: TempDir,
    vm: Place,
    guest: Guest<StandIn>,
}
impl Test {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path();
        executable(bin, "podbag", include_str!("fixtures/podbag.sh"));
        executable(bin, "sha256sum", "#!/bin/sh\ncat\n");
        executable(bin, "stat", "#!/bin/sh\ncat \"$3\"\n");
        for name in ["old-data", "db-data"] {
            let dir = bin.join("volumes-dir").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("meta.json"),
                "1:2:2026-12-01 00:00:00.008000030 +0000",
            )
            .unwrap();
        }
        for (file, s) in [
            ("containers", include_str!("fixtures/containers.txt")),
            ("images", include_str!("fixtures/images.txt")),
            ("volumes", include_str!("fixtures/volumes.txt")),
            ("networks", include_str!("fixtures/networks.txt")),
        ] {
            fs::write(bin.join(file), s.split_once('\n').unwrap().1).unwrap();
        }
        fs::create_dir_all(bin.join("ledger/projects")).unwrap();
        fs::create_dir_all(bin.join("proc")).unwrap();
        fs::create_dir_all(bin.join("work/a b")).unwrap();
        let guest = Guest::new(StandIn(Local::new(bin)), bin.join("cache"));
        Self {
            dir,
            vm: Place {
                id: "one".into(),
                name: "dev".into(),
                on: true,
                ..Place::default()
            },
            guest,
        }
    }
    fn write(&self, file: &str, s: &str) {
        fs::write(self.dir.path().join(file), s).unwrap();
    }
    fn get(&self, file: &str) -> String {
        fs::read_to_string(self.dir.path().join(file)).unwrap()
    }
    fn read(&self, page: Page) -> Snapshot {
        self.guest.read(&self.vm, page).unwrap()
    }
    fn plan(&self, act: &Act) -> Result<Plan, Error> {
        self.guest.plan(&self.vm, act)
    }
    fn apply(&self, act: &Act) -> Result<Done, Error> {
        self.guest.apply(
            &self.vm,
            act,
            &self.plan(act)?,
            &Stop::default(),
            &mut |_| {},
        )
    }
}

#[test]
fn an_overview_uses_only_the_four_observation_requests() {
    let t = Test::new();
    let rows = t.read(Page::Overview);
    assert!(rows.missing.is_empty());
    assert_eq!(
        t.get("paths"),
        "/containers/json?all=1\n/images/json\n/volumes\n/networks\n"
    );
    assert!(!t.get("calls").contains("stats"));
    assert_eq!(rows.engine.version, "0.6.1");
    assert_eq!(rows.containers[0].health.as_deref(), Some("healthy"));
    assert_eq!(rows.containers[1].ports, None);
    assert_eq!(rows.images.len(), 4);
    assert_eq!(rows.images[1].used_by, ["web"]);
    assert_eq!(rows.images[2].used_by, ["db"]);
    assert_eq!(rows.volumes[0].used_by, ["db"]);
    assert_eq!(rows.networks[1].members, ["db"]);
    assert_eq!(rows.projects[0].members.len(), 2);
    assert_eq!(rows.projects[0].file, None);
}

#[test]
fn opening_a_sleeping_engine_reads_once_and_timers_keep_the_rows() {
    let t = Test::new();
    t.write("standby", "");
    let rows = t.guest.open(&t.vm, Page::Containers).unwrap();
    assert!(!rows.containers.is_empty());
    assert!(!rows.asleep);
    let before = t.get("calls");
    assert_eq!(
        before
            .matches("engine --target podbag list container")
            .count(),
        1
    );
    let cached = t.read(Page::Containers);
    assert!(cached.asleep);
    assert_eq!(cached.containers, rows.containers);
    assert_eq!(t.get("calls"), before);
}

#[test]
fn a_sleeping_service_keeps_its_last_time_and_is_not_restarted() {
    let t = Test::new();
    let old = t.read(Page::Overview);
    t.write("standby", "");
    let before = t.get("calls");
    let rows = t.read(Page::Containers);
    assert!(rows.asleep);
    assert_eq!(old.observed, rows.observed);
    assert_eq!(old.containers, rows.containers);
    assert_eq!(before, t.get("calls"));
    fs::remove_file(t.dir.path().join("standby")).unwrap();
    for f in ["silent", "refused"] {
        t.write(f, "");
        assert!(t.read(Page::Volumes).asleep);
        fs::remove_file(t.dir.path().join(f)).unwrap();
    }
    assert!(!t.get("paths").contains("/system/df"));
    t.write("silent", "");
    let other = Place {
        id: "two".into(),
        on: true,
        ..Place::default()
    };
    assert_eq!(t.guest.read(&other, Page::Images), Err(Lack::Asleep));
}

#[test]
fn only_visible_running_containers_are_sampled_and_only_open_volumes_are_sized() {
    let t = Test::new();
    let rows = t.read(Page::Containers);
    assert_eq!(rows.containers[0].r#use.as_ref().unwrap().cpu, 150);
    assert!(!t.get("paths").contains("/system/df"));
    t.write(
        "containers",
        &t.get("containers").replace("\"running\"", "\"exited\""),
    );
    let rows = t.read(Page::Containers);
    assert_eq!(rows.containers[0].ports, Some(vec![Port::tcp(8080, 80)]));
    assert_eq!(t.get("calls").matches("stats --no-stream").count(), 1);
    assert_eq!(t.read(Page::Volumes).volumes[0].bytes, None);
    assert_eq!(t.read(Page::Measure).volumes[0].bytes, Some(84));
    assert_eq!(t.read(Page::Volumes).volumes[0].bytes, Some(84));
    assert_eq!(t.get("paths").matches("/system/df").count(), 1);
}

#[test]
fn a_missing_section_leaves_other_rows_intact_but_blocks_deletion() {
    let t = Test::new();
    t.write("swarm", "");
    let rows = t.read(Page::Overview);
    assert_eq!(rows.missing, [Page::Networks]);
    assert_eq!(rows.containers.len(), 2);
    assert_eq!(t.plan(&Act::Clean(What::Volumes)), Err(Error::Incomplete));
    t.write("standby", "");
    let asleep = t.read(Page::Overview);
    assert!(asleep.asleep);
    assert_eq!(asleep.missing, rows.missing);
    assert_eq!(asleep.containers, rows.containers);
}

#[test]
fn a_stopped_database_keeps_its_network_volume_and_image() {
    let t = Test::new();
    for act in [
        Act::RemoveNetwork("back".into()),
        Act::RemoveVolume("db-data".into()),
        Act::RemoveImage("docker.io/library/postgres:17".into()),
    ] {
        assert_eq!(t.plan(&act), Err(Error::UsedBy(vec!["db".into()])));
    }
    for (kind, name) in [
        (What::Volumes, "old-data"),
        (What::Networks, "unused"),
        (What::Images, "old:3"),
        (What::Containers, "db"),
    ] {
        let plan = t.plan(&Act::Clean(kind)).unwrap();
        assert_eq!(plan.goes.len(), 1);
        assert_eq!(plan.goes[0].name, name);
        assert_eq!(plan.data, kind == What::Volumes);
    }
    t.apply(&Act::Clean(What::Volumes)).unwrap();
    t.apply(&Act::Clean(What::Networks)).unwrap();
    let calls = t.get("calls");
    assert!(calls.contains("volume rm old-data\n") && calls.contains("network rm unused\n"));
    assert!(
        !calls.contains("prune") && !calls.contains("rm db-data") && !calls.contains("rm back")
    );
}

#[test]
fn replacing_a_volume_with_the_same_name_requires_a_new_confirmation() {
    let t = Test::new();
    let act = Act::RemoveVolume("old-data".into());
    let plan = t.plan(&act).unwrap();
    t.write(
        "volumes",
        &t.get("volumes").replace("2026-12-02", "2026-12-03"),
    );
    assert!(matches!(
        t.guest
            .apply(&t.vm, &act, &plan, &Stop::default(), &mut |_| {}),
        Err(Error::Changed(_))
    ));
    assert!(!t.get("calls").contains("volume rm"));
}

fn new_web() -> Act {
    Act::Create(NewContainer {
        name: "web".into(),
        image: "nginx:1.29".into(),
        data_at: Some("/data".into()),
        memory: Some(512 << 20),
        ports: vec![Port::tcp(8080, 80)],
        environment: vec![("DEMO".into(), "do-not-print' x".into())],
        ..NewContainer::default()
    })
}

#[test]
fn creation_picks_the_next_name_and_port_and_passes_only_an_environment_name() {
    let t = Test::new();
    t.write("proc/tcp", "1: 00000000:1F91 ignored\n");
    t.write("proc/tcp6", "");
    let done = t.apply(&new_web()).unwrap();
    assert_eq!(done.name.as_deref(), Some("web-2"));
    assert_eq!(done.ports, [Port::tcp(8082, 80)]);
    let calls = t.get("calls");
    assert!(calls.contains("run -d --restart unless-stopped --name web-2"));
    assert!(calls.contains("-p 8082:80/tcp -m 536870912 -e DEMO nginx:1.29"));
    assert!(!calls.contains("do-not-print"));
    assert!(
        t.dir
            .path()
            .join(format!("ledger/running/{:064}", 1))
            .exists()
    );
}

#[test]
fn a_failed_start_removes_only_its_new_volume_and_preserves_three_error_lines() {
    let t = Test::new();
    t.write("fail", "");
    assert_eq!(
        t.apply(&new_web()),
        Err(Error::Program(vec![
            "could not run".into(),
            "cause: bad option".into(),
            "fix: check it".into()
        ]))
    );
    assert!(t.get("calls").contains("volume rm web-2-data"));
    assert!(!t.get("calls").contains("volume rm old-data"));
}

#[test]
fn a_kernel_without_bridge_or_veth_cannot_start_a_container() {
    let t = Test::new();
    t.write("calls", "");
    t.write("missing", "");
    assert_eq!(
        t.apply(&new_web()),
        Err(Error::Lack(Lack::Kernel(vec![Part::Bridge, Part::Veth])))
    );
    assert!(!t.get("calls").contains("run -d"));
    assert!(t.get("calls").is_empty());
}

#[test]
fn logs_follow_two_hundred_lines_and_processes_create_no_engine_event() {
    let t = Test::new();
    let mut lines = vec![];
    assert_eq!(
        t.guest
            .logs(&t.vm, "web", &Stop::default(), &mut |line| lines.push(line)),
        End::Code(0)
    );
    assert_eq!(lines.len(), 2);
    assert!(!lines[1].contains('<'));
    assert_eq!(
        t.guest.processes(&t.vm, "web").unwrap()[1],
        "root 1 0 nginx"
    );
    let cmd = t.guest.terminal(&t.vm, "web").unwrap();
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        ["exec", "-it", "web", "/bin/sh"]
    );
    let calls = t.get("calls");
    assert!(calls.contains("logs --follow --tail 200 web") && calls.contains("top web"));
    assert!(!calls.contains("engine top"));
}

// The file is in the stand-in guest, so its host path must also be a Linux path.
#[cfg(unix)]
#[test]
fn native_compose_checks_the_whole_path_stops_containers_and_never_drops_volumes() {
    let t = Test::new();
    let file = t.dir.path().join("work/a b/compose.yaml");
    t.write("work/a b/compose.yaml", &format!("{}\n", "a".repeat(64)));
    t.write("members", "0123456789abcdef\nabcdef\n");
    let project = Compose {
        name: "shop".into(),
        file: file.to_str().unwrap().into(),
    };
    let up = Act::Up(project.clone());
    let plan = t.plan(&up).unwrap();
    assert!(plan.goes.is_empty());
    assert_eq!(plan.comes, ["api"]);
    assert_eq!(plan.kept.len(), 2);
    t.write("work/a b/compose.yaml", &format!("{}\n", "b".repeat(64)));
    assert!(matches!(
        t.guest
            .apply(&t.vm, &up, &plan, &Stop::default(), &mut |_| {}),
        Err(Error::Changed(_))
    ));
    assert!(!t.get("calls").contains("up -d"));
    t.apply(&up).unwrap();
    assert_eq!(
        t.read(Page::Projects).projects[0].file.as_ref(),
        Some(&project.file)
    );
    t.apply(&Act::StopProject("shop".into())).unwrap();
    let down = Act::Down(project.clone());
    t.write("members", "0123456789abcdef\n");
    assert_eq!(t.plan(&down), Err(Error::Incomplete));
    t.write("members", "0123456789abcdef\nabcdef\n");
    assert_eq!(t.plan(&down).unwrap().goes.len(), 3);
    t.apply(&down).unwrap();
    let calls = t.get("calls");
    let prefix = format!("compose -f {} -p shop ", project.file);
    let cmd = |verb: &str| format!("{prefix}{verb}");
    assert!(calls.contains(&format!(
        "{}\n{}\n{}",
        cmd("config -q"),
        cmd("ps -a --format {{.ID}}"),
        cmd("up -d --build")
    )));
    assert!(calls.contains("stop -t 10 0123456789abcdef"));
    assert!(calls.contains(&cmd("down -t 10")));
    assert!(
        !calls.contains(&cmd("stop")) && !calls.contains("down -v") && !calls.contains("volume rm")
    );
    assert!(!t.dir.path().join("ledger/projects/shop").exists());
}

#[test]
fn removing_data_requires_the_container_ledger_and_a_matching_volume_label() {
    let t = Test::new();
    let act = Act::Remove {
        name: "db".into(),
        data: true,
    };
    t.write(
        "volumes",
        &t.get("volumes").replacen(
            "\"Labels\":{}",
            "\"Labels\":{\"io.firecrab.owner\":\"owned\"}",
            1,
        ),
    );
    assert_eq!(t.plan(&act).unwrap().goes.len(), 1);
    fs::create_dir_all(t.dir.path().join("ledger/containers")).unwrap();
    t.write("ledger/containers/abcdef", "other\n");
    assert_eq!(t.plan(&act).unwrap().goes.len(), 1);
    t.write("ledger/containers/abcdef", "owned\n");
    let preview = t.plan(&act).unwrap();
    assert!(preview.data);
    assert_eq!(preview.goes.len(), 2);
    t.apply(&act).unwrap();
    assert!(t.get("calls").contains("rm abcdef\nvolume rm db-data"));
}

#[test]
fn an_incomplete_container_cannot_make_a_volume_look_safe_to_delete() {
    let t = Test::new();
    t.write(
        "containers",
        &t.get("containers").replace("\"Mounts\"", "\"Bad\""),
    );
    assert_eq!(
        t.plan(&Act::RemoveVolume("db-data".into())),
        Err(Error::Incomplete)
    );
    t.write("containers", "[{\"Names\":[\"/name\"]}]");
    assert_eq!(t.plan(&Act::Clean(What::Networks)), Err(Error::Incomplete));
}

#[test]
fn hostile_labels_cannot_turn_into_a_different_project() {
    let t = Test::new();
    t.write(
        "containers",
        &t.get("containers")
            .replacen("\"shop\"", "\"sh\\u0007op\"", 1),
    );
    let rows = t.read(Page::Projects);
    assert!(
        rows.projects
            .iter()
            .all(|p| p.name != "shop" || p.members.len() == 1)
    );
}

#[test]
fn cleaning_a_stopped_container_never_includes_its_volume() {
    let t = Test::new();
    t.apply(&Act::Clean(What::Containers)).unwrap();
    let calls = t.get("calls");
    assert!(calls.contains("rm abcdef\n"));
    assert!(!calls.contains("rm -v") && !calls.contains("volume rm"));
}

#[test]
fn a_failed_plan_for_a_replaced_image_cannot_remove_the_new_tag() {
    let t = Test::new();
    let clean = Act::Clean(What::Images);
    let old = t.plan(&clean).unwrap();
    t.write(
        "images",
        &t.get("images").replace("sha256:ccc", "sha256:new"),
    );
    assert!(matches!(
        t.guest
            .apply(&t.vm, &clean, &old, &Stop::default(), &mut |_| {}),
        Err(Error::Changed(_))
    ));
    assert!(!t.get("calls").contains("rmi old:3"));
}

#[test]
fn a_slow_sandbox_does_not_block_another_or_get_a_second_reader() {
    use std::sync::{Arc, Barrier};
    struct Delayed {
        first: Arc<Barrier>,
        next: Arc<Barrier>,
        sh: StandIn,
    }
    impl Shell for Delayed {
        fn run(
            &self,
            vm: &Place,
            script: &str,
            args: &[&str],
            limit: Limit,
        ) -> Result<Output, Lack> {
            assert!(limit.time <= Limit::READ.time);
            if vm.id == "slow" && args.get(1) == Some(&"look") {
                self.first.wait();
                self.next.wait();
                assert!(limit.time < Limit::READ.time);
                return Err(Lack::Timeout);
            }
            self.sh.run(vm, script, args, limit)
        }
        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            End::Stopped
        }
    }
    let t = Test::new();
    let first = Arc::new(Barrier::new(2));
    let next = Arc::new(Barrier::new(2));
    let sh = Delayed {
        first: first.clone(),
        next: next.clone(),
        sh: StandIn(Local::new(t.dir.path())),
    };
    let guest = Guest::new(sh, t.dir.path());
    let slow = Place {
        id: "slow".into(),
        on: true,
        ..Place::default()
    };
    std::thread::scope(|scope| {
        let delayed = scope.spawn(|| guest.read(&slow, Page::Images));
        first.wait();
        let other = guest.read(&t.vm, Page::Images);
        let second = guest.read(&slow, Page::Images);
        let containers = guest.read(&slow, Page::Containers);
        let plan = guest.plan(&slow, &Act::RemoveVolume("old-data".into()));
        next.wait();
        assert!(containers.is_ok() && plan.is_ok());
        assert_eq!(delayed.join().unwrap(), Err(Lack::Timeout));
        assert_eq!(second, Err(Lack::Busy));
        assert_eq!(other.unwrap().images.len(), 4);
    });
}

#[test]
fn a_project_never_learns_a_path_from_an_untrusted_label() {
    let t = Test::new();
    t.write("containers",&t.get("containers").replace("\"io.podbag.compose.service\":\"front\"","\"io.podbag.compose.service\":\"front\",\"com.docker.compose.project.config_files\":\"/root/wrong\""));
    assert!(t.read(Page::Overview).projects[0].file.is_none());
    t.write("ledger/projects/shop", "/root/my compose.yaml\n");
    assert_eq!(
        t.read(Page::Overview).projects[0].file.as_deref(),
        Some("/root/my compose.yaml")
    );
}

#[test]
fn a_bad_environment_name_cannot_become_a_command() {
    let t = Test::new();
    for name in [
        "NAME;false",
        "LD_PRELOAD",
        "PODBAG_DATA_DIR",
        "A=B",
        "PATH",
        "IFS",
        "BASH_ENV",
        "1WHAT",
    ] {
        let act = Act::Create(NewContainer {
            name: "example".into(),
            image: "nginx".into(),
            environment: vec![(name.into(), "x".into())],
            ..NewContainer::default()
        });
        assert!(matches!(
            t.plan(&act),
            Err(Error::Invalid | Error::Environment(_))
        ));
    }
    assert!(!t.dir.path().join("calls").exists());
}

#[test]
fn a_volume_created_elsewhere_is_never_rolled_back() {
    let t = Test::new();
    t.write("external", "");
    t.write("owner", "different");
    assert!(t.apply(&new_web()).is_err());
    let calls = t.get("calls");
    assert!(!calls.contains("run -d") && !calls.contains("volume rm"));
    assert_eq!(t.get("owner"), "different");
}

#[test]
fn a_pull_reports_cached_and_downloaded_layers() {
    let t = Test::new();
    let act = Act::Pull("alpine:latest".into());
    let mut steps = vec![];
    t.guest
        .apply(
            &t.vm,
            &act,
            &t.plan(&act).unwrap(),
            &Stop::default(),
            &mut |step| steps.push(step),
        )
        .unwrap();
    assert!(steps.contains(&Step::Layer {
        done: 1,
        of: 2,
        size: 0
    }));
    assert!(steps.contains(&Step::Layer {
        done: 2,
        of: 2,
        size: 4_200_000
    }));
}

#[test]
fn an_older_version_is_reported_before_using_new_flags() {
    let t = Test::new();
    t.write("old", "");
    assert_eq!(
        t.guest.read(&t.vm, Page::Engine),
        Err(Lack::Podbag {
            found: Some("0.6.0".into())
        })
    );
    assert_eq!(t.get("calls"), "--version\n");
}

#[test]
fn renaming_and_starting_use_the_confirmed_id_even_when_a_name_is_reused() {
    let t = Test::new();
    t.apply(&Act::Rename {
        name: "db".into(),
        to: "db-new".into(),
    })
    .unwrap();
    t.apply(&Act::Start("db".into())).unwrap();
    t.apply(&Act::Restart("db".into())).unwrap();
    t.apply(&Act::Stop("db".into())).unwrap();
    let calls = t.get("calls");
    for cmd in [
        "rename abcdef db-new",
        "start abcdef",
        "restart -t 10 abcdef",
        "stop -t 10 abcdef",
    ] {
        assert!(calls.contains(cmd));
    }
    assert!(!t.dir.path().join("ledger/running/abcdef").exists());
}

#[test]
fn prepare_and_update_refuse_to_downgrade_a_newer_engine() {
    let t = Test::new();
    executable(
        t.dir.path(),
        "podbag",
        "#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho 'podbag 0.10.0'\n",
    );
    for act in [Act::Prepare, Act::Update] {
        assert_eq!(t.plan(&act), Err(Error::Lack(Lack::Newer("0.10.0".into()))));
    }
}

#[test]
fn installation_and_boot_never_mount_over_an_existing_hierarchy() {
    let dir = tempfile::tempdir().unwrap();
    let sh = Local::new(dir.path());
    let vm = Place {
        on: true,
        ..Default::default()
    };
    for script in [
        include_str!("../src/guest/podbag/install.sh"),
        include_str!("../src/guest/podbag/boot.sh"),
    ] {
        let start = script.find("if ! grep").unwrap();
        let fragment = script[start..].split_once("\nfi\n").unwrap().0;
        let fragment = fragment
            .replace("/sys/fs/cgroup", "./tree")
            .replace("/proc/mounts", "./mounts");
        let test = format!("mount() {{ touch attempted; }}\n{fragment}\nfi\n");
        fs::write(
            dir.path().join("mounts"),
            "tmpfs ./tree tmpfs ro 0 0\ncgroup2 ./tree/unified cgroup2 rw 0 0\n",
        )
        .unwrap();
        let result = sh.run(&vm, &test, &[], Limit::READ).unwrap();
        assert!(!dir.path().join("attempted").exists());
        assert_eq!(result.code, 51);
        fs::write(dir.path().join("mounts"), "").unwrap();
        fs::create_dir_all(dir.path().join("tree")).unwrap();
        fs::write(dir.path().join("tree/.keep"), "").unwrap();
        assert_eq!(sh.run(&vm, &test, &[], Limit::READ).unwrap().code, 51);
        assert!(!dir.path().join("attempted").exists());
        fs::remove_file(dir.path().join("tree/.keep")).unwrap();
        assert_eq!(sh.run(&vm, &test, &[], Limit::READ).unwrap().code, 0);
        fs::remove_file(dir.path().join("attempted")).unwrap();
    }
}

#[test]
fn a_measured_volume_keeps_its_size_only_for_the_same_creation() {
    let t = Test::new();
    let act = Act::RemoveVolume("old-data".into());
    let old = t.plan(&act).unwrap();
    assert_eq!(old.bytes, None);
    t.write(
        "disk",
        r#"{"Volumes":[{"Name":"old-data","UsageData":{"Size":71}}]}"#,
    );
    t.read(Page::Measure);
    let current = t.plan(&act).unwrap();
    assert_eq!(current.bytes, Some(71));
    assert_eq!(old.print, current.print);
    t.guest
        .apply(&t.vm, &act, &old, &Stop::default(), &mut |_| {})
        .unwrap();
    t.write("volumes", &t.get("volumes").replace("2026-12", "2027-01"));
    assert_eq!(t.plan(&act).unwrap().bytes, None);
    assert_eq!(t.get("paths").matches("/system/df").count(), 1);
}

#[test]
fn tags_and_pinned_names_must_all_go_before_the_image_frees_space() {
    let t = Test::new();
    t.write("images",r#"[{"Id":"sha256:ccc","RepoTags":["old:3","old:latest"],"RepoDigests":["old@sha256:ccc"],"Created":3,"Size":40}]"#);
    let remove = Act::RemoveImage("old:3".into());
    assert_eq!(t.plan(&remove).unwrap().bytes, Some(0));
    let clean = Act::Clean(What::Images);
    let plan = t.plan(&clean).unwrap();
    assert_eq!(plan.goes.len(), 2);
    assert_eq!(plan.bytes, Some(40));
    t.write("images", &t.get("images").replace(",\"old:latest\"", ""));
    assert_eq!(t.plan(&remove).unwrap().bytes, Some(40));
    t.write("pins", "docker.io/library/old@sha256:ccc   ccc    40 B\n");
    assert_eq!(t.plan(&remove).unwrap().bytes, Some(0));
    let plan = t.plan(&clean).unwrap();
    assert_eq!(plan.goes.len(), 2);
    assert_eq!(plan.bytes, Some(40));
    assert!(plan.goes.iter().any(|r| r.name == "old@sha256:ccc"));
}

// The file is in the stand-in guest, so its host path must also be a Linux path.
#[cfg(unix)]
#[test]
fn down_skips_labelled_networks_that_no_project_member_uses() {
    let t = Test::new();
    let file = t.dir.path().join("work/a b/compose.yaml");
    t.write("work/a b/compose.yaml", &format!("{}\n", "a".repeat(64)));
    t.write("members", "0123456789abcdef\nabcdef\n");
    t.write(
        "networks",
        &t.get("networks").replace(
            "\"Id\":\"net3\"",
            "\"Id\":\"net3\",\"Labels\":{\"io.podbag.compose.project\":\"shop\"}",
        ),
    );
    let act = Act::Down(Compose {
        name: "shop".into(),
        file: file.to_str().unwrap().into(),
    });
    let plan = t.plan(&act).unwrap();
    assert_eq!(plan.goes.len(), 3);
    assert!(!plan.goes.iter().any(|r| r.name == "unused"));
}

// The file is in the stand-in guest, so its host path must also be a Linux path.
#[cfg(unix)]
#[test]
fn compose_keeps_the_programs_own_explanation_without_the_prefix() {
    let t = Test::new();
    t.write("compose-error", "");
    let file = t.dir.path().join("work/a b/compose.yaml");
    let act = Act::Up(Compose {
        name: "shop".into(),
        file: file.to_str().unwrap().into(),
    });
    assert_eq!(
        t.plan(&act),
        Err(Error::Program(vec!["service changed".into()]))
    );
}

#[test]
fn long_names_and_a_bad_row_do_not_hide_the_rest_of_the_page() {
    let t = Test::new();
    let name = "a".repeat(1024);
    let mut list: serde_json::Value = serde_json::from_str(&t.get("containers")).unwrap();
    list[0]["Names"][0] = format!("/{name}").into();
    let mut invalid = list[0].clone();
    invalid["Names"][0] = format!("/{name}x").into();
    list.as_array_mut().unwrap().push(invalid);
    t.write("containers", &list.to_string());
    let rows = t.read(Page::Containers);
    assert_eq!(rows.containers.len(), 2);
    assert_eq!(rows.containers[0].name, name);
    assert_eq!(rows.skipped, 1);
    assert!(rows.missing.is_empty());
    assert_eq!(t.plan(&Act::Clean(What::Volumes)), Err(Error::Incomplete));
}

#[test]
fn stopped_and_created_rows_show_only_an_elapsed_time() {
    let t = Test::new();
    t.write(
        "containers",
        &t.get("containers")
            .replace("Up About a minute (healthy)", "Created")
            .replace("\"running\"", "\"created\""),
    );
    let rows = t.read(Page::Containers);
    assert_eq!(rows.containers[1].since, "10 seconds ago");
    assert!(rows.containers[0].since.is_empty());
}

#[test]
fn a_space_between_the_size_and_unit_keeps_the_limit_in_gibibytes() {
    let t = Test::new();
    fs::create_dir(t.dir.path().join("etc")).unwrap();
    t.write(
        "etc/config.toml",
        "  store_limit = \"10 GiB\" # local setting\n",
    );
    assert_eq!(t.read(Page::Engine).engine.limit, Some(10 << 30));
}

#[test]
fn container_values_cannot_change_a_shell_builtin_or_the_clients_configuration() {
    let t = Test::new();
    for key in [
        "UID",
        "EUID",
        "PPID",
        "BASHOPTS",
        "DOCKER_CONFIG",
        "HTTP_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "NO_PROXY",
        "XDG_CONFIG_HOME",
    ] {
        let act = Act::Create(NewContainer {
            name: "example".into(),
            image: "demo".into(),
            environment: vec![(key.into(), "x".into())],
            ..Default::default()
        });
        assert_eq!(t.plan(&act), Err(Error::Environment(key.into())));
    }
}

#[test]
fn available_modules_are_tried_before_reporting_missing_kernel_parts() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path();
    executable(bin, "busybox", "#!/bin/sh\ncat \"$2\"\n");
    let config = [
        "BRIDGE",
        "VETH",
        "NF_TABLES",
        "NF_NAT",
        "NF_CONNTRACK",
        "NFT_NAT",
        "NFT_MASQ",
        "NFT_CT",
    ]
    .map(|key| format!("CONFIG_{key}=m\n"))
    .concat();
    fs::write(bin.join("config.gz"), &config).unwrap();
    let folder = bin.join("modules/release");
    fs::create_dir_all(&folder).unwrap();
    for line in config.lines() {
        let name = line
            .trim_start_matches("CONFIG_")
            .trim_end_matches("=m")
            .to_ascii_lowercase();
        fs::write(folder.join(format!("{name}.ko")), "").unwrap();
    }
    fs::write(bin.join("filesystems"), "").unwrap();
    let script = include_str!("../src/guest/podbag/kernel.sh")
        .replace("/etc/firecrab/busybox", "$TMPDIR/busybox")
        .replace("/proc/", "$TMPDIR/")
        .replace("/lib/modules/$(uname -r)", "$TMPDIR/modules/release")
        .replace("/sys/module/", "$TMPDIR/missing/");
    let script = format!(
        "mount() {{ : >\"$TMPDIR/mount-tried\"; }}\numount() {{ :; }}\npodbag() {{ : >\"$TMPDIR/trial-ran\"; }}\n{script}"
    );
    let result = Local::new(bin)
        .run(
            &Place {
                on: true,
                ..Default::default()
            },
            &script,
            &[],
            Limit::READ,
        )
        .unwrap();
    assert_eq!(result.code, 0);
    assert!(result.out.is_empty());
    assert!(bin.join("mount-tried").exists() && bin.join("trial-ran").exists());

    // Recorded from the registry kernel. The root filesystem had no modules.
    fs::write(
        bin.join("config.gz"),
        "# CONFIG_NF_TABLES is not set\nCONFIG_BRIDGE=m\nCONFIG_VETH=m\nCONFIG_OVERLAY_FS=m\n",
    )
    .unwrap();
    fs::remove_dir_all(folder).unwrap();
    let result = Local::new(bin)
        .run(
            &Place {
                on: true,
                ..Default::default()
            },
            &script,
            &[],
            Limit::READ,
        )
        .unwrap();
    assert_eq!(
        String::from_utf8(result.out).unwrap(),
        "bridge\nveth\nnftables\n"
    );
}

#[test]
fn slow_and_short_changes_have_separate_slots_in_every_sandbox() {
    let t = Test::new();
    for guest in [&t.guest as &dyn Podbag, &Mock::sample()] {
        let long = Act::Pull("alpine:latest".into());
        let short = Act::Stop("web".into());
        let pulling = guest.plan(&t.vm, &long).unwrap();
        let stopping = guest.plan(&t.vm, &short).unwrap();
        let mut once = true;
        guest
            .apply(&t.vm, &long, &pulling, &Stop::default(), &mut |_| {
                if once {
                    once = false;
                    let nested = guest.apply(&t.vm, &long, &pulling, &Stop::default(), &mut |_| {});
                    assert_eq!(nested, Err(Error::Lack(Lack::Busy)));
                    guest
                        .apply(&t.vm, &short, &stopping, &Stop::default(), &mut |_| {})
                        .unwrap();
                }
            })
            .unwrap();
    }
}

#[test]
fn a_caller_can_cancel_a_pull_and_use_the_same_slot_again() {
    let t = Test::new();
    for guest in [&t.guest as &dyn Podbag, &Mock::sample()] {
        let act = Act::Pull("alpine:latest".into());
        let plan = guest.plan(&t.vm, &act).unwrap();
        let stop = Stop::default();
        let result = guest.apply(&t.vm, &act, &plan, &stop, &mut |_| stop.ask());
        assert_eq!(result, Err(Error::Lack(Lack::Stopped)));
        guest
            .apply(&t.vm, &act, &plan, &Stop::default(), &mut |_| {})
            .unwrap();
    }
}

#[test]
fn a_kernel_check_reports_missing_parts_and_keeps_the_same_rows() {
    let t = Test::new();
    t.write("missing", "");
    assert!(matches!(
        t.apply(&Act::Check),
        Err(Error::Lack(Lack::Kernel(_)))
    ));
    fs::remove_file(t.dir.path().join("missing")).unwrap();
    t.apply(&Act::Check).unwrap();
    assert!(!t.get("calls").contains("volume rm"));
    let guest = Mock::sample();
    let rows = guest.read(&t.vm, Page::Overview).unwrap();
    let plan = guest.plan(&t.vm, &Act::Check).unwrap();
    guest
        .apply(&t.vm, &Act::Check, &plan, &Stop::default(), &mut |_| {})
        .unwrap();
    assert_eq!(guest.read(&t.vm, Page::Overview).unwrap(), rows);
    guest.set(&t.vm, Switch::Kernel);
    assert!(matches!(
        guest.apply(&t.vm, &Act::Check, &plan, &Stop::default(), &mut |_| {}),
        Err(Error::Lack(Lack::Kernel(_)))
    ));
}

// The stand-in shell of Windows splits its own command line at single quotes.
#[cfg(unix)]
#[test]
fn words_after_the_image_reach_the_command_literally_and_keep_their_boundaries() {
    let t = Test::new();
    let Act::Create(mut c) = new_web() else {
        unreachable!()
    };
    c.args = vec![
        "server".into(),
        "/data dir".into(),
        "$(touch injected)".into(),
        "a'b".into(),
        "".into(),
    ];
    let act = Act::Create(c);
    t.write("check-args", "");
    t.apply(&act).unwrap();
    assert!(t.dir.path().join("args-ok").exists());
    assert!(!t.dir.path().join("injected").exists());
    for guest in [&t.guest as &dyn Podbag, &Mock::sample()] {
        assert_eq!(guest.plan(&t.vm, &act).unwrap().comes, ["web-2"]);
    }
}

#[test]
fn dropping_a_row_from_a_confirmation_cannot_authorize_its_removal() {
    let t = Test::new();
    for guest in [&t.guest as &dyn Podbag, &Mock::sample()] {
        let act = Act::RemoveVolume("old-data".into());
        let mut plan = guest.plan(&t.vm, &act).unwrap();
        plan.goes.clear();
        let result = guest.apply(&t.vm, &act, &plan, &Stop::default(), &mut |_| {});
        assert!(matches!(result, Err(Error::Changed(_))));
    }
}

// The file is in the stand-in guest, so its host path must also be a Linux path.
#[cfg(unix)]
#[test]
fn a_service_with_a_default_build_tag_warns_of_possible_replacement() {
    let t = Test::new();
    let file = t.dir.path().join("work/a b/compose.yaml");
    t.write("work/a b/compose.yaml", &format!("{}\n", "a".repeat(64)));
    t.write("members", "0123456789abcdef\nabcdef\n");
    t.write(
        "containers",
        &t.get("containers")
            .replace("nginx:1.29", "docker.io/library/shop-front:latest"),
    );
    let up = Act::Up(Compose {
        name: "shop".into(),
        file: file.to_str().unwrap().into(),
    });
    let plan = t.plan(&up).unwrap();
    t.apply(&up).unwrap();
    assert!(t.get("calls").contains("up -d --build"));
    assert_eq!(plan.kept[0].rebuild.as_deref(), Some("front"));
    assert_eq!(plan.comes, ["api"]);
    assert!(plan.goes.is_empty());
    assert!(t.get("calls").contains("config --services"));
    assert!(!t.get("calls").contains("config\n"));
}

#[test]
fn a_newer_install_target_is_protected_even_when_the_search_path_hides_it() {
    let t = Test::new();
    executable(
        t.dir.path(),
        "target",
        "#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho 'podbag 1.0.0'\n",
    );
    assert_eq!(
        t.plan(&Act::Prepare),
        Err(Error::Lack(Lack::Newer("1.0.0".into())))
    );
}

#[test]
fn a_bad_tag_does_not_hide_another_name_of_the_same_image() {
    let t = Test::new();
    t.write(
        "images",
        r#"[{"Id":"sha256:ccc","RepoTags":["old:3","bad\u0001"],"Created":3,"Size":40}]"#,
    );
    let rows = t.read(Page::Images);
    assert_eq!(rows.images.len(), 1);
    assert_eq!(rows.images[0].name, "old:3");
    assert_eq!(rows.skipped, 1);
    assert_eq!(t.plan(&Act::Clean(What::Images)), Err(Error::Incomplete));
}

#[test]
fn a_missing_measurement_does_not_discard_the_previous_size() {
    let t = Test::new();
    t.write(
        "disk",
        r#"{"Volumes":[{"Name":"old-data","UsageData":{"Size":17}}]}"#,
    );
    t.read(Page::Measure);
    t.write("disk", r#"{"Volumes":[]}"#);
    let act = Act::RemoveVolume("old-data".into());
    assert_eq!(t.read(Page::Measure).volumes[1].bytes, Some(17));
    assert_eq!(t.plan(&act).unwrap().bytes, Some(17));
}

#[test]
fn a_container_may_use_unrelated_names_with_a_familiar_prefix() {
    let t = Test::new();
    let act = Act::Create(NewContainer {
        name: "demo".into(),
        image: "demo".into(),
        environment: ["DOCKER_LABEL", "COMPOSE_GREETING", "XDG_CUSTOM"]
            .iter()
            .map(|name| (name.to_string(), "x".into()))
            .collect(),
        ..Default::default()
    });
    assert!(t.plan(&act).is_ok());
}

#[test]
fn an_empty_alpine_guest_shows_all_four_pages() {
    let t = Test::new();
    // Recorded on Alpine with BusyBox awk and podbag 0.6.1.
    t.write("containers", "[]");
    t.write("images", "[]");
    t.write("networks", "[]");
    t.write("volumes", r#"{"Volumes":[],"Warnings":[]}"#);
    executable(
        t.dir.path(),
        "awk",
        r#"#!/bin/sh
case "$1" in
    *'&& length {'*) echo 'awk: cmd. line:5: Unexpected token' >&2; exit 1 ;;
esac
PATH=${PATH#*:}
exec awk "$@"
"#,
    );
    let rows = t.read(Page::Overview);
    assert!(rows.missing.is_empty(), "{:?}", rows.missing);
}

#[test]
fn replacing_a_volume_within_one_second_invalidates_the_plan_and_the_size() {
    let t = Test::new();
    // Recorded on Alpine. Both creations had the same API timestamp and inode.
    let file = "volumes-dir/old-data/meta.json";
    t.write(file, "65024:5385:2026-12-26 23:22:38.544000207 +0000");
    t.write(
        "disk",
        r#"{"Volumes":[{"Name":"old-data","UsageData":{"Size":71}}]}"#,
    );
    t.read(Page::Measure);
    let act = Act::RemoveVolume("old-data".into());
    let old = t.plan(&act).unwrap();
    assert_eq!(old.bytes, Some(71));
    t.write(file, "65024:5385:2026-12-26 23:22:38.570592499 +0000");
    let result = t
        .guest
        .apply(&t.vm, &act, &old, &Stop::default(), &mut |_| {});
    assert!(matches!(result,Err(Error::Changed(plan)) if plan.bytes.is_none()));
    assert!(!t.get("calls").contains("volume rm"));
    fs::remove_file(t.dir.path().join(file)).unwrap();
    assert_eq!(t.plan(&act), Err(Error::Incomplete));
}

#[test]
fn a_missing_kernel_feature_blocks_setup_and_creation_before_a_download() {
    let t = Test::new();
    t.write("missing", "");
    for act in [Act::Prepare, new_web()] {
        assert!(matches!(t.plan(&act), Err(Error::Lack(Lack::Kernel(_)))));
    }
    assert!(matches!(
        t.guest.read(&t.vm, Page::Containers),
        Err(Lack::Kernel(_))
    ));
}
