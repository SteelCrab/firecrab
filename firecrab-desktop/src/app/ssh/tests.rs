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
    assert!(!h.shows("ssh dev.firecrab"));
    h.click_id(Id::of(("ssh-key", "id_ed25519")));
    assert!(h.shows("ssh dev.firecrab"));
    h.click_id(Id::of("ssh-copy"));
    assert_eq!(h.clipboard().read().as_deref(), Some("ssh dev.firecrab"));
    h.click_id(Id::of(("ssh-make", "1")));
    h.click_id(Id::of(("ssh-public", "1")));
    assert!(h.clipboard().read().unwrap().starts_with("ssh-ed25519 "));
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
        let left = h.hitbox(Id::of("ssh-new")).unwrap().x;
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
        ("disabled", "ssh.invalid"),
        ("busy", "guest.checking"),
        ("error", "ssh.config"),
        ("denied", "ssh.denied"),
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
    }
}

#[test]
fn three_short_names_remain_buttons_in_a_narrow_window() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.ssh_picture_case("on");
    let mut h = Harness::with_fonts(UiView::new(app), 500., 1250., podbag_ui::load_fonts());
    h.repaint();
    assert!(h.hitbox(Id::of(("ssh-vm", "3"))).is_some());
    h.click_id(Id::of(("ssh-vm", "3")));
    h.click_id(Id::of("ssh-copy"));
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
