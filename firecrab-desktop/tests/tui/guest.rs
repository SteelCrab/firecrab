use super::*;

#[test]
fn sections_show_counts_only_after_their_lists_arrive() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    assert!(!screen(&mut app).contains("Containers 0"));
    for (section, title, detail) in [
        ('2', "Containers 3", "nginx:1.29"),
        ('3', "Images 4", "mysql:9.4"),
        ('4', "Linux apps 5", "GIMP"),
    ] {
        key(&mut app, Char(section));
        let page = screen(&mut app);
        assert!(page.contains(title) && page.contains(detail), "{page}");
        assert!(text(&draw(&mut app, 40, 12)).contains(detail));
    }
}

#[test]
fn a_container_can_be_reviewed_and_cancelled_without_removing_it() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('2'));
    screen(&mut app);
    key(&mut app, Char('d'));
    let question = screen(&mut app);
    assert!(
        question.contains("Delete the web container?")
            && question.contains("Container web")
            && !question.contains("Check the list")
            && question.contains("Also delete data"),
        "{question}"
    );
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("nginx:1.29"));
}

#[test]
fn management_shows_a_group_for_each_sandbox_and_can_filter() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    screen(&mut app);
    keys(&mut app, &[Tab, Down, Down, Down, Down, Down, Down, Enter]);
    let page = screen(&mut app);
    assert!(
        page.contains("nginx:1.29")
            && page.contains(Words::EN.t("guest.podbag"))
            && page.contains("Sandboxes that are off 1"),
        "{page}"
    );
    key(&mut app, Char('f'));
    key(&mut app, Down);
    key(&mut app, Enter);
    let page = screen(&mut app);
    assert!(
        page.contains("nginx:1.29") && !page.contains(Words::EN.t("guest.podbag")),
        "{page}"
    );
}

#[test]
fn choosing_a_recipe_shows_the_plan_before_starting() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('2'));
    screen(&mut app);
    key(&mut app, Char('a'));
    app.event(Event::Paste("postgr".into()));
    let preview = screen(&mut app);
    assert!(
        preview.contains("PostgreSQL") && preview.contains("5433"),
        "{preview}"
    );
    key(&mut app, Down);
    assert!(!screen(&mut app).contains("5433"));
    key(&mut app, Up);
    key(&mut app, Enter);
    let page = screen(&mut app);
    assert!(
        page.contains("Generate password")
            && page.contains("5433")
            && page.contains("Add and start"),
        "{page}"
    );
}

#[test]
fn container_variable_values_stay_hidden_while_editing() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('2'));
    screen(&mut app);
    key(&mut app, Char('a'));
    app.event(Event::Paste("nginx".into()));
    keys(&mut app, &[Enter, Tab, BackTab, BackTab]);
    let page = screen(&mut app);
    assert!(page.contains("Variable value"));
    app.event(Event::Paste("sample-text".into()));
    assert!(!screen(&mut app).contains("sample-text"));
    key(&mut app, BackTab);
    assert!(!screen(&mut app).contains("sample-text"));
}

#[test]
fn a_shelf_install_names_the_program_and_expands_the_extra_packages_on_request() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('4'));
    screen(&mut app);
    key(&mut app, Char('a'));
    screen(&mut app);
    key(&mut app, Enter);
    let page = screen(&mut app);
    assert!(
        page.contains("Install Inkscape in dev?") && page.contains("2 additional packages"),
        "{page}"
    );
    assert!(!page.contains("adwaita-icon-theme"));
    key(&mut app, Char(' '));
    assert!(screen(&mut app).contains("adwaita-icon-theme"));
    key(&mut app, Char(' '));
    assert!(!screen(&mut app).contains("adwaita-icon-theme"));
}

#[test]
fn a_program_search_is_scoped_to_the_chosen_sandbox() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('4'));
    screen(&mut app);
    key(&mut app, Char('a'));
    screen(&mut app);
    key(&mut app, Char('a'));
    assert!(screen(&mut app).contains("Find a program"));
    app.event(Event::Paste("inkscape".into()));
    key(&mut app, Enter);
    let page = screen(&mut app);
    assert!(
        page.contains("inkscape") && page.contains("Install") && !page.contains("Epiphany"),
        "{page}"
    );
}

#[test]
fn removing_the_filtered_sandbox_restores_the_other_groups() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    screen(&mut app);
    keys(&mut app, &[Tab, Down, Down, Down, Down, Down, Down, Enter]);
    screen(&mut app);
    keys(&mut app, &[Char('f'), Down, Enter]);
    assert!(screen(&mut app).contains("nginx:1.29"));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms.remove(0);
    app.apply(Msg::Snapshot(Ok(snapshot)));
    let page = screen(&mut app);
    assert!(
        page.contains("All sandboxes")
            && page.contains("Sandboxes that are off 1")
            && page.contains(Words::EN.t("guest.podbag")),
        "{page}"
    );
}

#[test]
fn a_click_on_a_previous_frame_does_not_run_another_rows_action() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('2'));
    let page = screen(&mut app);
    let (y, line) = page
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("nginx:"))
        .unwrap();
    let x = line.split_once("Open").unwrap().0.width();
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms.remove(0);
    app.apply(Msg::Snapshot(Ok(snapshot)));
    let click = app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x as u16,
        row: y as u16,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(click.is_none() && mock.asked().is_empty());
}

#[test]
fn a_refresh_keeps_the_draft_and_the_last_sandbox_in_view() {
    let mock = sample(|s| {
        for i in 4..=20 {
            let name = if i == 20 {
                "z".repeat(55) + "المثل"
            } else {
                format!("vm-{i}")
            };
            s.vms.push(vm(
                &i.to_string(),
                &name,
                "debian",
                if i % 7 == 0 {
                    VmState::Stopped
                } else {
                    VmState::Running
                },
            ));
        }
    });
    let (mock, mut app) = open(mock, Store::sample(), false);
    draw(&mut app, 80, 24);
    keys(&mut app, &[Tab, Down, Down, Down, Down, Down, Down, Enter]);
    draw(&mut app, 80, 24);
    key(&mut app, End);
    let before = screen(&mut app);
    assert!(before.contains(&("z".repeat(55) + "المثل")), "{before}");
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms[0].name = "first".into();
    app.apply(Msg::Snapshot(Ok(snapshot)));
    assert!(screen(&mut app).contains("المثل"));
    keys(&mut app, &[Char('a'), Enter]);
    app.event(Event::Paste("postgr".into()));
    app.apply(Msg::Snapshot(mock.snapshot()));
    let page = screen(&mut app);
    assert!(
        page.contains("postgr") && page.contains("PostgreSQL"),
        "{page}"
    );
}

#[test]
fn deleting_a_container_asks_one_named_question_in_korean() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), true);
    key(&mut app, Char('2'));
    screen(&mut app);
    key(&mut app, Char('d'));
    let page = screen(&mut app);
    assert!(
        page.contains("web 컨테이너를 삭제할까요?")
            && page.contains("데이터도 삭제")
            && page.contains("y 삭제"),
        "{page}"
    );
    assert_eq!(page.matches("삭제할까요?").count(), 1);
}

#[test]
fn a_project_review_names_the_services_without_an_internal_identifier() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    screen(&mut app);
    keys(
        &mut app,
        &[Tab, Down, Down, Down, Down, Down, Down, Enter, Char('5')],
    );
    assert!(screen(&mut app).contains("shop"));
    key(&mut app, Enter);
    let page = screen(&mut app);
    assert!(page.contains("shop-front-1"), "{page}");
    assert!(
        !page
            .split_whitespace()
            .any(|word| word.len() >= 48 && word.chars().all(|c| c.is_ascii_hexdigit()))
    );
}

#[test]
fn management_folds_the_stopped_sandboxes_unless_every_sandbox_is_off() {
    for apps in [false, true] {
        for all_off in [false, true] {
            let mock = sample(|s| {
                for v in &mut s.vms {
                    if all_off || v.name == "legacy" {
                        v.state = VmState::Stopped;
                    }
                }
                s.vms.reverse();
            });
            let (_, mut app) = open(mock, Store::sample(), false);
            draw(&mut app, 80, 24);
            let mut nav = vec![Tab, Down, Down, Down, Down, Down, Down];
            if apps {
                nav.push(Down);
            }
            nav.push(Enter);
            keys(&mut app, &nav);
            let image = text(&draw(&mut app, 80, 36));
            let off = image.find("Sandboxes that are off").unwrap();
            let rows = &image[off..];
            assert_eq!(rows.contains("legacy"), all_off);
            assert_eq!(rows.contains("Turn on"), all_off);
            if !all_off {
                assert!(image[..off].contains("dev"));
            }
            if all_off {
                key(&mut app, Home);
            } else {
                key(&mut app, End);
            }
            let footer = text(&draw(&mut app, 100, 36));
            assert!(
                footer.contains(if all_off { "Hide" } else { "Show" }),
                "{footer}"
            );
            key(&mut app, Enter);
            let image = text(&draw(&mut app, 80, 36));
            let rows = &image[image.find("Sandboxes that are off").unwrap()..];
            assert_eq!(rows.contains("legacy"), !all_off);
            assert_eq!(rows.contains("Turn on"), !all_off);
            if !apps && !all_off {
                key(&mut app, End);
                let _ = draw(&mut app, 135, 46);
                key(&mut app, F(6));
                let guide = text(&draw(&mut app, 135, 46));
                assert!(guide.contains(Words::EN.t("about.podbag")));
            }
        }
    }
}

#[test]
fn overview_explains_how_to_reach_other_sandboxes() {
    for (ko, label) in [(false, "Other sandboxes"), (true, "다른 샌드박스")] {
        let (_, mut app) = open(Mock::sample(), Store::sample(), ko);
        let page = screen(&mut app);
        assert!(page.contains("Tab") && page.contains(label), "{page}");
    }
}

#[test]
fn the_page_and_sidebar_both_say_sandbox_images() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 140, 38);
    keys(
        &mut app,
        &[Tab, Down, Down, Down, Down, Down, Down, Down, Down, Enter],
    );
    let page = text(&draw(&mut app, 140, 38));
    assert_eq!(page.matches("Sandbox images").count(), 2);
}

#[test]
fn program_descriptions_start_in_one_column_after_the_longest_name() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('4'));
    let page = text(&draw(&mut app, 80, 24));
    let end = |name: &str| {
        let line = page.lines().find(|l| l.contains(name)).unwrap();
        let (start, rest) = line.split_once(name).unwrap();
        start.width() + name.width() + rest.width() - rest.trim_start().width()
    };
    assert_eq!(end("GIMP"), end("LibreOffice Writer"));
}

#[test]
fn a_sandbox_image_shows_its_size_and_keeps_the_raw_alias_in_its_menu() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 140, 48);
    keys(
        &mut app,
        &[Tab, Down, Down, Down, Down, Down, Down, Down, Down, Enter],
    );
    let page = text(&draw(&mut app, 140, 48));
    let mut lines = page.lines().skip_while(|line| !line.contains("Debian 13"));
    let first = lines.next().unwrap();
    assert!(
        first.contains("MB") && !first.contains("debian-13"),
        "{page}"
    );
    keys(&mut app, &[Down, Down, Enter]);
    assert!(text(&draw(&mut app, 140, 48)).contains("debian-13"));
}

#[test]
fn long_sandbox_names_fit_the_room_in_each_heading() {
    let full = "abcdefghijklmn-01234567890123456789-nopqrstuvwxyz";
    let mock = sample(|s| s.vms[0].name = full.to_owned());
    let (_, mut app) = open(mock, Store::sample(), false);
    let page = text(&draw(&mut app, 135, 40));
    assert!(page.contains(full));
    keys(&mut app, &[Char('2')]);
    assert!(text(&draw(&mut app, 135, 40)).contains(full));
}

#[test]
fn a_missing_kernel_feature_offers_a_new_sandbox_instead_of_adding_a_container() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let mock = Mock::sample();
    let place = Place::from(&mock.snapshot().unwrap().vms[0]);
    mock.guests()
        .sample_podbag()
        .unwrap()
        .set(&place, Switch::Kernel);
    let (_, mut app) = open(mock, Store::sample(), false);
    draw(&mut app, 100, 36);
    key(&mut app, Char('2'));
    let page = text(&draw(&mut app, 100, 36));
    assert!(
        page.contains("This sandbox's kernel cannot run containers."),
        "{page}"
    );
    assert!(page.contains("A new sandbox can.") && page.contains("New sandbox"));
    assert!(!page.contains("Add container"));
    key(&mut app, Char('a'));
    assert!(text(&draw(&mut app, 100, 36)).contains("A new sandbox can."));
    key(&mut app, Enter);
    assert!(text(&draw(&mut app, 100, 36)).contains("Create and start"));
}

#[test]
fn a_kernel_check_failure_wraps_above_the_new_sandbox_action() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let mock = Mock::sample();
    let vm = Place::from(&mock.snapshot().unwrap().vms[0]);
    let guests = mock.guests();
    let (_, mut app) = open(mock, Store::sample(), false);
    screen(&mut app);
    keys(
        &mut app,
        &[Tab, Down, Down, Down, Down, Down, Down, Enter, Char('6')],
    );
    draw(&mut app, 88, 36);
    guests.sample_podbag().unwrap().set(&vm, Switch::Kernel);
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 88, 36));
    assert!(
        page.contains("A new sandbox can.") && page.contains("New sandbox"),
        "{page}"
    );
    key(&mut app, Enter);
    assert!(text(&draw(&mut app, 88, 36)).contains("Create and start"));
}

#[test]
fn a_process_refresh_reports_a_timeout_and_can_be_retried() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let vm = Place::from(&mock.snapshot().unwrap().vms[0]);
    let engine = mock.guests.sample_podbag().unwrap();
    key(&mut app, Char('2'));
    screen(&mut app);
    key(&mut app, Char('p'));
    assert!(screen(&mut app).contains("UID PID"));
    engine.set(&vm, Switch::Never);
    key(&mut app, Char('p'));
    let failed = screen(&mut app);
    assert!(!failed.contains("UID PID"));
    assert!(failed.contains(Words::EN.t("guest.ssh_timeout")));
    assert!(!failed.contains(Words::EN.t("word.loading")));
    engine.set(&vm, Switch::NoProcesses);
    key(&mut app, Char('p'));
    assert!(screen(&mut app).contains(Words::EN.t("containers.empty_processes")));
    engine.set(&vm, Switch::Normal);
    key(&mut app, Char('p'));
    let again = screen(&mut app);
    assert!(again.contains("UID PID"));
}

#[test]
fn a_kernel_update_opens_the_same_question_from_the_container_notice() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let mock = Mock::sample().with_kernels();
    let place = Place::from(&mock.snapshot().unwrap().vms[0]);
    mock.guests()
        .sample_podbag()
        .unwrap()
        .set(&place, Switch::Kernel);
    let (_, mut app) = open(mock, Store::sample(), false);
    draw(&mut app, 100, 36);
    key(&mut app, Char('2'));
    let page = text(&draw(&mut app, 100, 36));
    assert!(page.contains("Update kernel"), "{page}");
    assert!(!page.contains("A new sandbox can."));
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 100, 36));
    assert!(page.contains("At next start"), "{page}");
    key(&mut app, Esc);
    assert!(text(&draw(&mut app, 100, 36)).contains("Update kernel"));
    key(&mut app, Enter);
    key(&mut app, Char('p'));
    let page = text(&draw(&mut app, 110, 36));
    assert!(page.contains("Next start · 7.3.11"), "{page}");
}

#[test]
fn a_kernel_notice_does_not_hide_the_terminal_or_take_container_keys() {
    let mock = Mock::sample().with_kernels();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_refused =
        Some(firecrab_api_types::KernelRefusal {
            version: "7.3.11".into(),
            reason: "guest_ended".into(),
            at_ms: 3,
        });
    let (_, mut app) = open(mock.clone(), Store::sample(), false);
    let page = text(&draw(&mut app, 120, 42));
    assert!(
        page.contains("Show why") && page.contains("Enter"),
        "{page}"
    );
    assert!(matches!(key(&mut app, Enter), Some(Effect::Shell { .. })));
    let (_, mut app) = open(mock, Store::sample(), false);
    screen(&mut app);
    keys(&mut app, &[Tab, Down, Down, Down, Down, Down, Down, Enter]);
    let page = screen(&mut app);
    assert!(
        page.contains("nginx:1.29") && !page.contains("Show why"),
        "{page}"
    );
    key(&mut app, Char('d'));
    assert!(screen(&mut app).contains("Delete the web container?"));
}

#[test]
fn a_kernel_question_begins_below_the_logo_and_reserves_the_button_rows() {
    let (_, mut app) = open(Mock::sample().with_kernels(), Store::sample(), false);
    draw(&mut app, 120, 40);
    key(&mut app, Char('+'));
    let page = text(&draw(&mut app, 120, 40));
    assert!(
        page.lines()
            .position(|l| l.contains("Restart and change"))
            .unwrap()
            >= 12,
        "{page}"
    );
}

#[test]
fn short_kernel_questions_never_write_through_the_buttons() {
    let (_, mut app) = open(Mock::sample().with_kernels(), Store::sample(), false);
    draw(&mut app, 40, 12);
    key(&mut app, Char('+'));
    for height in [12, 13] {
        let page = text(&draw(&mut app, 40, height));
        assert!(
            page.contains("Restart")
                && page.contains("At next start")
                && page.contains("Update now"),
            "{page}"
        );
        for line in page
            .lines()
            .filter(|l| l.contains("Esc Cancel") || l.contains("Update now"))
        {
            let body = line.split('│').next_back().unwrap().trim();
            assert!(
                matches!(
                    body,
                    "Esc Cancel   p At next start"
                        | "y Update now"
                        | "p At next start    y Update now"
                        | "Esc Cancel"
                ),
                "{page}"
            );
        }
    }
}
