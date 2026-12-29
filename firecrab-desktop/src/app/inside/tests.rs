use super::*;
use crate::guest::podbag;
use crate::mock::Mock;
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;
use podbag_ui::{KeyPress, ScrollDelta, Synthetic};

fn window() -> Harness<UiView<Desktop>> {
    let mut h = Harness::new(
        UiView::new(Desktop::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Words::EN,
        )),
        1000.,
        660.,
    );
    h.click_id(Id::of(("section", Section::Containers)));
    h
}

#[test]
fn a_plan_that_arrives_while_typing_focuses_cancel() {
    let mut h = window();
    h.click_id(Id::of("sidebar-find"));
    h.press_key(KeyPress::char("list"));
    let pages = &mut h.view_mut().app.session.inside;
    let key = pages
        .plan(
            "1",
            podbag::Act::Remove {
                name: "db".into(),
                data: false,
            },
        )
        .unwrap();
    h.repaint();
    let id = Id::of(("review", &key));
    assert_eq!(h.focused(), Some(id.with("cancel")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.view().app.session.inside.question(&key).is_none());
    h.click_id(Id::of(("vm", "1")));
    assert!(
        h.hitbox(Id::of(("container", "1", "mock-db", "db")))
            .is_some()
    );
}

#[test]
fn ten_more_log_lines_leave_the_reader_and_selection_on_the_same_text() {
    struct Reader(State);
    impl UiApp for Reader {
        type Message = ();
        fn ui(&mut self, ui: &mut Ui) {
            self.0.paint_log(ui, Id::of("tail"), ui.bounds(), "");
        }
        fn message(&mut self, _: (), _: &mut Cx) {}
        fn theme(&self, _: bool) -> Theme {
            look::window(false)
        }
    }
    let mut h = Harness::new(UiView::new(Reader(State::default())), 480., 200.);
    let first = Id::of("tail");
    let lines: VecDeque<_> = (0..2000).map(|i| format!("line-{i:04} is here")).collect();
    h.view_mut().app.0.append_log(first, 0, &lines, None);
    h.repaint();
    let r = h.hitbox(first).unwrap();
    h.input(Synthetic::Scroll(
        Point::new(r.x + 34., r.y + 32.),
        ScrollDelta::Pixels(0., 1150.),
    ));
    let point = Point::new(r.x + 12., r.y + 43.);
    h.drag(point, Point::new(point.x + 64., point.y + 42.));
    h.press_key(KeyPress::shortcut('c'));
    let copied = h.clipboard().read();
    let visible = |h: &Harness<UiView<Reader>>| {
        h.texts()
            .into_iter()
            .filter(|s| s.starts_with("line-"))
            .collect::<Vec<_>>()
    };
    let before = visible(&h);
    assert!(!before.is_empty());
    assert!(copied.as_ref().is_some_and(|s| !s.is_empty()));
    let next = (10..2010).map(|i| format!("line-{i:04} is here")).collect();
    h.view_mut().app.0.append_log(first, 10, &next, None);
    h.repaint();
    assert_eq!(before, visible(&h));
    h.clipboard().write(String::new());
    h.press_key(KeyPress::shortcut('c'));
    assert_eq!(copied, h.clipboard().read());
}

fn create(app: &mut Desktop) {
    let pages = &mut app.session.inside;
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    assert!(draft.choose(0));
    pages.act("1", draft.finish().unwrap());
}

#[test]
fn the_same_name_has_one_card_and_deleting_the_container_closes_it() {
    let mut h = window();
    create(&mut h.view_mut().app);
    h.repaint();
    assert_eq!(h.view().app.guest.secrets.len(), 1);
    let mut second = window();
    create(&mut second.view_mut().app);
    let (vm, name, value) = second
        .view_mut()
        .app
        .session
        .inside
        .news()
        .into_iter()
        .find_map(|n| {
            if let News::Secret {
                vm,
                container,
                value,
                ..
            } = n
            {
                Some((vm, container, value))
            } else {
                None
            }
        })
        .unwrap();
    h.view_mut().app.guest.remember(vm, name.clone(), value);
    assert_eq!(h.view().app.guest.secrets.len(), 1);
    let key = h
        .view_mut()
        .app
        .session
        .inside
        .plan("1", podbag::Act::Remove { name, data: false })
        .unwrap();
    h.repaint();
    h.click_id(Id::of(("review", &key)).with("apply"));
    h.repaint();
    assert!(h.view().app.guest.secrets.is_empty());
}

#[test]
fn an_empty_shelf_from_the_sandbox_overrides_the_builtin_list() {
    let shelf = crate::guest::apps::shelf().unwrap();
    let family = *shelf[0].packages.keys().next().unwrap();
    let visible =
        |items: &[apps::Choice]| super::super::apps::choices(items, &[], family, Words::EN, &[]);
    assert!(visible(&[]).is_empty());
    assert_eq!(visible(&shelf[..1]).len(), 1);
    assert!(visible(&shelf).len() > 1);
}

#[test]
fn an_updated_plan_does_not_keep_focus_on_the_previous_choice() {
    let mut h = window();
    let key = h
        .view_mut()
        .app
        .session
        .inside
        .plan(
            "1",
            podbag::Act::Remove {
                name: "db".into(),
                data: false,
            },
        )
        .unwrap();
    h.repaint();
    h.click_id(Id::of(("review", &key)).with("data"));
    let Some(Dialog::Review(review)) = h.view().app.dialog.as_ref() else {
        panic!();
    };
    assert!(review.key != key);
    assert_eq!(
        h.focused(),
        Some(Id::of(("review", &review.key)).with("cancel"))
    );
}

#[test]
fn a_second_install_question_keeps_the_added_window_row() {
    use crate::nav::Shelf;
    let mut h = window();
    h.view_mut().app.nav.apps(Shelf::Add);
    h.repaint();
    for choice in ["inkscape", "calc"] {
        let pages = &mut h.view_mut().app.session.inside;
        let act = pages
            .shelf("1")
            .known()
            .unwrap()
            .iter()
            .find(|c| c.key == choice)
            .unwrap()
            .install("en");
        let key = pages.plan("1", act).unwrap();
        h.repaint();
        let id = Id::of(("review", &key));
        h.click_id(id.with(if choice == "inkscape" {
            "apply"
        } else {
            "cancel"
        }));
        h.repaint();
        assert_eq!(h.view().app.session.inside.added("1"), ["inkscape"]);
    }
    h.view_mut().app.nav.apps(Shelf::Installed);
    h.repaint();
    assert!(h.view().app.session.inside.added("1").is_empty());
}

#[test]
fn a_shelf_search_uses_the_card_key_for_the_meter_and_the_package_for_open() {
    use crate::nav::Shelf;
    let mut h = window();
    h.view_mut().app.nav.apps(Shelf::Add);
    h.repaint();
    let app = &mut h.view_mut().app;
    let pages = &mut app.session.inside;
    let hits = pages.shelf_hits("1", "spreadsheet");
    let package = hits[0].package.name.clone();
    let card = hits[0].shelf.as_ref().unwrap().0.clone();
    assert_ne!(card, package);
    app.guest.results.insert("1".into(), hits);
    let install = Id::of(("find-app", "1")).with(&package);
    h.repaint();
    assert!(h.hitbox(install).is_some());
    let pages = &mut h.view_mut().app.session.inside;
    let key = pages
        .plan(
            "1",
            apps::Act::Shelf {
                key: card.clone(),
                language: "en".into(),
            },
        )
        .unwrap();
    let replies = pages.hold_replies();
    assert!(pages.go(&key));
    h.repaint();
    assert!(
        h.view()
            .app
            .session
            .inside
            .installing("1", Some(&key.name))
            .is_some()
    );
    assert!(h.hitbox(install).is_none());
    let app = &mut h.view_mut().app;
    while !app
        .session
        .inside
        .apps("1")
        .known()
        .is_some_and(|rows| rows.iter().any(|r| r.package.as_ref() == Some(&package)))
    {
        let _ = app.session.apply(
            replies
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
        );
    }
    h.repaint();
    assert!(
        h.hitbox(Id::of(("open-added", "1", card.as_str())))
            .is_some()
    );
}

const SENTENCE: &str = "The task did not finish.";

fn printed() -> apps::Problem {
    apps::Problem::Program(
        (1..=20)
            .map(|n| format!("Gtk-WARNING {n}: theme"))
            .collect(),
    )
}

fn said(h: &Harness<UiView<Desktop>>, text: &str) -> usize {
    h.texts().iter().filter(|t| t.contains(text)).count()
}

fn sandbox_apps(mock: Mock) -> Harness<UiView<Desktop>> {
    let desktop = Desktop::new(Arc::new(mock), Jobs::Inline, Words::EN);
    let mut h = Harness::new(UiView::new(desktop), 1000., 660.);
    h.click_id(Id::of(("section", Section::Apps)));
    h
}

#[test]
fn a_long_failure_is_one_sentence_in_its_row_with_the_lines_on_request() {
    let mut h = sandbox_apps(Mock::sample());
    let app = "org.gnome.Calculator";
    let key = h
        .view_mut()
        .app
        .session
        .inside
        .fail_launch("1", app, printed());
    h.repaint();
    h.repaint();
    assert_eq!(said(&h, SENTENCE), 0);
    assert_eq!(said(&h, "Gtk-WARNING"), 0);
    h.click_id(Id::of(("program", "1", app)).with("problem"));
    assert_eq!(said(&h, SENTENCE), 1);
    h.click_id(Id::of(("details", &key)));
    assert_eq!(said(&h, "Gtk-WARNING 20: theme"), 1);
    assert_eq!(said(&h, "What the program reported"), 1);
    assert_eq!(said(&h, SENTENCE), 1);
    h.click_id(Id::of(("details", &key)).with("copy"));
    assert!(
        h.clipboard()
            .read()
            .is_some_and(|text| text.lines().count() == 20)
    );
}

#[test]
fn a_failure_elsewhere_gives_one_short_notice_that_leaves_with_its_row() {
    let mut h = window();
    let app = "org.gnome.Calculator";
    for close in [true, false] {
        let pages = &mut h.view_mut().app.session.inside;
        let key = pages.fail_launch("1", app, printed());
        h.repaint();
        assert_eq!(said(&h, SENTENCE), 1);
        assert_eq!(said(&h, "Gtk-WARNING"), 0);
        let pages = &mut h.view_mut().app.session.inside;
        if close {
            pages.dismiss(&key);
        } else {
            pages.act("1", apps::Act::Launch(app.into()));
        }
        h.repaint();
        assert_eq!(said(&h, SENTENCE), 0);
    }
}

#[test]
fn a_long_notice_ends_on_its_third_line() {
    let desktop = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let mut h = Harness::with_fonts(UiView::new(desktop), 1000., 660., podbag_ui::load_fonts());
    let long = "A sentence that goes on. ".repeat(40);
    h.view_mut().app.messages.push(long.clone(), true);
    h.repaint();
    let shown = h
        .texts()
        .into_iter()
        .find(|t| t.starts_with("A sentence"))
        .unwrap();
    assert!(shown.ends_with('…') && shown.len() < long.len() / 2);
}

#[test]
fn the_sandbox_tab_offers_no_install_and_sends_an_empty_one_to_add() {
    let mut h = sandbox_apps(Mock::sample());
    h.repaint();
    assert!(said(&h, "Calculator") > 0);
    assert_eq!(said(&h, Words::EN.t("guest.install")), 0);
    assert!(matches!(
        h.view().app.session.inside.shelf("1"),
        View::Reading
    ));
    let empty = Mock::sample();
    if let Ok(snapshot) = &mut *empty.state.lock().unwrap() {
        snapshot.vms[0].name = "empty".into();
    }
    let mut h = sandbox_apps(empty);
    h.repaint();
    assert_eq!(said(&h, Words::EN.t("apps.empty")), 1);
    h.click_id(Id::of(("add-apps", "1")));
    let app = &h.view().app;
    assert_eq!(app.nav.page(), &Page::Apps(Shelf::Add));
    assert_eq!(app.nav.filter(), Some("1"));
}

#[test]
fn the_engine_has_its_own_panel_and_every_container_uses_the_same_columns() {
    let mut h = window();
    for width in [1000., 735., 500.] {
        h.resize(width, 720.);
        let icons = &h.scene().layers[0].icons;
        assert!(icons.iter().any(|i| i.icon == Icon::Bag.id()));
        let panel = icons
            .iter()
            .find(|i| i.icon == Icon::Podbag.id() && i.rect.w == 28.)
            .unwrap();
        assert_eq!(panel.color, rgb(0x8b65bf));
        assert!(icons.iter().any(|i| i.icon == Icon::PodbagInk.id()
            && i.rect == panel.rect
            && i.color == rgb(0xffffff)));
        let add = h.hitbox(Id::of("add-container")).unwrap();
        assert_eq!(add.w, 28.);
        assert!(add.y > panel.rect.bottom());
        for (i, (name, action, addr)) in [
            ("web", "word.open", "127.0.0.1:8080"),
            ("db", "sandbox.copy_address", "127.0.0.1:5432"),
            ("cache", "power.on", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let id = Id::of(("container", "1", format!("mock-{name}"), name));
            let row = h.hitbox(id).unwrap();
            let button = h.hitbox(id.with((action, addr))).unwrap();
            let menu = h.hitbox(id.with("more")).unwrap();
            assert_eq!(menu.x, add.x);
            assert_eq!(button.w, 72.);
            assert_eq!(button.right() + 12., menu.x);
            assert_eq!(row.h, 52.);
            assert!((row.y - add.y - 30. - 52. * i as f32).abs() < 1.);
            assert_eq!(h.hitbox(id.with("icon")).unwrap().x, panel.rect.x);
            let label_x = |label: &str| {
                h.scene()
                    .layers
                    .iter()
                    .flat_map(|l| &l.texts)
                    .find(|t| {
                        t.layout.text() == label && t.x > panel.rect.x && t.y >= panel.rect.y - 10.
                    })
                    .unwrap()
                    .x
            };
            assert_eq!(label_x(name), label_x("Podbag"));
        }
        assert!(!h.shows("Healthy"));
        assert!(!h.shows("127.0.0.1:8080"));
    }
}

#[test]
fn an_old_engine_offers_only_the_update_button_before_the_list() {
    use crate::guest::Place;
    let mock = Mock::interactive();
    let place = Place::from(&mock.snapshot().unwrap().vms[0]);
    mock.guests
        .sample_podbag()
        .unwrap()
        .set(&place, podbag::Switch::Old);
    let mut h = Harness::new(
        UiView::new(Desktop::new(Arc::new(mock), Jobs::Inline, Words::EN)),
        1000.,
        660.,
    );
    h.click_id(Id::of(("section", Section::Containers)));
    assert!(h.shows("0.6.0") && h.hitbox(Id::of(("lack", "1", "ai.update"))).is_some());
    assert!(h.hitbox(Id::of("add-container")).is_none());
    assert!(
        h.hitbox(Id::of(("lack", "1", "guest.install_engine")))
            .is_none()
    );
    h.click_id(Id::of(("lack", "1", "ai.update")));
    assert!(
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.icons)
            .any(|i| i.icon == Icon::Podbag.id() && i.rect.w == 28.)
    );
}

#[test]
fn the_container_film_shows_the_podbag_mark_only_with_its_version() {
    use crate::scene::{Kind, Scene};
    let scene = Scene::new("container").unwrap();
    for t in [0.9, 1.2, 1.6, 5.0] {
        let shapes = scene.at(t);
        let logo = shapes.iter().find(|s| {
            matches!(
                s.kind,
                Kind::Logo {
                    name: "podbag",
                    size: 15.,
                    ..
                }
            )
        });
        let text = shapes
            .iter()
            .find(|s| s.label(&Words::EN) == "Podbag 0.6.1");
        assert_eq!(logo.map(|s| s.opacity), text.map(|s| s.opacity));
        if t > 1. {
            assert!(logo.is_some());
        }
    }
}

#[test]
fn the_icon_opens_at_the_row_and_gives_focus_back_after_enter_or_escape() {
    let mut h = window();
    let button = Id::of(("container", "1", "mock-db", "db")).with("icon");
    h.click_id(button);
    let tile = button.with(("tile", 0usize));
    assert!(h.hitbox(tile).is_some());
    h.press_key(KeyPress::named(NamedKey::ArrowRight));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(
        h.view()
            .app
            .hints
            .icons()
            .chosen("container:1/db")
            .unwrap()
            .value(),
        "line:globe"
    );
    assert_eq!(h.focused(), Some(button));
    h.click_id(button);
    h.press_key(KeyPress::named(NamedKey::ArrowRight));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert_eq!(h.focused(), Some(button));
    assert!(h.hitbox(tile).is_none());
    h.click_id(button);
    h.click_id(tile);
    assert!(
        h.view()
            .app
            .hints
            .icons()
            .chosen("container:1/db")
            .is_none()
    );
}

#[test]
fn an_icon_picked_on_the_card_uses_the_same_key_as_its_tab() {
    let mut h = Harness::new(
        UiView::new(Desktop::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Words::EN,
        )),
        735.,
        550.,
    );
    let button = Id::of(("sandbox-icon", "1"));
    h.click_id(button);
    h.click_id(button.with(("tile", 4usize)));
    assert_eq!(
        h.view().app.hints.icons().chosen("vm:1").unwrap().value(),
        "line:shield"
    );
    assert_eq!(h.focused(), Some(button));
}

#[test]
fn manage_has_one_engine_version_and_the_guide_in_the_group_header() {
    let mut h = window();
    h.resize(1100., 1050.);
    h.click_id(Id::of(("manage", "container")));
    // With reduced motion the film shows a still that also names the version.
    h.view_mut().app.guest.containers.as_mut().unwrap().folded = true;
    h.repaint();
    let first = Id::of(("engine", "1"));
    let missing = Id::of(("engine", "3"));
    assert_eq!(said(&h, "0.6.1"), 1);
    for key in [first, missing] {
        assert!(h.hitbox(key.with("more")).is_none());
        assert!(h.hitbox(key.with("about")).is_some());
    }
    assert!(
        h.hitbox(Id::of(("lack", "3", "guest.install_engine")))
            .is_none()
    );
    let step = Id::of(("film-step", "podbag", 0_usize));
    assert!(h.hitbox(step).is_none());
    h.click_id(first.with("about"));
    assert!(h.hitbox(step).unwrap().y > h.hitbox(first.with("about")).unwrap().y);
    h.click_id(first.with("about"));
    assert!(h.hitbox(step).is_none());
    h.click_id(Id::of(("guest-tab", What::Podbag(Tab::Engine))));
    assert!(h.hitbox(first.with("about")).is_none());
    assert!(
        h.hitbox(Id::of(("lack", "3", "guest.install_engine")))
            .is_some()
    );
}

#[test]
fn engine_details_show_the_version_only_once_per_sandbox() {
    let mut h = window();
    h.click_id(Id::of(("manage", "container")));
    h.click_id(Id::of(("guest-tab", What::Podbag(Tab::Engine))));
    let icons = h.scene().layers[0]
        .icons
        .iter()
        .filter(|i| i.icon == Icon::Podbag.id() && i.rect.w == 18.);
    assert_eq!(icons.count(), 1);
}

fn stored_window(mock: &Arc<Mock>, file: &std::path::Path) -> Harness<UiView<Desktop>> {
    let app = Desktop::with_store(
        mock.clone(),
        Jobs::Inline,
        Words::EN,
        crate::settings::Store::at(file.to_owned()),
        true,
    );
    Harness::new(UiView::new(app), 1000., 720.)
}

#[test]
fn a_change_in_one_window_reaches_the_other_on_the_next_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    std::fs::write(&file, r#"{"guided":true,"tips":false}"#).unwrap();
    let mock = Arc::new(Mock::sample());
    let mut first = stored_window(&mock, &file);
    let mut second = stored_window(&mock, &file);
    let button = Id::of(("sandbox-icon", "1"));
    first.click_id(button);
    first.click_id(button.with(("tile", 4usize)));
    second.message(Msg::Snapshot(mock.snapshot()));
    let icon = crate::icons::personal(&crate::identity::Art::Line("shield"));
    assert!(
        second.scene().layers[0]
            .icons
            .iter()
            .filter(|i| i.icon == icon)
            .count()
            >= 3
    );
    second.click_id(button);
    second.click_id(button.with(("tile", 0usize)));
    first.message(Msg::Snapshot(mock.snapshot()));
    assert!(first.view().app.hints.icons().chosen("vm:1").is_none());
}

#[test]
fn only_a_successful_delete_clears_that_sandbox_and_its_containers_in_both_windows() {
    use crate::identity::{Art, Target};
    use crate::settings::Store;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let settings = serde_json::json!({"guided":true, "tips":false, "icons":{
        "vm:1":"line:bolt", "vm:2":"line:shield",
        "container:2/web":"logo:redis", "container:1/web":"line:plug"
    }});
    std::fs::write(&file, settings.to_string()).unwrap();
    let mock = Arc::new(Mock::sample());
    let mut first = stored_window(&mock, &file);
    let mut second = stored_window(&mock, &file);
    let done = |result| Msg::Done {
        key: "2".into(),
        action: crate::host::Action::Delete("2".into()),
        result,
    };
    let before = Store::at(file.clone());
    first.message(done(Err("busy".into())));
    assert_eq!(
        first.view().app.hints.icons().values(),
        before.icons().values()
    );
    assert_eq!(
        Store::at(file.clone()).icons().values(),
        before.icons().values()
    );

    // The other window changed a choice since the last read.
    second
        .view_mut()
        .app
        .hints
        .store_mut()
        .set_icon(
            &Target::container("2", "cache", "redis"),
            Some(Art::Line("box")),
        )
        .unwrap();
    first.message(done(Ok(())));
    second.message(Msg::Snapshot(mock.snapshot()));
    let saved = Store::at(file);
    for icons in [
        first.view().app.hints.icons(),
        second.view().app.hints.icons(),
        saved.icons(),
    ] {
        assert_eq!(icons.values().len(), 2);
        assert_eq!(icons.chosen("vm:1"), Some(&Art::Line("bolt")));
        assert_eq!(icons.chosen("container:1/web"), Some(&Art::Line("plug")));
    }
}

#[test]
fn deleting_by_command_only_forgets_icons_on_success_for_the_current_host() {
    use crate::identity::{Art, Target};
    let mock = Arc::new(Mock::sample());
    let mut app = Desktop::new(mock.clone(), Jobs::Inline, Words::EN);
    let dev = Target::sandbox(app.session.vm("2").unwrap());
    app.hints
        .store_mut()
        .set_icon(&dev, Some(Art::Line("bolt")))
        .unwrap();
    let catalog = mock.catalog().unwrap();
    for (host, code, kept) in [("other", 0, true), ("", 1, true), ("", 0, false)] {
        *mock.exit_code.lock().unwrap() = Some(code);
        let mut form = crate::commands::Form::new(catalog.command("vm delete").unwrap());
        form.set("--host", host);
        form.set("<VM>", "legacy");
        assert_eq!(form.at().host, host);
        let news = app.session.run(form.line());
        let deletions = news
            .iter()
            .filter_map(|n| match n {
                crate::session::News::Deleted(id) => Some(id.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(deletions, if kept { vec![] } else { vec!["2"] });
        app.hear(news);
        assert_eq!(
            app.hints.icons().chosen(&dev.key).is_some(),
            kept,
            "{host} {code}"
        );
    }
}

#[test]
fn a_failed_container_keeps_the_next_row_in_place_and_opens_details_when_pressed() {
    use crate::guest::Place;
    let mock = Arc::new(Mock::interactive());
    let place = Place::from(&mock.snapshot().unwrap().vms[0]);
    let podbag = mock.guests.sample_podbag().unwrap();
    let mut h = Harness::new(
        UiView::new(Desktop::new(mock.clone(), Jobs::Inline, Words::EN)),
        1000.,
        720.,
    );
    h.click_id(Id::of(("section", Section::Containers)));
    let db = Id::of(("container", "1", "mock-db", "db"));
    let y = h.hitbox(db).unwrap().y;
    podbag.set(&place, podbag::Switch::Kernel);
    let key = h
        .view_mut()
        .app
        .session
        .inside
        .act("1", podbag::Act::Restart("web".into()))
        .unwrap();
    podbag.set(&place, podbag::Switch::Normal);
    h.repaint();
    h.repaint();
    assert!(h.view().app.session.inside.error("1", "web").is_some());
    assert_eq!(h.hitbox(db).unwrap().y, y);
    h.click_id(Id::of(("container", "1", "mock-web", "web")).with("problem"));
    h.click_id(Id::of(("dismiss", &key)));
    assert!(h.view().app.session.inside.error("1", "web").is_none());
}

#[test]
fn apps_share_name_action_and_menu_columns_with_or_without_a_running_mark() {
    let mut h = sandbox_apps(Mock::sample());
    for width in [1000., 735., 500.] {
        h.resize(width, 900.);
        let a = Id::of(("program", "1", "gimp"));
        let b = Id::of(("program", "1", "xterm"));
        for (left, right) in [
            (a, b),
            (a.with("launch"), b.with("launch")),
            (
                Id::of(("launch", "1", "gimp")),
                Id::of(("launch", "1", "xterm")),
            ),
        ] {
            assert_eq!(h.hitbox(left).unwrap().x, h.hitbox(right).unwrap().x);
        }
    }
}

#[test]
fn leaving_a_package_check_does_not_open_a_late_sheet() {
    use crate::nav::Shelf;
    for next in [Some(Shelf::Updates), None] {
        let mut h = window();
        h.view_mut().app.nav.apps(Shelf::Add);
        h.repaint();
        let app = &mut h.view_mut().app;
        let key = app
            .session
            .inside
            .plan("1", apps::Act::Install("foot".into()))
            .unwrap();
        if let Some(page) = next {
            app.nav.apps(page);
        } else {
            h.press_key(KeyPress::named(NamedKey::Escape));
        }
        h.repaint();
        assert!(h.view().app.session.inside.question(&key).is_none());
        assert!(!matches!(h.view().app.dialog, Some(Dialog::Review(_))));
    }
}

#[test]
fn add_keeps_catalog_marks_during_search_and_a_window_for_other_hits() {
    let mut h = window();
    h.resize(1000., 1350.);
    h.view_mut().app.nav.apps(Shelf::Add);
    h.repaint();
    let mark = |h: &Harness<UiView<Desktop>>, id: Id| {
        let label = h.hitbox(id.with("title")).expect("program title");
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.icons)
            .find(|i| {
                (i.rect.y + i.rect.h * 0.5 - label.y - label.h * 0.5).abs() < 1.
                    && (0. ..=16.).contains(&(label.x - i.rect.right()))
            })
            .map(|i| i.icon)
            .expect("program mark")
    };
    let inkscape = mark(&h, Id::of(("install", "1", "inkscape")));
    let calc = mark(&h, Id::of(("install", "1", "libreoffice-calc")));
    assert_ne!(inkscape, Icon::Win.id());
    assert_ne!(calc, inkscape);
    let mut hits = h.view().app.session.inside.shelf_hits("1", "spreadsheet");
    let mut other = hits[0].clone();
    other.shelf = None;
    other.package.name = "libreoffice-tools".into();
    hits.push(other);
    h.view_mut().app.guest.results.insert("1".into(), hits);
    h.repaint();
    let search = Id::of(("find-app", "1"));
    assert_eq!(mark(&h, search.with("libreoffice-calc")), calc);
    assert_eq!(mark(&h, search.with("libreoffice-tools")), Icon::Win.id());
}

#[test]
fn a_tab_after_the_container_count_stays_in_place_while_the_count_arrives() {
    let mut h = Harness::with_fonts(
        UiView::new(Desktop::new(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Words::EN,
        )),
        1000.,
        660.,
        podbag_ui::load_fonts(),
    );
    let x = |h: &Harness<UiView<Desktop>>| h.hitbox(Id::of(("section", Section::Apps))).unwrap().x;
    let before = x(&h);
    h.view_mut().app.session.inside.frame(
        Instant::now(),
        &[crate::session::inside::Look {
            vm: "1",
            what: What::Podbag(Tab::Containers),
        }],
    );
    h.repaint();
    assert!(
        h.view()
            .app
            .session
            .inside
            .containers("1")
            .known()
            .is_some()
    );
    assert_eq!(x(&h), before);
}

#[test]
fn an_update_without_a_desktop_app_uses_a_package_box() {
    let mut h = window();
    h.view_mut().app.nav.apps(Shelf::Updates);
    h.repaint();
    h.view_mut()
        .app
        .session
        .inside
        .add_library_update("1", "libc6");
    h.repaint();
    let is_box = |package: &str| {
        let id = Id::of(("update", "1", package)).with("label");
        let r = h.hitbox(id).unwrap();
        h.scene().layers.iter().flat_map(|l| &l.icons).any(|i| {
            i.icon == Icon::Box.id()
                && i.rect.y >= r.y
                && i.rect.bottom() <= r.bottom()
                && (0. ..=16.).contains(&(r.x - i.rect.right()))
        })
    };
    assert!(is_box("libc6"));
    assert!(!is_box("libreoffice-writer"));
}
