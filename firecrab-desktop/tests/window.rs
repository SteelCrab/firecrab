//! The window, driven by clicks and keys without a screen.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;

use firecrab_desktop::app::{Desktop, Jobs, LEAST, MenuChoice, Msg, SIZE, TrayView, WindowEvent};
use firecrab_desktop::host::{
    Action, Host, Keep, Network, NewSandbox, SandboxImage, Snapshot, Trouble, VmState,
};
use firecrab_desktop::mock::{Mock, vm};
use firecrab_desktop::settings::{Settings, Store};
use firecrab_desktop::words::{Words, label};
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;
use podbag_ui::{
    Id, KeyPress, ModifiersState, NamedKey, Point, ScrollDelta, Synthetic, WindowFrame,
};

#[path = "window/controls.rs"]
mod controls;
#[path = "window/kernels.rs"]
mod kernels;

type Window = Harness<UiView<Desktop>>;

fn open(mock: Mock) -> (Arc<Mock>, Window) {
    in_language(mock, true)
}

fn in_language(mock: Mock, korean: bool) -> (Arc<Mock>, Window) {
    let mock = Arc::new(mock);
    let app = Desktop::new(
        mock.clone(),
        Jobs::Inline,
        if korean { Words::KO } else { Words::EN },
    );
    (mock, Harness::new(UiView::new(app), SIZE.0, SIZE.1))
}

/// The sample, with something changed.
fn sample(change: impl FnOnce(&mut Snapshot)) -> Mock {
    let mock = Mock::sample();
    change(mock.state.lock().unwrap().as_mut().unwrap());
    mock
}

fn home(path: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(path)
}

/// A control in the line of a connected folder.
fn of_folder(what: &str, path: &str) -> Id {
    Id::of((what, &home(path)))
}

/// Opens a "…" menu and takes one of its entries.
fn choose(h: &mut Window, menu: Id, entry: Id) {
    h.click_id(menu);
    h.click_id(entry);
}

fn terminal(vm: &str, folder: Option<PathBuf>) -> Action {
    Action::Terminal {
        vm: vm.into(),
        folder,
    }
}

#[test]
fn the_first_sandbox_shows_with_its_folders() {
    let (_, h) = open(Mock::sample());
    for text in [
        "legacy",
        "web-test",
        "dev",
        "Ubuntu 26.04",
        "172.31.240.10",
        "최신 상태",
        "충돌 · 2",
    ] {
        assert!(h.shows(text), "{text}");
    }
}

#[test]
fn a_running_sandbox_turns_off_and_on() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("title-power"));
    assert_eq!(mock.asked(), [Action::Stop("1".into())]);
    assert!(h.shows("꺼짐"));
    // A reserved address remains editable while off.
    assert!(h.shows("172.31.240.10"));
    h.press_key(KeyPress::named(NamedKey::Space));
    assert_eq!(mock.asked()[1], Action::Start("1".into()));
    assert!(h.shows("172.31.240.10"));
}

#[test]
fn ctrl_tab_goes_around_the_sandboxes() {
    let (_, mut h) = open(Mock::sample());
    let next = ModifiersState::CONTROL;
    let before = next | ModifiersState::SHIFT;
    for (mods, linux) in [
        (next, "Debian 13"),
        (next, "Fedora 42"),
        (next, "Ubuntu 26.04"),
        (before, "Fedora 42"),
    ] {
        h.press_key(KeyPress::named(NamedKey::Tab).with_mods(mods));
        assert!(h.shows(linux), "{linux}");
    }
}

#[test]
fn the_chosen_tab_comes_into_view_when_there_are_many() {
    let (_, mut h) = open(sample(|snapshot| {
        for i in 4..=30 {
            let (id, name) = (i.to_string(), format!("sandbox-{i}"));
            snapshot
                .vms
                .push(vm(&id, &name, "ubuntu", VmState::Stopped));
        }
    }));
    h.resize(750., 660.);
    let [first, near, last] = ["1", "8", "30"].map(|id| Id::of(("vm", id)));
    let [left, right] = ["tabs-left", "tabs-right"].map(Id::of);
    assert!(h.hitbox(left).is_none(), "nothing before the first tab");
    let end = h.hitbox(right).unwrap().x;
    let whole = h.hitbox(first).unwrap();
    assert!(h.hitbox(last).unwrap().x > end);

    let x = h.hitbox(near).unwrap().x;
    h.input(Synthetic::Scroll(
        Point::new(400., 26.),
        ScrollDelta::Pixels(0., -80.),
    ));
    assert_eq!(h.hitbox(near).unwrap().x, x - 80.);

    let before = ModifiersState::CONTROL | ModifiersState::SHIFT;
    h.press_key(KeyPress::named(NamedKey::Tab).with_mods(before));
    assert!(h.shows("꺼짐"));
    // Only the part of a tab that shows takes clicks.
    let shown = h.hitbox(last).unwrap();
    assert!(shown.w == whole.w && shown.right() <= end);
    assert!(h.hitbox(right).is_none(), "nothing after the last tab");

    // The arrows only look; they choose nothing.
    let mut pages = 0;
    while h.hitbox(left).is_some() {
        h.click_id(left);
        pages += 1;
        assert!(pages < 10);
    }
    assert_eq!(h.hitbox(first), Some(whole));
    assert!(h.shows("꺼짐"));
}

#[test]
fn sandbox_controls_stay_in_place_when_folders_scroll_in_a_small_window() {
    let (mock, mut h) = open(sample(|snapshot| {
        for i in 0..8 {
            let mut row = snapshot.folders[0].clone();
            row.folder = home(&format!("work/project-{i}"));
            snapshot.folders.push(row);
        }
    }));
    h.resize(LEAST.0, LEAST.1);
    let open_terminal = Id::of("terminal");
    let bounds = h.hitbox(open_terminal).unwrap();
    let folder = of_folder("folder-menu", "work/hello");
    let before_scroll = h.hitbox(folder).unwrap();
    h.input(Synthetic::Scroll(
        Point::new(400., 400.),
        ScrollDelta::Pixels(0., -80.),
    ));
    assert!(h.hitbox(folder).unwrap().y < before_scroll.y);
    assert_eq!(h.hitbox(open_terminal), Some(bounds));

    h.click_id(open_terminal);
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "1")));
    assert_eq!(mock.asked(), [terminal("1", None)]);
}

#[test]
fn terminals_open_for_the_chosen_sandbox_and_for_a_folder() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "3")));
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "3")));
    h.click_id(Id::of(("vm", "1")));
    choose(
        &mut h,
        of_folder("folder-menu", "work/hello"),
        of_folder("folder-terminal", "work/hello"),
    );
    assert_eq!(mock.asked(), [terminal("3", None)]);
    h.click_id(Id::of(("terminal-window", "1")));
    assert_eq!(
        mock.asked(),
        [terminal("3", None), terminal("1", Some(home("work/hello"))),]
    );
}

#[test]
fn a_stopped_sandbox_turns_on_with_a_terminal_from_its_menu() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    assert!(h.hitbox(Id::of("terminal")).is_some());
    choose(&mut h, Id::of("more"), Id::of("menu-terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert_eq!(mock.asked(), [terminal("2", None)]);
}

#[test]
fn a_menu_works_with_the_keys() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of("more"));
    use NamedKey::{ArrowDown, ArrowUp, Enter};
    // The second item starts the sandbox and opens its terminal.
    for key in [
        NamedKey::End,
        NamedKey::Home,
        ArrowDown,
        ArrowDown,
        ArrowUp,
        Enter,
    ] {
        assert!(mock.asked().is_empty());
        h.press_key(KeyPress::named(key));
    }
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert_eq!(mock.asked(), [terminal("2", None)]);
}

#[test]
fn a_menu_closes_without_a_choice() {
    let (mock, mut h) = open(Mock::sample());
    let menu = of_folder("folder-menu", "work/hello");
    let entry = of_folder("disconnect", "work/hello");
    let ways: [fn(&mut Window); 3] = [
        |h| h.press_key(KeyPress::named(NamedKey::Escape)),
        |h| h.click(Point::new(400., 100.)),
        |h| h.click_id(of_folder("folder-menu", "work/hello")),
    ];
    for close in ways {
        h.click_id(menu);
        assert!(h.hitbox(entry).is_some());
        close(&mut h);
        assert!(h.hitbox(entry).is_none());
    }
    assert!(mock.asked().is_empty());
}

#[test]
fn an_open_menu_stays_with_its_folder_when_the_list_changes() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(of_folder("folder-menu", "work/shop-api"));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.folders.remove(0);
    h.message(Msg::Snapshot(Ok(snapshot)));
    h.click_id(of_folder("disconnect", "work/shop-api"));
    assert_eq!(
        mock.asked(),
        [Action::Disconnect {
            vm: "1".into(),
            folder: home("work/shop-api")
        }]
    );
}

#[test]
fn without_the_shell_command_a_stopped_sandbox_can_still_open_a_terminal() {
    let (mock, mut h) = open(Mock::basic());
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of("more"));
    assert!(h.hitbox(Id::of("delete")).is_some());
    assert!(h.hitbox(Id::of("terminal")).is_some());
    assert!(mock.asked().is_empty());
    assert!(!h.shows("폴더 연결을 지원하지 않습니다"));
    assert!(!h.shows(Words::KO.t("folder.title")));
    assert!(h.hitbox(Id::of("connect")).is_none());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("켜고 터미널 열기"));
    assert!(h.hitbox(Id::of("title-power")).is_some());
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert_eq!(
        mock.asked(),
        [Action::Start("2".into()), terminal("2", None)]
    );
    assert!(h.shows(Words::KO.t("terminal.opened")));
}

#[test]
fn the_old_command_shows_one_start_in_progress_before_the_terminal_opens() {
    let (mock, mut h, read) = with_replies(Mock::basic(), false);
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert!(h.shows("Turning on"));
    assert!(h.shows("Starting"));
    assert!(!h.shows("Off"));
    for id in ["start", "terminal"] {
        assert!(h.hitbox(Id::of(id)).is_none());
    }
    answer(&mut h, &read);
    assert_eq!(
        mock.asked(),
        [Action::Start("2".into()), terminal("2", None)]
    );
    assert!(h.shows(Words::EN.t("terminal.opened")));
}

#[test]
fn a_service_mismatch_offers_the_update_page_in_the_window() {
    let (mock, mut h) = open(Mock::basic());
    *mock.failure.lock().unwrap() = Some("The Firecrab service is older than this command.".into());
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert!(h.shows(Words::KO.t("guest.needs_update")));
    h.click_id(Id::of(("error-repair", 0usize)));
    assert!(h.shows(Words::KO.t("group.update.name")));
    assert_eq!(
        mock.update_reads.load(std::sync::atomic::Ordering::Relaxed),
        1
    );
}

#[test]
fn folder_support_controls_the_window_and_its_delete_question() {
    for folder in [false, true] {
        let mock = sample(|s| {
            s.abilities.folder = folder;
            s.vms[0].state = VmState::Stopped;
        });
        let (_, mut h) = in_language(mock, false);
        h.click_id(Id::of(("vm", "1")));
        assert_eq!(h.shows(Words::EN.t("folder.title")), folder);
        choose(&mut h, Id::of("more"), Id::of("delete"));
        assert_eq!(h.shows(Words::EN.of(label::FOLDER_LOSS)), folder);
        assert_eq!(h.shows("connected folders"), folder);
    }
}

#[test]
fn a_failed_start_never_opens_the_terminal() {
    let (mock, mut h) = open(Mock::basic());
    *mock.failure.lock().unwrap() = Some("cannot start this sandbox".into());
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "2")));
    assert_eq!(mock.asked(), [Action::Start("2".into())]);
    assert!(h.shows("cannot start this sandbox"));
    assert!(!h.shows(Words::KO.t("terminal.opened")));
}

#[test]
fn deleting_asks_first_and_escape_keeps_the_sandbox() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    choose(&mut h, Id::of("more"), Id::of("delete"));
    assert!(h.shows("legacy 샌드박스를 삭제할까요?"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(!h.shows("삭제할까요?"));
    assert!(mock.asked().is_empty());
    choose(&mut h, Id::of("more"), Id::of("delete"));
    h.click_id(Id::of("confirm"));
    assert_eq!(mock.asked(), [Action::Delete("2".into())]);
    assert!(!h.shows("legacy"));
}

#[test]
fn a_sandbox_being_started_cannot_be_deleted() {
    let (_, mut h) = open(sample(|s| s.vms[0].state = VmState::Starting));
    h.click_id(Id::of(("vm", "1")));
    h.click_id(Id::of("more"));
    assert!(h.hitbox(Id::of("delete")).is_none());
}

#[test]
fn a_new_sandbox_gets_the_form_and_is_chosen() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("new"));
    // `dev` is taken, so the form proposes the next name.
    h.click_id(Id::of("confirm"));
    assert_eq!(
        mock.asked(),
        [Action::Create(NewSandbox {
            name: "dev-2".into(),
            cpu: 2,
            ram_mib: 4096,
            disk_gb: 16,
            image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
            network: None,
        })]
    );
    h.click_id(Id::of("title-power"));
    assert_eq!(mock.asked()[1], Action::Stop("new".into()));
}

#[test]
fn a_sandbox_that_is_being_made_shows_after_the_tabs() {
    let mock = Arc::new(Mock::sample());
    let mut snapshot = mock.snapshot().unwrap();
    // The answers come when this test sends them.
    let jobs = Jobs::Threads {
        send: Arc::new(|_| {}),
        refresh: channel().0,
    };
    let choices = mock.choices();
    let app = Desktop::new(mock, jobs, Words::KO);
    let mut h = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
    h.message(Msg::Snapshot(Ok(snapshot.clone())));
    h.click_id(Id::of("new"));
    h.message(Msg::Choices(1, choices));
    h.click_id(Id::of("confirm"));
    assert!(h.shows("dev-2 만드는 중"));
    assert!(h.hitbox(Id::of("new")).is_none(), "one at a time");

    // It is in the list before the command ends, and is chosen once that did.
    let made = vm("4", "dev-2", "debian-13", VmState::Running);
    snapshot.vms.push(made);
    h.message(Msg::Snapshot(Ok(snapshot.clone())));
    assert!(!h.shows("dev-2 만드는 중"));
    assert!(h.shows("Ubuntu 26.04"));
    let new = NewSandbox {
        name: "dev-2".into(),
        cpu: 2,
        ram_mib: 4096,
        disk_gb: 16,
        image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
        network: None,
    };
    h.message(Msg::Done {
        key: "create".into(),
        action: Action::Create(new),
        result: Ok(()),
    });
    h.message(Msg::Snapshot(Ok(snapshot)));
    assert!(h.shows("Debian 13"));
    assert!(h.hitbox(Id::of("new")).is_some());
}

#[test]
fn one_enter_downloads_linux_and_creates_the_first_sandbox() {
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        let (mock, mut h) = in_language(Mock::without_images(), korean);
        h.click_id(Id::of("first"));
        assert!(h.shows("Ubuntu"));
        assert!(h.shows(words.t("sandbox.download")));
        assert!(h.shows(if words == Words::KO {
            "처음 한 번 내려받습니다."
        } else {
            "This is downloaded once first."
        }));
        assert!(h.hitbox(Id::of("get")).is_none());
        assert!(h.hitbox(Id::of("download")).is_none());
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(!h.shows(words.of(label::NEW)));
        assert_eq!(
            mock.asked(),
            [Action::Create(NewSandbox {
                name: "dev".into(),
                cpu: 2,
                ram_mib: 4096,
                disk_gb: 16,
                image: Some(SandboxImage::Download("Ubuntu", "ubuntu:latest")),
                network: None,
            })]
        );
        assert!(h.shows("dev"));
    }
}

#[test]
fn the_linux_field_lists_installed_images_first_and_checks_the_chosen_disk() {
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        let mock = Mock::basic();
        {
            let mut choices = mock.choices.lock().unwrap();
            choices.images[0].min_disk_gb = 32;
            choices.images.reverse();
            choices.networks.push(Network {
                id: "n2".into(),
                name: "lab".into(),
            });
        }
        let (mock, mut h) = in_language(mock, korean);
        h.click_id(Id::of("new"));
        assert!(h.shows("Ubuntu 26.04"));
        assert!(h.shows(&words.disk_problem(32)));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(mock.asked().is_empty());

        assert!(h.shows("Debian 13"));
        assert!(h.shows("Fedora"));
        assert!(h.shows(words.t("sandbox.download")));
        assert!(h.shows(words.t("sandbox.find_more")));
        h.click_id(Id::of(("linux", "fedora:latest")));
        let hint = if words == Words::KO {
            "몇 분 걸릴 수 있습니다."
        } else {
            "It can take a few minutes."
        };
        assert!(h.shows(hint));
        assert!(!h.shows(&words.disk_problem(32)));
        h.click_id(Id::of(("linux", "debian-13")));
        assert!(!h.shows(hint));
        let network = Id::of("network");
        choose(&mut h, network, network.with(("item", 1_usize)));
        h.click_id(Id::of("confirm"));
        let [Action::Create(new)] = &mock.asked()[..] else {
            panic!()
        };
        assert_eq!(new.image, Some(SandboxImage::Installed("debian-13".into())));
        assert_eq!(new.network.as_deref(), Some("n2"));
    }
}

#[test]
fn the_linux_icons_follow_the_window_appearance_in_the_field_and_its_list() {
    use firecrab_desktop::{distro::Distro, icons::Icon};
    use podbag_ui::{layer, rgb};

    let (_, mut h) = open(Mock::sample());
    h.set_dark(false);
    h.message(Msg::Window(WindowEvent::Appearance(Some(true))));
    h.click_id(Id::of("new"));
    h.click_id(Id::of("linux-more"));
    h.click_id(Id::of("image"));
    let ubuntu = Distro::of("ubuntu");
    for layer in [layer::MODAL, layer::MODAL_POPUP] {
        let icon = h.scene().layers[layer]
            .icons
            .iter()
            .find(|i| i.icon == Icon::logo(ubuntu.logo))
            .unwrap();
        assert_eq!(icon.color, rgb(ubuntu.color(true)));
    }
}

#[test]
fn several_small_scrolls_move_the_linux_list_by_one_row() {
    let mock = Mock::sample();
    {
        let mut choices = mock.choices.lock().unwrap();
        let mut row = choices.images[0].clone();
        for index in 0..25 {
            row.alias = format!("test-{index}");
            choices.images.push(row.clone());
        }
    }
    let (_, mut h) = open(mock);
    h.click_id(Id::of("new"));
    h.click_id(Id::of("linux-more"));
    let id = Id::of("image");
    h.click_id(id);
    // Workload images are in the expanded list.
    for key in [NamedKey::End, NamedKey::Enter, NamedKey::Home] {
        h.press_key(KeyPress::named(key));
    }
    let first = id.with(("item", 0_usize));
    let row = h.hitbox(first).unwrap();
    let point = Point::new(row.x + 20., row.y + 10.);
    for _ in 0..3 {
        h.input(Synthetic::Scroll(point, ScrollDelta::Pixels(0., -7.)));
        assert_eq!(h.hitbox(first), Some(row));
    }
    h.input(Synthetic::Scroll(point, ScrollDelta::Pixels(0., -7.)));
    assert!(h.hitbox(first).is_none());
    assert_eq!(h.hitbox(id.with(("item", 1_usize))), Some(row));
}

#[test]
fn more_linux_images_are_reachable_with_the_keyboard_even_with_shell() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("new"));
    h.click_id(Id::of("linux-more"));
    h.click_id(Id::of("image"));
    assert!(!h.shows("Kali Linux"));
    for key in [NamedKey::End, NamedKey::Enter] {
        h.press_key(KeyPress::named(key));
    }
    assert!(h.shows("Kali Linux"));
    for key in [NamedKey::End, NamedKey::Enter] {
        h.press_key(KeyPress::named(key));
    }
    assert!(mock.asked().is_empty());
    h.click_id(Id::of("confirm"));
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
fn a_failed_download_reports_the_original_error_and_can_be_retried() {
    let mock = Mock::without_images();
    let error = "registry replied: unavailable (503)";
    *mock.download_failure.lock().unwrap() = Some(error.into());
    let (mock, mut h) = open(mock);
    h.click_id(Id::of("first"));
    h.click_id(Id::of("new-name"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows(error));
    assert!(h.hitbox(Id::of("confirm")).is_none());
    assert!(mock.snapshot().unwrap().vms.is_empty());
    *mock.download_failure.lock().unwrap() = None;
    h.click_id(Id::of("first"));
    h.click_id(Id::of("confirm"));
    assert!(h.shows("dev"));
}

fn with_replies(mock: Mock, korean: bool) -> (Arc<Mock>, Window, std::sync::mpsc::Receiver<Msg>) {
    let mock = Arc::new(mock);
    let (send, read) = channel();
    let jobs = Jobs::Threads {
        // Background readings have no fixed place among the requested replies.
        send: Arc::new(move |msg| {
            if !matches!(msg, Msg::ReducedMotion(_) | Msg::Usage(_)) {
                let _ = send.send(msg);
            }
        }),
        refresh: channel().0,
    };
    let app = Desktop::new(
        mock.clone(),
        jobs,
        if korean { Words::KO } else { Words::EN },
    );
    let mut h = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
    h.message(Msg::Snapshot(mock.snapshot()));
    answer(&mut h, &read);
    (mock, h, read)
}

fn answer(h: &mut Window, read: &std::sync::mpsc::Receiver<Msg>) {
    h.message(
        read.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap(),
    );
}

#[test]
fn the_first_screen_and_the_tabs_show_each_stage_of_creation() {
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        for first in [true, false] {
            let mock = if first {
                Mock::without_images()
            } else {
                Mock::basic()
            };
            mock.choices.lock().unwrap().images.clear();
            let (mock, mut h, replies) = with_replies(mock, korean);
            let button = if first { "first" } else { "new" };
            let name = if first { "dev" } else { "dev-2" };
            h.click_id(Id::of(button));
            answer(&mut h, &replies);
            h.click_id(Id::of("confirm"));
            assert!(h.hitbox(Id::of("confirm")).is_none());
            assert!(h.hitbox(Id::of(button)).is_none());
            assert!(h.shows(&words.downloading(name, "Ubuntu")));
            let hint = if words == Words::KO {
                "처음 한 번 내려받습니다."
            } else {
                "This is downloaded once first."
            };
            assert_eq!(h.shows(hint), first);
            if first {
                assert!(h.shows(words.first().0));
                assert!(h.shows(words.t("sidebar.manage")));
                assert!(h.shows(words.of(label::CREATING)));
            }
            answer(&mut h, &replies);
            assert!(h.shows(&words.making(name)));
            assert!(!h.shows(hint));
            answer(&mut h, &replies);
            h.message(Msg::Snapshot(mock.snapshot()));
            assert!(h.shows(name));
            assert!(h.hitbox(Id::of("edit")).is_some());
        }
    }
}

#[test]
fn a_startup_failure_and_stop_notices_stay_above_the_folders_and_can_be_copied() {
    let reason = format!("<disk> {} & stopped", "a".repeat(250));
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        let mock = Mock::with_notice();
        let mut snapshot = mock.snapshot().unwrap();
        let dev = &mut snapshot.vms[0];
        dev.state = VmState::Error;
        dev.startup_error = Some(reason.clone());
        dev.previous_shutdown = Some("unclean".into());
        let notices = words.notices(dev);
        let (_, mut h, replies) = with_replies(mock, korean);
        h.message(Msg::Snapshot(Ok(snapshot)));
        assert!(h.shows(&reason));
        assert!(h.shows(if words == Words::KO {
            "마지막에 강제로"
        } else {
            "It was turned off by force."
        }));
        let notice = Id::of(("notice", "1", 0_usize));
        let first = h.hitbox(notice).unwrap();
        assert_eq!(first.y, 44. + 40. + 18. + 212. + 14.);
        let second = h.hitbox(Id::of(("notice", "1", 1_usize))).unwrap();
        assert_eq!(second.y, first.bottom() + 6.);
        h.click_id(notice);
        h.press_key(KeyPress::shortcut('a'));
        h.press_key(KeyPress::shortcut('c'));
        assert_eq!(h.clipboard().read().as_ref(), notices.first());
        choose(&mut h, Id::of("more"), Id::of("menu-start"));
        assert!(h.shows(if words == Words::KO {
            "켜는 중"
        } else {
            "Starting"
        }));
        for notice in notices {
            assert!(h.shows(&notice));
        }
        answer(&mut h, &replies);
    }
}

fn old_version() -> Mock {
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

fn confirm_stop(h: &mut Window, number: u64) {
    let id = Id::of("stop-dialog").with(number);
    assert_eq!(h.focused(), Some(id.with("cancel")));
    assert!(h.hitbox(id.with("confirm")).is_none());
    let now = std::time::Instant::now() + std::time::Duration::from_millis(700);
    assert!(h.view_mut().app.advance_stop(now));
    h.repaint();
    h.click_id(id.with("confirm"));
}

#[test]
fn the_window_asks_before_a_stop_that_could_lose_files() {
    for korean in [true, false] {
        let words = if korean { Words::KO } else { Words::EN };
        for state in [VmState::Running, VmState::Paused] {
            let mock = old_version();
            mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = state;
            let (mock, mut h) = in_language(mock, korean);
            h.click_id(Id::of(("vm", "1")));
            h.click_id(Id::of("title-power"));
            assert!(mock.asked().is_empty());
            let (title, warning) = words.stop("dev");
            assert!(h.shows(&title) && h.shows(warning));
            h.click_id(Id::of("stop-dialog").with(1_u64).with("cancel"));
            assert!(mock.asked().is_empty());
            assert!(h.shows(words.vm_state(state)));
            h.click_id(Id::of("title-power"));
            confirm_stop(&mut h, 2);
            assert_eq!(mock.asked(), [Action::Stop("1".into())]);
        }
    }
}

#[test]
fn a_tray_stop_brings_back_the_window_and_waits_for_the_open_dialog() {
    struct Tray;
    impl TrayView for Tray {
        fn show(&mut self, _: Option<&Snapshot>, _: Words) {}
    }
    let (mock, mut h) = open(old_version());
    h.view_mut().app.set_tray(Box::new(Tray));
    h.click_id(Id::of("new"));
    h.close_window();
    assert!(!h.window_visible());
    h.message(Msg::Menu(MenuChoice::Stop("3".into())));
    assert!(h.window_visible());
    assert!(h.shows("새 샌드박스"));
    assert!(!h.shows("끌까요?"));
    assert!(mock.asked().is_empty());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("web-test 샌드박스를 끌까요?"));
    confirm_stop(&mut h, 1);
    assert_eq!(mock.asked(), [Action::Stop("3".into())]);
}

#[test]
fn a_stop_question_closes_when_another_view_stops_or_removes_the_sandbox() {
    for gone in [true, false] {
        let (mock, mut h) = open(old_version());
        h.message(Msg::Menu(MenuChoice::Stop("1".into())));
        assert!(h.shows("dev 샌드박스를 끌까요?"));
        let mut snapshot = mock.snapshot().unwrap();
        if gone {
            snapshot.vms.remove(0);
        } else {
            snapshot.vms[0].state = VmState::Stopped;
        }
        h.message(Msg::Snapshot(Ok(snapshot)));
        assert!(
            h.hitbox(Id::of("stop-dialog").with(1_u64).with("cancel"))
                .is_none()
        );
        assert!(mock.asked().is_empty());
    }
}

#[test]
fn an_answered_tray_question_does_not_return_when_the_sandbox_restarts() {
    let (mock, mut h) = open(old_version());
    h.click_id(Id::of("new"));
    h.message(Msg::Menu(MenuChoice::Stop("1".into())));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms[0].state = VmState::Stopped;
    h.message(Msg::Snapshot(Ok(snapshot)));
    h.message(Msg::Snapshot(mock.snapshot()));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(
        h.hitbox(Id::of("stop-dialog").with(1_u64).with("cancel"))
            .is_none()
    );
    assert!(mock.asked().is_empty());
}

#[test]
fn a_redundant_start_leaves_a_stop_question_for_the_person_to_decide() {
    let (mock, mut h, _) = with_replies(old_version(), false);
    h.click_id(Id::of("title-power"));
    h.message(Msg::Menu(MenuChoice::Start("1".into())));
    h.click_id(Id::of("stop-dialog").with(1_u64).with("cancel"));
    assert!(mock.asked().is_empty());
}

#[test]
fn deleting_a_sandbox_with_folders_warns_about_unsent_changes() {
    for korean in [true, false] {
        let mock = sample(|s| s.vms[0].state = VmState::Stopped);
        let (_, mut h) = in_language(mock, korean);
        h.click_id(Id::of(("vm", "1")));
        choose(&mut h, Id::of("more"), Id::of("delete"));
        assert!(h.shows((if korean { Words::KO } else { Words::EN }).of(label::FOLDER_LOSS)));
        h.press_key(KeyPress::named(NamedKey::Escape));
        h.click_id(Id::of(("vm", "2")));
        choose(&mut h, Id::of("more"), Id::of("delete"));
        assert!(!h.shows((if korean { Words::KO } else { Words::EN }).of(label::FOLDER_LOSS)));
    }
}

#[test]
fn connecting_a_folder_warns_before_it_copies() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("connect"));
    assert!(h.shows("/work/new project"));
    assert!(h.shows("삭제가 양쪽에"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of("confirm"));
    assert_eq!(
        mock.asked(),
        [Action::Connect {
            vm: "1".into(),
            folder: "/work/new project".into()
        }]
    );
}

#[test]
fn a_closed_folder_dialog_asks_nothing() {
    let mock = Mock::sample();
    *mock.picked.lock().unwrap() = None;
    let (mock, mut h) = open(mock);
    h.click_id(Id::of("connect"));
    assert!(h.hitbox(Id::of("confirm")).is_none());
    assert!(mock.asked().is_empty());
}

#[test]
fn conflicts_are_resolved_one_by_one() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(of_folder("resolve", "work/shop-api"));
    assert!(h.shows("config.toml"));
    h.click_id(Id::of("confirm"));
    assert!(h.shows("src/main.rs"));
    h.click_id(Id::of("confirm"));
    assert!(!h.shows("어느 파일을 남길까요?"));
    let file = |path: &str| Action::Resolve {
        vm: "1".into(),
        file: home("work/shop-api").join(path),
        keep: Keep::Computer,
    };
    assert_eq!(mock.asked(), [file("config.toml"), file("src/main.rs")]);
}

#[test]
fn a_failure_shows_what_the_command_said() {
    let mock = Mock::sample();
    *mock.failure.lock().unwrap() = Some("the disk is full".into());
    let (_, mut h) = open(mock);
    h.click_id(Id::of("title-power"));
    assert!(h.shows("the disk is full"));
    // Still there, and it can be tried again.
    assert!(h.hitbox(Id::of("title-power")).is_some());
}

#[test]
fn troubles_say_what_to_do() {
    let (_, mut h) = open(Mock::new(Err(Trouble::NoCommand)));
    assert!(h.shows("Firecrab을 준비합니다"));
    for title in [
        "이 컴퓨터",
        "firecrab 명령",
        "Firecrab 서비스",
        "준비 시작",
        "명령 보기",
    ] {
        assert!(h.shows(title), "{title}");
    }
    h.click_id(Id::of("setup-show"));
    assert!(h.hitbox(Id::of("setup-copy")).is_some());
    h.click_id(Id::of("setup-show"));
    assert!(h.hitbox(Id::of("setup-copy")).is_none());
    let (mock, mut h) = open(Mock::new(Err(Trouble::ServiceOff)));
    h.click_id(Id::of("service"));
    assert_eq!(mock.asked(), [Action::StartService]);
}

#[test]
fn a_sandbox_that_goes_away_closes_its_dialog() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    choose(&mut h, Id::of("more"), Id::of("delete"));
    assert!(h.shows("삭제할까요?"));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms.retain(|vm| vm.id != "2");
    h.message(Msg::Snapshot(Ok(snapshot)));
    assert!(!h.shows("삭제할까요?"));
}

#[test]
fn a_moving_sandbox_takes_no_second_order() {
    let (_, mut h) = open(sample(|snapshot| {
        snapshot.vms[0].state = VmState::Stopping;
    }));
    h.click_id(Id::of(("vm", "1")));
    assert!(h.shows("끄는 중"));
    for id in ["terminal", "stop", "start"] {
        assert!(h.hitbox(Id::of(id)).is_none(), "{id}");
    }
}

#[test]
fn the_window_has_buttons_of_its_own_only_where_the_system_draws_none() {
    let (_, mut h) = open(Mock::sample());
    assert!(h.hitbox(Id::of("close")).is_none());
    h.set_window_frame(WindowFrame::Client { maximized: false });
    h.click_id(Id::of("maximize"));
    let maximized = WindowFrame::Client { maximized: true };
    assert_eq!(h.window_frame(), maximized);
    h.click_id(Id::of("close"));
    assert!(h.quit_requested());
}

#[test]
fn menu_choices_act_and_closing_without_a_tray_quits() {
    let (mock, mut h) = open(Mock::sample());
    h.message(Msg::Menu(MenuChoice::Stop("3".into())));
    assert_eq!(mock.asked(), [Action::Stop("3".into())]);
    h.close_window();
    assert!(h.quit_requested());
}

#[test]
fn enter_on_return_from_a_terminal_does_not_open_it_again() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("terminal"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("terminal-window", "1")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(mock.asked(), [terminal("1", None)]);
}

#[test]
fn the_address_can_be_selected_and_copied_after_a_click() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of("address"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::shortcut('c'));
    assert_eq!(h.clipboard().read().as_deref(), Some("172.31.240.10"));
}

#[test]
fn a_clicked_control_loses_focus_but_a_name_field_keeps_it() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    assert_eq!(h.focused(), None);
    h.click_id(Id::of("new"));
    h.click_id(Id::of("new-name"));
    assert!(h.ime_enabled());
}

#[test]
fn a_maximized_window_takes_tab_clicks_at_the_screen_edge() {
    let (_, mut h) = open(Mock::sample());
    let tab = Id::of(("vm", "2"));
    h.resize(720., 540.);
    h.set_window_frame(WindowFrame::Client { maximized: false });
    let rect = h.hitbox(tab).unwrap();
    let top = Point::new(rect.x + 10., 0.);
    h.click(top);
    assert!(h.shows("Ubuntu 26.04"));
    h.click_id(Id::of("maximize"));
    h.click(top);
    assert!(h.shows("Debian 13"));
    assert_eq!(h.hitbox(tab).unwrap().bottom(), rect.bottom());
}

#[test]
fn only_a_normal_linux_window_has_an_edge_above_the_controls() {
    let (_, mut h) = open(Mock::sample());
    for (frame, normal) in [
        (WindowFrame::Client { maximized: false }, true),
        (WindowFrame::Client { maximized: true }, false),
        (WindowFrame::System, false),
    ] {
        h.set_window_frame(frame);
        let edge = &h.scene().layers[podbag_ui::layer::WINDOW_CONTROLS].overlay;
        assert_eq!(!edge.is_empty(), cfg!(target_os = "linux") && normal);
    }
}

fn first_start(mock: Mock, korean: bool) -> (Arc<Mock>, Window) {
    let mock = Arc::new(mock);
    let store = Store::memory(Settings::default());
    let app = Desktop::with_store(
        mock.clone(),
        Jobs::Inline,
        if korean { Words::KO } else { Words::EN },
        store,
        true,
    );
    (mock, Harness::new(UiView::new(app), SIZE.0, SIZE.1))
}

fn no_sandboxes() -> Mock {
    sample(|snapshot| {
        snapshot.vms.clear();
        snapshot.folders.clear();
    })
}

#[test]
fn the_first_steps_wait_until_the_service_can_list_sandboxes() {
    let (_, mut h) = first_start(Mock::new(Err(Trouble::NoCommand)), true);
    assert!(h.shows("Firecrab을 준비합니다"));
    h.message(Msg::Snapshot(Err(Trouble::ServiceOff)));
    assert!(h.shows("서비스 시작"));
    for id in ["menu", "guide-next", "tip-close"] {
        assert!(h.hitbox(Id::of(id)).is_none());
    }
    let read = || Msg::Snapshot(Mock::sample().snapshot());
    h.message(read());
    assert!(h.shows("오신 것을 환영합니다"));
    assert!(!h.shows("legacy"));
    assert!(h.hitbox(Id::of("menu")).is_none());
    assert!(h.hitbox(Id::of("tip-close")).is_none());
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.message(read());
    assert!(h.shows("legacy"));
    assert!(h.shows("Ctrl+Tab"));
    assert!(h.hitbox(Id::of("menu")).is_some());
}

#[test]
fn a_held_or_modified_enter_does_not_advance_the_guide() {
    let (_, mut h) = first_start(Mock::sample(), false);
    let enter = KeyPress::named(NamedKey::Enter);
    h.press_key(enter.clone());
    h.press_key(KeyPress {
        repeat: true,
        ..enter.clone()
    });
    assert!(h.shows("1 / 2"));
    for mods in [
        ModifiersState::CONTROL,
        ModifiersState::ALT,
        ModifiersState::SUPER,
    ] {
        h.press_key(enter.clone().with_mods(mods));
        assert!(h.shows("1 / 2"));
    }
    h.press_key(enter);
    assert!(h.shows("2 / 2"));
}

#[test]
fn the_guide_ignores_one_enter_on_return_from_a_tray_terminal() {
    let (mock, mut h) = first_start(Mock::sample(), false);
    h.tab();
    h.message(Msg::Menu(MenuChoice::Terminal("1".into())));
    assert!(mock.asked().is_empty());
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("Welcome to Firecrab"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("1 / 2"));
}

#[test]
fn moving_in_the_guide_after_a_terminal_restores_enter() {
    let (_, mut h) = first_start(no_sandboxes(), false);
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.message(Msg::Snapshot(Mock::sample().snapshot()));
    h.message(Msg::Menu(MenuChoice::Terminal("1".into())));
    h.message(Msg::Snapshot(Mock::sample().snapshot()));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("3 / 3"));
}

#[test]
fn enter_uses_the_guide_button_reached_by_tab() {
    let (_, mut h) = first_start(Mock::sample(), false);
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.tab();
    h.tab();
    assert_eq!(h.focused(), Some(Id::of("guide-back")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("Welcome to Firecrab"));
    h.shift_tab();
    assert_eq!(h.focused(), Some(Id::of("guide-language")));
    h.shift_tab();
    assert_eq!(h.focused(), Some(Id::of("guide-skip")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("legacy"));
}

#[test]
fn enter_on_a_size_selects_it_without_leaving_the_page() {
    let (_, mut h) = first_start(no_sandboxes(), false);
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.tab();
    assert_eq!(h.focused(), Some(Id::of(("guide-size", 0_usize))));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("2 / 3"));
    assert!(h.shows("2 GB"));
}

#[test]
fn a_dialog_over_the_guide_gets_the_keys() {
    use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Escape};
    let (mock, mut h) = first_start(no_sandboxes(), false);
    h.press_key(KeyPress::named(Enter));
    h.press_key(KeyPress::named(Enter));
    h.message(Msg::Snapshot(Mock::sample().snapshot()));
    let picked = || Msg::Picked {
        vm: "1".into(),
        folder: Some("/work/picked".into()),
    };
    h.message(picked());
    for key in [ArrowDown, ArrowUp, ArrowLeft, ArrowRight, Enter, Escape] {
        h.press_key(KeyPress::named(key));
        assert!(h.shows("2 / 3") && h.shows("4 GB"), "{key:?}");
        assert_eq!(h.shows("/work/picked"), key != Escape);
    }
    h.message(picked());
    h.tab();
    assert_eq!(h.focused(), Some(Id::of("confirm")));
    h.press_key(KeyPress::named(Enter));
    assert!(h.shows("2 / 3") && !h.shows("/work/picked"));
    assert_eq!(
        mock.asked(),
        [Action::Connect {
            vm: "1".into(),
            folder: "/work/picked".into(),
        }]
    );
}

#[test]
fn the_first_guide_applies_the_tip_choice_when_finished_or_skipped() {
    for end in ["guide-next", "guide-skip", "escape"] {
        for tips in [false, true] {
            let (_, mut h) = first_start(no_sandboxes(), false);
            for _ in 0..3 {
                h.press_key(KeyPress::named(NamedKey::Enter));
            }
            if !tips {
                h.click_id(Id::of("tips-at-start"));
            }
            if end == "escape" {
                h.press_key(KeyPress::named(NamedKey::Escape));
            } else {
                h.click_id(Id::of(end));
            }
            assert!(h.shows("Create your first sandbox"));
            assert_eq!(h.hitbox(Id::of("tip-close")).is_some(), tips, "{end}");
        }
    }
}

#[test]
fn the_first_sandbox_keeps_the_chosen_size_and_waits_for_confirmation() {
    use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter};
    let mut host = no_sandboxes();
    host.resources.as_mut().unwrap()["current"]["memoryMib"] = serde_json::json!(8192);
    let (mock, mut h) = first_start(host, false);
    h.resize(LEAST.0, LEAST.1);
    let next = Id::of("guide-next");
    let bottom = h.hitbox(next).unwrap().bottom();
    h.press_key(KeyPress::named(Enter));
    assert!(h.shows("1 / 3"));
    h.press_key(KeyPress::named(ArrowRight));
    assert!(h.shows("2 / 3"));
    assert!(h.shows("16 GB"));
    h.press_key(KeyPress::named(ArrowUp));
    assert!(h.shows("2 GB"));
    h.press_key(KeyPress::named(ArrowDown));
    assert!(h.shows("4 GB"));
    let large = h.hitbox(Id::of(("guide-size", 2_usize))).unwrap();
    h.click(Point::new(large.right() - 1., large.y + 10.));
    assert!(h.shows("32 GB"));
    h.click_id(next);
    h.press_key(KeyPress::named(ArrowLeft));
    assert!(h.shows("32 GB"));
    h.press_key(KeyPress::named(Enter));
    assert!(h.shows("3 / 3"));
    assert!(h.shows("You are here"));
    assert!(h.shows("In the menu"));
    assert_eq!(h.hitbox(next).unwrap().bottom(), bottom);
    // Another program took the proposed name while the guide was open.
    h.message(Msg::Snapshot(Mock::sample().snapshot()));
    h.press_key(KeyPress::named(Enter));
    assert!(h.shows("New sandbox"));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of("confirm"));
    assert_eq!(
        mock.asked(),
        [Action::Create(NewSandbox {
            name: "dev-2".into(),
            cpu: 4,
            ram_mib: 8192,
            disk_gb: 32,
            image: Some(SandboxImage::Installed("ubuntu-26.04".into())),
            network: None,
        })]
    );
}

#[test]
fn the_menu_reopens_the_steps_without_a_question_or_a_second_sandbox() {
    let (mock, mut h) = open(Mock::sample());
    let menu = Id::of("menu");
    h.click_id(menu);
    for label in [
        "모든 명령",
        "처음 안내 보기",
        "팁 보기",
        "시작할 때 팁 보기",
        "터미널에서 열기",
        "브라우저에서 열기",
    ] {
        assert!(h.shows(label));
    }
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("1 / 2"));
    h.click_id(Id::of("guide-next"));
    assert!(h.shows("2 / 2"));
    assert!(h.shows("시작하기"));
    assert!(h.hitbox(Id::of("guide-skip")).is_none());
    h.tab();
    assert_eq!(h.focused(), Some(Id::of("tips-at-start")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("2 / 2"));
    h.tab();
    assert_eq!(h.focused(), Some(Id::of("guide-next")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("legacy"));
    assert!(h.shows("Ctrl+Tab"));
    assert!(h.hitbox(Id::of("confirm")).is_none());
    assert!(mock.asked().is_empty());
    assert!(!menu_checked(&mut h));
}

fn menu_checked(h: &mut Window) -> bool {
    let menu = Id::of("menu");
    h.click_id(menu);
    let at = h.hitbox(Id::of("toggle-tips")).unwrap();
    let checked = h.scene().layers[podbag_ui::layer::POPUP]
        .icons
        .iter()
        .any(|icon| {
            icon.icon == firecrab_desktop::icons::Icon::Check.id()
                && icon.rect.intersect(&at).h > 0.
        });
    h.press_key(KeyPress::named(NamedKey::Escape));
    checked
}

#[test]
fn closing_a_tip_and_changing_the_next_start_are_independent() {
    let (_, mut h) = open(no_sandboxes());
    assert!(h.shows("첫 샌드박스"));
    assert!(h.shows("Ctrl+Tab"));
    assert!(menu_checked(&mut h));
    h.click_id(Id::of("tip-after"));
    assert!(h.shows("폴더를 연결하면"));
    h.click_id(Id::of("tip-before"));
    assert!(h.shows("Ctrl+Tab"));
    h.click_id(Id::of("tips-at-start"));
    assert!(!menu_checked(&mut h));
    assert!(h.shows("Ctrl+Tab"));
    h.click_id(Id::of("tip-close"));
    assert!(!h.shows("Ctrl+Tab"));
    choose(&mut h, Id::of("menu"), Id::of("toggle-tips"));
    assert!(menu_checked(&mut h));
    assert!(!h.shows("Ctrl+Tab"));
    choose(&mut h, Id::of("menu"), Id::of("show-tip"));
    assert!(h.shows("Ctrl+Tab"));
    h.message(Msg::Snapshot(Err(Trouble::Other("busy".into()))));
    assert!(!h.shows("Ctrl+Tab"));
    assert!(h.hitbox(Id::of("menu")).is_none());
}

#[test]
fn a_visible_tip_stays_until_the_user_turns_the_page() {
    struct Tray;
    impl TrayView for Tray {
        fn show(&mut self, _: Option<&Snapshot>, _: Words) {}
    }
    let (mock, mut h) = open(Mock::sample());
    for _ in 0..4 {
        h.click_id(Id::of("tip-after"));
    }
    assert!(h.shows("주소를 끌어서"));
    h.view_mut().app.set_tray(Box::new(Tray));
    h.repaint();
    assert!(h.shows("주소를 끌어서"));
    h.click_id(Id::of("tip-before"));
    assert!(h.shows("exit"));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.abilities.folder = false;
    h.message(Msg::Snapshot(Ok(snapshot)));
    assert!(h.shows("exit"));
    h.click_id(Id::of("tip-after"));
    assert!(h.shows("주소를 끌어서"));
}

#[test]
fn the_app_menu_stays_closed_when_the_service_comes_back() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("menu"));
    assert!(h.hitbox(Id::of("show-guide")).is_some());
    h.message(Msg::Snapshot(Err(Trouble::ServiceOff)));
    assert!(h.hitbox(Id::of("menu")).is_none());
    h.message(Msg::Snapshot(mock.snapshot()));
    assert!(h.hitbox(Id::of("menu")).is_some());
    assert!(h.hitbox(Id::of("show-guide")).is_none());
}

#[test]
fn the_tip_reserves_its_own_space_below_the_folders() {
    let (_, mut h) = open(Mock::sample());
    let bottom = |h: &Window| {
        h.scene()
            .scrollers
            .iter()
            .find(|hit| hit.id == Id::of("main"))
            .unwrap()
            .rect
            .bottom()
    };
    assert_eq!(bottom(&h), SIZE.1 - 40.);
    h.resize(LEAST.0, LEAST.1);
    let next = h.hitbox(Id::of("tip-after")).unwrap();
    assert!(next.y > bottom(&h));
    h.input(Synthetic::Scroll(
        Point::new(300., 390.),
        ScrollDelta::Pixels(0., -200.),
    ));
    assert_eq!(h.hitbox(Id::of("tip-after")), Some(next));
    h.click_id(Id::of("tip-close"));
    assert_eq!(bottom(&h), LEAST.1);
}

#[test]
fn the_app_menu_stays_below_the_scrolling_sandboxes() {
    let (_, mut h) = open(sample(|s| {
        for i in 4..30 {
            s.vms.push(vm(
                &i.to_string(),
                "a-long-name",
                "ubuntu",
                VmState::Stopped,
            ));
        }
    }));
    for client in [false, true] {
        if client {
            h.set_window_frame(WindowFrame::Client { maximized: true });
        }
        let menu = h.hitbox(Id::of("menu")).unwrap();
        assert_eq!(
            (menu.x, menu.bottom(), menu.w, menu.h),
            (10., SIZE.1 - 10., 192., 30.)
        );
        h.input(Synthetic::Scroll(
            Point::new(100., 300.),
            ScrollDelta::Pixels(0., -500.),
        ));
        assert_eq!(Some(menu), h.hitbox(Id::of("menu")));
        assert!(h.hitbox(Id::of("sidebar-find")).unwrap().bottom() < 85.);
    }
}

#[test]
fn closing_checks_whether_the_tray_can_still_bring_the_window_back() {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Tray(Rc<Cell<bool>>);
    impl TrayView for Tray {
        fn show(&mut self, _: Option<&Snapshot>, _: Words) {}
        fn visible(&self) -> bool {
            self.0.get()
        }
    }
    let visible = Rc::new(Cell::new(true));
    let (_, mut h) = open(Mock::sample());
    h.view_mut().app.set_tray(Box::new(Tray(visible.clone())));
    h.close_window();
    assert!(!h.window_visible() && !h.quit_requested());
    h.message(Msg::Menu(MenuChoice::Open));
    assert!(h.window_visible());
    visible.set(false);
    h.close_window();
    assert!(h.quit_requested());
}

#[test]
fn a_failure_to_open_another_view_is_shown_in_the_window() {
    let (_, mut h) = open(Mock::sample());
    h.message(Msg::Window(WindowEvent::Failed("failed to open".into())));
    assert!(h.shows("failed to open"));
}

#[test]
fn a_keyboard_launch_also_clears_the_focus() {
    let (mock, mut h) = open(Mock::sample());
    for key in ["terminal", "connect"] {
        for _ in 0..50 {
            h.tab();
            if h.focused() == Some(Id::of(key)) {
                break;
            }
        }
        assert_eq!(h.focused(), Some(Id::of(key)));
        h.press_key(KeyPress::named(NamedKey::Enter));
        if key == "terminal" {
            assert!(mock.asked().is_empty());
            h.click_id(Id::of(("terminal-window", "1")));
            assert_eq!(h.focused(), None);
            h.click_id(Id::of((
                "section",
                firecrab_desktop::nav::Section::Overview,
            )));
        } else {
            assert_eq!(h.focused(), None);
        }
    }
    assert_eq!(mock.asked(), [terminal("1", None)]);
}

#[test]
fn a_normal_window_with_two_connected_folders_needs_no_scrolling() {
    let (_, mut h) = open(Mock::sample());
    let row = of_folder("folder-menu", "work/hello");
    let before = h.hitbox(row);
    h.input(Synthetic::Scroll(
        Point::new(300., 390.),
        ScrollDelta::Pixels(0., -200.),
    ));
    assert_eq!(h.hitbox(row), before);
}

#[test]
fn the_focus_follows_the_size_chosen_with_the_arrow_keys() {
    let (_, mut h) = first_start(no_sandboxes(), true);
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.tab();
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::Space));
    assert!(h.shows("32 GB"));
}

#[test]
fn an_appearance_change_updates_the_paper_the_sandbox_and_an_open_menu_together() {
    use firecrab_desktop::look;
    use podbag_ui::layer;
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of("more"));
    for appearance in [Some(true), Some(false), Some(true), None] {
        h.message(Msg::Window(WindowEvent::Appearance(appearance)));
        let dark = appearance.unwrap_or(false);
        let base = &h.scene().layers[layer::BASE];
        assert_eq!(base.quads[0].color, look::window(dark).page);
        let screen = base
            .quads
            .iter()
            .find(|q| q.rect.y == 102. && q.radius == 10.)
            .unwrap();
        assert_eq!(screen.color, look::screen(dark).page);
        let popup = &h.scene().layers[layer::POPUP];
        let paper = popup.quads.iter().find(|q| q.border == 1.).unwrap();
        assert_eq!(paper.color, look::raised(dark).surface);
    }
}

#[test]
fn the_labels_of_a_sandbox_that_is_off_have_enough_contrast() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    for dark in [false, true] {
        h.set_dark(dark);
        let labels = h.scene().layers[podbag_ui::layer::BASE]
            .texts
            .iter()
            .filter(|t| t.layout.text() == "CPU")
            .collect::<Vec<_>>();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].color, podbag_ui::rgb(0x929083));
    }
}

fn find_command(h: &mut Window, text: &str) {
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.ime_enabled());
    h.press_key(KeyPress::char(text));
    h.press_key(KeyPress::named(NamedKey::Enter));
}

fn field(name: &str) -> Id {
    Id::of(("field", name))
}

fn value(h: &mut Window, name: &str, text: &str) {
    h.click_id(field(name));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::char(text));
}

fn run_command(h: &mut Window) {
    h.press_key(KeyPress::named(NamedKey::Enter).with_mods(KeyPress::shortcut('k').mods));
}

#[test]
fn closing_command_search_returns_to_the_chosen_sandbox() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("vm", "2")));
    choose(&mut h, Id::of("menu"), Id::of("all-commands"));
    assert!(h.hitbox(Id::of("command-heading")).is_some() && h.ime_enabled());
    h.click_id(Id::of(("group", "volume")));
    assert!(!h.shows("firecrab volume"));
    assert!(h.hitbox(Id::of("command-heading")).is_some());
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::shortcut('w'));
    assert!(h.shows("Debian 13"));
    assert!(h.hitbox(Id::of("commands")).is_none());
    assert!(!h.quit_requested());
    h.click_id(Id::of("new"));
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.hitbox(Id::of("commands")).is_none());
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::shortcut('w'));
    assert!(h.shows("Debian 13"));
}

#[test]
fn opening_commands_during_the_guide_keeps_the_place_in_the_guide() {
    let (_, mut h) = first_start(Mock::sample(), false);
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.shows("Find a command"));
    h.press_key(KeyPress::shortcut('w'));
    assert!(h.shows("1 / 2"));
}

#[test]
fn search_has_one_heading_for_each_group_and_enter_still_uses_the_best_match() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(735., 1080.);
    h.press_key(KeyPress::shortcut('k'));
    for label in ["Sandboxes", "Screens"] {
        assert_eq!(h.texts().iter().filter(|s| *s == label).count(), 1);
    }
    h.press_key(KeyPress::char("volume create"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(Id::of("command-options")).is_some());
}

#[test]
fn search_results_and_the_form_survive_visits_to_sandboxes() {
    let (mock, mut h) = open(Mock::sample());
    find_command(&mut h, "image inspect");
    assert!(mock.lines().is_empty());
    value(&mut h, "<REFERENCE>", "debian:13");
    run_command(&mut h);
    assert!(h.shows("single platform: no"));
    h.click_id(Id::of("command-output"));
    h.press_key(KeyPress::named(NamedKey::Home));
    assert!(h.shows("OCI IMAGE debian-13"));
    let tab = KeyPress::named(NamedKey::Tab);
    h.press_key(tab.clone().with_mods(ModifiersState::CONTROL));
    assert!(h.shows("Ubuntu 26.04"));
    h.press_key(tab.with_mods(ModifiersState::CONTROL | ModifiersState::SHIFT));
    assert!(h.shows("Fedora 42"));
    find_command(&mut h, "image inspect");
    assert!(h.shows("OCI IMAGE debian-13"));
    assert_eq!(mock.lines().len(), 1);
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("찾은 것"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(Id::of("search-all")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("Fedora 42"));
}

#[test]
fn a_missing_command_stays_out_of_reach_but_a_stopped_service_can_be_started() {
    let (_, mut h) = open(Mock::new(Err(Trouble::NoCommand)));
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.hitbox(Id::of("commands")).is_none());
    h.message(Msg::Snapshot(Err(Trouble::ServiceOff)));
    find_command(&mut h, "service start");
    h.click_id(Id::of("command-line"));
    assert!(h.shows("firecrab service start"));
    h.message(Msg::Snapshot(Err(Trouble::NoCommand)));
    assert!(h.hitbox(Id::of("commands")).is_none());
    let (_, mut h) = open(no_sandboxes());
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.shows("화면"));
    h.press_key(KeyPress::shortcut('w'));
    assert!(h.shows("첫 샌드박스"));
}

#[test]
fn a_missing_value_disables_run_and_gets_the_focus_on_the_shortcut() {
    let (mock, mut h) = open(Mock::sample());
    find_command(&mut h, "volume create");
    h.click_id(Id::of("command-options"));
    h.click_id(field("<NAME>"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::named(NamedKey::Backspace));
    assert!(h.hitbox(Id::of("run")).is_none());
    assert!(h.shows("값을 넣으세요."));
    run_command(&mut h);
    assert!(mock.lines().is_empty());
    assert_eq!(h.focused(), Some(field("<NAME>")));
    assert!(h.shows("값을 넣으세요."));
    h.press_key(KeyPress::char("archive"));
    value(&mut h, "--size", "abc");
    run_command(&mut h);
    assert_eq!(h.focused(), Some(field("--size")));
    assert!(h.shows("1~65535 사이로 입력하세요"));
    value(&mut h, "--size", "10");
    h.click_id(Id::of("command-options"));
    assert!(h.hitbox(Id::of("copy-line")).is_none());
    h.click_id(Id::of("command-line"));
    h.click_id(Id::of("copy-line"));
    assert_eq!(
        h.clipboard().read().as_deref(),
        Some("firecrab volume create --size 10 archive")
    );
    run_command(&mut h);
    assert_eq!(mock.lines().len(), 1);
}

#[test]
fn a_row_supplies_the_id_and_a_read_runs_at_once() {
    let (mock, mut h) = open(Mock::sample());
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.click_id(Id::of(("group", "volume")));
    let row = Id::of(("item", "volume", "v2"));
    let menu = row.with("more");
    h.click_id(row);
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(menu.with("volume attach")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(menu.with("volume attach")).is_none());
    choose(&mut h, menu, menu.with("volume inspect"));
    assert_eq!(mock.lines()[0].shown(), "firecrab volume inspect v2");
    assert!(h.shows("cache (8 GB)"));
    assert!(h.shows("다시 실행"));
    h.click_id(Id::of("command-back"));
    choose(&mut h, menu, menu.with("volume delete"));
    run_command(&mut h);
    assert!(h.shows("cache 볼륨을 삭제할까요?"));
    assert_eq!(h.focused(), Some(Id::of("cancel")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(mock.lines().len(), 1);
    assert!(!h.shows("cache 볼륨을 삭제할까요?"));
    run_command(&mut h);
    h.click_id(Id::of("confirm"));
    assert_eq!(mock.lines()[1].shown(), "firecrab volume delete v2");
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(!h.shows("cache"));
}

#[test]
fn editing_and_restoring_a_value_hides_and_restores_the_same_output() {
    let (mock, mut h) = open(Mock::sample());
    h.resize(800., 900.);
    find_command(&mut h, "image inspect");
    value(&mut h, "<REFERENCE>", "debian:13");
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.click_id(Id::of("run"));
    h.click_id(Id::of("copy-result"));
    let result = h.clipboard().read().unwrap();
    assert!(result.starts_with("OCI IMAGE debian-13\n"));
    assert!(result.ends_with("no\n"));
    h.click_id(Id::of("command-output"));
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::shortcut('c'));
    assert_eq!(h.clipboard().read(), Some(result));
    value(&mut h, "<REFERENCE>", "debian:12");
    assert!(!h.shows("다시 실행"));
    assert!(h.hitbox(Id::of("copy-result")).is_none());
    value(&mut h, "<REFERENCE>", "debian:13");
    assert!(h.shows("다시 실행"));
    assert_eq!(mock.lines().len(), 1);
}

#[test]
fn a_picked_folder_is_quoted_once_and_the_question_keeps_the_whole_line() {
    let (mock, mut h) = open(Mock::sample());
    find_command(&mut h, "folder add");
    h.click_id(field("[PATH]").with("choose"));
    assert!(h.shows("/work/new project"));
    run_command(&mut h);
    assert!(h.shows("firecrab folder add --yes '/work/new project'"));
    h.click_id(Id::of("confirm"));
    assert_eq!(
        mock.lines()[0].args,
        ["folder", "add", "--yes", "/work/new project"]
    );
}

#[test]
fn the_words_in_a_terminal_can_span_several_lines() {
    let (mock, mut h) = open(Mock::sample());
    find_command(&mut h, "shell");
    value(&mut h, "[NAME]", "dev");
    h.click_id(Id::of("command-options"));
    value(&mut h, "[COMMAND]", "printf");
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::char("'hello world'"));
    assert!(h.shows("터미널에서 실행"));
    run_command(&mut h);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while mock.lines().is_empty() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(
        mock.lines()[0].args,
        ["shell", "dev", "--", "printf", "hello world"]
    );
    assert_eq!(mock.outside.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(!h.shows("터미널 창을 열었습니다."));
}

#[test]
fn the_arrows_move_within_groups_and_results_even_at_the_smallest_width() {
    let (_, mut h) = open(Mock::sample());
    h.resize(500., 460.);
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    for name in ["terminal", "ssh", "folder", "network", "image", "volume"] {
        h.press_key(KeyPress::named(NamedKey::ArrowDown));
        assert_eq!(h.focused(), Some(Id::of(("group", name))));
        assert!(h.hitbox(Id::of(("group", name))).unwrap().w > 0.);
    }
    assert!(!h.shows("firecrab volume"));
    assert!(h.hitbox(Id::of("command-heading")).is_some());
    let first = h.hitbox(Id::of(("group", "sandbox"))).unwrap();
    let last = h.hitbox(Id::of(("group", "volume"))).unwrap();
    assert_eq!(first.y, last.y);
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::char("volume"));
    assert!(h.shows("찾은 것"));
    assert!(h.shows("볼륨"));
    assert!(!h.shows("volume create"));
    assert!(h.shows("화면"));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(Id::of("command-back")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(Id::of("command-back")).is_some());
}

#[test]
fn a_list_can_be_retried_and_its_commands_stay_available() {
    let mock = Mock::sample();
    let list = mock.tables.lock().unwrap().remove("network list").unwrap();
    let (mock, mut h) = open(mock);
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.click_id(Id::of(("group", "network")));
    assert!(h.shows("다시 시도"));
    assert!(h.hitbox(Id::of(("command", "network create"))).is_some());
    mock.tables
        .lock()
        .unwrap()
        .insert("network list".into(), list);
    h.click_id(Id::of("retry-list"));
    assert!(h.shows("172.31.240.0/24"));
    assert!(!h.shows("다시 시도"));
}

#[test]
fn the_last_of_two_hundred_sandboxes_is_reachable_in_the_list_and_in_a_field() {
    let (_, mut h) = open(sample(|s| {
        for i in 4..=200 {
            let id = i.to_string();
            s.vms
                .push(vm(&id, &format!("box-{i}"), "ubuntu", VmState::Stopped));
        }
    }));
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    let head = h.hitbox(Id::of("primary-command"));
    assert!(!h.shows("box-200 (ubuntu)"));
    h.input(Synthetic::Scroll(
        Point::new(540., 300.),
        ScrollDelta::Pixels(0., -200. * firecrab_desktop::look::grid::ROW),
    ));
    assert_eq!(h.hitbox(Id::of("primary-command")), head);
    let menu = Id::of(("item", "sandbox", "200")).with("more");
    assert!(h.hitbox(menu).is_some());
    find_command(&mut h, "volume attach");
    h.click_id(field("--vm"));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("box-200 (ubuntu)"));
    h.click_id(Id::of("command-line"));
    assert!(h.shows("--vm 200"));
}

#[test]
fn long_output_wraps_in_the_card_and_can_be_copied_in_full() {
    let mock = Mock::sample();
    let text = format!(
        "first\n{}\n{}last\n",
        "가나다".repeat(20_000),
        "next\n".repeat(4997)
    );
    *mock.failure.lock().unwrap() = Some(text.clone());
    let (_, mut h) = open(mock);
    h.resize(500., 460.);
    find_command(&mut h, "service status");
    assert!(h.shows("last"));
    assert!(h.shows("실패했습니다. 오류 코드 1"));
    assert!(h.texts().len() < 100);
    let run = h.hitbox(Id::of("run"));
    let output = Id::of("command-output");
    let rect = h.hitbox(output).unwrap();
    assert!(rect.h <= 300.);
    h.input(Synthetic::Scroll(
        Point::new(rect.x + 2., rect.y + 2.),
        ScrollDelta::Pixels(0., 500_000.),
    ));
    assert!(h.shows("first") && !h.shows("last"));
    assert_eq!(h.hitbox(Id::of("run")), run);
    h.click_id(output);
    h.press_key(KeyPress::shortcut('a'));
    h.press_key(KeyPress::shortcut('c'));
    assert_eq!(h.clipboard().read(), Some(text));
}

fn running_change() -> (Arc<Mock>, Window, std::sync::mpsc::Receiver<Msg>) {
    hold_change(Mock::sample())
}

fn hold_change(mock: Mock) -> (Arc<Mock>, Window, std::sync::mpsc::Receiver<Msg>) {
    mock.hold.store(true, std::sync::atomic::Ordering::Release);
    let (mock, mut h, read) = with_replies(mock, false);
    h.press_key(KeyPress::shortcut('k'));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    answer(&mut h, &read);
    h.click_id(Id::of(("group", "service")));
    h.click_id(Id::of(("command", "service start")));
    run_command(&mut h);
    h.click_id(Id::of("confirm"));
    assert!(h.shows("Running…"));
    (mock, h, read)
}

#[test]
fn closing_quitting_and_the_tray_ask_before_stopping_a_change() {
    let (_mock, mut h, _read) = running_change();
    h.close_window();
    assert!(h.shows("Keep running") && !h.quit_requested());
    assert_eq!(h.focused(), Some(Id::of("cancel")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("Running…") && !h.quit_requested());
    h.press_key(KeyPress::shortcut('q'));
    assert!(h.shows("Keep running") && !h.quit_requested());
    h.press_key(KeyPress::named(NamedKey::Escape));
    struct Tray;
    impl TrayView for Tray {
        fn show(&mut self, _: Option<&Snapshot>, _: Words) {}
    }
    h.view_mut().app.set_tray(Box::new(Tray));
    h.close_window();
    assert!(!h.window_visible());
    h.message(Msg::Menu(MenuChoice::Quit));
    assert!(h.window_visible() && h.shows("Keep running"));
    h.click_id(Id::of("confirm"));
    assert!(h.quit_requested());
}

#[test]
fn stopping_a_change_leaves_its_output_and_allows_a_new_run() {
    let (_mock, mut h, read) = running_change();
    h.click_id(Id::of("run"));
    h.message(
        read.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap(),
    );
    assert!(h.shows("Stopped.") && !h.shows("Run again"));
    assert!(h.hitbox(Id::of("run")).is_some());
    h.close_window();
    assert!(h.quit_requested());
}

#[test]
fn a_change_that_finishes_in_a_sandbox_tab_says_so_once() {
    let (mock, mut h, read) = running_change();
    h.click_id(Id::of(("vm", "2")));
    mock.hold.store(false, std::sync::atomic::Ordering::Release);
    for _ in 0..2 {
        h.message(
            read.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap(),
        );
    }
    h.message(Msg::Snapshot(mock.snapshot()));
    assert_eq!(
        h.texts()
            .iter()
            .filter(|s| s.contains("Start the service: done."))
            .count(),
        1
    );
    find_command(&mut h, "service start");
    assert!(!h.shows("Run again") && h.shows("Start the service"));
    assert_eq!(mock.lines().len(), 1);
}

#[test]
fn a_field_without_a_korean_explanation_shows_none_in_korean() {
    let (_, mut h) = open(Mock::sample());
    find_command(&mut h, "vm create");
    h.click_id(Id::of("command-options"));
    assert!(!h.shows("User-facing MicroVM name"));
    assert!(h.shows("이름:/경로 형식입니다. 한 줄에 하나씩 씁니다."));
}

#[test]
fn shrinking_the_window_keeps_the_bad_field_in_view() {
    let (_, mut h) = open(Mock::sample());
    h.resize(800., 900.);
    find_command(&mut h, "vm create");
    h.click_id(Id::of("command-options"));
    h.click_id(Id::of(("plan", "--template", "ubuntu-26.04")));
    value(&mut h, "--name", "workers");
    value(&mut h, "--ram", "abc");
    run_command(&mut h);
    let target = field("--ram");
    assert_eq!(h.focused(), Some(target));
    h.resize(500., 460.);
    let field = h.hitbox(target).unwrap();
    assert!(field.h >= 28.);
    assert!(field.bottom() + 8. <= 460.);
}

#[test]
fn the_end_of_a_run_stays_visible_as_the_first_output_arrives() {
    let mock = Mock::sample();
    *mock.failure.lock().unwrap() = Some("output\n".repeat(100));
    let (mock, mut h, read) = hold_change(mock);
    h.resize(500., 460.);
    mock.hold.store(false, std::sync::atomic::Ordering::Release);
    for _ in 0..2 {
        h.message(
            read.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap(),
        );
    }
    assert!(h.hitbox(Id::of("run")).unwrap().h >= 28.);
}

#[test]
fn the_last_line_follows_a_long_read_after_resizing() {
    let mock = Mock::sample();
    *mock.failure.lock().unwrap() = Some("answer\n".repeat(5000));
    let (_, mut h) = open(mock);
    h.resize(1100., 950.);
    find_command(&mut h, "service status");
    h.resize(500., 460.);
    assert!(h.hitbox(Id::of("run")).unwrap().h >= 28.);
}

#[test]
fn returning_from_a_host_change_reloads_the_list_for_the_new_host() {
    let (mock, mut h) = open(Mock::sample());
    find_command(&mut h, "host use");
    let name = field("<NAME>");
    if h.hitbox(name).is_some() {
        choose(&mut h, name, name.with(1_usize));
    } else {
        assert!(h.shows("office"));
    }
    run_command(&mut h);
    assert_eq!(mock.lines()[0].shown(), "firecrab host use office");
    assert!(h.shows("찾은 것"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("office.example.com"));
    assert!(h.hitbox(Id::of(("item", "sandbox", "1"))).is_some());
}

#[test]
fn a_long_result_leaves_room_for_the_back_and_run_buttons() {
    let mock = Mock::sample();
    *mock.failure.lock().unwrap() = Some(format!("{}last line\n", "a line\n".repeat(50)));
    let (_, mut h) = open(mock);
    find_command(&mut h, "image inspect");
    value(&mut h, "<REFERENCE>", "debian:13");
    run_command(&mut h);
    assert!(h.shows("last line"));
    assert!(h.hitbox(Id::of("run")).unwrap().h >= 28.);
    assert!(h.hitbox(Id::of("command-back")).unwrap().h >= 28.);
}

#[test]
fn a_double_click_on_a_row_opens_its_menu_at_the_smallest_size() {
    let (_, mut h) = open(Mock::sample());
    h.resize(500., 460.);
    choose(&mut h, Id::of("menu"), Id::of("all-commands"));
    let row = Id::of(("item", "sandbox", "1"));
    h.click_id(row);
    h.click_id(row);
    let remove = row.with("more").with("vm delete");
    assert!(h.hitbox(remove).is_some_and(|r| r.bottom() <= 460.));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(remove).is_none());
    assert!(!h.shows("firecrab vm"));
    assert!(h.hitbox(Id::of("command-heading")).is_some());
}

#[test]
fn showing_a_new_window_keeps_the_command_form_and_its_values() {
    let (_, mut h) = open(Mock::sample());
    find_command(&mut h, "image inspect");
    h.click_id(Id::of("command-line"));
    value(&mut h, "<REFERENCE>", "debian:13");
    let (send, events) = channel();
    h.view_mut()
        .app
        .remap_on_open(Arc::new(move |msg| send.send(msg).unwrap()));
    h.message(Msg::Menu(MenuChoice::Open));
    assert!(!h.window_visible());
    h.message(events.try_recv().unwrap());
    assert!(h.window_visible());
    assert!(h.shows("firecrab image inspect debian:13"));
}

#[test]
fn the_delete_question_closes_if_the_sandbox_starts_elsewhere() {
    for busy in [true, false] {
        let (mock, mut h, replies) = with_replies(Mock::sample(), false);
        h.click_id(Id::of(("vm", "2")));
        choose(&mut h, Id::of("more"), Id::of("delete"));
        assert!(h.hitbox(Id::of("confirm")).is_some());
        if busy {
            h.message(Msg::Menu(MenuChoice::Start("2".into())));
        } else {
            let mut state = mock.snapshot().unwrap();
            state.vms[1].state = VmState::Running;
            h.message(Msg::Snapshot(Ok(state)));
        }
        assert!(h.hitbox(Id::of("confirm")).is_none());
        if busy {
            answer(&mut h, &replies);
        }
        assert!(
            !mock
                .asked()
                .iter()
                .any(|action| matches!(action, Action::Delete(_)))
        );
    }
}

#[test]
fn only_four_distinct_errors_stay_and_each_can_be_closed() {
    let (_, mut h) = open(Mock::sample());
    for text in [
        "one failed",
        "two failed",
        "three failed",
        "four failed",
        "five failed",
        "four failed",
    ] {
        h.message(Msg::Window(WindowEvent::Failed(text.into())));
    }
    assert!(!h.shows("one failed"));
    assert!(h.shows("two failed"));
    h.click_id(Id::of(("close-error", 3usize)));
    assert!(!h.shows("four failed"));
    assert!(h.shows("five failed"));
}

#[test]
fn quitting_from_the_tray_asks_until_creation_ends() {
    let (_, mut h, replies) = with_replies(Mock::without_images(), false);
    h.click_id(Id::of("first"));
    answer(&mut h, &replies);
    h.click_id(Id::of("confirm"));
    h.message(Msg::Menu(MenuChoice::Quit));
    assert!(!h.quit_requested() && h.shows("The sandbox dev is still being made."));
    answer(&mut h, &replies);
    assert!(h.shows("Keep running"));
    answer(&mut h, &replies);
    assert!(!h.shows("Keep running") && !h.quit_requested());
}

#[test]
fn a_wayland_tray_open_or_question_unmaps_before_showing_the_window() {
    for choice in [MenuChoice::Open, MenuChoice::Stop("1".into())] {
        let (_, mut h) = open(old_version());
        let (send, events) = channel();
        h.view_mut()
            .app
            .remap_on_open(Arc::new(move |msg| send.send(msg).unwrap()));
        h.message(Msg::Menu(choice.clone()));
        assert!(!h.window_visible());
        h.message(events.try_recv().unwrap());
        assert!(h.window_visible());
        let id = Id::of("stop-dialog").with(1_u64);
        assert_eq!(
            h.hitbox(id.with("cancel")).is_some(),
            choice != MenuChoice::Open
        );
        assert!(h.hitbox(id.with("confirm")).is_none());
        let now = std::time::Instant::now() + std::time::Duration::from_millis(700);
        assert_eq!(
            h.view_mut().app.advance_stop(now),
            choice != MenuChoice::Open
        );
        h.repaint();
        assert_eq!(
            h.hitbox(id.with("confirm")).is_some(),
            choice != MenuChoice::Open
        );
    }
}

#[test]
fn closing_an_error_by_key_gives_focus_back_and_tab_still_reaches_the_page() {
    for key in [NamedKey::Space, NamedKey::Enter] {
        let (_, mut h) = open(Mock::sample());
        h.message(Msg::Window(WindowEvent::Failed("disk full".into())));
        let close = Id::of(("close-error", 0usize));
        let at = h.hitbox(close).unwrap();
        assert_eq!((at.w, at.h), (24., 24.));
        assert_eq!(at.right(), SIZE.0 - 24.);
        h.tab();
        let first = h.focused();
        assert!(first.is_some() && first != Some(close));
        h.shift_tab();
        assert_eq!(h.focused(), Some(close));
        h.press_key(KeyPress::named(key));
        assert!(!h.shows("disk full"));
        assert_eq!(h.focused(), first);
    }
}

#[test]
fn closing_an_error_with_the_pointer_returns_to_the_new_name() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of("new"));
    h.click_id(Id::of("new-name"));
    h.message(Msg::Window(WindowEvent::Failed("offline".into())));
    h.click_id(Id::of(("close-error", 0usize)));
    assert!(!h.shows("offline"));
    assert_eq!(h.focused(), Some(Id::of("new-name")));
}

#[test]
fn clicking_an_error_keeps_the_keyboard_on_the_same_button() {
    let (_, mut h) = open(Mock::sample());
    h.tab();
    let before = h.focused();
    assert!(before.is_some());
    h.message(Msg::Window(WindowEvent::Failed("offline".into())));
    h.click_id(Id::of(("close-error", 0usize)));
    assert_eq!(h.focused(), before);
}

#[test]
fn the_sample_mark_is_visible_on_both_widths_of_the_sidebar() {
    for (korean, label) in [(false, "Sample"), (true, "예시")] {
        for (width, height) in [SIZE, LEAST] {
            let app = Desktop::new(
                Arc::new(Mock::sample()),
                Jobs::Inline,
                if korean { Words::KO } else { Words::EN },
            );
            let h = Harness::new(UiView::new(app), width, height);
            assert!(h.shows(label));
        }
    }
}

#[test]
fn the_first_guide_changes_language_without_advancing() {
    let (_, mut h) = first_start(Mock::sample(), true);
    assert!(h.shows("예시"));
    h.click_id(Id::of("guide-language"));
    h.click_id(Id::of(("language", "en")));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("Sample"));
    assert!(h.shows("Welcome"));
    assert!(h.hitbox(Id::of("guide-language")).is_some());
    assert!(h.hitbox(Id::of("language-close")).is_none());
}

#[test]
fn the_language_dialog_stays_open_as_the_window_changes_language() {
    let (_, mut h) = open(Mock::sample());
    choose(&mut h, Id::of("menu"), Id::of("language"));
    h.click_id(Id::of(("language", "en")));
    assert!(h.shows("Language"));
    h.click_id(Id::of(("language", "ko")));
    assert!(h.shows("언어 · Language"));
}

#[test]
fn dragging_the_sidebar_keeps_the_grab_offset_and_switches_while_held() {
    let (_, mut h) = open(Mock::sample());
    let edge = |h: &Window| {
        let zone = h.hitbox(Id::of("sidebar-handle")).unwrap();
        assert_eq!(zone.w, 8.);
        zone.x + 4.
    };
    let at = |x| Point::new(x, 168.);
    assert_eq!(edge(&h), 212.);
    h.input(Synthetic::Press(at(215.)));
    for (pointer, width) in [
        (216., 212.),
        (218., 215.),
        (119., 180.),
        (118., 52.),
        (135., 52.),
        (136., 180.),
        (335., 320.),
    ] {
        h.input(Synthetic::Move(at(pointer)));
        assert_eq!(edge(&h), width);
    }
    h.input(Synthetic::Release(at(335.)));
    h.resize(760., 660.);
    assert_eq!(edge(&h), 280.);
    h.resize(759., 660.);
    assert_eq!(edge(&h), 52.);
    h.resize(1000., 660.);
    assert_eq!(edge(&h), 320.);
    h.drag(at(317.), at(100.));
    assert_eq!(edge(&h), 52.);
    h.drag(at(49.), at(227.));
    assert_eq!(edge(&h), 230.);
}

#[test]
fn the_edge_takes_keys_and_the_shortcut_restores_the_chosen_width() {
    let (_, mut h) = open(Mock::sample());
    let id = Id::of("sidebar-handle");
    for _ in 0..30 {
        h.tab();
        if h.focused() == Some(id) {
            break;
        }
    }
    assert_eq!(h.focused(), Some(id));
    for (key, x) in [
        (NamedKey::ArrowLeft, 196.),
        (NamedKey::ArrowRight, 212.),
        (NamedKey::Home, 52.),
        (NamedKey::End, 320.),
        (NamedKey::Enter, 52.),
    ] {
        h.press_key(KeyPress::named(key));
        assert_eq!(h.hitbox(id).unwrap().x + 4., x);
    }
    h.press_key(KeyPress::shortcut('b'));
    assert_eq!(h.hitbox(id).unwrap().x + 4., 320.);
}

#[test]
fn each_sandbox_remembers_its_section_even_when_another_is_off() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("section", Section::Containers)));
    assert!(h.shows("nginx:1.29"));
    assert!(h.shows("GET /"));
    h.click_id(Id::of(("vm", "2")));
    assert!(!h.shows(Words::EN.t("guest.off")));
    h.click_id(Id::of(("section", Section::Apps)));
    assert!(h.shows(Words::EN.t("guest.off")));
    h.click_id(Id::of(("vm", "1")));
    assert!(h.shows("nginx:1.29"));
    h.click_id(Id::of(("vm", "2")));
    assert!(h.shows(Words::EN.t("guest.off")));
}

#[test]
fn deleting_a_container_asks_about_its_data_and_escape_keeps_it() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("section", Section::Containers)));
    let db = Id::of(("container", "1", "mock-db", "db"));
    choose(&mut h, db.with("more"), db.with("remove"));
    assert!(h.shows(Words::EN.t("containers.also_data")));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(!h.shows(Words::EN.t("containers.also_data")));
    assert!(h.hitbox(db).is_some());
}

#[test]
fn choosing_an_image_with_enter_keeps_the_recipe_open_until_accepted() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("section", Section::Containers)));
    h.click_id(Id::of("add-container"));
    h.click_id(Id::of("container-image"));
    h.press_key(KeyPress::char("nginx"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(Id::of("container-change")).is_some());
    h.click_id(Id::of("container-change"));
    assert!(h.hitbox(Id::of(("field.name", 0usize))).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(Id::of("container-image")).is_none());
}

#[test]
fn container_memory_must_be_valid_before_run() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1060., 1160.);
    h.click_id(Id::of(("section", Section::Containers)));
    h.click_id(Id::of("add-container"));
    h.click_id(Id::of("container-image"));
    h.press_key(KeyPress::char("nginx"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.click_id(Id::of("container-change"));
    let memory = Id::of(("containers.memory", 0usize));
    h.click_id(memory);
    for value in ["-1", "512MiB", "4294967296", "0", "256"] {
        h.press_key(KeyPress::named(NamedKey::End));
        h.press_key(KeyPress::named(NamedKey::Home).with_mods(ModifiersState::SHIFT));
        h.press_key(KeyPress::char(value));
        assert!(h.texts().iter().any(|text| text == value));
        assert_eq!(h.shows(Words::EN.t("guest.invalid")), value != "256");
    }
    h.click_id(Id::of("confirm"));
    assert!(h.hitbox(memory).is_none());
}

#[test]
fn power_restart_and_shell_belong_to_the_container_row() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("section", Section::Containers)));
    for name in ["web", "db"] {
        let id = Id::of(("container", "1", format!("mock-{name}"), name));
        h.click_id(id);
        assert!(h.hitbox(Id::of(("detail", "1", name, 0usize))).is_some());
        assert!(
            h.hitbox(Id::of(("log-stop", "1", format!("mock-{name}"))))
                .is_none()
        );
        h.click_id(id.with("more"));
        for item in ["stop", "restart", "shell"] {
            assert!(h.hitbox(id.with(item)).is_some());
        }
        h.press_key(KeyPress::named(NamedKey::Escape));
    }
}

#[test]
fn a_shelf_install_names_the_program_and_expands_the_extra_packages_on_request() {
    use firecrab_desktop::nav::{Section, Shelf};
    use firecrab_desktop::session::inside::What;
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("section", Section::Apps)));
    h.click_id(Id::of(("manage", "app")));
    h.click_id(Id::of(("guest-tab", What::Apps(Shelf::Add))));
    h.click_id(Id::of(("install", "1", "inkscape")));
    assert!(h.shows("함께 설치되는 항목 2개"));
    assert!(!h.shows("adwaita-icon-theme"));
    h.click_id(Id::of("install-extra"));
    assert!(h.shows("adwaita-icon-theme"));
    h.click_id(Id::of("install-extra"));
    assert!(!h.shows("adwaita-icon-theme"));
}

#[test]
fn installed_programs_can_be_seen_from_the_sandbox_and_from_management() {
    use firecrab_desktop::nav::{Section, Shelf};
    use firecrab_desktop::session::inside::What;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("section", Section::Apps)));
    assert!(h.shows("GIMP"));
    h.click_id(Id::of(("manage", "app")));
    h.click_id(Id::of(("guest-tab", What::Apps(Shelf::Add))));
    assert!(h.hitbox(Id::of(("find-app", "1"))).is_some());
    h.click_id(Id::of(("guest-tab", What::Apps(Shelf::Installed))));
    assert!(h.shows("GIMP"));
}

#[test]
fn the_linux_search_finds_a_distribution_outside_the_seven_cards() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("new"));
    h.click_id(Id::of("linux-more"));
    h.click_id(Id::of("linux-search"));
    h.press_key(KeyPress::char("kali"));
    assert!(h.shows("Kali"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(mock.asked().is_empty());
    h.click_id(Id::of("confirm"));
    assert!(
        matches!(&mock.asked()[..],[Action::Create(new)] if matches!(new.image,Some(SandboxImage::Download("Kali Linux",_))))
    );
}

#[test]
fn a_seen_film_folds_when_the_command_is_opened_again() {
    let (_, mut h) = open(Mock::sample());
    find_command(&mut h, "volume create");
    if h.hitbox(Id::of("film-seek")).is_none() {
        assert!(h.hitbox(Id::of(("step", "guide.next"))).is_some());
        return;
    }
    h.click_id(Id::of("film-play"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    find_command(&mut h, "volume create");
    h.click_id(Id::of("film-seek"));
    h.press_key(KeyPress::named(NamedKey::End));
    h.press_key(KeyPress::named(NamedKey::Escape));
    find_command(&mut h, "volume create");
    assert!(h.hitbox(Id::of("film-seek")).is_none());
    h.click_id(Id::of("film-open"));
    assert!(h.hitbox(Id::of("film-seek")).is_some());
}

#[test]
fn an_empty_list_explains_why_the_command_cannot_run() {
    let (mock, mut h) = in_language(no_sandboxes(), false);
    find_command(&mut h, "vm stop");
    assert!(h.shows(Words::EN.t("plan.vm stop.none")));
    assert!(h.hitbox(Id::of("run")).is_none());
    run_command(&mut h);
    assert!(mock.lines().is_empty());
}

#[test]
fn reduced_motion_keeps_the_steps_available_without_starting_the_film() {
    let (_, mut h) = open(Mock::sample());
    find_command(&mut h, "vm create");
    h.message(Msg::ReducedMotion(true));
    assert!(h.hitbox(Id::of("film-play")).is_none());
    let next = Id::of(("step", "guide.next"));
    h.click_id(next);
    assert!(h.hitbox(Id::of(("step", "guide.back"))).is_some());
}

#[test]
fn the_engine_check_reports_a_successful_check_in_the_window() {
    use firecrab_desktop::nav::Tab;
    use firecrab_desktop::session::inside::What;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("manage", "container")));
    h.click_id(Id::of(("guest-tab", What::Podbag(Tab::Engine))));
    h.click_id(Id::of(("engine", "1")).with("check"));
    assert!(h.shows(Words::EN.t("guest.podbag_checked")));
}

#[test]
fn a_changed_deletion_plan_needs_a_new_decision() {
    use firecrab_desktop::{
        guest::{Place, podbag::Switch},
        nav::Section,
    };
    let mock = Mock::sample();
    let vm = Place::from(&mock.snapshot().unwrap().vms[0]);
    mock.guests
        .sample_podbag()
        .unwrap()
        .set(&vm, Switch::Changed);
    let (_, mut h) = in_language(mock, false);
    h.click_id(Id::of(("section", Section::Containers)));
    let db = Id::of(("container", "1", "mock-db", "db"));
    choose(&mut h, db.with("more"), db.with("remove"));
    let cancel = h.focused().unwrap();
    h.shift_tab();
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows(Words::EN.t("guest.podbag_changed")));
    assert_ne!(h.focused(), Some(cancel));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(db).is_some());
}

#[test]
fn a_sandbox_that_goes_away_during_a_press_does_not_open_its_neighbor() {
    let (mock, mut h) = open(Mock::sample());
    let vm = Id::of(("vm", "2"));
    let row = h.hitbox(vm).unwrap();
    let point = Point::new(row.x + row.w / 2., row.y + row.h / 2.);
    h.input(Synthetic::Press(point));
    let mut snapshot = mock.snapshot().unwrap();
    snapshot.vms.remove(1);
    h.message(Msg::Snapshot(Ok(snapshot)));
    h.input(Synthetic::Release(point));
    assert!(h.shows("dev"));
    assert!(!h.shows("Fedora 42"));
}

#[test]
fn a_timed_out_sandbox_leaves_the_other_groups_available() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    let mock = sample(|s| {
        for i in 4..=20 {
            let name = if i == 6 {
                "a".repeat(60)
            } else {
                format!("lab-{i}")
            };
            s.vms.push(vm(
                &i.to_string(),
                &name,
                "alpine",
                if i % 8 == 0 {
                    VmState::Stopped
                } else {
                    VmState::Running
                },
            ));
        }
    });
    let vm = Place::from(&mock.snapshot().unwrap().vms[2]);
    mock.guests.sample_podbag().unwrap().set(&vm, Switch::Never);
    let (_, mut h) = in_language(mock, false);
    h.resize(1000., 2000.);
    h.click_id(Id::of(("manage", "container")));
    assert!(h.shows("nginx:1.29"));
    assert!(h.shows(Words::EN.of(label::TRY_AGAIN)));
    assert!(h.shows(Words::EN.t("manage.off")));
    assert!(!h.shows(Words::EN.t("guest.off")));
    assert!(h.shows("lab-4"));
}

#[test]
fn picking_a_linux_by_name_uses_the_installed_alias_or_the_listed_download() {
    for (query, expected) in [
        ("debian", SandboxImage::Installed("debian-13".into())),
        ("fedora", SandboxImage::Download("Fedora", "fedora:latest")),
    ] {
        let (mock, mut h) = open(Mock::sample());
        h.click_id(Id::of("new"));
        h.click_id(Id::of("linux-more"));
        h.click_id(Id::of("linux-search"));
        h.press_key(KeyPress::char(query));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(mock.asked().is_empty());
        h.click_id(Id::of("confirm"));
        let [Action::Create(new)] = &mock.asked()[..] else {
            panic!()
        };
        assert_eq!(new.image, Some(expected));
    }
}

#[test]
fn a_linux_version_outside_the_list_never_creates_the_default() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("new"));
    h.click_id(Id::of("linux-more"));
    h.click_id(Id::of("linux-search"));
    h.press_key(KeyPress::char("debian:999"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(mock.asked().is_empty());
    assert!(h.hitbox(Id::of("confirm")).is_none());
    assert!(h.shows(Words::KO.t("sandbox.unavailable")));
}

#[test]
fn container_suggestions_leave_the_settings_and_submit_button_visible() {
    use firecrab_desktop::nav::Section;
    for (width, height) in [SIZE, LEAST] {
        let (_, mut h) = in_language(Mock::sample(), false);
        h.resize(width, height);
        h.click_id(Id::of(("section", Section::Containers)));
        h.click_id(Id::of("add-container"));
        let field = Id::of("container-image");
        h.click_id(field);
        h.press_key(KeyPress::char("database"));
        let result = h.hitbox(field.with("postgres:17")).unwrap();
        let change = h.hitbox(Id::of("container-change")).unwrap();
        assert!(result.bottom() < change.y);
        assert!(h.hitbox(Id::of("cancel")).unwrap().bottom() < height);
    }
}

#[test]
fn typing_a_category_previews_the_highlighted_recipe_instead_of_a_name_error() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("section", Section::Containers)));
    h.click_id(Id::of("add-container"));
    h.click_id(Id::of("container-image"));
    h.press_key(KeyPress::char("데이터"));
    assert!(!h.shows(Words::KO.t("guest.invalid")));
    assert!(h.shows("5433"));
    assert!(h.shows(Words::KO.t("containers.automatic")));
    h.press_key(KeyPress::named(NamedKey::ArrowDown));
    assert!(h.shows("3306"));
    h.click_id(Id::of("container-change"));
    assert!(h.hitbox(Id::of(("field.name", 0usize))).is_some());
    assert!(h.shows("3306"));
}

#[test]
fn sandbox_images_show_names_and_versions_and_keep_aliases_in_the_tooltip() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1000., 1100.);
    h.click_id(Id::of(("manage", "image")));
    for name in ["Ubuntu", "26.04", "Debian", "13"] {
        assert!(h.shows(name), "{name}");
    }
    assert!(!h.shows("ubuntu-26.04"));
    assert!(
        h.hitbox(Id::of(("image-row", "ubuntu-26.04")).with("more"))
            .is_some()
    );
}

#[test]
fn the_image_command_follows_the_highlight_until_a_suggestion_is_chosen() {
    let (mock, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1040.);
    find_command(&mut h, "image import");
    h.click_id(Id::of("command-line"));
    value(&mut h, "<REFERENCE>", "de");
    assert!(h.shows("debian:13"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(mock.lines().is_empty());
    assert!(h.shows("debian:13"));
}

#[test]
fn the_sandbox_summary_shows_each_unit_once_and_the_cards_use_distribution_names() {
    let (_, mut h) = in_language(Mock::sample(), false);
    find_command(&mut h, "vm create");
    assert!(h.shows("Debian 13"));
    let options = h.hitbox(Id::of("command-options")).unwrap();
    show_tip(
        &mut h,
        Point::new(options.x + 12., options.y + 10.),
        "Memory 4 GB",
    );
    assert!(h.shows("Memory 4 GB"));
    assert!(h.shows("Disk 16 GB"));
    assert!(!h.shows("Memory (MiB) 4 GB"));
}

#[test]
fn deleting_a_container_names_it_once_and_marks_what_will_go() {
    use firecrab_desktop::nav::Section;
    for (ko, title, item) in [
        (true, "db 컨테이너를 삭제할까요?", "컨테이너 db"),
        (false, "Delete the db container?", "Container db"),
    ] {
        let (_, mut h) = in_language(Mock::sample(), ko);
        h.click_id(Id::of(("section", Section::Containers)));
        let db = Id::of(("container", "1", "mock-db", "db"));
        choose(&mut h, db.with("more"), db.with("remove"));
        let words = if ko { Words::KO } else { Words::EN };
        assert!(h.shows(title));
        assert!(h.shows(item));
        assert!(!h.shows(words.t("guest.review")));
        assert!(h.shows(words.t("word.delete")));
    }
}

#[test]
fn the_first_available_volume_and_linux_are_already_in_the_command() {
    for (path, value) in [
        ("volume attach", "v2"),
        ("vm create", "--template ubuntu-26.04"),
    ] {
        let (mock, mut h) = open(Mock::sample());
        find_command(&mut h, path);
        assert!(mock.lines().is_empty());
        assert!(h.hitbox(Id::of("copy-line")).is_none());
        h.click_id(Id::of("command-line"));
        h.click_id(Id::of("copy-line"));
        assert!(h.clipboard().read().is_some_and(|s| s.contains(value)));
        assert!(h.hitbox(Id::of("run")).is_some());
    }
}

#[test]
fn a_new_sandbox_offers_small_medium_and_large() {
    for (ko, sizes) in [
        (true, ["작게", "보통", "크게"]),
        (false, ["Small", "Medium", "Large"]),
    ] {
        let (_, mut h) = in_language(Mock::sample(), ko);
        h.click_id(Id::of("new"));
        for size in sizes {
            assert!(h.shows(size));
        }
    }
}

#[test]
fn a_kernel_error_after_an_engine_check_opens_the_new_sandbox_form() {
    use firecrab_desktop::{
        guest::{Place, podbag::Switch},
        nav::Tab,
        session::inside::What,
    };
    let mock = Mock::sample();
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
    assert!(h.shows("This sandbox's kernel cannot run containers. A new sandbox can."));
    h.click_id(Id::of(("kernel-new", "1", "@engine")));
    assert!(h.hitbox(Id::of("new-name")).is_some());
}

fn show_tip(h: &mut Window, at: Point, part: &str) {
    h.input(Synthetic::Move(at));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !h.shows(part) {
        let wake = h.wake_at().expect("tooltip timer");
        assert!(std::time::Instant::now() < deadline);
        std::thread::park_timeout(
            wake.min(deadline)
                .saturating_duration_since(std::time::Instant::now()),
        );
        h.timer();
        h.repaint();
    }
}

#[test]
fn the_container_icon_and_the_row_have_different_tooltips() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    let row = Id::of(("container", "1", "mock-web", "web"));
    let icon = h.hitbox(row.with("icon")).unwrap();
    show_tip(
        &mut h,
        Point::new(icon.x + 14., icon.y + 14.),
        "Change the icon",
    );
    assert!(!h.shows("127.0.0.1:8080"));
}

#[test]
fn the_menus_open_the_icon_picker_at_the_originating_button() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(735., 900.);
    let card = Id::of(("sandbox-icon", "1"));
    h.click_id(Id::of("more"));
    assert!(h.shows("Change the icon"));
    h.click_id(card.with("change"));
    let tab = Id::of(("vm", "1"));
    let palette = h.hitbox(tab.with("icons")).unwrap();
    let anchor = h.hitbox(tab).unwrap();
    assert!(palette.y > anchor.y + anchor.h / 2.);
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert_eq!(h.focused(), Some(tab));
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    let row = Id::of(("container", "1", "mock-web", "web"));
    let button = row.with("icon");
    h.click_id(row.with("more"));
    h.click_id(button.with("change"));
    assert!(h.hitbox(button.with("icons")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert_eq!(h.focused(), Some(button));
}

#[test]
fn container_time_uses_the_largest_unit_in_the_window_language() {
    for (korean, time) in [(true, "3시간"), (false, "3 h")] {
        let (_, mut h) = in_language(Mock::sample(), korean);
        h.click_id(Id::of((
            "section",
            firecrab_desktop::nav::Section::Containers,
        )));
        assert!(!h.shows(time));
        let row = h
            .hitbox(Id::of(("container", "1", "mock-web", "web")))
            .unwrap();
        show_tip(&mut h, Point::new(row.x + 60., row.y + 26.), time);
        assert!(h.shows("127.0.0.1:8080"));
        assert!(!h.shows("3 hours"));
    }
}

#[test]
fn the_running_mark_is_centered_in_the_container_row() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    let row = h
        .hitbox(Id::of(("container", "1", "mock-web", "web")))
        .unwrap();
    assert!(h.scene().layers[0].quads.iter().any(|q| {
        let r = q.rect;
        r.x > row.x && r.w == 7. && r.h == 7. && (r.y + 3.5 - row.y - row.h / 2.).abs() < 1.
    }));
}

#[test]
fn the_container_log_has_only_one_frame() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    assert!(h.shows("GET /"));
    assert!(
        !h.scene().layers[0]
            .quads
            .iter()
            .any(|q| { q.rect.h == 116. && q.border > 0. && q.border_color != q.color })
    );
}

#[test]
fn the_chat_column_makes_room_for_the_sandbox_and_remembers_the_choice() {
    let (_, mut h) = in_language(Mock::interactive(), false);
    let chat = Id::of("chat-title");
    let edge = Id::of("sidebar-handle");
    assert!(h.hitbox(chat).is_none());
    h.press_key(KeyPress::shortcut('j'));
    assert_eq!(h.hitbox(chat).unwrap().x, 1000. - 304.);
    h.resize(936., 660.);
    assert_eq!(h.hitbox(edge).unwrap().x, 48.);
    assert_eq!(h.hitbox(chat).unwrap().x, 936. - 304.);
    assert!(h.hitbox(Id::of("chat-shade")).is_none());
    h.resize(735., 660.);
    assert!(h.hitbox(Id::of("chat-shade")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(chat).is_none());
    h.resize(1000., 660.);
    assert_eq!(h.hitbox(edge).unwrap().x, 208.);
    h.click_id(Id::of("chat-toggle"));
    h.click_id(Id::of(("vm", "2")));
    assert!(h.hitbox(chat).is_none());
    h.click_id(Id::of(("vm", "1")));
    assert!(h.hitbox(chat).is_some());
}

#[test]
fn the_three_agent_pages_are_above_management_in_both_sidebars() {
    let (_, mut h) = open(Mock::sample());
    for width in [1000., 735.] {
        h.resize(width, 660.);
        for page in ["ai.all", "ai.scope", "ai.accounts"] {
            let id = Id::of(("ai", page));
            assert!(h.hitbox(id).unwrap().y < h.hitbox(Id::of(("manage", "container"))).unwrap().y);
            h.click_id(id);
            assert!(h.shows(Words::KO.t(page)));
        }
    }
}

#[path = "window/grid.rs"]
mod grid;

#[path = "window/accounts.rs"]
mod accounts;

#[path = "window/chats.rs"]
mod chats;

#[path = "window/review.rs"]
mod review;

#[cfg(unix)]
mod program;
#[cfg(unix)]
#[path = "window/terminal.rs"]
mod terminal;

#[test]
fn searching_for_a_page_opens_the_status_and_the_existing_form() {
    for (query, key, label, line) in [
        ("service", 'r', "CPU 8개", "firecrab service restart"),
        ("버전", 'u', "새 버전 0.4.4", "--apply"),
    ] {
        let (host, mut h) = open(Mock::sample());
        h.resize(1050., 900.);
        find_command(&mut h, query);
        assert!(h.shows(label));
        h.click_id(Id::of(("panel", key)));
        h.click_id(Id::of("command-line"));
        assert!(h.shows(line), "{line}");
        assert!(host.asked().is_empty() && host.lines().is_empty());
    }
}

#[test]
fn power_races_from_the_tray_do_not_send_a_second_request() {
    for state in [VmState::Starting, VmState::Resuming, VmState::Running] {
        let (mock, mut w) = open(sample(|s| s.vms[0].state = state));
        w.message(Msg::Menu(MenuChoice::Start("1".into())));
        assert!(mock.asked().is_empty());
    }
}

#[test]
fn service_errors_show_only_the_reason_until_details_are_opened() {
    let (host, mut w) = in_language(Mock::sample(), false);
    let raw = r#"HTTP 409: {"error":{"code":"invalid_state","fields":{"state":"starting"},"requestId":"hidden"}}"#;
    *host.failure.lock().unwrap() = Some(raw.into());
    w.click_id(Id::of(("vm", "2")));
    w.click_id(Id::of("title-power"));
    assert!(w.shows("legacy · Turn on failed"));
    assert!(w.shows("Sandbox is starting"));
    assert!(!w.shows("legacy is starting"));
    assert!(!w.shows("requestId"));
    w.click_id(Id::of(("error-details", 0usize)));
    assert!(w.shows("hidden"));
    w.click_id(Id::of("copy-details"));
    assert_eq!(w.clipboard().read().as_deref(), Some(raw));
}

#[test]
fn a_notice_identifies_the_sandbox_and_leaves_when_it_is_on() {
    let (host, mut w) = open(Mock::sample());
    *host.failure.lock().unwrap() = Some("sample failure".into());
    w.click_id(Id::of(("vm", "2")));
    w.click_id(Id::of("title-power"));
    assert!(w.shows("legacy · 켜기 실패"));
    w.message(Msg::Snapshot(host.snapshot()));
    assert!(w.shows("sample failure"));
    host.state.lock().unwrap().as_mut().unwrap().vms[1].state = VmState::Running;
    w.message(Msg::Snapshot(host.snapshot()));
    assert!(!w.shows("sample failure"));
}

#[test]
fn an_error_offers_the_log_of_that_sandbox() {
    let (host, mut w) = open(sample(|s| s.vms[0].state = VmState::Error));
    w.click_id(Id::of(("vm", "1")));
    assert!(w.shows("부팅 기록 보기"));
    w.click_id(Id::of("boot-log"));
    assert!(w.shows("dev"));
    assert!(
        host.lines()
            .iter()
            .any(|l| l.path == "vm logs" && l.args.iter().any(|a| a == "1"))
    );
}

#[test]
fn a_start_shows_elapsed_time_and_the_reported_step() {
    let (_, mut h) = open(sample(|s| {
        s.vms[0]=serde_json::from_value(serde_json::json!({"id":"1","name":"dev","state":"starting","startupStep":"preparingDisk","template":"x","cpu":1,"ram":512,"diskGb":8})).unwrap();
    }));
    h.click_id(Id::of(("vm", "1")));
    assert!(h.shows("켜는 중 · "));
    assert!(h.shows("디스크 준비"));
}

#[test]
fn a_missing_engine_offers_installation() {
    let (_, mut w) = open(Mock::sample());
    w.click_id(Id::of(("vm", "3")));
    w.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    assert!(!w.shows("컨테이너 엔진이 아직 없습니다"));
    assert!(w.shows("설치"));
    assert!(
        w.hitbox(Id::of(("lack", "3", "guest.install_engine")))
            .is_some()
    );
    assert!(w.hitbox(Id::of("add-container")).is_none());
}

#[test]
fn a_name_that_fits_is_not_shortened() {
    let name = "workspace-with-a-long-but-readable-name";
    let (_, mut w) = open(sample(|s| s.vms[0].name = name.into()));
    w.resize(1130., 800.);
    w.click_id(Id::of(("vm", "1")));
    assert!(w.shows(name));
}

#[test]
fn the_title_keeps_power_in_place_on_every_tab() {
    use firecrab_desktop::nav::Section;
    let (mock, mut w) = open(Mock::sample());
    #[cfg(unix)]
    w.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals("true"));
    w.repaint();
    let power = Id::of("title-power");
    assert!(w.hitbox(power).is_some());
    assert!(w.hitbox(Id::of("stop")).is_none());
    let mut title_y = None;
    for tab in [
        #[cfg(unix)]
        Section::Terminal,
        Section::Containers,
        Section::Images,
        Section::Apps,
    ] {
        w.click_id(Id::of(("section", tab)));
        let y = w.hitbox(power).unwrap().y;
        assert_eq!(*title_y.get_or_insert(y), y);
        assert!(w.hitbox(Id::of("stop")).is_none());
    }
    w.click_id(power);
    assert_eq!(mock.asked(), [Action::Stop("1".into())]);
}

#[test]
fn more_pages_start_folded_and_keep_the_selected_page_when_folded() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1100., 1100.);
    let item = |key| Id::of(("manage", key));
    let more = Id::of("manage-more");
    assert!(h.hitbox(item("container")).is_some() && h.hitbox(item("app")).is_some());
    assert!(h.hitbox(item("network")).is_none());
    assert!(h.hitbox(item("image")).is_some());
    h.click_id(more);
    h.click_id(item("network"));
    assert!(h.hitbox(item("image")).is_some());
    h.click_id(more);
    assert!(h.hitbox(item("network")).is_some());
    assert!(h.hitbox(item("volume")).is_none());
    h.click_id(item("container"));
    assert!(h.hitbox(item("network")).is_none());
}

#[test]
fn a_seen_service_guide_reopens_from_the_title_above_the_service_controls() {
    let mut settings = Settings {
        guided: true,
        ..Settings::default()
    };
    settings.seen_films.insert("scene.service".into());
    let app = Desktop::with_store(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Words::EN,
        Store::memory(settings),
        true,
    );
    let mut h = Harness::new(UiView::new(app), 1100., 1150.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "service")));
    let open = Id::of(("film-open", "service"));
    if cfg!(target_os = "linux") {
        assert!(h.hitbox(open).is_none());
        assert!(h.hitbox(Id::of(("panel", 'r'))).is_some());
        assert!(h.hitbox(Id::of(("panel", 's'))).is_some());
        return;
    }
    assert!(h.hitbox(open).unwrap().y < h.hitbox(Id::of(("panel", 'r'))).unwrap().y);
    h.click_id(open);
    h.click_id(Id::of(("manage", "app")));
    h.click_id(Id::of(("manage", "service")));
    assert!(h.hitbox(open).is_none());
}

#[test]
fn empty_search_lists_destinations_and_returns_to_the_same_page() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1110., 1200.);
    h.click_id(Id::of(("manage", "app")));
    h.press_key(KeyPress::shortcut('k'));
    let all = Id::of("search-all");
    assert!(h.hitbox(all).is_some());
    assert!(h.hitbox(Id::of(("group", "sandbox"))).is_none());
    assert!(h.shows("legacy") && h.shows("화면"));
    h.click_id(all);
    assert!(h.hitbox(Id::of(("group", "sandbox"))).is_some());
    h.press_key(KeyPress::shortcut('w'));
    assert!(h.hitbox(Id::of("filter")).is_some());
}

#[test]
fn pinned_programs_keep_their_check_mark_in_the_menu() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1190., 1100.);
    h.click_id(Id::of(("manage", "app")));
    let key = Id::of(("program", "1", "gimp"));
    assert!(h.hitbox(key.with(("switch", true))).is_none());
    assert!(!h.shows("In this computer’s launcher"));
    h.click_id(key);
    assert!(h.hitbox(key.with(("launcher", true))).is_some());
}

#[test]
fn copying_an_address_confirms_which_address_was_copied() {
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Containers,
    )));
    let db = Id::of(("container", "1", "mock-db", "db"));
    h.click_id(db);
    h.click_id(db.with(("sandbox.copy_address", "127.0.0.1:5432")));
    let address = h.clipboard().read().unwrap();
    assert_eq!(address, "127.0.0.1:5432");
    assert!(h.shows("복사했습니다 · 127.0.0.1:5432"));
}

#[test]
fn both_container_pages_offer_tabs_and_return_to_the_selected_details() {
    use firecrab_desktop::nav::Section;
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1200., 1300.);
    let section = |s| Id::of(("section", s));
    let db = Id::of(("container", "1", "mock-db", "db"));
    let info = Id::of(("detail", "1", "db", 1usize));
    let menu = db.with("more");
    h.click_id(section(Section::Containers));
    h.click_id(db);
    assert!(h.hitbox(info).is_some());
    h.click_id(info);
    assert!(h.shows("mock-db"));
    h.click_id(section(Section::Images));
    h.click_id(section(Section::Containers));
    assert!(h.shows("mock-db") && h.hitbox(menu).is_some());
    h.click_id(Id::of(("manage", "container")));
    h.click_id(db);
    assert!(h.hitbox(info).is_some() && h.hitbox(menu).is_some());
}

#[test]
fn a_different_host_keeps_the_sandbox_container_detail_tab() {
    use firecrab_desktop::nav::Section;
    let (mock, mut h) = in_language(Mock::sample(), false);
    h.resize(1200., 1300.);
    let section = |s| Id::of(("section", s));
    h.click_id(section(Section::Containers));
    h.click_id(Id::of(("container", "1", "mock-db", "db")));
    h.click_id(Id::of(("detail", "1", "db", 1usize)));
    assert!(h.shows("mock-db"));
    h.click_id(section(Section::Images));
    let mut other = mock.snapshot().unwrap();
    other.vms.retain(|v| v.id != "1");
    h.message(Msg::Snapshot(Ok(other)));
    h.click_id(section(Section::Containers));
    h.message(Msg::Snapshot(mock.snapshot()));
    h.click_id(Id::of(("vm", "1")));
    h.click_id(section(Section::Containers));
    assert!(h.shows("mock-db"));
}

#[test]
fn an_update_shows_the_app_and_both_versions() {
    use firecrab_desktop::{nav::Shelf, session::inside::What};
    let (_, mut h) = open(Mock::sample());
    h.click_id(Id::of(("manage", "app")));
    h.click_id(Id::of(("guest-tab", What::Apps(Shelf::Updates))));
    assert!(h.shows("LibreOffice Writer") && h.shows("26.2.1 → 26.2.3"));
}

#[test]
fn the_delete_question_names_the_selected_volume_without_its_id() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1000., 900.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "volume")));
    let menu = Id::of(("item", "volume", "v2")).with("more");
    choose(&mut h, menu, menu.with("volume delete"));
    assert!(h.shows("볼륨 삭제"));
    run_command(&mut h);
    assert!(h.shows("cache 볼륨을 삭제할까요?"));
    assert!(h.shows("삭제"));
    assert_eq!(h.focused(), Some(Id::of("cancel")));
}

#[test]
fn a_successful_deletion_returns_to_the_updated_volume_list_with_a_notice() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1000., 900.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "volume")));
    let menu = Id::of(("item", "volume", "v2")).with("more");
    choose(&mut h, menu, menu.with("volume delete"));
    run_command(&mut h);
    h.click_id(Id::of("confirm"));
    assert!(h.shows("볼륨 삭제: 끝났습니다."));
    assert!(h.hitbox(Id::of("command-back")).is_none());
    assert!(h.hitbox(menu).is_none() && !h.shows("다시 실행"));
}

#[test]
fn the_command_line_is_folded_until_asked_for_and_the_choice_sticks() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1050., 1260.);
    find_command(&mut h, "service start");
    let toggle = Id::of("command-line");
    assert!(!h.shows("firecrab service start"));
    assert!(h.shows("명령줄 보기"));
    h.click_id(toggle);
    assert!(h.shows("firecrab service start"));
    find_command(&mut h, "service restart");
    assert!(h.shows("firecrab service restart"));
    h.click_id(toggle);
    assert!(!h.shows("firecrab service restart"));
}

#[test]
fn a_single_confirmation_stops_then_deletes_and_a_failed_stop_keeps_the_sandbox() {
    for fail in [false, true] {
        let (mock, mut h) = open(Mock::sample());
        let more = Id::of("more");
        let delete = Id::of("delete");
        h.click_id(more);
        assert!(h.shows("끄고 삭제…"));
        h.click_id(delete);
        assert!(h.shows("dev 샌드박스를 끄고 삭제할까요?"));
        assert!(h.shows("끄고 삭제"));
        h.click_id(Id::of("cancel"));
        assert!(mock.asked().is_empty());
        if fail {
            *mock.failure.lock().unwrap() = Some("Stop failed".into());
        }
        choose(&mut h, more, delete);
        h.click_id(Id::of("confirm"));
        let mut actions = vec![Action::Stop("1".into())];
        if !fail {
            actions.push(Action::Delete("1".into()));
        }
        assert_eq!(mock.asked(), actions);
        assert_eq!(
            mock.snapshot().unwrap().vms.iter().any(|v| v.id == "1"),
            fail
        );
    }
}

#[test]
fn a_failed_file_save_on_an_older_service_aborts_before_stopping() {
    let mut mock = old_version();
    mock.save_result = Some(Err(firecrab_desktop::guest::Lack::NoAnswer(
        "no response".into(),
    )));
    let (mock, mut h) = open(mock);
    choose(&mut h, Id::of("more"), Id::of("delete"));
    h.click_id(Id::of("confirm"));
    assert_eq!(mock.saves.lock().unwrap().len(), 1);
    assert!(mock.asked().is_empty());
}

#[test]
fn the_prompt_opens_a_terminal_and_an_untested_image_explains_the_label() {
    let (mock, mut h) = open(Mock::sample());
    h.click_id(Id::of("shell-prompt"));
    assert!(mock.asked().is_empty());
    assert!(h.shows(Words::KO.t("term.unavailable")));
    h.click_id(Id::of(("terminal-window", "1")));
    assert_eq!(mock.asked(), [terminal("1", None)]);
    let (_, mut h) = open(Mock::without_images());
    h.resize(1090., 1140.);
    h.click_id(Id::of("first"));
    assert!(h.shows("시험 안 됨"));
    h.click_id(Id::of(("linux", "almalinux:9")));
    assert!(h.shows("이 리눅스가 샌드박스에서 시작되는지 아직 시험하지 않았습니다."));
}

#[test]
fn service_details_stay_out_of_folder_and_startup_notices() {
    let raw = r#"HTTP 500: {"error":{"message":"Disk unavailable","requestId":"trace-example"}}"#;
    let (_, mut h) = in_language(
        sample(|s| {
            s.vms[0].state = VmState::Error;
            s.vms[0].startup_error = Some(raw.into());
            s.folder_error = Some(raw.into());
        }),
        false,
    );
    h.click_id(Id::of(("vm", "1")));
    assert!(!h.shows("trace-example"));
    assert!(h.shows("Disk unavailable"));
    h.input(Synthetic::Scroll(
        Point::new(SIZE.0 - 100., SIZE.1 - 64.),
        ScrollDelta::Pixels(0., -240.),
    ));
    h.repaint();
    h.click_id(Id::of("show-details"));
    assert!(h.shows("trace-example"));
}

#[test]
fn service_details_and_recovery_are_available_after_a_failed_first_read() {
    let (_, mut h) = in_language(
        Mock::new(Err(Trouble::Other("unreachable: offline".into()))),
        false,
    );
    assert!(h.shows(Words::EN.t("service.start")));
    h.click_id(Id::of("show-details"));
    assert!(h.shows("unreachable: offline"));
}

#[test]
fn closing_a_nested_search_restores_the_original_command_and_its_inputs() {
    let (_, mut h) = open(Mock::sample());
    h.resize(1100., 1250.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "volume")));
    let menu = Id::of(("item", "volume", "v2")).with("more");
    choose(&mut h, menu, menu.with("volume delete"));
    assert!(h.shows("cache (8 GB)"));
    find_command(&mut h, "service status");
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.click_id(Id::of("close-search"));
    assert!(h.shows("볼륨 삭제") && h.shows("cache (8 GB)"));
    h.click_id(Id::of("command-back"));
    assert!(h.hitbox(menu).is_some());
}

#[test]
fn boot_detail_can_be_read_even_without_the_boot_log_command() {
    let (_, mut h) = in_language(
        sample(|s| {
            s.vms[0].state = VmState::Error;
            s.vms[0].startup_error = Some("failed stage\nsecond line".into());
        }),
        false,
    );
    h.click_id(Id::of(("vm", "1")));
    assert!(h.shows("failed stage"));
    assert!(!h.shows("second line"));
    let details = Id::of(("startup-details", "1"));
    assert!(h.hitbox(details).is_some());
    h.click_id(details);
    assert!(h.shows("second line"));
}

#[test]
fn notice_buttons_keep_their_identity_after_an_earlier_notice_resolves() {
    let (host, mut h) = open(Mock::sample());
    h.message(Msg::Done {
        key: "1".into(),
        action: Action::Stop("1".into()),
        result: Err("first".into()),
    });
    h.message(Msg::Window(WindowEvent::Failed(
        "unreachable: offline".into(),
    )));
    let repair = Id::of(("error-repair", 1usize));
    let details = Id::of(("error-details", 1usize));
    assert!(h.hitbox(repair).is_some() && h.hitbox(details).is_some());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
    h.message(Msg::Snapshot(host.snapshot()));
    assert!(!h.shows("first"));
    assert!(h.hitbox(repair).is_some() && h.hitbox(details).is_some());
}

#[test]
fn when_the_terminal_is_unavailable_the_tab_waits_for_an_explicit_click() {
    use firecrab_desktop::nav::Section;
    for from in ["tab", "tray", "button", "sign-in"] {
        let (mock, mut h) = open(Mock::sample());
        match from {
            "tab" => h.click_id(Id::of(("section", Section::Terminal))),
            "tray" => h.message(Msg::Menu(MenuChoice::Terminal("1".into()))),
            "sign-in" => {
                assert!(
                    h.view_mut()
                        .app
                        .sign_in("1", firecrab_desktop::ai::Provider::Claude)
                );
                h.repaint();
            }
            _ => h.click_id(Id::of("terminal")),
        }
        assert!(mock.asked().is_empty());
        assert!(h.shows(Words::KO.t("term.unavailable")));
        assert!(h.shows(Words::KO.t("term.window")));
        if from != "sign-in" {
            h.click_id(Id::of(("terminal-window", "1")));
            assert_eq!(mock.asked(), [terminal("1", None)]);
        }
    }
}
#[path = "window/edit.rs"]
mod edit;

#[test]
fn the_old_service_offers_an_update_with_external_terminal_in_more() {
    let host = Mock::sample();
    host.state
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .abilities
        .orderly_stop = false;
    let (mock, mut h) = in_language(host, false);
    h.click_id(Id::of((
        "section",
        firecrab_desktop::nav::Section::Terminal,
    )));
    assert!(h.shows(Words::EN.t("term.update")));
    assert!(!h.shows(Words::EN.t("term.unavailable")) && !h.shows(Words::EN.t("term.window")));
    assert!(h.hitbox(Id::of(("terminal-update", "1"))).is_some());
    assert!(mock.asked().is_empty());
    choose(
        &mut h,
        Id::of(("terminal-more", "1")),
        Id::of(("terminal-window", "1")),
    );
    assert_eq!(mock.asked(), [terminal("1", None)]);
}

#[test]
fn a_sidebar_label_only_needs_a_tooltip_when_hidden_or_cut() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1350.);
    let id = Id::of(("manage", "ssh"));
    let hover = |h: &mut Window| {
        let r = h.hitbox(id).unwrap();
        h.input(Synthetic::Move(Point::new(r.x + 15., r.y + r.h * 0.5)));
        std::thread::sleep(podbag_ui::ui::TOOLTIP_DELAY + std::time::Duration::from_millis(25));
        h.timer();
        h.repaint();
    };
    let count = |h: &Window| {
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.texts)
            .filter(|t| t.layout.text().contains("SSH keys"))
            .count()
    };
    assert_eq!(count(&h), 1);
    hover(&mut h);
    assert_eq!(count(&h), 1);
    h.input(Synthetic::Move(Point::new(0., 0.)));
    h.resize(735., 1350.);
    assert_eq!(count(&h), 0);
    hover(&mut h);
    assert_eq!(count(&h), 1);

    let long = "a-sandbox-too-long-for-the-sidebar";
    let mock = sample(|s| s.vms[1].name = long.into());
    let app = Desktop::new(Arc::new(mock), Jobs::Inline, Words::EN);
    let mut h = Harness::with_fonts(UiView::new(app), 1000., 780., podbag_ui::load_fonts());
    let row = h.hitbox(Id::of(("vm", "2"))).unwrap();
    let tip = |h: &Window| {
        h.scene().layers[podbag_ui::layer::TOP]
            .texts
            .iter()
            .any(|text| text.layout.text().contains(long))
    };
    assert!(!tip(&h));
    h.input(Synthetic::Move(Point::new(
        row.x + 15.,
        row.y + row.h * 0.5,
    )));
    std::thread::sleep(podbag_ui::ui::TOOLTIP_DELAY + std::time::Duration::from_millis(25));
    h.timer();
    h.repaint();
    assert!(tip(&h));
}

#[test]
fn a_process_refresh_replaces_old_lines_on_timeout_and_retry() {
    use firecrab_desktop::guest::{Place, podbag::Switch};
    use firecrab_desktop::nav::Section;
    let (mock, mut h) = in_language(Mock::sample(), false);
    let vm = Place::from(&mock.snapshot().unwrap().vms[0]);
    let engine = mock.guests.sample_podbag().unwrap();
    h.resize(1000., 1000.);
    h.click_id(Id::of(("section", Section::Containers)));
    h.click_id(Id::of(("container", "1", "mock-web", "web")));
    let processes = Id::of(("detail", "1", "web", 2usize));
    h.click_id(processes);
    assert!(h.shows("UID PID"));
    engine.set(&vm, Switch::Never);
    h.click_id(processes);
    assert!(!h.shows("UID PID"));
    assert!(h.shows(Words::EN.t("guest.ssh_timeout")));
    engine.set(&vm, Switch::NoProcesses);
    h.click_id(processes);
    assert!(h.shows(Words::EN.t("containers.empty_processes")));
    engine.set(&vm, Switch::Normal);
    h.click_id(processes);
    assert!(h.shows("UID PID"));
    assert!(!h.shows(Words::EN.t("guest.ssh_timeout")));
}
