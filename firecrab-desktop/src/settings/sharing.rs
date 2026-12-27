use super::*;
use std::fs;

#[test]
fn a_field_with_the_wrong_type_does_not_erase_other_choices() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"tips":42,"guided":true,"language":"ko","sidebar":{"narrow":"no","width":212.5},"films":{},"future":[4]}"#).unwrap();
    let mut store = Store::at(file.clone());
    assert_eq!(store.words(), Words::KO);
    assert!(store.get().guided && store.get().tips && store.get().films);
    assert_eq!(
        store.get().sidebar,
        Sidebar {
            narrow: false,
            width: 213
        }
    );
    store.change(|s| s.films = false);
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(raw["future"][0], 4);
}

#[test]
fn a_failed_write_is_kept_through_the_next_successful_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut store = Store::at(file.clone());
    fs::create_dir(&file).unwrap();
    store.change(|s| s.guided = true);
    store.change(|s| s.sidebar.narrow = true);
    fs::remove_dir(&file).unwrap();
    fs::write(
        &file,
        r#"{"tips":false,"language":"ko","sidebar":{"width":260}}"#,
    )
    .unwrap();
    store.change(|s| s.next_tip = 9);
    let read = Store::at(file);
    assert!(read.get().guided && read.get().sidebar.narrow);
    assert!(!read.get().tips);
    assert_eq!(read.get().sidebar.width, 260);
    assert_eq!(read.words(), Words::KO);
    assert_eq!(read.get().next_tip, 9);
}

#[test]
fn simultaneous_views_keep_every_film_and_leave_unrelated_files_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let other = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&other, "untouched").unwrap();
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for i in 0..8 {
            let mut store = Store::at(file.clone());
            let barrier = &start;
            scope.spawn(move || {
                barrier.wait();
                store.change(|s| {
                    s.seen_films.insert(i.to_string());
                });
            });
        }
    });
    assert_eq!(Store::at(file).get().seen_films.len(), 8);
    assert_eq!(fs::read_to_string(other).unwrap(), "untouched");
}

#[test]
fn refresh_joins_films_and_does_not_reload_unchanged_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut first = Store::at(file.clone());
    first.change(|s| {
        s.seen_films.insert("first".into());
    });
    fs::write(&file, r#"{"films":false,"seenFilms":["second"]}"#).unwrap();
    assert!(first.refresh());
    assert!(!first.get().films);
    assert!(!first.refresh());
    assert_eq!(first.get().seen_films.len(), 2);
    first.change(|s| s.guided = true);
    assert_eq!(Store::at(file).get().seen_films.len(), 2);
}

#[test]
fn an_unknown_language_type_keeps_newer_preferences_after_a_tip() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"language":{},"future":{"flag":true}}"#).unwrap();
    let store = Store::at(file.clone());
    assert_eq!(store.language(), Choice::System);
    let _ = crate::hints::Hints::new(store);
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(raw["future"]["flag"], true);
}
