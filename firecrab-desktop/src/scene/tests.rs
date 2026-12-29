use super::*;
use std::time::{Duration, Instant};

#[test]
fn sleeping_and_covering_the_window_do_not_skip_steps() {
    let mut player = Player::new(Scene::new("network").unwrap());
    let start = Instant::now();
    assert!(player.frame(start, true, false, false));
    let mut now = start + Duration::from_millis(100);
    assert!(player.frame(now, true, false, false));
    let t = player.time;
    now += Duration::from_secs(3600);
    assert!(player.frame(now, true, false, false));
    assert_eq!(player.time, t);
    assert!(!player.frame(now, false, false, false));
    assert!(player.frame(now + Duration::from_millis(120), true, false, false));
    assert_eq!(player.time, t);
    player.time = player.scene.length;
    assert!(!player.frame(now, true, false, false));
}

#[test]
fn reduced_motion_shows_only_the_still_chosen_by_the_reader() {
    let mut player = Player::new(Scene::new("network").unwrap());
    let now = Instant::now();
    assert!(!player.frame(now, true, true, false));
    assert_eq!(player.time, player.scene.still(0));
    player.seek(2);
    assert!(!player.frame(now + Duration::from_millis(150), true, true, false));
    assert_eq!(player.time, player.scene.still(2));
    assert_eq!(player.progress(2), 1.);
    assert_eq!(player.progress(3), 0.);
}

#[test]
fn unusual_times_show_the_first_or_the_last_picture() {
    for key in KEYS {
        let scene = Scene::new(key).unwrap();
        for (time, expected) in [
            (-1., 0.),
            (f64::NEG_INFINITY, 0.),
            (f64::NAN, 0.),
            (f64::INFINITY, scene.length),
            (scene.length + 100., scene.length),
        ] {
            assert_eq!(
                serde_json::to_value(scene.at(time)).unwrap(),
                serde_json::to_value(scene.at(expected)).unwrap(),
                "{key}"
            )
        }
    }
}

#[test]
fn no_film_shows_a_translation_key_as_text() {
    use crate::words::Words;

    // Include labels that disappear before the end of a step.
    fn reveal(parts: &mut [Part]) {
        for part in parts {
            part.opacity = 1.into();
            if let Kind::Group { parts } = &mut part.kind {
                reveal(parts);
            }
        }
    }

    let scenes = KEYS.into_iter().map(|key| Scene::new(key).unwrap());
    for mut scene in scenes.chain([
        ai_acct::scene(false),
        use_acct::scene(false),
        ai_ctl::scene(true),
    ]) {
        let labels = scene.labels();
        reveal(&mut scene.parts);
        for shape in scene.at(scene.length) {
            if let Kind::Text { value, .. } = shape.kind
                && crate::lang::Lang::En.get(value).is_some()
            {
                assert_ne!(shape.label(&Words::EN), value, "{}", scene.key);
                assert!(labels.contains(&value), "{}: {value}", scene.key);
            }
        }
    }
}

#[test]
fn every_step_has_a_picture_and_wires_only_turn_at_right_angles() {
    for key in KEYS {
        let scene = Scene::new(key).unwrap();
        for step in 0..scene.steps.len() {
            let t = scene.still(step);
            assert_eq!(scene.step(t), step);
            let shapes = scene.at(t);
            assert!(shapes.iter().any(|s| s.main));
            for s in shapes {
                assert!(s.x.is_finite() && s.y.is_finite() && (0.0..=1.).contains(&s.opacity));
                match s.kind {
                    Kind::Line { points, .. } => assert!(
                        points
                            .windows(2)
                            .all(|p| p[0][0] == p[1][0] || p[0][1] == p[1][1])
                    ),
                    Kind::Text { room, .. } => assert!(room > 0.),
                    Kind::Group { .. } => panic!("group in flat picture"),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn a_long_label_keeps_whole_letters_and_stays_in_its_box() {
    let measure = |s: &str, size| s.graphemes(true).count() as f64 * size;
    let (value, size) = fit("a\u{301}bc def", 11., 32., measure);
    assert_eq!(size, 9.5);
    assert_eq!(value, "a\u{301}b…");
    assert!(measure(&value, size) <= 32.);
    assert_eq!(fit("short", 16., 70., measure), ("short".to_owned(), 14.));
}

#[test]
fn one_account_never_offers_to_switch_to_another() {
    for (key, count) in [("ai/acct", 2), ("use/acct", 3)] {
        assert!(Scene::with_accounts(key, Accounts::None, false).is_none());
        let one = Scene::with_accounts(key, Accounts::One, false).unwrap();
        assert_eq!(one.steps.len(), count);
        for i in 0..=100 {
            let t = one.length * f64::from(i) / 100.;
            let visible = one.at(t);
            let labels = visible
                .iter()
                .filter_map(|s| match s.kind {
                    Kind::Text { value, .. }
                        if value == "scene.acct.personal" || value == "scene.acct.work" =>
                    {
                        Some(value)
                    }
                    _ => None,
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert!(labels.len() <= 1);
        }
        let several = Scene::with_accounts(key, Accounts::Several, false).unwrap();
        assert_eq!(several.steps.len(), 4);
        assert_eq!(
            several.json().unwrap(),
            Scene::new(key).unwrap().json().unwrap()
        );
    }
}

#[test]
fn rounded_font_metrics_get_the_full_allowed_shrink_before_an_ellipsis() {
    let (text, size) = fit("This computer", 12.5, 81., |s, px| {
        s.len() as f64 * (px * 0.5 + 0.5)
    });
    assert_eq!(text, "This computer");
    assert_eq!(size, 12.5 * 0.85);
}

#[test]
fn the_control_range_without_folder_support_has_no_link_even_in_the_still() {
    let scene = Scene::with_accounts("ai/ctl", Accounts::None, false).unwrap();
    assert_eq!(scene.steps[4].1, "scene.ctl.step5_plain");
    for t in [11.8, 12.1, 12.6, scene.still(4)] {
        let shapes = scene.at(t);
        assert!(!shapes.iter().any(|s| matches!(
            s.kind,
            Kind::Text {
                value: "scene.ctl.folder" | "~/work/shop",
                ..
            } | Kind::Sign { name: "folder", .. }
        )));
        assert!(!shapes.iter().any(|s| matches!(&s.kind,
            Kind::Line {points, ..} if points.as_slice() == [[518., 200.], [518., 226.]]
        )));
        assert!(!shapes.iter().any(|s| matches!(s.kind, Kind::Dot { .. })
            && s.x == 518.
            && (200.0..=226.0).contains(&s.y)));
    }
}

#[test]
fn a_flat_frame_has_no_group_layers() {
    let scene = Scene::new("ai/ctl").unwrap();
    let frame = serde_json::to_value(scene.at(7.26)).unwrap();
    for shape in frame.as_array().unwrap() {
        assert!(shape.get("layers").is_none());
    }
}

#[test]
fn slow_frames_reach_the_end_but_sleep_does_not_advance_the_film() {
    let mut player = Player::new(Scene::new("network").unwrap());
    player.scene.length = 14.;
    let mut now = Instant::now();
    player.frame(now, true, false, false);
    now += Duration::from_secs(5);
    player.frame(now, true, false, false);
    assert_eq!(player.time, 0.);
    for _ in 0..100 {
        now += Duration::from_millis(300);
        player.frame(now, true, false, false);
    }
    assert!(player.finished());
    player.seek(0);
    player.frame(now, true, false, false);
    player.frame(now + Duration::from_secs(1), true, false, false);
    assert_eq!(player.time, 0.25);
}

#[test]
fn the_permission_choice_applies_to_dev_and_leaves_build_unchanged() {
    let scene = Scene::new("use/ctl").unwrap();
    let dialog = scene.at(6.5);
    for key in ["scene.ctl.once", "scene.ctl.always", "scene.ctl.deny"] {
        assert!(
            dialog
                .iter()
                .any(|s| matches!(s.kind, Kind::Text { value, .. } if value == key)),
            "{key}"
        );
    }
    for (t, sandbox, choice) in [
        (5., "dev", "scene.ctl.ask"),
        (scene.still(2), "dev", "scene.ctl.allow"),
        (8.2, "dev", "scene.ctl.allow"),
        (scene.still(3), "build", "scene.ctl.ask"),
    ] {
        let frame = scene.at(t);
        assert!(
            frame
                .iter()
                .any(|s| matches!(s.kind, Kind::Text { value, .. } if value == sandbox))
        );
        let row = frame
            .iter()
            .find(|s| {
                matches!(
                    s.kind,
                    Kind::Text {
                        value: "scene.ctl.container",
                        ..
                    }
                )
            })
            .unwrap();
        assert!(
            frame.iter().any(|s| {
                (s.y - row.y).abs() < 1.
                    && matches!(s.kind, Kind::Text { value, colour: "ink", .. } if value == choice)
            }),
            "{sandbox} at {t}"
        );
    }
}

#[test]
fn the_sidebar_shows_only_available_pages_without_a_gap() {
    for key in ["use/all", "use/ctl", "use/acct", "use/work"] {
        let scene = Scene::new(key).unwrap();
        assert!(!scene.labels().contains(&"scene.auto.title"), "{key}");
        if matches!(key, "use/ctl" | "use/acct") {
            let rows = scene
                .at(0.)
                .into_iter()
                .filter_map(|s| match s.kind {
                    Kind::Text { value, style, .. } if s.x == 52. => Some((value, s.y, style)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                rows,
                [
                    ("scene.all.overview", 74.5, "n"),
                    (
                        "scene.ctl.title",
                        104.5,
                        if key == "use/ctl" { "b" } else { "n" }
                    ),
                    (
                        "scene.acct.title",
                        134.5,
                        if key == "use/acct" { "b" } else { "n" }
                    ),
                ]
            );
        }
    }
}

#[test]
fn work_guides_wait_for_the_screen_view_even_with_accounts() {
    for accounts in [Accounts::None, Accounts::One, Accounts::Several] {
        for key in ["ai/work", "use/work"] {
            assert!(
                Scene::with_accounts(key, accounts, false).is_none(),
                "{key}"
            );
            assert!(Scene::with_accounts(key, accounts, true).is_some(), "{key}");
        }
        for key in ["ai/auto", "use/auto"] {
            assert!(Scene::with_accounts(key, accounts, true).is_none(), "{key}");
        }
    }
}

#[test]
fn the_update_guide_identifies_versions_without_inventing_numbers() {
    let scene = Scene::new("update").unwrap();
    let has = |at, label| {
        scene
            .at(at)
            .iter()
            .any(|part| matches!(part.kind, Kind::Text {value,..} if value == label))
    };
    assert!(has(1., "scene.update.current"));
    assert!(has(1., "scene.update.new"));
    assert!(has(8., "scene.update.new"));
}
#[test]
fn the_account_guide_shows_the_program_and_its_weekly_usage() {
    let scene = Scene::with_accounts("ai/acct", Accounts::One, false).unwrap();
    let labels = scene
        .at(5.)
        .iter()
        .filter_map(|part| match part.kind {
            Kind::Text { value, .. } => Some(value),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(labels.contains(&"Codex"));
    assert!(labels.contains(&"ai.gauge.week"));
    assert!(scene.labels().contains(&"ai.gauge.week"));
    assert!(!labels.contains(&"scene.acct.personal"));
}

#[test]
fn image_layers_leave_the_registry_label_uncovered() {
    let film = Scene::new("container").unwrap();
    let mut seen = 0;
    for i in 250..450 {
        for shape in film.at(f64::from(i) / 100.) {
            if let Kind::Rect {
                fill: "wire", w, ..
            } = shape.kind
                && w == 44.
                && shape.opacity > 0.
            {
                seen += 1;
                assert!(shape.x >= 136.);
            }
        }
    }
    assert!(seen > 0);
}

#[test]
fn translated_labels_fit_the_narrowest_stage() {
    for (key, time, label, needed) in [
        ("ai/auto", 2., "scene.auto.check", 118.),
        ("ai/auto", 9., "scene.ctl.once", 61.),
        ("use/auto", 1., "scene.auto.fresh", 108.),
        ("ai/ctl", 2., "scene.ctl.shutdown", 116.),
        ("ai/ctl", 6., "scene.ctl.once", 61.),
        ("ai/all", 10., "scene.ctl.once", 61.),
        ("use/all", 10., "scene.ctl.once", 61.),
        ("use/all", 10., "scene.all.changed", 156.),
        ("ai/acct", 5., "scene.acct.one", 59.),
        ("ai/acct", 5., "scene.acct.fix", 66.),
        ("use/acct", 1., "scene.acct.add", 82.),
        ("ai/work", 9., "scene.work.looking", 110.),
        ("use/work", 1., "scene.work.agent", 160.),
        ("use/all", 8., "scene.work.signin", 61.),
        ("use/work", 1., "scene.work.signin", 61.),
        ("network", 9., "scene.network.local", 111.),
        ("host", 1., "scene.network.local", 111.),
        ("schedule", 2., "scene.schedule.days", 115.),
        ("schedule", 2., "scene.schedule.start", 92.),
        ("schedule", 2., "scene.schedule.stop", 92.),
    ] {
        let frame = Scene::new(key).unwrap().at(time);
        assert!(
            frame.iter().any(|shape| {
                shape.opacity > 0.9
                    && matches!(shape.kind, Kind::Text { value, room, .. }
                        if value == label && room >= needed)
            }),
            "{key} needs {needed} points for {label}"
        );
    }
}
#[test]
fn the_moving_clock_leaves_the_hour_and_status_labels_clear() {
    let scene = Scene::new("schedule").unwrap();
    for (time, baseline) in [(3.8, 152.), (3.4, 214.)] {
        for shape in scene.at(time) {
            if let Kind::Line { points, .. } = shape.kind {
                for pair in points.windows(2) {
                    let [x, y] = pair[0];
                    let [end, bottom] = pair[1];
                    if x == end {
                        assert!(y.min(bottom) >= baseline || y.max(bottom) <= baseline);
                    }
                }
            }
        }
    }
}

#[test]
fn the_sign_in_film_keeps_the_agent_present_and_adds_focus_only_for_the_person() {
    let scene = Scene::new("use/work").unwrap();
    assert_eq!(scene.length, 10.6);
    for (time, line, focus) in [
        (0., "scene.work.login", false),
        (3.5, "scene.work.together", false),
        (4.8, "scene.work.together", true),
        (6.6, "scene.work.together", true),
        (8.5, "scene.work.resume", false),
    ] {
        let frame = scene.at(time);
        let has =
            |test: fn(&Kind<f64>) -> bool| frame.iter().any(|p| p.opacity > 0.9 && test(&p.kind));
        assert!(has(|k| matches!(
            k,
            Kind::Sign {
                name: "pointer",
                colour: "hold",
                ..
            }
        )));
        assert!(has(|k| matches!(k, Kind::Rect { edge: "hold", .. })));
        assert_eq!(has(|k| matches!(k, Kind::Rect { edge: "ink2", .. })), focus);
        for key in [line, "scene.work.agent"] {
            assert!(frame.iter().any(|p|p.opacity>0.9 && matches!(p.kind,Kind::Text{value,..} if value==key)));
        }
    }
}

#[test]
fn the_three_screen_films_show_the_window_tab_and_the_chat_keeps_its_steps() {
    for (key, time) in [("use/work", 6.), ("ai/work", 12.), ("ai/all", 13.)] {
        let frame = Scene::new(key).unwrap().at(time);
        assert!(
            frame
                .iter()
                .any(|p| matches!(p.kind, Kind::Sign { name: "plus", .. }) && p.opacity > 0.9),
            "{key}"
        );
        assert!(
            frame.iter().any(|p| matches!(
                p.kind,
                Kind::Sign {
                    name: "monitor",
                    ..
                }
            ) && p.opacity > 0.9),
            "{key}"
        );
        assert!(
            frame
                .iter()
                .any(|p| matches!(p.kind, Kind::Rect { edge: "hold", .. }) && p.opacity > 0.9),
            "{key}"
        );
        assert!(!frame.iter().any(|p| matches!(
            p.kind,
            Kind::Text {
                value: "scene.all.waiting",
                ..
            }
        ) && p.opacity > 0.9));
    }
}

#[test]
fn ssh_films_have_four_equal_steps_and_keep_the_private_keys_in_place() {
    for key in ["guide/ssh", "use/ssh"] {
        let film = Scene::ready(key).unwrap();
        assert_eq!(film.seen_key(), "scene.ssh");
        assert_eq!(film.length, 13.6);
        assert_eq!(film.steps.len(), 4);
        for i in 0..4 {
            assert!((film.steps[i].0 - i as f32 * 3.4).abs() < 0.001);
            assert!(film.steps[i].1.starts_with("ssh."));
            assert_eq!(film.step(film.still(i)), i);
            assert!(!film.at(film.still(i)).is_empty());
        }
    }
    let usage = Scene::new("use/ssh").unwrap();
    assert!(usage.labels().contains(&"ssh.import"));
    assert!(usage.labels().contains(&"ssh.connect"));
    let film = Scene::new("guide/ssh").unwrap();
    for frame in 0..=136 {
        for shape in film.at(frame as f64 / 10.) {
            match shape.kind {
                Kind::Text {
                    value: "ssh.secret",
                    ..
                } => assert!(shape.x < 200.),
                Kind::Text {
                    value: "ssh.secret_git",
                    ..
                } => assert!((205. ..395.).contains(&shape.x)),
                _ => {}
            }
        }
    }
    assert!(film.labels().contains(&"ssh.public"));
}

#[test]
fn the_chosen_icon_replaces_linux_in_the_card_and_the_sidebar() {
    let film = Scene::ready("icon").unwrap();
    assert_eq!(film.steps.len(), 3);
    let count = |step, name| {
        film.at(film.still(step))
            .iter()
            .filter(|s| matches!(s.kind,Kind::Logo{name:key,..} if key==name))
            .count()
    };
    assert_eq!(count(0, "ubuntu"), 2);
    assert_eq!(count(1, "nginx"), 1);
    assert_eq!(count(2, "nginx"), 2);
    assert_eq!(count(2, "ubuntu"), 0);
}

#[test]
fn the_bag_and_the_engine_version_appear_in_the_same_frame() {
    let film = Scene::ready("container").unwrap();
    for time in [0., 1.2, 1.5, 10.] {
        let frame = film.at(time);
        let mark = frame
            .iter()
            .find(|s| {
                matches!(
                    s.kind,
                    Kind::Logo {
                        name: "podbag",
                        size: 15.,
                        ..
                    }
                )
            })
            .map(|s| s.opacity);
        let version = frame
            .iter()
            .find(|s| {
                matches!(
                    s.kind,
                    Kind::Text {
                        value: "Podbag 0.6.1",
                        ..
                    }
                )
            })
            .map(|s| s.opacity);
        assert_eq!(mark, version);
        if time >= 1.5 {
            assert!(mark.is_some());
        }
    }
}

#[test]
fn the_edit_film_keeps_the_files_on_screen_through_one_restart() {
    let scene = Scene::ready("edit").unwrap();
    assert_eq!(Scene::ready("feature.edit").unwrap().key, scene.key);
    assert_eq!(scene.steps.len(), 4);
    for (step, (start, _)) in scene.steps.iter().enumerate() {
        assert_eq!(*start, 3. * step as f32);
        let frame = serde_json::to_string(&scene.at(scene.still(step))).unwrap();
        assert!(frame.contains("index.html"));
        assert!(frame.contains("ubuntu"));
    }
    let last = serde_json::to_string(&scene.at(11.8)).unwrap();
    assert!(last.contains("127.0.0.1:8080"));
}

#[test]
fn the_podbag_film_adds_the_engine_then_two_containers_and_a_port() {
    let film = Scene::ready("podbag").unwrap();
    assert_eq!(film.steps.len(), 4);
    for step in 0..4 {
        let shapes = film.at(film.still(step));
        for (name, first) in [("ubuntu", 0), ("podbag", 1), ("nginx", 2), ("postgres", 2)] {
            assert_eq!(
                shapes.iter().any(
                    |s| matches!(s.kind, Kind::Logo { name: key, .. } if key == name)
                        && s.opacity > 0.5
                ),
                step >= first
            );
        }
        assert_eq!(
            shapes.iter().any(|s| matches!(
                s.kind,
                Kind::Text {
                    value: "localhost:8080",
                    ..
                }
            ) && s.opacity > 0.5),
            step == 3
        );
    }
}
