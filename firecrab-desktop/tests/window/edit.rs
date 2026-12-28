use super::*;

#[test]
fn edits_stay_in_the_card_until_one_restart() {
    let (mock, mut h) = open(Mock::sample());
    for width in [1000., 735., 500.] {
        h.resize(width, 660.);
        let start = h.hitbox(Id::of("edit")).unwrap();
        h.click_id(Id::of("edit"));
        assert!(h.hitbox(Id::of("edit-save")).is_none());
        h.click_id(Id::of(("edit-value", 0usize, 2u32)));
        h.press_key(KeyPress::named(NamedKey::ArrowLeft));
        h.click_id(Id::of("edit-save"));
        assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 4);
        assert!(mock.asked().is_empty());
        assert_eq!(start.y, h.hitbox(Id::of("edit")).unwrap().y);
        h.click_id(Id::of("edit-undo"));
        assert!(h.hitbox(Id::of("restart")).is_none());
    }
    h.click_id(Id::of("edit"));
    h.click_id(Id::of(("edit-value", 0usize, 2u32)));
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
    h.click_id(Id::of(("edit-value", 2usize, 64u32)));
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
    h.click_id(Id::of(("edit-value", 0usize, 2u32)));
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
    assert!(h.hitbox(Id::of(("edit-value", 2usize, 64u32))).is_none());
    for row in [0usize, 4] {
        assert!(h.hitbox(Id::of(("card-value", row))).is_some());
    }
    h.click_id(Id::of(("edit-value", 0usize, 2u32)));
    h.click_id(Id::of(("edit-value", 1usize, 2048u32)));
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
