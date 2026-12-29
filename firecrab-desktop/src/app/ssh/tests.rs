use super::*;
use podbag_ui::{testing::Harness, ui::UiView};

#[test]
fn switching_a_key_shows_a_command_and_github_actions_need_confirmation_to_delete() {
    let app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    let mut h = Harness::new(UiView::new(app), 1000., 1250.);
    h.click_id(Id::of(("manage", "ssh")));
    assert!(h.shows("SSH keys"));
    assert!(h.hitbox(Id::of(("ssh-copy", "1"))).is_none());
    h.click_id(Id::of(("ssh-key", "id_ed25519")));
    assert!(h.shows(".firecrab"));
    h.click_id(Id::of(("ssh-copy", "1")));
    assert_eq!(h.clipboard().read().as_deref(), Some("ssh dev.firecrab"));
    h.click_id(Id::of(("ssh-make", "1")));
    h.click_id(Id::of(("ssh-create", "1")));
    assert!(h.view().app.session.ssh.github("1").is_none());
    h.click_id(Id::of("ssh-submit"));
    h.click_id(Id::of(("ssh-more", "1")));
    h.click_id(Id::of(("ssh-public", "1")));
    assert!(h.clipboard().read().unwrap().starts_with("ssh-ed25519 "));
    h.click_id(Id::of(("ssh-more", "1")));
    h.click_id(Id::of(("ssh-check", "1")));
    assert!(h.shows("octo-dev"));
    h.click_id(Id::of(("ssh-more", "1")));
    h.click_id(Id::of(("ssh-remove", "1")));
    assert!(h.shows("until you delete it"));
    h.click_id(Id::of("cancel"));
    assert!(h.shows("octo-dev"));
    h.click_id(Id::of(("ssh-more", "1")));
    h.click_id(Id::of(("ssh-remove", "1")));
    h.click_id(Id::of("confirm"));
    assert!(h.view().app.session.ssh.github("1").is_none());
    assert!(h.hitbox(Id::of(("ssh-make", "2"))).is_none());
}

#[test]
fn even_long_translations_keep_the_actions_inside_a_narrow_sandbox_row() {
    for lang in crate::lang::Lang::available() {
        let mut app = Desktop::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words { lang },
        );
        app.ssh_picture_case("ready");
        let mut h = Harness::new(UiView::new(app), 500., 1280.);
        h.repaint();
        let left = h.hitbox(Id::of(("ssh-name", "1"))).unwrap().x;
        h.click_id(Id::of(("ssh-more", "1")));
        for id in ["ssh-public", "ssh-add", "ssh-check", "ssh-more"] {
            let area = h.hitbox(Id::of((id, "1"))).unwrap();
            assert!(
                area.x + 1. >= left && area.right() <= 490.,
                "{lang:?} {id} {area:?} left {left}"
            );
        }
    }
}

#[test]
fn sample_states_put_the_error_and_busy_message_on_the_affected_row() {
    for (case, word) in [
        ("disabled", "cell.failed"),
        ("busy", "guest.checking"),
        ("error", "ssh.config"),
        ("denied", "cell.failed"),
        ("empty", "ssh.empty"),
    ] {
        let mut app = Desktop::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words::EN,
        );
        app.ssh_picture_case(case);
        let mut h = Harness::new(UiView::new(app), 1000., 1250.);
        h.repaint();
        assert!(h.shows(Words::EN.t(word)), "{case}");
        if case == "error" {
            h.click_id(Id::of("ssh-config-copy"));
            assert_eq!(h.clipboard().read().as_deref(), Some(keys::CONFIG_LINE));
        }
    }
}

#[test]
fn the_copy_button_stays_with_its_running_sandbox_in_a_narrow_window() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.ssh_picture_case("on");
    let mut h = Harness::with_fonts(UiView::new(app), 500., 1250., podbag_ui::load_fonts());
    h.repaint();
    assert!(h.hitbox(Id::of(("ssh-copy", "2"))).is_none());
    h.click_id(Id::of(("ssh-copy", "3")));
    assert_eq!(
        h.clipboard().read().as_deref(),
        Some("ssh web-test.firecrab")
    );
}

#[test]
fn the_full_checking_message_fits_in_the_korean_row() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::KO,
    );
    app.ssh_picture_case("busy");
    let mut h = Harness::with_fonts(UiView::new(app), 1000., 1250., podbag_ui::load_fonts());
    h.repaint();
    assert!(h.shows("확인하는 중"));
}

#[test]
fn clicking_a_changed_key_forgets_it_without_enabling_a_replacement() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.ssh_picture_case("disabled");
    let mut h = Harness::new(UiView::new(app), 1000., 1250.);
    h.click_id(Id::of(("ssh-key", "id_ed25519")));
    assert!(!h.view().app.session.ssh.enabled());
    assert!(!h.shows("id_ed25519"));
}

#[test]
fn connected_unchecked_and_off_sandboxes_share_columns() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.ssh_picture_case("connected");
    app.session.ssh_act(Act::Make("3".into()));
    let mut h = Harness::new(UiView::new(app), 735., 1250.);
    h.repaint();
    for key in ["ssh-name", "ssh-status", "ssh-more"] {
        let x = |id: &str| h.hitbox(Id::of((key, id))).unwrap().x;
        assert_eq!(x("1"), x("3"), "{key}");
        if key == "ssh-name" {
            assert_eq!(x("1"), x("2"));
        }
    }
}

#[test]
fn a_key_can_be_renamed_and_limited_before_it_is_enabled() {
    use podbag_ui::KeyPress;
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.ssh_picture_case("off");
    let mut h = Harness::new(UiView::new(app), 735., 1210.);
    h.click_id(Id::of(("ssh-key-more", "id_ed25519")));
    h.click_id(Id::of(("ssh-rename", "id_ed25519")));
    h.press_key(KeyPress::char("Laptop"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("Laptop"));
    h.click_id(Id::of(("ssh-key-more", "id_ed25519")));
    h.click_id(Id::of(("ssh-scope", "id_ed25519")));
    h.click_id(Id::of("ssh-all"));
    assert!(h.view().app.dialog.is_some());
    h.click_id(Id::of(("ssh-use", "1")));
    h.click_id(Id::of("confirm"));
    assert!(!h.view().app.session.ssh.enabled());
    h.click_id(Id::of(("ssh-key", "id_ed25519")));
    assert!(h.view().app.session.ssh.command("1").is_some());
    assert!(h.view().app.session.ssh.command("3").is_none());
}

#[test]
fn confirming_a_github_import_once_closes_the_editor_and_the_dialog() {
    for replace in [false, true] {
        let mut app = Desktop::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words::EN,
        );
        app.ssh_picture_case(if replace { "ready" } else { "off" });
        assert_eq!(app.session.ssh.github("1").is_some(), replace);
        app.ssh.edit = Some(Editor::new(Op::Inspect, "1", "dev", Words::EN));
        let (send, receive) = std::sync::mpsc::channel();
        app.ssh.picking = Some(receive);
        send.send(Some("office".into())).unwrap();
        let mut h = Harness::new(UiView::new(app), 1000., 1250.);
        h.repaint();
        h.click_id(Id::of("ssh-submit"));
        assert!(h.view().app.dialog.is_some());
        h.click_id(Id::of("confirm"));
        if replace {
            assert!(h.view().app.dialog.is_some());
            h.click_id(Id::of("confirm"));
        }
        h.repaint();
        assert_eq!(
            h.view()
                .app
                .session
                .ssh
                .github("1")
                .unwrap()
                .label
                .as_deref(),
            Some("dev")
        );
        assert!(h.view().app.dialog.is_none());
        assert!(h.view().app.ssh.edit.is_none());
    }
}
