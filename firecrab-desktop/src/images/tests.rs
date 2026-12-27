use super::*;

fn first(query: &str) -> Suggestion {
    suggest(query, Place::Any, &[], &[]).remove(0)
}

#[test]
fn references_keep_registry_tags_and_digests() {
    let full = "docker.io/library/nginx:1.27@sha256:0123456789";
    assert_eq!(known(full).unwrap().key, "nginx");
    assert_eq!(first(full).value, full);
    assert_eq!(
        known("mcr.microsoft.com/dotnet/sdk:10.0").unwrap().key,
        "dotnet"
    );
    for text in ["lab/nginx", "registry.test:5000/tools:dev", "x@sha256:1"] {
        assert!(known(text).is_none());
        assert_eq!(
            suggest(text, Place::Any, &[], &[]).last().unwrap().value,
            text
        );
    }
}

#[test]
fn composing_a_korean_word_finds_the_same_images_as_its_initials() {
    for text in [
        "우부",
        "우ㅂ",
        "ㅇㅂㅌ",
        "우분투",
        "우분투",
        "ウブントゥ",
        "乌班图",
    ] {
        assert_eq!(first(text).logo, "ubuntu", "{text}");
    }
    for (query, key) in [("레디스", "redis"), ("파이썬", "python"), ("노드", "node")] {
        assert_eq!(first(query).logo, key);
    }
}

#[test]
fn the_name_comes_before_aliases_and_one_typo_is_allowed_from_four_letters() {
    let hit = first("pOst");
    assert_eq!(&hit.name[hit.ranges[0].clone()], "Post");
    for spelling in ["pytHon", "pyton", "pythonn", "pyhton", "pythxn"] {
        assert_eq!(first(spelling).logo, "python", "{spelling}");
    }
    assert_eq!(Query::new("abc").matches("axc"), None);
    assert!(Query::new("abcde").matches("axcde").is_some());
    assert!(Query::new("abcde").matches("axydz").is_none());
    assert!(Query::new("Linux").name("Rocky Linux").0 == Some(Rank::Word));
}

#[test]
fn suggestions_limit_the_results_and_prefer_local_matches_with_equal_rank() {
    let top = suggest("", Place::Sandbox, &[], &[]);
    assert_eq!(top.len(), 6);
    assert!(
        top.iter()
            .all(|s| known(&s.value).unwrap().kind == Kind::Linux)
    );
    assert_eq!(suggest("", Place::Container, &[], &[]).len(), 6);
    let db = suggest("데이터베이스", Place::Any, &["redis:8".into()], &["ko"]);
    assert_eq!(db.len(), 8);
    assert_eq!(db[0].logo, "redis");
    assert!(db[0].installed);
    assert!(suggest("우분투", Place::Sandbox, &["ubuntu-26.04".into()], &[])[0].installed);
    assert!(!suggest_for("archlinux", Place::Sandbox, &[], &[], "aarch64")[0].fits);
    assert!(suggest_for("archlinux", Place::Sandbox, &[], &[], "x86_64")[0].fits);
}

#[test]
fn container_search_finds_common_korean_words_and_english_names() {
    for (what, name) in [
        ("데이터베이스", "postgres"),
        ("웹 서버", "nginx"),
        ("캐시", "redis"),
        ("mysql", "mysql"),
    ] {
        let rows = suggest(what, Place::Container, &[], &["ko"]);
        assert!(rows.iter().any(|s| s.value.starts_with(name)), "{what}");
    }
    for what in ["가", "☃", "a b", ":", "@", &"🙂".repeat(256)] {
        let _ = suggest(what, Place::Container, &[], &[]);
    }
}

#[test]
fn every_language_can_find_a_database_without_knowing_a_brand() {
    assert_eq!(KINDS.len(), 18);
    for (lang, kinds) in KINDS.iter() {
        let word = kinds[Kind::Database as usize]
            .split_whitespace()
            .next()
            .unwrap();
        let results = suggest(word, Place::Container, &[], &[lang]);
        assert!(
            results
                .iter()
                .any(|s| known(&s.value).unwrap().kind == Kind::Database),
            "{lang} {word}"
        );
    }
    for q in [
        "資料庫",
        "サーバー",
        "web server",
        "base de datos",
        "Datenbank",
        "ฐานข้อมูล",
        "数据库",
        "वेब सर्वर",
    ] {
        assert!(!suggest(q, Place::Container, &[], &[]).is_empty(), "{q}");
    }
}

#[test]
fn an_exact_tag_wins_over_an_installed_variant_and_prefixes_remain_choices() {
    let installed = ["postgres:17-alpine".to_owned()];
    let exact = suggest("postgres:17", Place::Container, &installed, &[]);
    assert_eq!(exact[0].value, "postgres:17");
    assert_eq!(exact[1].value, installed[0]);
    let partial = suggest("postgres:17-a", Place::Container, &installed, &[]);
    assert_eq!(partial[0].value, installed[0]);
    assert_eq!(partial.last().unwrap().value, "postgres:17-a");
}

#[test]
fn a_colon_offers_tags_instead_of_other_names() {
    let rows = suggest("postgres:", Place::Container, &[], &[]);
    assert_eq!(rows[0].value, "postgres:17");
    assert!(rows.len() > 1);
    assert!(rows.iter().all(|row| row.value.starts_with("postgres:")));
    let tagged = suggest(
        "postgres:17",
        Place::Container,
        &["docker.io/library/postgres:17".into()],
        &[],
    );
    assert!(tagged[0].installed);
    assert!(!tagged[1].installed);
    assert_eq!(first("postgres:custom").value, "postgres:custom");
}

#[test]
fn each_logo_is_legible_on_both_backgrounds_in_either_theme() {
    let mut keys = std::collections::BTreeSet::new();
    for image in all() {
        assert!(keys.insert(image.key));
        assert_eq!(known(image.reference).unwrap().key, image.key);
        assert!(logo(image.logo).unwrap().starts_with('M'), "{}", image.logo);
        assert!(image.reference.ends_with(&format!(":{}", image.tags[0])));
        for (dark, bg) in [
            (false, 0xffffff),
            (false, 0xf5f4f0),
            (true, 0x24231e),
            (true, 0x1b1a17),
        ] {
            let a = luminance(bg) + 0.05;
            let b = luminance(color(image.logo, dark)) + 0.05;
            assert!(a.max(b) / a.min(b) >= 3.0, "{}", image.logo);
        }
    }
    assert!(keys.len() >= 70);
    assert!(logo("unknown").is_none());
}
