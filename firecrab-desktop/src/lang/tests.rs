use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn keys(tag: &str) -> BTreeMap<String, String> {
    let data = FILES.iter().find(|(name, _)| *name == tag).unwrap().1;
    serde_json::from_str(data).unwrap()
}

fn fields(text: &str) -> Vec<&str> {
    let mut names = vec![];
    for part in text.split('{').skip(1) {
        let (key, _) = part.split_once('}').unwrap();
        assert!(!key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_'));
        names.push(key);
    }
    assert_eq!(names.len(), text.matches('}').count(), "{text}");
    names.sort();
    names
}

#[test]
fn every_translation_has_the_same_fields_and_the_right_plural_forms() {
    use Lang::*;
    let en = keys("en");
    for &(tag, _) in FILES {
        let lang = Lang::of(tag).unwrap();
        assert_eq!(lang.tag(), tag);
        let forms = match lang {
            Ar => "zero one two few many other",
            Pl | Ru => "one few many",
            Fr | It | Es | PtBr => "one many other",
            Ja | Ko | ZhHans | ZhHant | Id | Vi | Th => "other",
            _ => "one other",
        };
        let units = match lang {
            Ar => "days weeks months years",
            Es | It | PtBr | De | Pl | Ru => "months years",
            Fr => "years",
            _ => "",
        };
        let mut actual = keys(tag);
        let mut check = |key: &str, source: &str| {
            let text = actual.remove(key).unwrap_or_else(|| panic!("{tag}: {key}"));
            assert!(
                !text.trim().is_empty() && unicode_normalization::is_nfc(&text),
                "{tag}: {key}"
            );
            let mut expected = fields(source);
            let mut got = fields(&text);
            if let Some((_, form)) = key.split_once('#') {
                expected.dedup();
                got.dedup();
                if matches!(form, "one" | "two" | "zero") && !got.contains(&"count") {
                    expected.retain(|name| *name != "count");
                }
            }
            assert_eq!(expected, got, "{tag}: {key}");
        };
        for (key, source) in &en {
            if let Some(base) = key.strip_suffix("#other") {
                for form in forms.split_whitespace() {
                    check(&format!("{base}#{form}"), source);
                }
            } else if !key.contains('#') {
                check(key, source);
            }
        }
        for unit in units.split_whitespace() {
            let key = format!("unit.{unit}");
            for form in forms.split_whitespace() {
                check(&format!("{key}#{form}"), &en[&key]);
            }
        }
        assert!(actual.is_empty(), "{tag}: {actual:?}");
    }
}

fn collect(path: &Path, text: &mut String) {
    for item in std::fs::read_dir(path).unwrap() {
        let item = item.unwrap().path();
        if item.is_dir() {
            collect(&item, text);
        } else if item.extension().is_some_and(|ext| ext == "rs") && !item.ends_with("tests.rs") {
            text.push_str(&std::fs::read_to_string(item).unwrap());
            text.push('\n');
        }
    }
}

#[test]
fn all_labels_have_text_and_every_text_has_a_reader() {
    let mut src = String::from(include_str!("../commands/names.json"));
    collect(Path::new("src"), &mut src);
    let known: BTreeSet<String> = keys("en")
        .into_keys()
        .map(|name| name.split('#').next().unwrap().to_string())
        .collect();
    // Some keys come from records in the offline catalogs.
    let mut indexed = BTreeSet::new();
    for image in crate::images::all() {
        indexed.insert(format!("image.{}.about", image.key));
    }
    for app in crate::guest::apps::shelf().unwrap() {
        indexed.insert(app.kind.into());
    }
    let plans: BTreeMap<String, crate::plans::Plan> =
        serde_json::from_str(include_str!("../plans/plans.json")).unwrap();
    for (path, plan) in plans {
        use crate::plans::Control;
        if !matches!(path.as_str(), "shell" | "host show")
            && plan
                .ask
                .iter()
                .any(|a| matches!(a.control, Control::Cards | Control::List))
        {
            indexed.insert(format!("plan.{path}.none"));
        }
    }
    let films: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("../demo/films.json")).unwrap();
    for (path, film) in films {
        for stage in ["before", "after"] {
            if !film[stage].is_null() {
                indexed.insert(format!("demo.{path}.{stage}"));
            }
        }
    }
    let desktop = include_str!("../../packaging/firecrab-desktop.desktop");
    assert!(
        desktop
            .lines()
            .any(|line| line.strip_prefix("Comment=")
                == Some(keys("en")["desktop.comment"].as_str()))
    );
    indexed.insert("desktop.comment".into());
    for key in &indexed {
        assert!(known.contains(key), "missing text {key}");
    }
    for key in &known {
        assert!(
            src.contains(&format!("\"{key}\"")) || indexed.contains(key),
            "unused text {key}"
        );
    }
    for call in [".t(", ".fill(", ".count(", ".of(", ": Text ="] {
        for after in src.split(call).skip(1) {
            if let Some(rest) = after.trim_start().strip_prefix('"') {
                let key = rest.split('"').next().unwrap();
                assert!(known.contains(key), "missing text {key}");
            }
        }
    }
}

#[test]
fn system_languages_skip_dictionaries_that_have_not_been_installed() {
    for (lang, tag, _) in LANGUAGES {
        let preferred = Lang::preferred(["unavailable", tag, "ko", "en"]);
        let expected = if Lang::available().any(|l| l == lang) {
            lang
        } else {
            Lang::Ko
        };
        assert_eq!(preferred, expected);
    }
}

#[test]
fn system_languages_match_whole_tags_and_scripts() {
    for (tags, lang) in [
        ("en_US.UTF-8 POSIX C", Lang::En),
        ("pt pt-BR pt_PT", Lang::PtBr),
        ("in in_ID id", Lang::Id),
        ("zh zh-CN zh-Hans-SG", Lang::ZhHans),
        ("zh-TW zh-HK zh_MO zh-Hant-CA", Lang::ZhHant),
    ] {
        for tag in tags.split_whitespace() {
            assert_eq!(Lang::of(tag), Some(lang), "{tag}");
        }
    }
    for tag in ["hi-Latn", "hi-Latn-IN", "kok", "korea", ""] {
        assert_eq!(Lang::of(tag), None);
    }
    for (lang, tag, name) in LANGUAGES {
        assert_eq!(lang.tag(), tag);
        assert_eq!(lang.name(), name);
        assert_eq!(Lang::of(tag), Some(lang));
    }
}

#[test]
fn whole_numbers_use_their_own_plural_forms() {
    use Lang::*;
    for (lang, values, forms) in [
        (
            Ar,
            &[0, 1, 2, 3, 10, 11, 99, 100, 102, 103, 111][..],
            "zero one two few few many many other other few many",
        ),
        (
            Pl,
            &[0, 1, 2, 4, 5, 12, 14, 21, 22, 112],
            "many one few few many many many many few many",
        ),
        (
            Ru,
            &[0, 1, 2, 5, 11, 12, 21, 23, 101, 111],
            "many one few many many many one few one many",
        ),
        (Fr, &[0, 1, 2, 1_000_000], "one one other many"),
        (Hi, &[0, 1, 2], "one one other"),
        (PtBr, &[0, 1, 2], "one one other"),
        (Ko, &[0, 1, 2], "other other other"),
        (En, &[0, 1, 2], "other one other"),
    ] {
        assert!(
            values
                .iter()
                .map(|&n| lang.plural(n))
                .eq(forms.split_whitespace()),
            "{lang:?}"
        );
    }
}

#[test]
fn account_buttons_use_add_and_a_short_code_confirmation() {
    for (tag, add) in [("de", "Hinzufügen"), ("it", "Aggiungi"), ("ru", "Добавить")] {
        assert_eq!(keys(tag)["ai.add"], add);
    }
    assert_eq!(keys("ko")["ai.confirm_code"], "확인");
    assert_eq!(keys("en")["ai.confirm_code"], "OK");
}

#[test]
fn provider_hints_have_only_two_meanings_in_every_language() {
    use crate::{
        ai::{Provider, SignIn},
        words::Words,
    };
    for &(tag, _) in FILES {
        let words = Words {
            lang: Lang::of(tag).unwrap(),
        };
        for p in Provider::ALL {
            let sign = p.entry().sign_in;
            let key = if sign == SignIn::Key {
                "ai.api_key"
            } else {
                "ai.login"
            };
            assert_eq!(sign.label(words), words.t(key), "{tag} {p:?}");
        }
    }
}
