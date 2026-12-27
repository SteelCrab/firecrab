use super::*;
use crate::commands::Catalog;
use crate::words::Words;
use std::sync::LazyLock;

static MAC: LazyLock<Catalog> = LazyLock::new(|| {
    Catalog::from_pages("macos", include_str!("../../tests/help/macos-next.txt")).unwrap()
});

fn show(path: &str) -> Film {
    film_for(MAC.command(path).unwrap(), "macos", Words::KO, |_| "…")
}

#[test]
fn a_volume_joins_the_same_sandbox_and_a_deleted_volume_disappears() {
    let film = show("volume attach");
    let Stage::Scene(begin) = film.at(-1.0).stage else {
        panic!()
    };
    let Stage::Scene(end) = film.at(100.0).stage else {
        panic!()
    };
    assert_eq!(begin.links[0].state, LinkState::Dashed);
    assert_eq!(end.links[0].state, LinkState::Joined);
    assert_eq!(end.things[0].note, "/data");
    for (a, b) in begin.things.iter().zip(end.things) {
        assert_eq!(a.key, b.key);
    }
    let Stage::Scene(gone) = show("volume delete").at(f32::INFINITY).stage else {
        panic!()
    };
    assert_eq!(gone.things[0].state, State::Gone);
}

#[test]
fn the_pointer_moves_before_each_press_and_choices_light_in_order() {
    let film = show("vm create");
    assert_eq!(film.steps()[1].from, 1.2);
    let t = film.steps()[1].from;
    let pointer = film.at(t + 0.175).pointer.unwrap();
    assert_eq!(pointer.to, Target::Field(0));
    assert!((pointer.progress - 0.875).abs() < 0.001);
    assert!(!pointer.pressed);
    let Stage::Form { fields, .. } = film.at(t + 0.4).stage else {
        panic!()
    };
    assert_eq!(fields[0].selected, Some(0));
    assert_eq!(fields[0].logo.as_deref(), Some("ubuntu"));
    assert!(fields[1].value.is_empty());
    let t = film.steps()[2].from;
    let Stage::Form { fields, .. } = film.at(t + MOVE + 0.12).stage else {
        panic!()
    };
    assert_eq!(fields[1].value, "de");
    let t = film.steps()[3].from;
    assert!(matches!(
        film.at(t + 0.4).stage,
        Stage::Form {
            run: Press::Down,
            ..
        }
    ));
    let Stage::Terminal { line, out } = film.at(t + 1.9).stage else {
        panic!()
    };
    assert!(line.contains("--name dev"));
    assert!(out.iter().any(|l| l.contains("created")));
}

#[test]
fn seeking_to_any_time_is_deterministic_even_without_a_form() {
    for command in MAC.groups.iter().flat_map(|g| &g.commands) {
        let film = show(&command.path);
        assert_eq!(film.at(f32::NAN), film.at(0.0));
        assert_eq!(film.at(f32::NEG_INFINITY), film.at(0.0));
        assert_eq!(film.at(f32::INFINITY), film.at(film.length()));
        for step in film.steps() {
            assert_eq!(film.at(step.from), film.at(step.from));
            assert!(!step.caption.is_empty());
        }
        let last = film.steps().last().unwrap().from;
        assert!((film.length() - last - END).abs() < 0.001);
        assert!(matches!(film.at(last - 0.1).stage, Stage::Terminal { .. }));
        assert!(matches!(
            film.at(last - ANSWER - 0.1).stage,
            Stage::Form {
                run: Press::Down,
                ..
            }
        ));
    }
}

#[test]
fn a_new_command_gets_a_form_and_line_without_an_invented_result() {
    let mut command = MAC.command("volume create").unwrap().clone();
    command.path = "volume copy".into();
    let sample = film(&command, Words::EN, |_| "…");
    assert!(sample.before.is_none() && sample.after.is_none());
    assert!(matches!(sample.at(0.0).stage, Stage::Form { .. }));
    let Stage::Terminal { line, out } = sample.at(50.0).stage else {
        panic!()
    };
    assert!(line.starts_with("firecrab volume copy"));
    assert!(out.is_empty());
}

#[test]
fn a_check_without_choices_has_time_to_read_the_result() {
    let film = show("vm list");
    assert_eq!(film.length(), 5.0);
    let Stage::Scene(last) = film.at(5.0).stage else {
        panic!()
    };
    assert_eq!(last.table[0][1], "NAME");
    assert_eq!(last.table[1][1], "dev");
}
