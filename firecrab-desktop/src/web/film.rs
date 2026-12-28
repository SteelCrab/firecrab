//! Only the demonstration goes to the browser. Never use values from a live form.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::Command;
use crate::demo::{self, Scene, Stage, State, ThingKind};
use crate::lang::Lang;
use crate::plans::Control;
use crate::words::Words;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Watch {
    pub path: String,
    #[serde(default)]
    pub played: bool,
    pub folded: Option<bool>,
}

pub(super) fn translated(w: Words, key: &str) -> &'static str {
    w.lang.get(key).or_else(|| Lang::En.get(key)).unwrap_or("")
}

pub(super) fn control(kind: Control) -> &'static str {
    match kind {
        Control::Cards => "cards",
        Control::Chips => "chips",
        Control::List => "list",
        Control::Search => "search",
        Control::Folder => "folder",
        Control::Text => "text",
        Control::When => "when",
    }
}

fn scene(scene: Scene, w: Words) -> Value {
    let things: Vec<_> = scene.things.iter().map(|thing| {
        let note = if thing.note.is_empty() && thing.kind == ThingKind::Sandbox && thing.state == State::Off {
            w.t("state.off")
        } else {
            &thing.note
        };
        json!({"key":thing.key, "kind":format!("{:?}",thing.kind), "state":format!("{:?}",thing.state),
            "name":thing.name,"note":note,"logo":thing.logo})
    }).collect();
    let links: Vec<_> = scene
        .links
        .iter()
        .map(|link| json!({"from":link.from,"to":link.to,"state":format!("{:?}",link.state)}))
        .collect();
    json!({"things":things,"links":links,"table":scene.table})
}

pub(super) fn story(command: &Command, w: Words, autoplay: bool) -> Value {
    let film = demo::film(command, w, |key| translated(w, key));
    let steps: Vec<_> = film.steps().iter().enumerate().map(|(i, step)| {
        let end = film.steps().get(i + 1).map_or(film.length(), |next| next.from);
        // The last picture of each step includes the whole input or answer.
        let mut item = json!({"from": step.from, "end":end, "caption":step.caption});
        match film.at(end - 0.001).stage {
            Stage::Scene(data) => item["scene"] = scene(data, w),
            Stage::Form { fields, .. } => {
                if let Some(f) = fields.into_iter().find(|f| f.active) {
                    item["field"] = json!({"label":f.label, "name":f.field, "control":control(f.control),
                        "value":f.value,"choices":f.choices,"selected":f.selected, "logo":f.logo});
                }
            }
            Stage::Terminal { line, out } => {
                item["line"] = line.into();
                item["out"] = json!(out);
            }
        }
        item
    }).collect();
    json!({"steps":steps,"length":film.length(),"duration":w.seconds(film.length().round() as u32),
        "autoplay":autoplay})
}
