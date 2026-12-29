use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use firecrab_desktop::create::sources;
use firecrab_desktop::host::SandboxImage;
use firecrab_desktop::words::label;

use super::*;

fn threaded(mock: Arc<Mock>, korean: bool) -> (Tui, Receiver<Msg>) {
    let (tx, rx) = channel();
    let jobs = Jobs::Threads {
        send: ordered(tx),
        refresh: channel().0,
    };
    let mut app = Tui::new(
        mock.clone(),
        jobs,
        Store::sample(),
        if korean { Words::KO } else { Words::EN },
    );
    app.apply(Msg::Snapshot(mock.snapshot()));
    receive(&mut app, &rx);
    (app, rx)
}

fn receive(app: &mut Tui, rx: &Receiver<Msg>) {
    app.apply(rx.recv_timeout(Duration::from_secs(5)).unwrap());
}

fn basic() -> Mock {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().images.clear();
    mock
}

fn old() -> Mock {
    let mock = Mock::with_notice();
    mock.state
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .abilities
        .orderly_stop = false;
    mock
}

fn failed_start() -> Mock {
    sample(|s| {
        let vm = &mut s.vms[1];
        vm.state = VmState::Error;
        vm.startup_error = Some("the VM shim exited before it accepted a connection".into());
        vm.previous_shutdown = Some("unclean".into());
    })
}

#[test]
fn one_enter_downloads_linux_and_creates_the_first_sandbox() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let (mock, mut app) = open(Mock::without_images(), Store::sample(), korean);
        key(&mut app, Enter);
        let buf = draw(&mut app, 80, 24);
        let page = text(&buf);
        let selected = page.lines().find(|line| line.contains("› Ubuntu")).unwrap();
        assert!(selected.contains(w.t("sandbox.download")), "{page}");
        assert!(page.contains(w.t("sandbox.create_start")), "{page}");
        key(&mut app, Enter);
        let [Action::Create(new)] = &mock.asked()[..] else {
            panic!()
        };
        assert_eq!(
            new.image,
            Some(SandboxImage::Download("Ubuntu", "ubuntu:latest"))
        );
        assert_eq!(mock.snapshot().unwrap().vms[0].name, "dev");
    }
}

#[test]
fn linux_cycles_from_installed_images_to_downloads_and_back() {
    let (mock, mut app) = open(Mock::basic(), Store::sample(), false);
    keys(&mut app, &[Char('n'), Down]);
    let page = screen(&mut app);
    assert!(
        page.contains("› Ubuntu 26.04  Available") && page.contains("Fedora  Download"),
        "{page}"
    );
    key(&mut app, Left);
    assert!(screen(&mut app).contains("Find more"));
    keys(&mut app, &[Right, Right]);
    assert!(screen(&mut app).contains("› Debian 13"));
    key(&mut app, Right);
    assert!(screen(&mut app).contains("› Fedora  Download"));
    keys(&mut app, &[Left, Left, Enter]);
    let [Action::Create(new)] = &mock.asked()[..] else {
        panic!()
    };
    assert_eq!(
        new.image,
        Some(SandboxImage::Installed("ubuntu-26.04".into()))
    );
}

#[test]
fn the_first_screen_explains_each_stage_until_the_sandbox_is_ready() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let mock = Arc::new(Mock::without_images());
        let (mut app, rx) = threaded(mock.clone(), korean);
        keys(&mut app, &[Enter, Enter]);
        assert!(screen(&mut app).contains(w.of(label::LOADING)));
        receive(&mut app, &rx);
        key(&mut app, Enter);
        let page = screen(&mut app);
        assert!(page.contains(&w.downloading("dev", "Ubuntu")), "{page}");
        assert!(!page.lines().next().unwrap().contains("dev"));
        let hint = sources(&[])[0].hint(w).unwrap().split(". ").next().unwrap();
        assert!(
            page.contains(hint) && page.contains(w.of(label::CREATING)),
            "{page}"
        );
        assert!(!page.contains(w.of(label::NEW)));
        receive(&mut app, &rx);
        let next = screen(&mut app);
        assert!(
            next.contains(&w.making("dev")) && !next.contains(hint),
            "{next}"
        );
        receive(&mut app, &rx);
        app.apply(Msg::Snapshot(mock.snapshot()));
        assert!(screen(&mut app).contains("dev  "));
    }
}

#[test]
fn the_tab_shortens_only_the_name_during_a_download() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let (mut app, rx) = threaded(Arc::new(basic()), korean);
        key(&mut app, Char('n'));
        receive(&mut app, &rx);
        app.event(Event::Paste("x".repeat(50)));
        key(&mut app, Enter);
        let downloaded = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        key(&mut app, Char(':'));
        for width in [40, 50, 80, 140] {
            let page = text(&draw(&mut app, width, 24));
            let line = page.lines().next().unwrap();
            assert!(line.contains(&w.downloading("", "Ubuntu")), "{line}");
            assert!(!line.contains(w.of(label::COMMANDS)), "{line}");
            if width < 96 {
                assert!(line.contains('?'), "{line}");
            }
        }
        app.apply(downloaded);
        let page = screen(&mut app);
        assert!(
            page.lines().next().unwrap().contains(w.of(label::CREATING)),
            "{page}"
        );
        receive(&mut app, &rx);
    }
}

#[test]
fn the_download_error_is_shown_once_and_the_next_form_reloads_images() {
    for korean in [true, false] {
        let (mock, mut app) = open(Mock::without_images(), Store::sample(), korean);
        *mock.download_failure.lock().unwrap() = Some("image: registry offline".into());
        keys(&mut app, &[Enter, Enter]);
        let page = screen(&mut app);
        assert_eq!(page.matches("image: registry offline").count(), 1, "{page}");
        *mock.download_failure.lock().unwrap() = None;
        *mock.failure.lock().unwrap() = Some("vm create: no room".into());
        keys(&mut app, &[Esc, Enter, Enter]);
        assert!(screen(&mut app).contains("vm create: no room"));
        keys(&mut app, &[Esc, Enter]);
        assert!(screen(&mut app).contains("› Ubuntu"));
    }
}

#[test]
fn enter_keeps_the_reason_visible_in_a_small_form() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let mock = Mock::basic();
        mock.choices.lock().unwrap().images[0].min_disk_gb = 32;
        let (mock, mut app) = open(mock, Store::sample(), korean);
        keys(&mut app, &[Char('n'), Backspace, Backspace, Up, Enter]);
        let page = text(&draw(&mut app, 40, 12));
        assert!(
            page.contains(w.name_problem("dev", true).unwrap()),
            "{page}"
        );
        keys(&mut app, &[Tab, Char('2'), Enter]);
        let page = text(&draw(&mut app, 40, 12));
        assert!(page.contains("32 GB"), "{page}");
        assert!(mock.asked().is_empty());
    }
}

#[test]
fn the_startup_reason_and_the_previous_shutdown_are_shown_in_order() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let (mock, mut app) = open(failed_start(), Store::sample(), korean);
        keys(&mut app, &[Tab, Char('2')]);
        let notes = w.notices(&mock.snapshot().unwrap().vms[1]);
        for busy in [false, true] {
            if busy {
                assert!(matches!(key(&mut app, Enter), Some(Effect::Shell { .. })));
            } else {
                key(&mut app, Char('s'));
                assert!(mock.asked().is_empty());
            }
            let page = screen(&mut app);
            let page = page
                .lines()
                .filter_map(|line| line.split_once('│'))
                .map(|(_, line)| line.trim())
                .collect::<Vec<_>>()
                .join(" ");
            let first = page
                .find(&format!("! {}", notes[0]))
                .unwrap_or_else(|| panic!("{page}"));
            let second = page
                .find(&format!("! {}", notes[1]))
                .unwrap_or_else(|| panic!("{page}"));
            assert!(
                first < second && second < page.find(w.of(label::FOLDERS)).unwrap(),
                "{page}"
            );
        }
    }
}

#[test]
fn notices_wrap_long_words_and_leave_room_for_the_folders() {
    let mock = sample(|s| {
        let vm = &mut s.vms[0];
        vm.state = VmState::Error;
        vm.startup_error = Some(format!("<&>{} end", "a".repeat(220)));
        vm.last_stop = Some("forced".into());
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Tab, Char('1')]);
    let page = text(&draw(&mut app, 80, 24));
    let lines = page
        .lines()
        .map(|line| line.split_once('│').map_or(line, |(_, r)| r))
        .collect::<Vec<_>>();
    let first = lines
        .iter()
        .position(|line| line.starts_with("  ! "))
        .unwrap();
    assert!(lines[first + 1].starts_with("    <&>a"), "{page}");
    let folders = lines
        .iter()
        .position(|line| line.trim() == "Connected folders")
        .unwrap();
    assert!(lines[folders - 1].contains("turned off by force"), "{page}");
    assert!(lines[folders + 2].contains("shop-api"), "{page}");
    let shorter = text(&draw(&mut app, 80, 20));
    assert!(shorter.contains("…\n    │  Connected folders"), "{shorter}");
    assert!(shorter.contains("shop-api"), "{shorter}");
    let tall = text(&draw(&mut app, 40, 40));
    let full = tall.lines().map(str::trim).collect::<String>();
    assert!(full.contains(&format!("<&>{}", "a".repeat(220))), "{tall}");
    assert!(tall.contains("end") && tall.contains("force"), "{tall}");
    let small = text(&draw(&mut app, 40, 12));
    assert!(
        small
            .lines()
            .any(|l| l.starts_with("  ! ") && l.ends_with('…')),
        "{small}"
    );
    assert!(!small.contains("force"));
}

#[test]
fn only_y_turns_off_an_old_sandbox_even_when_it_is_paused() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        for state in [VmState::Running, VmState::Paused] {
            let mock = old();
            mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = state;
            let (mock, mut app) = open(mock, Store::sample(), korean);
            keys(&mut app, &[Tab, Char('1'), Char('s'), Enter]);
            let buf = draw(&mut app, 80, 24);
            let page = text(&buf);
            assert!(
                page.contains(&w.stop("dev").0) && page.contains("sync"),
                "{page}"
            );
            assert!(!page.lines().any(|l| l.starts_with("  ! ")), "{page}");
            let (y, row) = page
                .lines()
                .enumerate()
                .find(|(_, line)| line.contains(&format!("y {}", w.of(label::TURN_OFF))))
                .unwrap();
            let x = row[..row.find("y ").unwrap()].width();
            assert!(
                buf[(x as u16, y as u16)]
                    .modifier
                    .contains(Modifier::REVERSED)
            );
            key(&mut app, Esc);
            assert!(mock.asked().is_empty());
            keys(&mut app, &[Char('s'), Char('y')]);
            assert_eq!(mock.asked(), [Action::Stop("1".into())]);
        }
    }
}

#[test]
fn clicking_turn_off_uses_the_same_question_and_an_orderly_stop_does_not_ask() {
    for orderly in [false, true] {
        let mock = Mock::with_notice();
        mock.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .abilities
            .orderly_stop = orderly;
        let (mock, mut app) = open(mock, Store::sample(), false);
        let page = screen(&mut app);
        let (y, row) = page
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains("[ ●]"))
            .unwrap();
        let x = row[..row.find("[ ●]").unwrap()].width() as u16;
        click(&mut app, x, y as u16);
        if !orderly {
            assert!(mock.asked().is_empty());
            assert!(screen(&mut app).contains("sync"));
            key(&mut app, Char('y'));
        }
        assert_eq!(mock.asked(), [Action::Stop("1".into())]);
    }
}

#[test]
fn an_outdated_stop_question_cannot_stop_another_sandbox() {
    for state in [None, Some(VmState::Stopping), Some(VmState::Stopped)] {
        let (mock, mut app) = open(old(), Store::sample(), false);
        key(&mut app, Char('s'));
        let mut changed = mock.snapshot().unwrap();
        if let Some(state) = state {
            changed.vms[0].state = state;
        } else {
            changed.vms.remove(0);
        }
        app.apply(Msg::Snapshot(Ok(changed)));
        assert!(!screen(&mut app).contains("sync"));
        key(&mut app, Char('y'));
        assert!(mock.asked().is_empty());
    }
}

#[test]
fn deletion_warns_about_unfinished_copies_only_with_a_folder() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let mock = sample(|s| s.vms[0].state = VmState::Stopped);
        let (_, mut app) = open(mock, Store::sample(), korean);
        keys(&mut app, &[Tab, Char('1'), Char('d')]);
        let page = screen(&mut app);
        let warning = w.of(label::FOLDER_LOSS);
        assert!(body(&page).contains(warning), "{page}");
        keys(&mut app, &[Esc, Tab, Char('2'), Char('d')]);
        assert!(!body(&screen(&mut app)).contains(warning));
    }
}

fn body(page: &str) -> String {
    page.lines()
        .filter_map(|line| line.split('│').rev().nth(1))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_long_first_name_leaves_room_for_the_stage_and_hint() {
    for korean in [false, true] {
        let w = if korean { Words::KO } else { Words::EN };
        let (mut app, rx) = threaded(Arc::new(Mock::without_images()), korean);
        key(&mut app, Enter);
        receive(&mut app, &rx);
        app.event(Event::Paste("x".repeat(60)));
        key(&mut app, Enter);
        for (width, height) in [(40, 12), (64, 20), (80, 24)] {
            let page = text(&draw(&mut app, width, height));
            assert!(
                page.lines()
                    .any(|l| l.contains(&w.downloading("", "Ubuntu")) && l.contains('…')),
                "{page}"
            );
            assert!(
                page.contains(if w == Words::KO {
                    "있습니다."
                } else {
                    "minutes."
                }),
                "{page}"
            );
            assert!(page.contains(w.of(label::CREATING)), "{page}");
        }
        receive(&mut app, &rx);
        receive(&mut app, &rx);
    }
}

#[test]
fn a_tip_gives_way_to_the_notices_before_the_folders_lose_space() {
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        let mock = sample(|s| {
            let vm = &mut s.vms[0];
            vm.last_stop = Some("forced".into());
            vm.previous_shutdown = Some("unclean".into());
            vm.network_warning = Some("dnsUnreachable".into());
        });
        let (_, mut app) = open(mock, Store::sample(), korean);
        key(&mut app, Char('t'));
        for (width, height) in [(80, 24), (64, 20), (40, 15)] {
            let page = text(&draw(&mut app, width, height));
            for item in [
                if words == Words::KO {
                    "! 마지막에"
                } else {
                    "! It was turned"
                },
                words.of(label::FOLDERS),
                "hello",
                "shop-api",
            ] {
                assert!(page.contains(item), "{width} × {height}\n{page}");
            }
            assert!(!page.contains(words.of(label::TIP_AFTER)), "{page}");
        }
        let tall = text(&draw(&mut app, 80, 30));
        assert!(tall.contains(words.of(label::TIP_AFTER)), "{tall}");
    }
}

#[test]
fn a_short_screen_keeps_both_folders_below_the_warning() {
    for korean in [true, false] {
        let mock = sample(|s| s.vms[0].last_stop = Some("forced".into()));
        let (_, mut app) = open(mock, Store::sample(), korean);
        for width in [40, 50, 64, 80] {
            for height in 15..25 {
                let page = text(&draw(&mut app, width, height));
                for name in ["  ! ", "hello", "shop-api"] {
                    assert!(page.contains(name), "{width} × {height}\n{page}");
                }
            }
        }
    }
}

#[test]
fn a_redundant_start_does_not_prevent_a_confirmed_stop() {
    use firecrab_desktop::session::MenuChoice;
    let mock = Arc::new(old());
    let (mut app, rx) = threaded(mock.clone(), false);
    app.apply(Msg::Menu(MenuChoice::Stop("1".into())));
    assert!(screen(&mut app).contains("sync"));
    app.apply(Msg::Menu(MenuChoice::Start("1".into())));
    key(&mut app, Char('y'));
    assert!(!screen(&mut app).contains("sync"));
    receive(&mut app, &rx);
    assert_eq!(mock.asked(), [Action::Stop("1".into())]);
}

#[test]
fn quitting_asks_during_the_download_and_stops_asking_when_creation_finishes() {
    for korean in [true, false] {
        let w = if korean { Words::KO } else { Words::EN };
        let (mut app, replies) = threaded(Arc::new(Mock::without_images()), korean);
        key(&mut app, Enter);
        receive(&mut app, &replies);
        key(&mut app, Enter);
        assert_eq!(key(&mut app, Char('q')), Some(Effect::Redraw));
        let first = if w == Words::KO {
            "dev 샌드박스를 아직 만드는 중입니다."
        } else {
            "The sandbox dev is still being made."
        };
        assert!(screen(&mut app).contains(first));
        receive(&mut app, &replies);
        assert!(screen(&mut app).contains(first));
        receive(&mut app, &replies);
        assert!(!screen(&mut app).contains(first));
    }
}

#[test]
fn a_paste_cannot_answer_a_stop_question_even_if_its_last_key_arrives_separately() {
    use std::time::Instant;
    let (mock, mut app) = open(old(), Store::sample(), false);
    let start = Instant::now();
    app.event_at(Event::Key(Char('s').into()), start);
    app.event_at(
        Event::Paste("Desktop\\toda".into()),
        start + Duration::from_secs(1),
    );
    app.event_at(
        Event::Key(Char('y').into()),
        start + Duration::from_millis(1100),
    );
    assert!(mock.asked().is_empty());
    assert!(screen(&mut app).contains("Turn off the sandbox dev?"));
    app.event_at(Event::Key(Esc.into()), start + Duration::from_millis(1101));
    assert!(!screen(&mut app).contains("Turn off the sandbox dev?"));
}

#[test]
fn a_tray_start_closes_the_terminal_delete_question_before_the_reply() {
    let mock = Arc::new(Mock::sample());
    let (mut app, replies) = threaded(mock.clone(), false);
    keys(&mut app, &[Tab, Char('2'), Char('d')]);
    assert!(screen(&mut app).contains("Delete the sandbox legacy?"));
    app.apply(Msg::Menu(firecrab_desktop::session::MenuChoice::Start(
        "2".into(),
    )));
    assert!(!screen(&mut app).contains("Delete the sandbox legacy?"));
    receive(&mut app, &replies);
    assert_eq!(mock.asked(), [Action::Start("2".into())]);
}

#[test]
fn create_on_find_more_returns_to_the_linux_choice_from_another_field() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    keys(&mut app, &[Char('n'), Down, Left, Down, Enter]);
    assert!(mock.asked().is_empty());
    app.event(Event::Paste("oracle".into()));
    let page = screen(&mut app);
    assert!(page.contains("Oracle Linux"), "{page}");
    keys(&mut app, &[Enter, Enter]);
    let [Action::Create(new)] = &mock.asked()[..] else {
        panic!()
    };
    assert!(matches!(
        new.image,
        Some(SandboxImage::Download("Oracle Linux", _))
    ));
}

#[test]
fn find_more_lets_the_user_choose_kali_even_with_shell() {
    let (mock, mut app) = main_screen();
    keys(&mut app, &[Char('n'), Down, Left]);
    assert!(screen(&mut app).contains("더 찾기"));
    key(&mut app, Enter);
    app.event(Event::Paste("kali".into()));
    assert!(screen(&mut app).contains("Kali Linux"));
    assert!(mock.asked().is_empty());
    keys(&mut app, &[Enter, Enter]);
    let [Action::Create(new)] = &mock.asked()[..] else {
        panic!()
    };
    assert_eq!(
        new.image,
        Some(SandboxImage::Download(
            "Kali Linux",
            "kalilinux/kali-rolling:latest"
        ))
    );
}

#[test]
fn a_size_preset_sets_cpu_memory_and_disk_together() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('n'));
    let page = screen(&mut app);
    let (y, row) = page
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("[Medium]"))
        .unwrap();
    assert!(row.contains("[Small]") && row.contains("[Large]"));
    let x = row.split_once("[Large]").unwrap().0.width();
    click(&mut app, x as u16, y as u16);
    let page = screen(&mut app);
    assert!(
        page.contains("‹ 4 ›") && page.contains("‹ 8 GB ›") && page.contains("‹ 32 GB ›"),
        "{page}"
    );
    keys(&mut app, &[Left, Left, Enter]);
    assert!(matches!(mock.asked().as_slice(), [Action::Create(new)] if new.disk_gb == 8));
}

#[test]
fn boot_details_are_available_without_a_boot_log_command() {
    let mock = sample(|s| {
        s.vms[0].state = VmState::Error;
        s.vms[0].startup_error = Some("failed stage\nsecond line".into());
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Tab, Char('1')]);
    let page = text(&draw(&mut app, 100, 30));
    assert!(page.contains("failed stage") && !page.contains("second line"));
    assert!(page.contains("! Details") && page.contains("e Edit"));
    key(&mut app, Char('!'));
    let details = text(&draw(&mut app, 100, 30));
    assert!(details.contains("second line"), "{details}");
}
