use super::*;

#[test]
fn the_kernel_question_replaces_the_card_actions_until_the_user_decides() {
    for width in [1000., 735.] {
        let (mock, mut h) = in_language(Mock::sample().with_kernels(), false);
        h.resize(width, 710.);
        assert!(h.shows("Update to 7.3.11"));
        h.click_id(Id::of("kernel-offer"));
        assert!(h.shows("At next start") && h.shows("Update now"));
        assert!(h.hitbox(Id::of("terminal")).is_none());
        assert_eq!(h.focused(), Some(Id::of("kernel-cancel")));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert_eq!(h.focused(), Some(Id::of("kernel-offer")));
        h.press_key(KeyPress::named(NamedKey::Enter));
        h.click_id(Id::of("kernel-later"));
        assert_eq!(
            mock.snapshot().unwrap().vms[0].kernel_next.as_deref(),
            Some("7.3.11")
        );
        assert!(h.shows("Next start · 7.3.11"));
        assert_eq!(h.focused(), Some(Id::of("terminal")));
    }
}

#[test]
fn the_console_log_can_be_opened_for_a_running_sandbox() {
    let (mock, mut h) = in_language(Mock::sample(), false);
    let row = h.hitbox(Id::of(("vm", "1"))).unwrap();
    h.right_click(Point::new(row.x + 26., row.y + 11.));
    assert!(h.shows("Show the log"));
    h.click_id(Id::of("menu-log"));
    assert!(
        mock.lines
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.path == "vm logs" && l.args.iter().any(|a| a == "1"))
    );
}
#[test]
fn manage_names_the_restarts_and_can_switch_automatic_updates_off() {
    let (_, mut h) = in_language(Mock::sample().with_kernels(), false);
    h.click_id(Id::of(("manage", "kernel")));
    h.click_id(Id::of((
        "film-control",
        firecrab_desktop::words::Words::EN.t("scene.card.fold"),
    )));
    assert!(h.shows("Distribution kernel") && h.shows("Newest"));
    h.click_id(Id::of("kernel-auto"));
    h.click_id(Id::of("kernel-all"));
    assert!(
        h.texts()
            .iter()
            .any(|line| line.contains("Restart") && line.contains("dev"))
    );
    h.click_id(Id::of("kernel-accept"));
    assert!(h.shows("7.3.11"));
    h.click_id(Id::of("kernel-clean"));
    h.click_id(Id::of("kernel-accept"));
    assert!(!h.shows("7.3.4"));
}

#[test]
fn an_engine_check_offers_a_compatible_kernel_before_a_new_sandbox() {
    use firecrab_desktop::{
        guest::{Place, podbag::Switch},
        nav::Tab,
        session::inside::What,
    };
    let mock = Mock::sample().with_kernels();
    let vm = Place::from(&mock.snapshot().unwrap().vms[0]);
    mock.guests
        .sample_podbag()
        .unwrap()
        .set(&vm, Switch::Kernel);
    let (_, mut h) = in_language(mock, false);
    h.resize(1000., 1100.);
    h.click_id(Id::of(("manage", "container")));
    h.click_id(Id::of(("guest-tab", What::Podbag(Tab::Engine))));
    h.click_id(Id::of(("engine", "1")).with("check"));
    assert!(h.shows("Update kernel"));
    h.click_id(Id::of(("kernel-new", "1", "@engine")));
    assert!(h.shows("At next start"));
    let labels = || h.scene().layers.iter().flat_map(|layer| &layer.texts);
    let question = labels()
        .find(|t| t.layout.text() == "Restart and change the kernel")
        .unwrap();
    assert!(labels().any(|t| t.layout.text() == "dev" && t.x >= question.x && t.y < question.y));
    assert_eq!(h.focused(), Some(Id::of(("kernel-cancel", "1"))));
    h.click_id(Id::of(("kernel-later", "1")));
    assert!(h.shows("Next start · 7.3.11"));
    assert!(h.hitbox(Id::of(("kernel-new", "1", "@engine"))).is_none());
}

#[test]
fn show_why_opens_the_console_of_the_rejected_kernel() {
    let mock = Mock::sample().with_kernels();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_refused =
        Some(firecrab_api_types::KernelRefusal {
            version: "7.3.11".into(),
            reason: "guest_ended".into(),
            at_ms: 3,
        });
    let (mock, mut h) = in_language(mock, false);
    let why = h.hitbox(Id::of("kernel-why")).unwrap();
    let terminal = h.hitbox(Id::of("terminal")).unwrap();
    assert!(why.bottom() <= terminal.y);
    assert!(h.hitbox(Id::of("edit")).is_some());
    h.click_id(Id::of("kernel-why"));
    assert!(mock.lines.lock().unwrap().iter().any(|line|line.path=="vm logs" && line.args.iter().any(|s|s=="--refused-kernel")));
}

#[test]
fn each_container_group_owns_its_kernel_notice() {
    let mock = Mock::sample().with_kernels();
    for vm in &mut mock.state.lock().unwrap().as_mut().unwrap().vms[..2] {
        vm.state = VmState::Running;
        vm.kernel_refused = Some(firecrab_api_types::KernelRefusal {
            version: "7.3.11".into(),
            reason: "guest_ended".into(),
            at_ms: 3,
        });
    }
    let (mock, mut h) = in_language(mock, false);
    h.resize(1100., 1600.);
    h.click_id(Id::of(("manage", "container")));
    h.click_id(Id::of(("kernel-close", "2")));
    assert!(h.hitbox(Id::of(("kernel-close", "1"))).is_some());
    assert!(h.hitbox(Id::of(("kernel-close", "2"))).is_none());
    h.click_id(Id::of(("kernel-why", "1")));
    assert!(
        mock.lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.path == "vm logs" && line.args.iter().any(|s| s == "1"))
    );
}
