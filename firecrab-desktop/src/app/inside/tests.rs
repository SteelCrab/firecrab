use super::*;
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
    assert_eq!(said(&h, SENTENCE), 1);
    assert_eq!(said(&h, "Gtk-WARNING"), 0);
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
