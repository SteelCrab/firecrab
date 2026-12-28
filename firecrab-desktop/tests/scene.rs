use firecrab_desktop::scene::{KEYS, Scene};
use firecrab_desktop::tui::scene as terminal;
use firecrab_desktop::words::Words;
use ratatui::{buffer::Buffer, layout::Rect};
use std::time::{Duration, Instant};

const LONG: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[test]
fn small_terminals_and_remote_sessions_use_lists() {
    let now = Instant::now();
    for key in KEYS {
        for (w, h, remote) in [
            (80, 30, true),
            (79, 30, false),
            (80, 29, false),
            (80, 30, false),
            (2, 2, false),
        ] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            let mut film = terminal::Card::new(Scene::new(key).unwrap(), remote, false);
            let height = film.draw(&mut buf, area, &Words::EN, now, true);
            if remote || w < 80 || h < 30 || key.starts_with("use/") {
                assert_eq!(buf[(0, 0)].symbol(), "1");
                assert!(film.deadline().is_none());
            } else {
                assert!((19..=20).contains(&height));
                assert_eq!(film.step_row(), Some(height - 1));
                assert_eq!(film.deadline(), Some(now + Duration::from_millis(100)));
                film.seek(1);
                film.reduced = true;
                film.draw(&mut buf, area, &Words::EN, now, true);
                assert_eq!(film.deadline(), None);
            }
        }
    }
}

#[test]
fn a_shorter_caption_replaces_the_previous_line() {
    let now = Instant::now();
    let area = Rect::new(0, 0, 80, 30);
    let mut buf = Buffer::empty(area);
    let mut card = terminal::Card::new(Scene::new("network").unwrap(), false, true);
    card.draw(&mut buf, area, &Words::EN, now, true);
    card.seek(1);
    card.draw(&mut buf, area, &Words::EN, now, true);
    let caption = (2..78).map(|x| buf[(x, 17)].symbol()).collect::<String>();
    assert_eq!(caption.trim(), Words::EN.t("scene.network.step2"));
}

#[test]
fn a_volume_keeps_its_name_after_the_sandbox_is_deleted() {
    let area = Rect::new(0, 0, 80, 30);
    let mut buf = Buffer::empty(area);
    let mut card = terminal::Card::new(Scene::new("volume").unwrap(), false, true);
    card.seek(3);
    card.draw(&mut buf, area, &Words::EN, Instant::now(), true);
    let picture = (0..17)
        .flat_map(|y| (2..78).map(move |x| (x, y)))
        .map(|xy| buf[xy].symbol())
        .collect::<String>();
    assert!(picture.contains("data · 20 GB"));
}

#[test]
fn unavailable_features_are_absent_from_the_guide() {
    for key in ["ai/auto", "ai/work", "use/auto", "use/work", "unknown"] {
        assert!(Scene::ready(key).is_none());
    }
    for key in ["network", "container", "app"] {
        assert!(Scene::ready(key).is_some());
    }
    use firecrab_desktop::scene::Accounts;
    for key in ["ai/all", "ai/ctl", "use/all", "use/ctl"] {
        assert!(Scene::ready(key).is_none());
        assert!(Scene::with_accounts(key, Accounts::None, false).is_some());
    }
    assert_eq!(
        Scene::ready("service").is_some(),
        cfg!(any(target_os = "macos", windows))
    );
}

#[cfg(feature = "window")]
mod window {
    use super::*;
    use firecrab_desktop::{
        app::scene::Card,
        look,
        settings::{Settings, Store},
    };
    use podbag_ui::{
        Cx, Id,
        testing::Harness,
        ui::{Theme, Ui, UiApp, UiView},
    };

    struct Page(Card);
    impl UiApp for Page {
        type Message = ();
        fn ui(&mut self, ui: &mut Ui) {
            self.0
                .title_button(ui, &mut ui.bounds().with_h(38.), Words::EN);
            self.0
                .draw(ui, ui.bounds(), Words::EN, ui.p.system_dark(), true);
        }
        fn message(&mut self, _: (), _: &mut Cx) {}
        fn theme(&self, dark: bool) -> Theme {
            look::window(dark)
        }
    }

    #[test]
    fn reduced_motion_keeps_the_selected_step_when_the_theme_changes() {
        let mut card = Card::new(Scene::new("network").unwrap(), None, &Settings::default());
        card.reduced = true;
        let mut h = Harness::new(UiView::new(Page(card)), 520., 400.);
        assert!(h.wake_at().is_none());
        h.click_id(Id::of(("film-step", "network", 2_usize)));
        h.set_dark(true);
        let player = &h.view().app.0.player;
        assert_eq!(player.time, player.scene.still(2));
    }

    #[test]
    fn a_long_caption_is_complete_without_moving_the_step_buttons() {
        for width in [520., 740.] {
            let mut scene = Scene::new("network").unwrap();
            scene.steps[1].1 = LONG;
            let mut card = Card::new(scene, None, &Settings::default());
            card.reduced = true;
            let mut h = Harness::with_fonts(
                UiView::new(Page(card)),
                width,
                600.,
                podbag_ui::load_fonts(),
            );
            let id = Id::of(("film-step", "network", 1_usize));
            let first = h.hitbox(id).unwrap();
            h.click_id(id);
            assert!(h.shows(LONG), "caption of 110 letters at {width}");
            assert_eq!(h.hitbox(id), Some(first));
            h.resize(500., 600.);
            assert!(h.hitbox(id).is_some());
            h.resize(499., 600.);
            assert!(h.hitbox(id).is_none());
            h.resize(519., 600.);
            assert!(h.hitbox(id).is_none());
            assert!(h.shows(&format!("2. {LONG}")));
        }
    }

    #[test]
    fn a_visible_list_or_the_last_still_marks_the_guide_as_seen_once() {
        for list in [true, false] {
            let mut card = Card::new(Scene::new("ai/ctl").unwrap(), None, &Settings::default());
            card.reduced = true;
            let now = Instant::now();
            card.player.frame(now, true, true, false);
            assert_eq!(card.take_seen(), None);
            if list {
                let mut h = Harness::new(UiView::new(Page(card)), 354., 500.);
                assert_eq!(h.view_mut().app.0.take_seen().as_deref(), Some("scene.ctl"));
                continue;
            }
            for run in 0..4 {
                card.player.seek(card.player.scene.steps.len() - 1);
                card.player.frame(now, true, true, false);
                assert!(!card.player.finished());
                assert_eq!(
                    card.take_seen().as_deref(),
                    (run == 0).then_some("scene.ctl")
                );
                card.player.seek(0);
            }
        }
    }

    #[test]
    fn a_moving_guide_has_pause_and_play_until_the_end() {
        let mut card = Card::new(Scene::new("ai/ctl").unwrap(), None, &Settings::default());
        card.reduced = false;
        let mut h = Harness::new(UiView::new(Page(card)), 624., 500.);
        let pause = Id::of(("film-control", "Pause"));
        let play = Id::of(("film-control", "Play"));
        assert!(h.hitbox(pause).is_some());
        h.click_id(pause);
        assert!(h.hitbox(play).is_some());
        assert!(h.view_mut().app.0.take_seen().is_none());
        h.click_id(play);
        assert!(h.hitbox(pause).is_some());
        h.click_id(pause);
        h.click_id(Id::of(("film-step", "ai/ctl", 1_usize)));
        assert!(h.hitbox(pause).is_some());
        h.view_mut().app.0.reduced = true;
        h.repaint();
        assert!(h.hitbox(pause).is_none());
        h.view_mut().app.0.reduced = false;
        h.view_mut().app.0.player.time = 100.;
        h.repaint();
        assert!(h.hitbox(pause).is_none());
    }

    #[test]
    fn the_two_views_of_a_played_guide_share_one_setting() {
        let mut store = Store::memory(Settings::default());
        let mut card = Card::new(
            Scene::new("ai/acct").unwrap(),
            Scene::new("use/acct"),
            store.get(),
        );
        assert!(card.take_seen().is_none());
        card.player.time = card.player.scene.length;
        let key = card.take_seen().unwrap();
        assert_eq!(key, "scene.acct");
        assert!(card.take_seen().is_none());
        store.change(|s| {
            s.seen_films.insert(key);
        });
        let mut card = Card::new(
            Scene::new("use/acct").unwrap(),
            Scene::new("ai/acct"),
            store.get(),
        );
        assert!(card.folded);
        card.reduced = true;
        let mut h = Harness::new(UiView::new(Page(card)), 624., 400.);
        h.click_id(Id::of(("film-open", "use/acct")));
        h.click_id(Id::of((
            "film-control",
            Words::EN.t("scene.card.structure"),
        )));
        assert_eq!(h.view().app.0.player.scene.key, "ai/acct");
        h.click_id(Id::of(("film-control", Words::EN.t("scene.card.fold"))));
        assert!(h.view().app.0.folded);
    }
    struct Guide {
        card: Card,
        words: Words,
        height: f32,
    }
    impl UiApp for Guide {
        type Message = ();
        fn ui(&mut self, ui: &mut Ui) {
            self.card
                .title_button(ui, &mut ui.bounds().with_h(38.), self.words);
            self.height = self
                .card
                .draw(ui, ui.bounds(), self.words, ui.p.system_dark(), true);
        }
        fn message(&mut self, _: (), _: &mut Cx) {}
        fn theme(&self, dark: bool) -> Theme {
            look::window(dark)
        }
    }

    #[test]
    fn resizing_a_card_keeps_its_layout_until_the_other_threshold() {
        let mut card = Card::new(Scene::new("network").unwrap(), None, &Settings::default());
        card.reduced = true;
        let mut h = Harness::new(
            UiView::new(Guide {
                card,
                words: Words::EN,
                height: 0.,
            }),
            519.,
            600.,
        );
        let id = Id::of(("film-step", "network", 0_usize));
        for (width, layout) in [
            (519., "list"),
            (520., "above"),
            (500., "above"),
            (499., "list"),
            (519., "list"),
            (520., "above"),
            (879., "above"),
            (880., "side"),
            (860., "side"),
            (859., "above"),
            (879., "above"),
            (880., "side"),
            (1400., "side"),
            (320., "list"),
        ] {
            h.resize(width, 600.);
            let height = h.view().app.height;
            match layout {
                "list" => assert!(h.hitbox(id).is_none()),
                "above" => {
                    assert!(h.hitbox(id).unwrap().x < 30.);
                    assert!(height <= 374., "{width} {height}");
                }
                _ => {
                    let row = h.hitbox(id).unwrap();
                    assert_eq!(height, 295.5);
                    assert_eq!(row.x, 602.);
                    assert_eq!(row.w, width - 614.);
                }
            }
        }
    }

    #[test]
    fn every_side_step_can_be_pressed_without_moving_the_page() {
        for words in [Words::EN, Words::KO] {
            for key in ["network", "ai/ctl"] {
                for long in [false, true] {
                    let mut scene = Scene::new(key).unwrap();
                    if long {
                        for (_, label) in &mut scene.steps {
                            *label = LONG;
                        }
                    }
                    let other = key
                        .starts_with("ai/")
                        .then(|| Scene::new("use/ctl").unwrap());
                    let mut card = Card::new(scene, other, &Settings::default());
                    card.reduced = true;
                    let mut h = Harness::with_fonts(
                        UiView::new(Guide {
                            card,
                            words,
                            height: 0.,
                        }),
                        880.,
                        600.,
                        podbag_ui::load_fonts(),
                    );
                    let fold = Id::of(("film-control", words.t("scene.card.fold")));
                    let footer = h.hitbox(fold).unwrap();
                    assert!(h.wake_at().is_none());
                    for i in 0..h.view().app.card.player.scene.steps.len() {
                        let id = Id::of(("film-step", key, i));
                        let row = h.hitbox(id).unwrap();
                        assert_eq!(row.w, 266.);
                        assert!(row.h >= 17. && row.y + row.h <= footer.y);
                        h.click_id(id);
                        let player = &h.view().app.card.player;
                        assert_eq!(player.time, player.scene.still(i));
                        assert!(h.shows(words.t(player.scene.steps[i].1)));
                        assert_eq!(h.hitbox(fold), Some(footer));
                        assert_eq!(h.view().app.height, 295.5);
                        if long {
                            let active = h.hitbox(id).unwrap();
                            assert!(active.h >= 51. && active.bottom() <= footer.y);
                            let next = (i + 1) % player.scene.steps.len();
                            assert_eq!(h.hitbox(Id::of(("film-step", key, next))).unwrap().h, 17.);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn management_guides_can_be_folded_on_every_layout() {
        for width in [354., 624., 900.] {
            let mut card = Card::new(Scene::new("network").unwrap(), None, &Settings::default());
            card.reduced = true;
            let mut h = Harness::new(
                UiView::new(Guide {
                    card,
                    words: Words::EN,
                    height: 0.,
                }),
                width,
                600.,
            );
            h.click_id(Id::of(("film-control", Words::EN.t("scene.card.fold"))));
            assert_eq!(h.view().app.height, 0.);
            let open = h.hitbox(Id::of(("film-open", "network"))).unwrap();
            assert_eq!(open.w, 28.);
            assert_eq!(open.right(), width - 4.);
            assert!(!h.shows(&format!("▶  {}", Words::EN.t("scene.card.structure"))));
            h.click_id(Id::of(("film-open", "network")));
            assert!(!h.view().app.card.folded);
        }
    }

    #[test]
    fn a_side_step_responds_to_the_keyboard() {
        let mut card = Card::new(Scene::new("network").unwrap(), None, &Settings::default());
        card.reduced = true;
        let mut h = Harness::new(UiView::new(Page(card)), 900., 600.);
        for _ in 0..2 {
            h.tab();
        }
        assert_eq!(h.focused(), Some(Id::of(("film-step", "network", 1_usize))));
        h.press_key(podbag_ui::KeyPress::named(podbag_ui::NamedKey::Enter));
        let player = &h.view().app.0.player;
        assert_eq!(player.time, player.scene.still(1));
    }

    #[test]
    fn reopening_the_window_keeps_the_management_card_folded_until_expanded() {
        use firecrab_desktop::{
            app::{Desktop, Jobs},
            mock::Mock,
        };
        let dir = std::env::temp_dir().join(format!("firecrab-window-fold-{}", std::process::id()));
        let file = dir.join("settings.json");
        Store::at(file.clone()).change(|s| s.guided = true);
        for (index, collapsed) in [false, true, false].into_iter().enumerate() {
            let app = Desktop::with_store(
                std::sync::Arc::new(Mock::sample()),
                Jobs::Inline,
                Words::EN,
                Store::at(file.clone()),
                true,
            );
            let mut h = Harness::new(UiView::new(app), 1000., 720.);
            if index == 0 {
                h.click_id(Id::of("manage-more"));
            }
            h.click_id(Id::of(("manage", "network")));
            let open = Id::of(("film-open", "network"));
            let close = Id::of(("film-control", Words::EN.t("scene.card.fold")));
            assert_eq!(h.hitbox(open).is_some(), collapsed);
            h.click_id(if collapsed { open } else { close });
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folding_one_guide_survives_a_restart_without_hiding_the_others() {
        let settings: Settings =
            serde_json::from_str(r#"{"foldedFilms":["scene.future","scene.network"]}"#).unwrap();
        let settings: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(Card::new(Scene::new("network").unwrap(), None, &settings).folded);
        assert!(!Card::new(Scene::new("volume").unwrap(), None, &settings).folded);
    }
}

#[test]
fn a_long_terminal_caption_continues_on_the_next_line() {
    let area = Rect::new(0, 0, 80, 30);
    let mut buf = Buffer::empty(area);
    let mut scene = Scene::new("network").unwrap();
    scene.steps[1].1 = LONG;
    let mut film = terminal::Card::new(scene, false, true);
    let now = Instant::now();
    let height = film.draw(&mut buf, area, &Words::EN, now, true);
    film.seek(1);
    assert_eq!(film.draw(&mut buf, area, &Words::EN, now, true), height);
    let caption = (17..=18)
        .flat_map(|y| (2..78).map(move |x| (x, y)))
        .map(|xy| buf[xy].symbol())
        .collect::<String>();
    assert_eq!(caption.trim(), LONG);
}

#[test]
fn a_terminal_reports_only_a_guide_that_was_on_screen() {
    for (width, remote) in [(79, false), (80, true), (80, false)] {
        let area = Rect::new(0, 0, width, 30);
        let mut buf = Buffer::empty(area);
        let mut card = terminal::Card::new(Scene::new("ai/all").unwrap(), remote, true);
        let now = Instant::now();
        card.draw(&mut buf, area, &Words::EN, now, false);
        assert_eq!(card.take_seen(), None);
        card.draw(&mut buf, area, &Words::EN, now, true);
        if width == 80 && !remote {
            assert_eq!(card.take_seen(), None);
            card.seek(card.player.scene.steps.len() - 1);
            card.draw(&mut buf, area, &Words::EN, now, true);
        }
        assert_eq!(card.take_seen().as_deref(), Some("scene.all"));
        for _ in 0..3 {
            card.seek(0);
            card.player.time = card.player.scene.length;
            assert_eq!(card.take_seen(), None);
        }
    }
}

#[test]
fn permission_words_describe_the_sandbox_and_the_one_time_choice() {
    for (words, once, always, caption) in [
        (
            Words::KO,
            "이번만 허용",
            "늘 허용",
            "물어볼 때 이 샌드박스에서는 늘 허용하게 할 수 있습니다.",
        ),
        (
            Words::EN,
            "Allow once",
            "Always allow",
            "When it asks, you can always allow it in this sandbox.",
        ),
    ] {
        assert_eq!(words.t("scene.ctl.once"), once);
        assert_eq!(words.t("scene.ctl.always"), always);
        assert_eq!(words.t("scene.use.ctl.step3"), caption);
    }
}
