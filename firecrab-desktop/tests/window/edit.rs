use super::*;

#[test]
fn the_service_editor_keeps_the_exact_memory_when_saving_a_cpu_change() {
    for (lang, width) in [
        (firecrab_desktop::lang::Lang::Ar, 735.),
        (firecrab_desktop::lang::Lang::De, 735.),
        (firecrab_desktop::lang::Lang::En, 1000.),
    ] {
        let mock = Arc::new(Mock::sample());
        let app = Desktop::new(mock.clone(), Jobs::Inline, Words { lang });
        let mut h = Harness::new(UiView::new(app), width, 680.);
        h.click_id(Id::of("menu"));
        h.click_id(Id::of("all-commands"));
        h.click_id(Id::of(("group", "service")));
        h.click_id(Id::of(("command", "service resorce")));
        assert!(h.hitbox(Id::of("resources-save")).is_none());
        h.click_id(Id::of("service-cpu").with(false));
        h.click_id(Id::of("resources-save"));
        assert_eq!(
            &mock.lines.lock().unwrap().last().unwrap().args[2..],
            ["--cpu", "7"]
        );
    }
}

#[test]
fn edits_stay_in_the_card_until_one_restart() {
    let (mock, mut h) = open(Mock::sample());
    for width in [1000., 735., 500.] {
        h.resize(width, 660.);
        let start = h.hitbox(Id::of("edit")).unwrap();
        h.click_id(Id::of("edit"));
        assert!(h.hitbox(Id::of("edit-save")).is_none());
        h.click_id(Id::of("edit-size").with(1usize));
        h.press_key(KeyPress::named(NamedKey::ArrowLeft));
        h.click_id(Id::of("edit-save"));
        assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 4);
        assert!(mock.asked().is_empty());
        assert_eq!(start.y, h.hitbox(Id::of("edit")).unwrap().y);
        h.click_id(Id::of("edit-undo"));
        assert!(h.hitbox(Id::of("restart")).is_none());
    }
    h.click_id(Id::of("edit"));
    h.click_id(Id::of("edit-size").with(1usize));
    h.press_key(KeyPress::named(NamedKey::ArrowLeft));
    h.click_id(Id::of("edit-save"));
    h.click_id(Id::of("restart"));
    if h.hitbox(Id::of("confirm")).is_some() {
        h.click_id(Id::of("confirm"));
    }
    assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 1);
}

#[test]
fn cancelling_the_card_keeps_the_size() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("edit"));
    h.click_id(Id::of("edit-disk"));
    h.click_id(Id::of("edit-cancel"));
    assert_eq!(mock.snapshot().unwrap().vms[0].disk_gb, 16);
    assert!(h.hitbox(Id::of("restart")).is_none());
}

#[test]
fn ports_follow_the_guest_number_until_the_host_number_is_edited() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("port-add"));
    h.click_id(Id::of("port-guest"));
    h.press_key(KeyPress::char("8080"));
    h.click_id(Id::of("port-save"));
    let state = mock.snapshot().unwrap();
    let rule = state.vms[0].port_forwards[0];
    assert_eq!((rule.host, rule.guest), (8080, 8080));
    choose(
        &mut h,
        Id::of(("port-menu", rule)),
        Id::of(("port-change", rule)),
    );
    h.click_id(Id::of("port-host"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char("8081"));
    h.click_id(Id::of("port-guest"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char("80"));
    h.click_id(Id::of("port-save"));
    let state = mock.snapshot().unwrap();
    let rule = state.vms[0].port_forwards[0];
    assert_eq!((rule.host, rule.guest), (8081, 80));
    choose(
        &mut h,
        Id::of(("port-menu", rule)),
        Id::of(("port-remove", rule)),
    );
    assert!(mock.snapshot().unwrap().vms[0].port_forwards.is_empty());
    assert!(mock.asked().is_empty());
}

#[test]
fn a_second_network_is_staged_and_removal_needs_a_second_press() {
    let (mock, mut h) = open(Mock::sample());
    h.resize(1000., 800.);
    h.click_id(Id::of("net-add"));
    h.click_id(Id::of("net-address"));
    h.press_key(KeyPress::char("10.20.0.18"));
    h.click_id(Id::of("net-save"));
    assert!(h.shows("10.20.0.18"));
    assert_eq!(
        mock.snapshot().unwrap().vms[0]
            .networks
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    h.click_id(Id::of(("net-remove", "n2")));
    assert!(h.shows("10.20.0.18"));
    h.click_id(Id::of(("net-confirm", "n2")));
    assert!(!h.shows("10.20.0.18"));
    assert!(h.hitbox(Id::of("restart")).is_none());
    h.click_id(Id::of(("net-edit", "n1")));
    h.click_id(Id::of("net-address"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char("172.31.240.18"));
    h.click_id(Id::of("net-save"));
    assert!(h.shows("172.31.240.18"));
    h.click_id(Id::of("edit-undo"));
    h.click_id(Id::of("address"));
    assert_eq!(h.clipboard().read().as_deref(), Some("172.31.240.10"));
}

#[test]
fn the_restart_hint_fits_in_the_narrow_korean_card() {
    let app = Desktop::with_store(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Words::KO,
        Store::sample(),
        true,
    );
    let mut h = Harness::with_fonts(UiView::new(app), 500., 1000., podbag_ui::load_fonts());
    h.set_window_frame(WindowFrame::Overlay(podbag_ui::Rect::new(
        65., 19., 14., 14.,
    )));
    h.click_id(Id::of("edit"));
    h.click_id(Id::of("edit-size").with(1usize));
    h.click_id(Id::of("edit-save"));
    assert!(h.shows(Words::KO.t("edit.pending")));
    assert!(h.shows(Words::KO.t("edit.undo")));
}

#[test]
fn right_aligned_list_headings_end_before_their_buttons() {
    let words = Words {
        lang: firecrab_desktop::lang::Lang::of("ar").unwrap(),
    };
    let app = Desktop::with_store(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        words,
        Store::sample(),
        true,
    );
    let h = Harness::with_fonts(UiView::new(app), 500., 1000., podbag_ui::load_fonts());
    for (heading, key) in [
        (words.t("group.network.name"), "net-add"),
        (words.of(label::FOLDERS), "connect"),
    ] {
        let button = h.hitbox(Id::of(key)).unwrap();
        let clip = h
            .scene()
            .layers
            .iter()
            .flat_map(|layer| &layer.texts)
            .find(|t| {
                t.layout.text().trim_matches(['\u{2067}', '\u{2069}']) == heading
                    && t.clip.y <= button.y
                    && t.clip.bottom() >= button.bottom()
            })
            .unwrap()
            .clip;
        assert!(
            clip.right() <= button.x,
            "{heading} ends at {} over {key} starting at {}",
            clip.right(),
            button.x
        );
    }
}

#[test]
fn escape_closes_the_inner_form_before_the_card() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1000., 1000.);
    for (button, input) in [("port-add", "port-guest"), ("net-add", "net-address")] {
        h.click_id(Id::of("edit"));
        h.click_id(Id::of(button));
        h.click_id(Id::of(input));
        h.press_key(KeyPress::named(NamedKey::Escape));
        assert!(h.hitbox(Id::of(input)).is_none(), "{button}");
        assert!(h.hitbox(Id::of("edit-cancel")).is_some());
        h.press_key(KeyPress::named(NamedKey::Escape));
        assert!(h.hitbox(Id::of("edit")).is_some());
    }
}

#[test]
fn service_warnings_survive_refresh_and_close_one_at_a_time() {
    let mut mock = Mock::sample();
    mock.update_warnings = vec![
        "Security group web rule 1 still refers to 10.0.2.5/32".into(),
        "Another rule".into(),
    ];
    let (_, mut h) = open(mock);
    h.resize(1000., 1000.);
    h.click_id(Id::of("net-add"));
    h.click_id(Id::of("net-save"));
    h.click_id(Id::of("restart"));
    if h.hitbox(Id::of("confirm")).is_some() {
        h.click_id(Id::of("confirm"));
    }
    assert!(h.shows("Security group web rule 1 still refers to 10.0.2.5/32"));
    h.click_id(Id::of("net-warning-close"));
    assert!(h.shows("Another rule"));
    h.click_id(Id::of("net-add"));
    h.click_id(Id::of("net-save"));
    assert!(!h.shows("Another rule"));
}

#[test]
fn a_stack_card_offers_only_cpu_and_memory_choices() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].network_lock =
        Some(firecrab_desktop::session::networks::Lock {
            kind: "stack".into(),
            name: Some("demo".into()),
        });
    let (_, mut h) = open(mock);
    h.click_id(Id::of("edit"));
    assert!(h.hitbox(Id::of("edit-name")).is_none());
    assert!(h.hitbox(Id::of("edit-disk")).is_none());
    for row in [0usize, 4] {
        assert!(h.hitbox(Id::of(("card-value", row))).is_some());
    }
    h.click_id(Id::of("edit-size").with(1usize));
    h.click_id(Id::of("edit-size").with(0usize));
    assert!(h.hitbox(Id::of("edit-save")).is_some());
}

#[test]
fn overview_rows_keep_the_same_columns_with_an_empty_action_or_end_cell() {
    let (_, mut h) = in_language(Mock::interactive(), false);
    for width in [1000., 735., 500.] {
        h.resize(width, 1000.);
        h.repaint();
        let x = |label| {
            h.scene()
                .layers
                .iter()
                .flat_map(|l| &l.texts)
                .find(|t| t.layout.text() == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .x
        };
        let at = |id| h.hitbox(id).unwrap_or_else(|| panic!("missing {id:?}"));
        let folder = firecrab_desktop::host::short_path(&home("work/hello"));
        assert_eq!(x("sandbox"), x(&folder));
        assert_eq!(x("sandbox"), x("3000"));
        assert_eq!(x("Internet"), x("Synced"));
        assert_eq!(x("Synced"), x("Conflicts · 2"));
        assert_eq!(
            at(Id::of(("net-edit", "n1"))).x,
            at(of_folder("resolve", "work/shop-api")).x
        );
        assert_eq!(at(Id::of("net-add")).x, at(Id::of("port-add")).x);
        assert_eq!(
            at(Id::of("port-add")).x,
            at(of_folder("folder-menu", "work/hello")).x
        );
        assert_eq!(
            at(Id::of(("network", "n1")).with("internet")).x,
            x("Internet")
        );
    }
}

#[test]
fn an_older_service_returns_the_cursor_to_the_memory_it_refused() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("edit"));
    h.click_id(Id::of("edit-ram").with(false));
    h.click_id(Id::of("edit-save"));
    *mock.failure.lock().unwrap() = Some("RAM must be a power of two".into());
    h.click_id(Id::of("restart"));
    if h.hitbox(Id::of("confirm")).is_some() {
        h.click_id(Id::of("confirm"));
    }
    assert!(h.hitbox(Id::of("edit-ram")).is_some());
    assert!(h.hitbox(Id::of("edit-save")).is_none());
    h.press_key(KeyPress::char("2"));
    assert!(h.hitbox(Id::of("edit-save")).is_some());
    h.click_id(Id::of("edit-cancel"));
    assert!(h.hitbox(Id::of("edit-ram")).is_none());
}

#[test]
fn service_fields_cannot_change_while_an_apply_is_running() {
    let mut mock = Mock::sample();
    mock.resources.as_mut().unwrap()["operation"] = serde_json::json!({"state":"applying"});
    let (_, mut h) = open(mock);
    for id in [
        Id::of("menu"),
        Id::of("all-commands"),
        Id::of(("group", "service")),
        Id::of(("command", "service resorce")),
    ] {
        h.click_id(id);
    }
    for id in [
        Id::of("service-cpu").with(false),
        Id::of("resources-save"),
        Id::of("resources-apply"),
    ] {
        assert!(h.hitbox(id).is_none());
    }
}

#[test]
fn a_right_aligned_read_error_leaves_space_before_retry() {
    let mut mock = Mock::sample();
    mock.resources = None;
    let words = Words {
        lang: firecrab_desktop::lang::Lang::Ar,
    };
    let app = Desktop::new(Arc::new(mock), Jobs::Inline, words);
    let mut h = Harness::with_fonts(UiView::new(app), 735., 680., podbag_ui::load_fonts());
    for id in [
        Id::of("menu"),
        Id::of("all-commands"),
        Id::of(("group", "service")),
        Id::of(("command", "service resorce")),
    ] {
        h.click_id(id);
    }
    let retry = h.hitbox(Id::of("resources-retry")).unwrap();
    let error = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .find(|t| t.layout.text() == words.t("sizes.failed"))
        .unwrap();
    assert!(error.clip.right() + 6. <= retry.x);
}

#[test]
fn a_template_change_updates_an_untouched_disk_even_if_the_options_were_closed() {
    let mock = Mock::sample();
    mock.tables
        .lock()
        .unwrap()
        .get_mut("image list")
        .unwrap()
        .items
        .iter_mut()
        .find(|row| row.choice.value == "debian-13")
        .unwrap()
        .cells[3] = "20".into();
    let (_, mut h) = in_language(mock, false);
    h.resize(1000., 1350.);
    find_command(&mut h, "vm create");
    h.click_id(Id::of(("plan", "--template", "debian-13")));
    h.click_id(Id::of("command-options"));
    assert!(h.shows("20"), "{:?}", h.texts());
    h.click_id(Id::of(("plan", "--template", "ubuntu-26.04")));
    assert!(h.shows("16"));
    value(&mut h, "--disk-gb", "30");
    h.click_id(Id::of(("plan", "--template", "debian-13")));
    assert!(h.shows("30"));
}

#[test]
fn empty_optional_numbers_show_their_limits_until_an_invalid_value_is_entered() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1500.);
    find_command(&mut h, "vm update");
    h.click_id(Id::of("command-options"));
    assert!(
        h.shows("Up to 32") && h.shows("Up to 500"),
        "{:?}",
        h.texts()
    );
    value(&mut h, "--cpu", "33");
    assert!(h.shows("Enter 1–32"));
}

#[test]
fn a_running_volume_command_locks_the_size_field_and_its_buttons() {
    let mock = Mock::sample();
    mock.hold.store(true, std::sync::atomic::Ordering::Release);
    let (mock, mut h, read) = with_replies(mock, false);
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    answer(&mut h, &read);
    h.click_id(Id::of(("group", "volume")));
    h.click_id(Id::of(("command", "volume create")));
    h.resize(1000., 1200.);
    for _ in 0..5 {
        if h.hitbox(Id::of("run")).is_some() {
            break;
        }
        answer(&mut h, &read);
    }
    assert!(h.hitbox(Id::of("run")).is_some(), "{:?}", h.texts());
    assert!(h.hitbox(field("--size").with(true)).is_some());
    h.click_id(Id::of("run"));
    if h.hitbox(Id::of("confirm")).is_some() {
        h.click_id(Id::of("confirm"));
    }
    h.repaint();
    assert!(h.shows("Running…"), "{:?}", h.texts());
    mock.hold.store(false, std::sync::atomic::Ordering::Release);
    assert!(h.hitbox(field("--size").with(true)).is_none());
    assert!(h.hitbox(field("--size")).is_none());
}

#[test]
fn enter_in_a_sandbox_number_saves_only_a_valid_change() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of("edit"));
    h.click_id(Id::of("edit-ram"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char("99"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(h.focused(), Some(Id::of("edit-ram")));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char("3"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(Id::of("edit-undo")).is_some());
}

#[test]
fn enter_in_a_service_number_saves_without_restarting() {
    let (mock, mut h) = in_language(Mock::sample(), false);
    find_command(&mut h, "service resource");
    h.click_id(Id::of("service-cpu"));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::Enter));
    let lines = mock.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(&lines[0].args[2..], ["--cpu", "7"]);
}

#[test]
fn the_pending_service_note_stays_muted_until_a_restart_would_stop_running_sandboxes() {
    let mut mock = Mock::sample();
    mock.resources.as_mut().unwrap()["pending"] = serde_json::json!(true);
    let (_, mut h) = in_language(mock, false);
    find_command(&mut h, "service resource");
    let color = |h: &Window, text: &str| {
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.texts)
            .find(|t| t.layout.text() == text)
            .unwrap_or_else(|| panic!("missing {text}"))
            .color
    };
    let muted = color(&h, "CPU");
    assert_eq!(color(&h, Words::EN.t("sizes.pending")), muted);
    h.click_id(Id::of("service-cpu").with(false));
    assert_ne!(color(&h, &Words::EN.count("sizes.stops", 2)), muted);
}

#[test]
fn every_page_name_has_one_size_and_shares_the_line_of_the_sandbox_name() {
    let (_, mut h) = in_language(Mock::sample().with_kernels(), false);
    h.resize(1100., 1400.);
    let line = |h: &Window, name: &str| {
        let draw = h
            .scene()
            .layers
            .iter()
            .flat_map(|layer| &layer.texts)
            .filter(|t| t.layout.text() == name && t.x > 200.)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("no page name {name}"));
        (draw.y + draw.layout.height / 2., draw.layout.height)
    };
    let (middle, height) = line(&h, "dev");
    h.click_id(Id::of("manage-more"));
    for (page, name) in [
        ("container", "Containers"),
        ("app", "Linux apps"),
        ("image", "Sandbox images"),
        ("kernel", "Kernels"),
        ("ssh", "SSH keys"),
        ("network", "Networks"),
        ("volume", "Volumes"),
        ("schedule", "Schedules"),
        ("host", "Hosts"),
        ("service", "Service"),
    ] {
        h.click_id(Id::of(("manage", page)));
        let (y, size) = line(&h, name);
        assert!((y - middle).abs() < 1.5, "{page}: {y}, not {middle}");
        assert!((size - height).abs() < 1.5, "{page}: {size}, not {height}");
    }
}
