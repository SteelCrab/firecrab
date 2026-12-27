use crate::scene::{Films, KEYS, Scene};
use crate::words::Words;
use serde_json::{Value, json};

pub(super) fn known(key: &str) -> bool {
    let Some(name) = key.strip_prefix("scene.") else {
        return false;
    };
    KEYS.iter().any(|k| k.strip_prefix("ai/") == Some(name))
}

pub(super) fn can_fold(key: &str) -> bool {
    known(key)
        || key
            .strip_prefix("scene.")
            .is_some_and(|name| KEYS.contains(&name) && !name.contains('/'))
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
