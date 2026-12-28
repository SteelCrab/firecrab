use crate::scene::{Films, KEYS, Scene};
use crate::words::Words;
use serde_json::{Value, json};

pub(super) fn known(key: &str) -> bool {
    let Some(name) = key.strip_prefix("scene.") else {
        return false;
    };
    name == "ssh"
        || KEYS
            .iter()
            .any(|k| *k == name || k.strip_prefix("ai/") == Some(name))
            && !name.contains('/')
}

impl Films {
    pub(super) fn revision(self) -> u8 {
        self.accounts as u8 | (u8::from(!self.folder) << 2)
    }
}

pub(super) fn data(words: Words, films: Option<Films>) -> Value {
    let mut scenes = json!({});
    let mut labels = json!({});
    for key in [
        "scene.card.structure",
        "scene.card.usage",
        "scene.card.again",
        "scene.card.play",
        "scene.card.pause",
        "scene.card.fold",
        "scene.card.both",
        "scene.card.step",
    ] {
        labels[key] = words.t(key).into();
    }
    for scene in KEYS.into_iter().filter_map(|key| match films {
        None => Scene::ready(key),
        Some(films) => films.scene(key, true),
    }) {
        for key in scene.labels() {
            labels[key] = words.t(key).into();
        }
        let key = scene.key;
        scenes[key] = json!(scene);
    }
    let mut answer = json!({"lang":words.lang.tag(),"scenes":scenes,"labels":labels});
    if let Some(films) = films {
        answer["films_rev"] = films.revision().into();
    }
    answer
}

#[cfg(test)]
#[test]
fn the_account_guide_supplies_a_translated_week() {
    let films = Films {
        accounts: crate::scene::Accounts::One,
        folder: true,
    };
    let result = data(Words::EN, Some(films));
    assert_eq!(
        result["labels"]["ai.gauge.week"],
        Words::EN.t("ai.gauge.week")
    );
}
