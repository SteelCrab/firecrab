use firecrab_desktop::guest::apps::{
    Act, Family, Problem,
    mock::{Mock, Switch},
    shelf,
};

#[test]
fn both_languages_show_seven_programs_one_terminal_two_running_and_one_update() {
    for ko in [false, true] {
        let dev = Mock::sample("dev", ko, 7200);
        let web = Mock::sample("web-test", ko, 7200);
        let rows = [dev.installed().unwrap(), web.installed().unwrap()].concat();
        assert_eq!(rows.len(), 7);
        assert_eq!(rows.iter().filter(|row| row.is_terminal()).count(), 1);
        assert_eq!(
            rows[0].name,
            if ko {
                "텍스트 편집기"
            } else {
                "Text Editor"
            }
        );
        assert_eq!(rows.iter().filter(|r| r.runs.is_some()).count(), 2);
        assert_eq!(rows.iter().filter(|r| r.in_launcher).count(), 2);
        assert_eq!(dev.updates().unwrap()[0].bytes, Some(41_000_000));
        assert_eq!(dev.find("").unwrap().len(), 12);
        assert!(shelf().unwrap().iter().all(|p| p.packages.len() == 7));
    }
}

#[test]
fn a_changed_removal_needs_a_second_confirmation() {
    let mut dev = Mock::sample("dev", true, 7200);
    let before = dev.plan(&Act::Remove("gimp".into())).unwrap();
    dev.switch = Switch::Changed;
    let Err(Problem::Changed(after)) = dev.apply(&before) else {
        panic!()
    };
    assert_eq!(dev.installed().unwrap().len(), 5);
    dev.apply(&after).unwrap();
    assert_eq!(dev.installed().unwrap().len(), 4);
}

#[test]
fn looking_at_programs_does_not_need_a_container_engine() {
    let mut vm = Mock::sample("web-test", false, 7200);
    for switch in [Switch::Asleep, Switch::NoPodbag, Switch::Kernel] {
        vm.switch = switch;
        assert_eq!(vm.installed().unwrap().len(), 2);
    }
}

#[test]
fn both_languages_cover_every_shelf_card_and_the_mock_completes_every_act() {
    use firecrab_desktop::words::Words;
    for (ko, words) in [(true, Words::KO), (false, Words::EN)] {
        let mut vm = Mock::sample("dev", ko, 7200);
        for item in shelf().unwrap() {
            assert_ne!(words.t(item.kind), item.kind);
            assert!(!item.title(words).is_empty());
        }
        let cards = vm.find("").unwrap();
        assert_eq!(
            cards[..6]
                .iter()
                .map(|card| card.package.bytes.unwrap() / 1_000_000)
                .collect::<Vec<_>>(),
            [312, 402, 760, 96, 28, 19]
        );
        for act in [
            Act::PrepareWindows,
            Act::Install("inkscape".into()),
            Act::Launch("inkscape".into()),
            Act::Launcher {
                id: "inkscape".into(),
                put: true,
            },
            Act::Close("inkscape".into()),
            Act::Update(Some("libreoffice-writer".into())),
            Act::Update(None),
            Act::Remove("inkscape".into()),
            Act::Repair,
        ] {
            let plan = vm.plan(&act).unwrap();
            vm.apply(&plan).unwrap();
        }
        assert_eq!(vm.installed().unwrap().len(), 5);
        assert!(vm.updates().unwrap().is_empty());
    }
}

#[test]
fn shelf_extras_are_selected_per_program_and_family() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../src/guest/shelf.json")).unwrap();
    let rows = data.as_array().unwrap();
    for row in rows {
        let extras = row["extras"]
            .as_object()
            .expect("each shelf entry declares its extras");
        for family in ["Apt", "Dnf4", "Dnf5", "Zypper"] {
            let has = |name: &str| extras[family].as_array().unwrap().iter().any(|p| p == name);
            match row["key"].as_str().unwrap() {
                "files" => assert!(has("gvfs")),
                "calc" | "writer" => assert!(
                    extras[family]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|p| p.as_str().unwrap().contains("{lang}"))
                ),
                "terminal" => assert!(!has("gvfs")),
                _ => assert!(has("adwaita-icon-theme")),
            }
        }
    }
}

#[test]
fn the_shelf_picks_only_the_requested_interface_language() {
    let mut vm = Mock::sample("dev", true, 7200);
    let calc = shelf()
        .unwrap()
        .into_iter()
        .find(|c| c.key == "calc")
        .unwrap();
    for (family, lang, expected) in [
        (Family::Apt, "ko", "libreoffice-l10n-ko"),
        (Family::Apt, "zh-Hans", "libreoffice-l10n-zh-cn"),
        (Family::Dnf5, "zh-Hant", "libreoffice-langpack-zh-Hant"),
        (Family::Apk3, "pt-BR", "libreoffice-lang-pt_br"),
        (Family::Zypper, "pt-BR", "libreoffice-l10n-pt_BR"),
        (Family::Pacman, "zh-Hant", "libreoffice-fresh-zh-tw"),
    ] {
        vm.family = family;
        let plan = vm.plan(&calc.install(lang)).unwrap();
        assert!(plan.changes.packages.iter().any(|p| p.name == expected));
    }
    vm.family = Family::Apt;
    let plan = vm.plan(&calc.install("en")).unwrap();
    assert!(
        !plan
            .changes
            .packages
            .iter()
            .any(|p| p.name.contains("l10n"))
    );
    vm.apply(&plan).unwrap();
    assert!(
        vm.installed()
            .unwrap()
            .iter()
            .any(|a| a.package.as_deref() == Some("libreoffice-calc"))
    );
    assert_eq!(vm.plan(&calc.install("ko --option")), Err(Problem::Invalid));
    assert_eq!(
        vm.plan(&Act::Shelf {
            key: "unknown".into(),
            language: "en".into()
        }),
        Err(Problem::Missing)
    );
}

#[test]
fn the_gtk_cards_supply_the_accessibility_bus_missing_with_no_recommends() {
    let stderr = include_str!("data/ubuntu-accessibility.txt");
    assert!(stderr.contains("org.a11y.Bus.service"));
    for card in shelf().unwrap() {
        let bus = card.extras[&Family::Apt]
            .iter()
            .any(|n| n == "at-spi2-core");
        assert_eq!(bus, card.key != "terminal", "{}", card.key);
    }
}
