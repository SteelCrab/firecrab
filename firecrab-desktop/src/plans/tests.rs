use super::*;
use crate::commands::{Catalog, Table};
use crate::host::{Host, VmState};
use crate::mock::{Mock, vm};

fn form(path: &str) -> Form {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        Catalog::from_pages("macos", include_str!("../../tests/help/macos-next.txt")).unwrap()
    });
    Form::new(catalog.command(path).unwrap())
}

fn sample() -> Around {
    let mock = Mock::sample();
    let snapshot = mock.snapshot().unwrap();
    let tables = mock.tables.lock().unwrap().clone().into_iter().collect();
    Around {
        vms: snapshot.vms,
        folders: snapshot.folders,
        tables,
        time_zone: "Asia/Seoul".into(),
        ..Around::default()
    }
}

fn fresh(path: &str, known: &Around) -> Form {
    let mut form = form(path);
    fill(&mut form, &BTreeSet::new(), known);
    form
}

fn choices<'a>(form: &'a Form, name: &str) -> Vec<&'a str> {
    form.field(name)
        .unwrap()
        .choices
        .iter()
        .map(|c| c.value.as_str())
        .collect()
}

#[test]
fn every_installed_command_gets_a_short_form_using_only_its_own_options() {
    let mut paths = BTreeSet::new();
    let known = sample();
    for (system, help) in [
        ("macos", include_str!("../../tests/help/macos-next.txt")),
        ("macos", include_str!("../../tests/help/macos-0.4.3.txt")),
        ("linux", include_str!("../../tests/help/linux.txt")),
        ("windows", include_str!("../../tests/help/windows.txt")),
    ] {
        let catalog = Catalog::from_pages(system, help).unwrap();
        for command in catalog.groups.iter().flat_map(|g| &g.commands) {
            let path = &command.path;
            paths.insert(path.clone());
            let plan = plans().get(path).unwrap_or_else(|| panic!("{path}"));
            assert!(plan.ask.len() <= 3, "{path}");
            let mut form = Form::new(command);
            for ask in &plan.ask {
                assert!(resolve(&form, ask).is_some(), "{path} {}", ask.field);
                assert!(ask.of.len() <= 6);
            }
            for name in plan.fill.keys() {
                assert!(form.field(name).is_some(), "{path} {name}");
            }
            fill(&mut form, &BTreeSet::new(), &known);
            assert!(asked(&form).len() <= 3, "{path}");
            for f in form
                .fields()
                .iter()
                .filter(|f| f.required && f.value.is_empty())
            {
                assert!(
                    asked(&form).iter().any(|a| a.field.name == f.name)
                        || plan.fill.contains_key(&f.name),
                    "{path} {}",
                    f.name
                );
            }
        }
    }
    assert_eq!(paths, plans().keys().cloned().collect());
}

#[test]
fn late_lists_change_untouched_defaults_but_keep_an_edit_even_if_it_is_empty() {
    let mut known = Around::default();
    let mut create = fresh("volume create", &known);
    assert_eq!(create.value("<NAME>"), "data");
    assert_eq!(create.value("--size"), "20");
    assert_eq!(asked(&create)[0].of, ["10", "20", "50", "100"]);
    assert!(asked(&create)[0].other());
    create.set("--size", "37");
    known = sample();
    fill(&mut create, &BTreeSet::from(["--size".into()]), &known);
    assert_eq!(create.value("<NAME>"), "data-2");
    assert_eq!(create.value("--size"), "37");
    assert!(create.check());
    create.set("<NAME>", "");
    fill(
        &mut create,
        &BTreeSet::from(["--size".into(), "<NAME>".into()]),
        &known,
    );
    assert!(create.value("<NAME>").is_empty());
    assert!(!create.check());
}

#[test]
fn the_state_filters_also_apply_to_the_old_id_argument_and_to_lists_without_a_snapshot() {
    let mut known = sample();
    known
        .vms
        .push(vm("4", "paused", "debian-13", VmState::Paused));
    for (path, ids) in [
        ("vm start", vec!["2"]),
        ("vm delete", vec!["2"]),
        ("vm stop", vec!["1", "3"]),
        ("vm pause", vec!["1", "3"]),
        ("vm resume", vec!["4"]),
    ] {
        let f = fresh(path, &known);
        assert_eq!(choices(&f, "<VM>"), ids);
        assert_eq!(asked(&f).is_empty(), ids.len() == 1);
        assert_eq!(none(&f), None);
    }
    let mut resume = fresh("vm resume", &sample());
    assert_eq!(none(&resume).as_deref(), Some("plan.vm resume.none"));
    assert!(!resume.check());
    let old =
        Catalog::from_pages("macos", include_str!("../../tests/help/macos-0.4.3.txt")).unwrap();
    let mut start = Form::new(old.command("vm start").unwrap());
    assert_eq!(asked(&start)[0].field.name, "<ID>");
    known.vms.clear();
    known.tables.insert(
        "vm list".into(),
        Table::read(
            "vm list",
            "ID\tNAME\tSTATE\tTEMPLATE\na\tdev\tRunning\tubuntu\nb\tlab\tStopped\tdebian",
            "",
        )
        .unwrap(),
    );
    fill(&mut start, &BTreeSet::new(), &known);
    assert_eq!(start.value("<ID>"), "b");
    assert!(start.check());
    assert_eq!(known.sandbox("b").unwrap().1, VmState::Stopped);
}

#[test]
fn a_row_keeps_its_target_even_if_only_another_sandbox_is_now_eligible() {
    let mut known = sample();
    let rows = Mock::sample()
        .table("vm list", &Default::default())
        .unwrap();
    let mut stop = Form::with(&form("vm stop").command, &rows.items[2]);
    fill(&mut stop, &BTreeSet::new(), &known);
    assert_eq!(stop.value("<VM>"), "3");
    assert!(stop.check());
    known.vms[2].state = VmState::Stopped;
    fill(&mut stop, &BTreeSet::new(), &known);
    assert_eq!(stop.value("<VM>"), "3");
    assert!(!stop.check());
    assert_eq!(choices(&stop, "<VM>"), ["1"]);
    assert_eq!(asked(&stop).len(), 1);
}

#[test]
fn a_sandbox_and_a_pool_get_the_installed_images_and_the_selected_images_minimum_disk() {
    let mut known = sample();
    known.vms.push(vm("4", "dev-2", "debian", VmState::Stopped));
    known
        .tables
        .get_mut("network list")
        .unwrap()
        .items
        .reverse();
    let images = &mut known.tables.get_mut("image list").unwrap().items;
    images
        .iter_mut()
        .find(|row| row.choice.value == "debian-13")
        .unwrap()
        .cells[3] = "40".into();
    for path in ["vm create", "vm run", "pool create"] {
        let mut f = fresh(path, &known);
        assert_eq!(
            choices(&f, "--template"),
            ["ubuntu-26.04", "debian-13", "fedora-42"]
        );
        assert_eq!(asked(&f)[0].control, Control::Cards);
        assert_eq!(
            f.value("--name"),
            if path == "pool create" {
                "pool"
            } else {
                "dev-3"
            }
        );
        assert_eq!(f.value("--network"), "n1");
        assert_eq!(f.value("--cpu"), "2");
        assert_eq!(f.value("--ram"), "4096");
        assert_eq!(f.value("--disk-gb"), "16");
        f.set("--template", "debian-13");
        fill(&mut f, &BTreeSet::from(["--template".into()]), &known);
        assert_eq!(f.value("--disk-gb"), "40");
        assert!(f.check());
        let values: Vec<_> = summed(&f).into_iter().map(|(_, v)| v).collect();
        assert_eq!(values[..4], ["2", "4 GB", "40 GB", "sandbox"]);
    }
}

#[test]
fn network_creation_by_name_leaves_the_subnet_to_the_service() {
    let mut form = fresh("network create", &sample());
    assert_eq!(asked(&form)[0].field.name, "[NAME]");
    assert_eq!(form.value("[NAME]"), "net");
    assert!(form.check());
    assert_eq!(form.line().args, ["network", "create", "net"]);
}

#[test]
fn a_subnet_must_not_overlap_any_wider_or_narrower_network() {
    let legacy = |known: &Around| {
        let catalog =
            Catalog::from_pages("macos", include_str!("../../tests/help/macos-0.4.3.txt")).unwrap();
        let mut form = Form::new(catalog.command("network create").unwrap());
        fill(&mut form, &BTreeSet::new(), known);
        form
    };
    let mut known = sample();
    let table = known.tables.get_mut("network list").unwrap();
    table.items[0].cells[2] = "172.31.240.0/22".into();
    table.items[1].cells[2] = "172.31.244.128/25".into();
    assert_eq!(legacy(&known).value("--subnet-cidr"), "172.31.245.0/24");
    known.tables.get_mut("network list").unwrap().items[0].cells[2] = "0.0.0.0/0".into();
    let mut f = legacy(&known);
    assert!(f.value("--subnet-cidr").is_empty());
    assert_eq!(asked(&f)[1].field.name, "--subnet-cidr");
    assert!(!f.check());
}

#[test]
fn a_mount_uses_the_volume_name_only_when_data_is_taken_in_that_sandbox() {
    let mut known = sample();
    let mut f = fresh("volume attach", &known);
    assert_eq!(choices(&f, "<TARGET>"), ["v2", "v3"]);
    assert_eq!(choices(&f, "--vm"), ["2"]);
    assert_eq!(
        choices(&fresh("volume delete", &known), "<TARGET>"),
        ["v2", "v3"]
    );
    assert_eq!(f.value("--mount-path"), "/data");
    assert!(choices(&fresh("volume detach", &known), "<TARGET>").is_empty());
    known.tables.get_mut("volume list").unwrap().items[0].cells[4] = "2".into();
    f.set("<TARGET>", "v2");
    fill(&mut f, &BTreeSet::from(["<TARGET>".into()]), &known);
    assert_eq!(f.value("--mount-path"), "/cache");
    assert!(f.check());
    assert_eq!(fresh("volume detach", &known).value("<TARGET>"), "v1");
}

#[test]
fn only_conflicted_folders_need_a_side_and_the_choice_applies_to_all_their_files() {
    let known = sample();
    let mut f = fresh("folder resolve", &known);
    assert_eq!(
        f.value("[PATHS]"),
        known.folders[1].folder.to_str().unwrap()
    );
    assert_eq!(f.value("--sandbox"), "1");
    assert_eq!(asked(&f)[0].of, ["mac", "sandbox"]);
    assert!(!f.check());
    f.set("--keep", "sandbox");
    assert!(f.check());
    assert!(f.line().args.iter().any(|a| a == "--all"));
}

#[test]
fn releasing_a_lease_finds_its_own_pool_and_keeps_the_cross_pool_list() {
    let mut known = sample();
    let mut pool = fresh("pool update", &known);
    assert_eq!(pool.value("--min-ready"), "2");
    assert_eq!(pool.value("--max-size"), "5");
    assert!(pool.check());
    known
        .tables
        .get_mut("pool list")
        .unwrap()
        .push("pool list", vec!["p2".into(), "test".into()]);
    known
        .leases
        .insert("p1".into(), known.tables["pool leases"].clone());
    known.leases.insert(
        "p2".into(),
        Table::read(
            "pool leases",
            "ID\tSTATE\tVM\nl2\tactive\tqa\nl3\texpired\told",
            "",
        )
        .unwrap(),
    );
    let mut f = fresh("pool release", &known);
    assert_eq!(choices(&f, "<LEASE>"), ["l1", "l2"]);
    f.set("<LEASE>", "l2");
    fill(&mut f, &BTreeSet::from(["<LEASE>".into()]), &known);
    assert_eq!(f.value("<POOL>"), "p2");
    assert_eq!(f.value("<LEASE>"), "l2");
    assert_eq!(choices(&f, "<LEASE>"), ["l1", "l2"]);
    assert!(f.check());
}

#[test]
fn a_schedule_keeps_its_disabled_state_and_zone_even_when_the_host_is_elsewhere() {
    let mut known = sample();
    known.schedules=serde_json::from_str(r#"[{"id":"s1","vmId":"1","name":"work","action":"stop","enabled":false,"timing":{"kind":"cron","expression":"0 19 * * Mon-Fri","timeZone":"Europe/Paris"}},{"id":"s2","vmId":"2","name":"once","action":"start","enabled":true,"timing":{"kind":"once","at":"2030-02-28T23:59:00-10:00"}}]"#).unwrap();
    assert_eq!(fresh("schedule enable", &known).value("<ID>"), "s1");
    assert_eq!(fresh("schedule disable", &known).value("<ID>"), "s2");
    let mut f = fresh("schedule update", &known);
    assert_eq!(asked(&f)[0].field.name, "<ID>");
    f.set("<ID>", "s1");
    fill(&mut f, &BTreeSet::new(), &known);
    assert_eq!(f.value("--action"), "stop");
    assert_eq!(f.value("--time-zone"), "Europe/Paris");
    assert_eq!(f.value("--disabled"), "true");
    assert_eq!(When::read(&f).unwrap().days, Days::Weekdays);
    assert!(f.check());
    f.set("<ID>", "s2");
    fill(&mut f, &BTreeSet::new(), &known);
    assert_eq!(f.value("--time-zone"), "");
    assert_eq!(f.value("--cron"), "");
    assert_eq!(f.value("--disabled"), "");
    assert_eq!(asked(&f)[2].field.name, "--at");
    assert_eq!(f.value("--at"), "2030-02-28T23:59:00-10:00");
    assert!(f.check());
}

#[test]
fn an_unusual_cron_line_stays_editable_and_a_one_time_schedule_sends_no_zone() {
    let known = sample();
    let mut f = fresh("schedule create", &known);
    f.set("--vm", "1");
    fill(&mut f, &BTreeSet::new(), &known);
    assert_eq!(f.value("--name"), "dev start 09:00 *");
    assert_eq!(f.value("--time-zone"), "Asia/Seoul");
    f.set("--cron", "*/15 * * * *");
    assert_eq!(asked(&f)[2].control, Control::Text);
    let once = When::from_at("2030-03-01T00:00:00+09:00").unwrap();
    assert!(once.put(&mut f, ""));
    fill(&mut f, &BTreeSet::from(["--at".into()]), &known);
    assert_eq!(f.value("--cron"), "");
    assert_eq!(f.value("--time-zone"), "");
    assert!(f.check());
    let next = When::from_cron("5 13 * * Sat,Sun").unwrap();
    assert!(!next.put(&mut f, ""));
    assert_eq!(When::read(&f), Some(once));
    assert!(next.put(&mut f, "America/Chicago"));
    assert_eq!(f.value("--at"), "");
    assert_eq!(f.value("--time-zone"), "America/Chicago");
    assert!(f.check());
}

#[test]
fn running_imports_come_first_and_then_the_last_one_is_shown() {
    let mut known = sample();
    known.imports=serde_json::from_str(r#"[{"alias":"fedora","status":"failed"},{"alias":"alpine","status":"running"},{"alias":"ubuntu","status":"running"}]"#).unwrap();
    let mut f = fresh("image import-status", &known);
    assert_eq!(choices(&f, "<ALIAS>"), ["alpine", "ubuntu"]);
    known.imports.truncate(1);
    fill(&mut f, &BTreeSet::new(), &known);
    assert_eq!(f.value("<ALIAS>"), "fedora");
    assert!(f.check());
}

#[test]
fn host_names_service_settings_and_log_limits_are_ready_to_run() {
    let mut known = sample();
    let mut add = form("host add");
    for (url, name) in [
        ("https://demo.example.com:5523", "demo"),
        ("https://192.0.2.20", "office-2"),
        ("http://[::1]:5523", "office-2"),
    ] {
        add.set("<URL>", url);
        fill(&mut add, &BTreeSet::new(), &known);
        assert_eq!(add.value("<NAME>"), name);
        assert!(add.check());
    }
    known.resources = Some(Resources {
        cpu: 6,
        memory_mib: 8192,
        disk_gib: 100,
    });
    let f = fresh("service resorce", &known);
    assert_eq!(f.value("--cpu"), "6");
    assert_eq!(f.value("--ram"), "8192");
    assert_eq!(f.value("--disk"), "100");
    assert_eq!(asked(&f)[2].of, ["128", "256", "512"]);
    let f = fresh("service debug", &known);
    assert!(asked(&f).is_empty());
    assert_eq!(f.value("--logs"), "true");
    assert_eq!(f.value("--tail"), "200");
    assert_eq!(fresh("vm logs", &known).value("--tail"), "200");
}

#[test]
fn the_network_row_wins_over_the_usual_sandbox_network() {
    let known = sample();
    let row = &known.tables["network list"].items[1];
    let mut create = Form::with(&form("vm create").command, row);
    fill(&mut create, &BTreeSet::new(), &known);
    assert_eq!(create.value("--network"), "n2");
}

#[test]
fn a_failed_or_pending_sandbox_read_is_not_an_empty_list() {
    let mut stop = form("vm stop");
    stop.set_choices(Value::Vm, Err("unavailable".into()));
    fill(&mut stop, &BTreeSet::new(), &Around::default());
    assert_eq!(
        stop.field("<VM>").unwrap().error.as_deref(),
        Some("unavailable")
    );
    assert_eq!(none(&stop), None);
    let mut start = form("vm start");
    start.command.fields[0].loading = true;
    fill(&mut start, &BTreeSet::new(), &Around::default());
    assert_eq!(none(&start), None);
}

#[test]
fn a_single_pool_can_use_the_existing_single_lease_table() {
    let mut release = fresh("pool release", &sample());
    assert_eq!(release.value("<LEASE>"), "l1");
    assert_eq!(release.value("<POOL>"), "p1");
    assert!(release.check());
}

#[test]
fn a_recurring_schedule_needs_a_zone_but_a_one_time_schedule_does_not() {
    let mut known = sample();
    known.time_zone.clear();
    let mut f = fresh("schedule create", &known);
    f.set("--vm", "1");
    assert!(!f.check());
    let once = When::from_at("2030-01-01T00:00:00-03:30").unwrap();
    assert!(once.put(&mut f, ""));
    fill(&mut f, &BTreeSet::from(["--at".into()]), &known);
    assert!(f.check());
}

#[test]
fn a_new_download_replaces_the_last_completed_one_if_nobody_chose_an_alias() {
    let mut known = sample();
    known.imports.push(Import {
        alias: "prior".into(),
        status: "succeeded".into(),
    });
    let mut f = fresh("image import-status", &known);
    assert_eq!(f.value("<ALIAS>"), "prior");
    known.imports.insert(
        0,
        Import {
            alias: "current".into(),
            status: "running".into(),
        },
    );
    fill(&mut f, &BTreeSet::new(), &known);
    assert_eq!(f.value("<ALIAS>"), "current");
}

#[test]
fn creating_a_sandbox_or_pool_selects_an_installed_image_before_sizing_the_disk() {
    let mut known = sample();
    let images = &mut known.tables.get_mut("image list").unwrap().items;
    images
        .iter_mut()
        .find(|row| row.choice.value == "ubuntu-26.04")
        .unwrap()
        .cells[3] = "32".into();
    for path in ["pool create", "vm create", "vm run"] {
        let mut f = fresh(path, &known);
        assert_eq!(f.value("--template"), "ubuntu-26.04");
        assert_eq!(f.value("--disk-gb"), "32");
        assert!(f.check());
        f.set("--template", "");
        fill(&mut f, &BTreeSet::from(["--template".into()]), &known);
        assert!(!f.check());
        assert_eq!(
            f.field("--template").unwrap().problem,
            Some(crate::words::label::ENTER_VALUE)
        );
    }
}

#[test]
fn inspecting_or_attaching_a_volume_selects_the_first_eligible_one_but_deleting_does_not() {
    let known = sample();
    for path in ["volume inspect", "volume attach"] {
        let mut f = fresh(path, &known);
        assert_eq!(f.value("<TARGET>"), choices(&f, "<TARGET>")[0]);
        assert!(f.check());
        f.set("<TARGET>", "");
        fill(&mut f, &BTreeSet::from(["<TARGET>".into()]), &known);
        assert!(!f.check());
        assert_eq!(
            f.field("<TARGET>").unwrap().problem,
            Some(crate::words::label::ENTER_VALUE)
        );
    }
    for (path, name) in [
        ("volume delete", "<TARGET>"),
        ("image delete", "<ALIAS>"),
        ("network delete", "<ID>"),
    ] {
        let mut f = fresh(path, &known);
        assert!(choices(&f, name).len() > 1);
        assert_eq!(f.value(name), "");
        assert!(!f.check());
    }
}
