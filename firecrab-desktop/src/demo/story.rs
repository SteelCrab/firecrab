use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::commands::{Choice, Command, Form};
use crate::distro::Distro;
use crate::plans::{self, Asked, Control, When};
use crate::words::Words;

use super::{ANSWER, CLICK, END, Film, MOVE, Scene, Shown, Step, ThingKind};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Story {
    values: BTreeMap<String, String>,
    choices: BTreeMap<String, Vec<(String, String)>>,
    out: Vec<String>,
    before: Option<Scene>,
    after: Option<Scene>,
}

static STORIES: LazyLock<BTreeMap<String, Story>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("films.json")).expect("invalid command demonstrations")
});

/// The command's own labels and help come from Words. The lookup supplies
/// captions and choice names from the same language as those labels.
pub fn film<'a>(command: &Command, words: Words, text: impl Fn(&str) -> &'a str) -> Film {
    film_for(command, std::env::consts::OS, words, text)
}

/// Also used to preview a saved catalog from another system.
pub fn film_for<'a>(
    command: &Command,
    system: &str,
    words: Words,
    text: impl Fn(&str) -> &'a str,
) -> Film {
    let path = &command.path;
    let variant = format!("{system}:{path}");
    let key = if STORIES.contains_key(&variant) {
        &variant
    } else {
        path
    };
    let story = STORIES.get(key);
    let mut form = Form::new(command);
    if let Some(story) = story {
        story.fill(&mut form);
    } else {
        preview(&mut form);
    }
    let before = story.and_then(|s| s.before.clone());
    let mut after = story.and_then(|s| s.after.clone());
    let out = story.map(|s| s.out.clone()).unwrap_or_default();
    if let Some(scene) = &mut after
        && let Some(table) = scene.things.iter_mut().find(|t| t.kind == ThingKind::Table)
    {
        table.name = command.name(words).into();
        scene.table = out
            .iter()
            .map(|line| line.split('\t').map(String::from).collect())
            .collect();
    }
    let mut steps = Vec::new();
    let mut fields = Vec::new();
    let mut time = 0.0;
    if before.is_some() {
        steps.push(Step {
            from: time,
            caption: text(&format!("demo.{key}.before")).into(),
        });
        time += 1.2;
    }
    for ask in plans::asked(&form) {
        let field = ask.field;
        let shown = display(&form, ask, words, &text);
        let help = field.help(words).trim();
        let caption = if help.is_empty() || help == shown.label {
            shown.label.clone()
        } else {
            format!("{} · {help}", shown.label)
        };
        steps.push(Step {
            from: time,
            caption,
        });
        time += if matches!(ask.control, Control::Text | Control::Search) {
            1.5
        } else {
            1.2
        };
        fields.push(shown);
    }
    steps.push(Step {
        from: time,
        caption: text("demo.run").into(),
    });
    let end = if after.is_some() { END } else { 0.0 };
    let length = (time + MOVE + CLICK + ANSWER + end).max(5.0);
    if after.is_some() {
        steps.push(Step {
            from: length - END,
            caption: text(&format!("demo.{key}.after")).into(),
        });
    }
    Film {
        steps,
        before,
        fields,
        line: form.line().shown_for(system == "windows"),
        out,
        after,
        length,
    }
}

impl Story {
    fn fill(&self, form: &mut Form) {
        for field in &mut form.command.fields {
            // Older versions use <ID> for the same sandbox choice.
            let name = match field.name.as_str() {
                "<ID>" if self.values.contains_key("<VM>") => "<VM>",
                "[NAME]" if form.command.path == "network create" => "--name",
                "--subnet" if form.command.path == "network create" => "--subnet-cidr",
                name => name,
            };
            if let Some(value) = self.values.get(name) {
                field.value.clone_from(value);
                if let Some(choices) = self.choices.get(name) {
                    field.choices = choices
                        .iter()
                        .map(|(value, name)| Choice {
                            value: value.clone(),
                            name: name.clone(),
                            detail: String::new(),
                        })
                        .collect();
                }
            }
        }
    }
}

// Future commands have no sample state or output. Only use their own metadata.
fn preview(form: &mut Form) {
    let values: Vec<_> = plans::asked(form)
        .into_iter()
        .map(|ask| {
            let f = ask.field;
            let value = f
                .default
                .clone()
                .or_else(|| f.choices.first().map(|c| c.value.clone()))
                .unwrap_or_else(|| {
                    if f.kind.flag() {
                        "true".into()
                    } else {
                        f.placeholder.clone()
                    }
                });
            (f.name.clone(), value)
        })
        .collect();
    for (field, value) in values {
        form.set(&field, value);
    }
}

fn display<'a>(
    form: &Form,
    ask: Asked<'_>,
    words: Words,
    text: &impl Fn(&str) -> &'a str,
) -> Shown {
    let field = ask.field;
    let show = |value: &str| -> String {
        match (field.name.as_str(), value) {
            ("--action", "start") => text("power.on").into(),
            ("--action", "stop") => text("power.off").into(),
            ("--keep", "mac") => text("conflict.here").into(),
            ("--keep", "sandbox") => text("conflict.there").into(),
            ("--template", image) => Distro::of(image).name,
            _ => value.into(),
        }
    };
    let mut choices: Vec<_> = ask.of.iter().map(|v| show(v)).collect();
    let mut value = show(&field.shown());
    if ask.control == Control::When
        && let Some(when) = When::read(form)
    {
        value = format!("{} {}", text(when.days.key()), when.time);
    }
    if matches!(ask.control, Control::Cards | Control::List) {
        choices = field.choices.iter().map(|c| show(&c.name)).collect();
        if choices.is_empty() {
            choices.push(value.clone());
        }
    }
    let selected = choices.iter().position(|v| *v == value);
    let logo = if ask.control == Control::Cards {
        Some(Distro::of(&field.value).logo.key().to_owned())
    } else {
        None
    };
    Shown {
        field: field.name.clone(),
        label: field.label(words).into(),
        control: ask.control,
        value,
        choices,
        selected,
        active: false,
        logo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Catalog;
    use std::collections::BTreeSet;

    #[test]
    fn every_example_uses_real_fields_and_the_line_of_a_valid_form() {
        let names: serde_json::Value =
            serde_json::from_str(include_str!("../commands/names.json")).unwrap();
        let mut seen = BTreeSet::new();
        for (system, pages) in [
            ("macos", include_str!("../../tests/help/macos-next.txt")),
            ("macos", include_str!("../../tests/help/macos-0.4.3.txt")),
            ("windows", include_str!("../../tests/help/windows.txt")),
            ("linux", include_str!("../../tests/help/linux.txt")),
        ] {
            let catalog = Catalog::from_pages(system, pages).unwrap();
            for command in catalog.groups.iter().flat_map(|g| &g.commands) {
                let path = &command.path;
                let variant = format!("{system}:{path}");
                for key in [path, &variant] {
                    if key == &variant && !STORIES.contains_key(key) {
                        continue;
                    }
                    let story = STORIES.get(key).unwrap_or_else(|| panic!("missing {key}"));
                    let mut form = Form::new(command);
                    story.fill(&mut form);
                    for (name, value) in &story.values {
                        let name = match name.as_str() {
                            "<VM>" if form.field(name).is_none() => "<ID>",
                            "--name" if form.field("[NAME]").is_some() => "[NAME]",
                            "--subnet-cidr" if form.field("--subnet").is_some() => "--subnet",
                            _ => name,
                        };
                        assert_eq!(form.value(name), value, "{system} {key} {name}");
                    }
                    assert!(
                        form.check(),
                        "{system} {key} {:?}",
                        form.fields()
                            .iter()
                            .filter(|f| f.problem.is_some())
                            .map(|f| &f.name)
                            .collect::<Vec<_>>()
                    );
                    if key == &variant || !STORIES.contains_key(&variant) {
                        let film = film_for(command, system, Words::EN, |_| "…");
                        assert_eq!(film.line, form.line().shown_for(system == "windows"));
                        assert_eq!(film.fields.len(), plans::asked(&form).len());
                        assert!((5.0..=10.0).contains(&film.length()), "{key}");
                        assert!(film.after.is_some());
                        if command.kind == crate::commands::Kind::Read {
                            assert!(film.before.is_none());
                            assert!(!film.after.as_ref().unwrap().table.is_empty(), "{key}");
                        }
                        for scene in film.before.iter().chain(&film.after) {
                            assert!((1..=3).contains(&scene.things.len()));
                            assert!(scene.links.iter().all(|l| l.from < scene.things.len()
                                && l.to < scene.things.len()
                                && l.from != l.to));
                            let keys: BTreeSet<_> = scene.things.iter().map(|s| &s.key).collect();
                            assert_eq!(keys.len(), scene.things.len());
                        }
                    }
                    seen.insert(key.clone());
                }
            }
        }
        for name in names["commands"].as_array().unwrap() {
            assert!(seen.contains(name["path"].as_str().unwrap()), "{name}");
        }
        assert_eq!(seen, STORIES.keys().cloned().collect());
    }
}
