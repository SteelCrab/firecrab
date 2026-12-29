use super::*;

#[test]
fn every_release_since_desktop_started_has_an_entry() {
    let doc = export();
    assert_eq!(doc["format"], 1);
    let versions = doc["versions"].as_array().unwrap();
    assert!(
        versions
            .iter()
            .any(|v| v["version"] == env!("CARGO_PKG_VERSION")),
        "Add this version to src/news.rs. For repairs only use an empty feature list."
    );
    for line in LOG.lines().filter_map(|s| s.strip_prefix("## [")) {
        let Some((release, _)) = line.split_once("] - ") else {
            continue;
        };
        if number(release) >= Some([0, 5, 0]) {
            assert!(
                versions.iter().any(|v| v["version"] == release),
                "Add {release} to src/news.rs"
            );
        }
    }
    for v in versions {
        let entries = v["features"].as_array().unwrap();
        assert!(entries.len() <= 5);
        for (i, entry) in entries.iter().enumerate() {
            assert!(
                entries[..i]
                    .iter()
                    .all(|previous| previous["film"] != entry["film"])
            );
        }
    }
    let original = &versions[versions.len() - 4..];
    let notes = changelog("0.5.3").unwrap();
    for feature in ["icon", "updates", "Podbag", "separate windows"] {
        assert!(notes.contains(feature), "{feature}");
    }
    assert_eq!(
        original
            .iter()
            .map(|v| v["features"].as_array().unwrap().len())
            .collect::<Vec<_>>(),
        [5, 2, 2, 4]
    );
    for (i, (film, place)) in [
        ("chat", "chat"),
        ("providers", "accounts"),
        ("edit", "overview"),
        ("inside", "terminal"),
        ("ssh", "ssh-keys"),
    ]
    .into_iter()
    .enumerate()
    {
        let feature = &original[0]["features"][i];
        assert_eq!(feature["film"]["key"], film);
        assert_eq!(feature["place"], place);
    }
    let edit = &original[0]["features"][2];
    assert_eq!(edit["film"]["key"], "edit");
    assert_eq!(edit["place"], "overview");
    let film = read::film(&edit["film"], &edit["words"], Words::EN.lang).unwrap();
    assert!(film.words.values().any(|s| s == "index.html"));
    assert!(film.words.values().any(|s| s == "127.0.0.1:8080"));
    let other = &original[0]["other"];
    assert_eq!(other["film"]["key"], "icon");
    assert_eq!(other["place"], "overview");
    assert!(
        original[0]["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["film"] != other["film"])
    );
    let feature = &original[0]["features"][0];
    assert_eq!(
        feature.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["film", "place", "sentence", "title", "words"]
    );
    assert_eq!(feature["place"], "chat");
    assert_eq!(
        original[2]["features"][1]["words"]["ko"]["command.busy"],
        Words::KO.t("command.busy")
    );
    assert_eq!(feature["words"].as_object().unwrap().len(), 18);
    assert_eq!(feature["title"].as_object().unwrap().len(), 18);
    assert_eq!(feature["sentence"].as_object().unwrap().len(), 18);
    let bytes = serde_json::to_vec(&doc).unwrap();
    assert!(bytes.len() <= LIMIT);
    for lang in Lang::available() {
        let editions = read(&bytes, lang).unwrap();
        assert_eq!(editions.len(), versions.len());
        for edition in &editions {
            if edition.version == "0.5.3" {
                for (feature, label) in edition.features.iter().zip(["ai.work", "ai.model"]) {
                    let words = &feature.film.as_ref().unwrap().words;
                    assert!(words.values().any(|value| value == Words { lang }.t(label)));
                    assert!(words.values().all(|value| value != label));
                }
                let other = edition.other.as_ref().unwrap();
                assert_eq!(other.title, Words { lang }.t("feature.icon"));
                assert_eq!(other.place, Some("overview"));
            }
            for (i, item) in edition.features.iter().chain(&edition.other).enumerate() {
                assert!(!item.title.is_empty() && !item.sentence.is_empty());
                // Details is a disclosure on errors, without a destination.
                assert_eq!(
                    item.place.is_some(),
                    !(edition.version == "0.5.1" && i == 1)
                );
                let film = item.film.as_ref().expect("every built-in film must play");
                assert!(film.scene.length <= 10.);
                assert!(!film.scene.at(film.scene.length).is_empty());
            }
        }
    }
}

#[test]
fn release_060_shows_five_features_and_the_regular_account_in_the_notes() {
    let doc = export();
    let versions = doc["versions"].as_array().unwrap();
    let edition = versions.iter().find(|v| v["version"] == "0.6.0").unwrap();
    let features = edition["features"].as_array().unwrap();
    assert_eq!(features.len(), 5);
    for (item, (key, destination)) in features.iter().chain([&edition["other"]]).zip([
        ("usage", "usage"),
        ("kernels", "kernels"),
        ("images", "images"),
        ("menu", "overview"),
        ("keys", "ssh-keys"),
        ("regular", "terminal"),
    ]) {
        assert_eq!(item["film"]["key"], key);
        assert_eq!(item["film"]["length"], 8.);
        assert_eq!(item["place"], destination);
        assert_eq!(place(destination), Some(destination));
        for lang in Lang::available() {
            for field in ["title", "sentence"] {
                let word = format!("news.{key}.{field}");
                assert_eq!(item[field][lang.tag()], lang.get(&word).unwrap());
            }
        }
    }
}

#[test]
fn the_next_version_reads_unreleased_notes_before_it_has_a_date() {
    let [major, minor, patch] = number(CURRENT).unwrap();
    let next = format!("{major}.{minor}.{}", patch + 1);
    let (_, rest) = LOG.split_once("\n## [Unreleased]").unwrap();
    assert_eq!(changelog(&next), rest.split("\n## ").next());
}

#[test]
fn an_untrusted_film_can_never_take_its_text_with_it() {
    let mut doc = export();
    let valid = doc["versions"][0]["features"][0].clone();
    for problem in [
        "count",
        "depth",
        "length",
        "colour",
        "icon",
        "type",
        "number",
        "link",
        "markup",
        "long",
        "other language",
        "shape",
    ] {
        let mut item = valid.clone();
        let scene = &mut item["film"];
        let part = scene["parts"][0].clone();
        match problem {
            "count" => scene["parts"] = json!(vec![part; 401]),
            "depth" => {
                let mut p = part;
                for _ in 0..5 {
                    p = json!({"x":0,"y":0,"scale":1,"opacity":1,"main":true,"type":"group","parts":[p]})
                }
                scene["parts"] = json!([p]);
            }
            "length" => scene["length"] = json!(21),
            "colour" => scene["parts"][0]["fill"] = json!("unknown"),
            "icon" => {
                scene["parts"][0] = json!({"type":"sign","name":"unknown","x":0,"y":0,"scale":1,"opacity":1,"main":true,"colour":"ink","fill":"none","w":20,"h":20,"stroke":2})
            }
            "type" => scene["parts"][0]["type"] = json!("video"),
            "number" => scene["parts"][0]["x"] = json!(1e60),
            "link" => item["words"]["en"]["a"] = json!("https://example.org"),
            "markup" => item["words"]["en"]["a"] = json!("<img>"),
            "other language" => item["words"]["ko"]["a"] = json!("a".repeat(301)),
            "long" => item["words"]["en"]["a"] = json!("a".repeat(301)),
            _ => scene["parts"][0]["x"] = json!({"keys":[]}),
        }
        doc["versions"][0]["other"] = item.clone();
        doc["versions"][0]["features"][0] = item;
        let editions = read(&serde_json::to_vec(&doc).unwrap(), Lang::En).unwrap();
        let first = &editions[0].features[0];
        assert_eq!(first.title, valid["title"]["en"]);
        assert!(first.film.is_none(), "{problem}");
        let other = editions[0].other.as_ref().unwrap();
        assert_eq!(other.title, first.title);
        assert!(other.film.is_none(), "{problem}");
    }
}

#[test]
fn oversized_editions_and_unknown_formats_are_refused() {
    let mut doc = export();
    assert!(read(&vec![b' '; LIMIT + 1], Lang::En).is_none());
    doc["format"] = json!(2);
    assert!(read(&serde_json::to_vec(&doc).unwrap(), Lang::En).is_none());
    doc["format"] = json!(1);
    doc["versions"] = json!(vec![json!({}); 61]);
    assert!(read(&serde_json::to_vec(&doc).unwrap(), Lang::En).is_none());
    assert_eq!(clean("x\n\u{202e}y").unwrap(), "xy");
}
