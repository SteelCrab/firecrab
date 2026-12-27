use firecrab_desktop::guest::podbag::*;
use firecrab_desktop::guest::shell::{Lack, Place, Stop};
fn vm(name: &str) -> Place {
    Place {
        id: name.into(),
        name: name.into(),
        on: name != "legacy",
        ..Place::default()
    }
}

#[test]
fn a_missing_or_unresponsive_sandbox_leaves_the_others_available() {
    let mock = Mock::sample();
    let rows = |name| mock.read(&vm(name), Page::Containers);
    assert_eq!(rows("legacy"), Err(Lack::Off));
    assert_eq!(rows("web-test"), Err(Lack::Podbag { found: None }));
    mock.set(&vm("fifth"), Switch::Never);
    assert_eq!(rows("fifth"), Err(Lack::Timeout));
    assert_eq!(rows("dev").unwrap().containers.len(), 3);
    assert_eq!(rows("build").unwrap().containers.len(), 2);
    let image_count = rows("dev").unwrap().images.len() + rows("build").unwrap().images.len();
    assert_eq!(image_count, 6);
    mock.set(&vm("dev"), Switch::Asleep);
    assert!(rows("dev").unwrap().asleep);
    let web = vm("web-test");
    let plan = mock.plan(&web, &Act::Prepare).unwrap();
    mock.apply(&web, &Act::Prepare, &plan, &Stop::default(), &mut |_| {})
        .unwrap();
    assert_eq!(rows("web-test").unwrap().engine.version, "0.6.1");
}

#[test]
fn a_mock_project_names_what_down_removes_and_keeps_its_data_separate() {
    let mock = Mock::sample();
    let dev = vm("dev");
    let p = mock.read(&dev, Page::Projects).unwrap().projects.remove(0);
    let down = Act::Down(Compose {
        name: p.name,
        file: p.file.unwrap(),
    });
    let preview = mock.plan(&dev, &down).unwrap();
    assert_eq!(preview.goes.len(), 3);
    assert!(!preview.data);
    mock.apply(&dev, &down, &preview, &Stop::default(), &mut |_| {})
        .unwrap();
    assert!(mock.read(&dev, Page::Projects).unwrap().projects.is_empty());
}

#[test]
fn mock_actions_update_the_tables_and_use_a_new_plan_after_a_change() {
    let mock = Mock::sample();
    let dev = vm("dev");
    let apply = |act| {
        mock.apply(
            &dev,
            &act,
            &mock.plan(&dev, &act).unwrap(),
            &Stop::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    apply(Act::Stop("web".into()));
    apply(Act::Start("web".into()));
    apply(Act::Rename {
        name: "web".into(),
        to: "web-new".into(),
    });
    assert_eq!(
        mock.read(&dev, Page::Images).unwrap().images[1].used_by,
        ["web-new"]
    );
    let clean = Act::Clean(What::Volumes);
    let preview = mock.plan(&dev, &clean).unwrap();
    mock.set(&dev, Switch::Changed);
    assert!(
        matches!(mock.apply(&dev,&clean,&preview,&Stop::default(), &mut |_|{}),Err(Error::Changed(revised)) if *revised!=preview)
    );
    apply(clean);
    let rows = mock.read(&dev, Page::Overview).unwrap();
    assert_eq!(rows.volumes.len(), 1);
    assert_eq!(rows.volumes[0].name, "db-data");
}

#[test]
fn both_languages_name_the_blocking_containers_and_ask_again_after_changes() {
    for lang in [
        include_str!("../src/lang/en.json"),
        include_str!("../src/lang/ko.json"),
    ] {
        let words: std::collections::HashMap<String, String> = serde_json::from_str(lang).unwrap();
        let fill = |key: &'static str, args: &[(&str, &str)]| {
            let mut text = words[key].clone();
            for (name, value) in args {
                text = text.replace(&format!("{{{name}}}"), value);
            }
            text
        };
        let error = Error::UsedBy(vec!["db".into(), "web".into()]);
        assert!(error.message(fill).contains("db, web"));
        assert!(
            !Error::Changed(Box::<Plan>::default())
                .message(fill)
                .is_empty()
        );
        assert!(
            Error::Environment("UID".into())
                .message(fill)
                .contains("UID")
        );
        assert!(
            Error::Lack(Lack::Newer("0.10.0".into()))
                .message(fill)
                .contains("0.10.0")
        );
        assert!(Error::Lack(Lack::Cgroup).message(fill).contains("cgroup2"));
        for key in [
            "guest.podbag_kept",
            "guest.podbag_rebuild",
            "guest.podbag_skipped",
            "guest.podbag_checked",
        ] {
            assert!(!words[key].is_empty());
        }
    }
}

#[test]
fn removing_a_mock_container_removes_its_logs_and_only_its_own_data() {
    use firecrab_desktop::guest::shell::End;
    let mock = Mock::sample();
    let dev = vm("dev");
    let apply = |act| {
        mock.apply(
            &dev,
            &act,
            &mock.plan(&dev, &act).unwrap(),
            &Stop::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    apply(Act::CreateVolume("keep".into()));
    let created = apply(Act::Create(NewContainer {
        name: "db".into(),
        image: "postgres:17.7".into(),
        volumes: vec![Mount {
            name: "keep".into(),
            path: "/other".into(),
        }],
        data_at: Some("/db".into()),
        ports: vec![Port::tcp(5432, 5432)],
        ..NewContainer::default()
    }));
    assert_eq!(created.name.as_deref(), Some("db-2"));
    assert_eq!(created.ports[0].outside, 5433);
    apply(Act::Remove {
        name: "db-2".into(),
        data: true,
    });
    let rows = mock.read(&dev, Page::Volumes).unwrap();
    assert!(
        rows.volumes
            .iter()
            .any(|v| v.name == "keep" && v.used_by.is_empty())
    );
    assert!(!rows.volumes.iter().any(|v| v.name == "db-2-data"));
    let mut logs = Vec::new();
    let end = mock.logs(&dev, "db-2", &Stop::default(), &mut |s| logs.push(s));
    assert!(matches!(end, End::Failed(_)) && logs.is_empty());
}

#[test]
fn a_mock_update_preserves_the_start_setting_and_pull_adds_a_removable_tag() {
    let mock = Mock::sample();
    let build = vm("build");
    let apply = |act| {
        mock.apply(
            &build,
            &act,
            &mock.plan(&build, &act).unwrap(),
            &Stop::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    apply(Act::Update);
    let engine = mock.read(&build, Page::Engine).unwrap().engine;
    assert_eq!(engine.version, "0.6.1");
    assert!(!engine.starts_with_sandbox);
    apply(Act::StartWithSandbox(true));
    assert!(
        mock.read(&build, Page::Engine)
            .unwrap()
            .engine
            .starts_with_sandbox
    );
    apply(Act::Pull("alpine:3".into()));
    apply(Act::RemoveImage("alpine:3".into()));
    assert_eq!(mock.read(&build, Page::Images).unwrap().images.len(), 2);
}

#[test]
fn starting_or_restarting_on_an_incomplete_kernel_reports_the_missing_parts() {
    let guest = Mock::sample();
    let dev = vm("dev");
    guest.set(&dev, Switch::Kernel);
    for act in [Act::Start("cache".into()), Act::Restart("web".into())] {
        let plan = guest.plan(&dev, &act).unwrap();
        assert!(matches!(
            guest.apply(&dev, &act, &plan, &Stop::default(), &mut |_| {}),
            Err(Error::Lack(Lack::Kernel(_)))
        ));
    }
}

#[test]
fn up_distinguishes_new_services_from_existing_containers() {
    let guest = Mock::sample();
    let dev = vm("dev");
    let act = |name: &str| {
        Act::Up(Compose {
            name: name.into(),
            file: "/root/work/compose.yaml".into(),
        })
    };
    let kept = guest.plan(&dev, &act("shop")).unwrap();
    assert!(kept.goes.is_empty() && kept.comes.is_empty());
    assert_eq!(kept.kept.len(), 3);
    assert_eq!(
        guest.plan(&dev, &act("demo")).unwrap().comes,
        ["front", "api", "db"]
    );
}
