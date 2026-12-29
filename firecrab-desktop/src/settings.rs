//! What the app remembers between two starts, in one small file for all its faces.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::lang::{Choice, Lang};
use crate::nav::{WIDTH_DEFAULT, WIDTH_MAX, WIDTH_MIN};
use crate::words::Words;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// The guide was finished or skipped.
    pub guided: bool,
    /// Show a tip at each start.
    pub tips: bool,
    /// The place of the tip for the next start.
    pub next_tip: usize,
    pub sidebar: Sidebar,
    pub chat_width: u16,
    pub manage_more: bool,
    pub command_line: bool,
    pub films: bool,
    /// AI guides already played, shared between the three views.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub seen_films: std::collections::BTreeSet<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub folded_films: std::collections::BTreeSet<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub open_films: std::collections::BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sidebar {
    #[serde(deserialize_with = "sidebar_width")]
    pub width: u16,
    pub narrow: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            width: WIDTH_DEFAULT,
            narrow: false,
        }
    }
}

fn sidebar_width<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u16, D::Error> {
    Ok(width(f64::deserialize(input)?))
}

fn width(value: f64) -> u16 {
    (value.round() as u16).clamp(WIDTH_MIN, WIDTH_MAX)
}

impl Settings {
    pub fn folded(&self, key: &str) -> bool {
        self.folded_films.contains(key)
            || self.seen_films.contains(key) && !self.open_films.contains(key)
    }

    pub fn fold(&mut self, key: String, folded: bool) {
        if folded {
            self.open_films.remove(&key);
            self.folded_films.insert(key);
        } else {
            self.folded_films.remove(&key);
            self.open_films.insert(key);
        }
    }

    pub fn autoplay(&self, path: &str) -> bool {
        self.films && !self.seen_films.contains(path) && !reduced_motion()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            guided: false,
            tips: true,
            next_tip: 0,
            sidebar: Sidebar::default(),
            chat_width: crate::nav::CHAT_MIN,
            manage_more: false,
            command_line: false,
            films: true,
            seen_films: Default::default(),
            folded_films: Default::default(),
            open_films: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pictures {
    Text,
    Graphics,
    #[default]
    #[serde(other)]
    Auto,
}

#[derive(Clone, Default)]
struct Saved {
    dismissed_kernels: std::collections::BTreeMap<String, u64>,
    ignored_ports: std::collections::HashMap<String, std::collections::BTreeSet<u16>>,
    edits: std::collections::HashMap<String, edits::Entry>,
    settings: Settings,
    pictures: Pictures,
    language: Option<String>,
    last_sandbox: Option<String>,
    ai: crate::ai::Settings,
    icons: crate::identity::Icons,
}

mod edits;
mod file;
pub use edits::Claim;
mod writer;
use file::Change;

mod motion;
pub(crate) use motion::{Motion, reduced_motion};

/// The settings and where they are kept.
#[derive(Clone)]
pub struct Store {
    writer: Option<std::sync::Arc<writer::Writer>>,
    /// `None`: only in memory.
    file: Option<PathBuf>,
    now: Saved,
    stamp: Option<(SystemTime, u64)>,
    pending: std::sync::Arc<file::Pending>,
    temporary: Option<Choice>,
}

impl Store {
    /// The settings of this user.
    pub fn open() -> Self {
        match folder() {
            Some(folder) => Self::at(folder.join("firecrab-desktop").join("settings.json")),
            None => Self::memory(Settings::default()),
        }
    }

    pub fn at(file: PathBuf) -> Self {
        let stamp = stamp(&file);
        let now = file::read(&file).unwrap_or_default();
        Self {
            writer: None,
            file: Some(file),
            stamp,
            pending: Default::default(),
            temporary: None,
            now,
        }
    }

    pub fn memory(now: Settings) -> Self {
        Self {
            writer: None,
            file: None,
            stamp: None,
            pending: Default::default(),
            temporary: None,
            now: Saved {
                settings: now,
                ..Saved::default()
            },
        }
    }

    /// For sample data: as if the guide was seen before. Nothing is written.
    pub fn sample() -> Self {
        Self::memory(Settings {
            guided: true,
            ..Settings::default()
        })
    }

    pub(crate) fn dismissed_kernels(&self) -> &std::collections::BTreeMap<String, u64> {
        &self.now.dismissed_kernels
    }

    pub(crate) fn remember_kernel_notice(&mut self, id: &str, at: Option<u64>) {
        if let Some(at) = at {
            self.now.dismissed_kernels.insert(id.into(), at);
        } else {
            self.now.dismissed_kernels.remove(id);
        }
        self.save(Change::KernelNotice(id.into(), at));
    }

    pub(crate) fn ignored_ports(&self, id: &str) -> impl Iterator<Item = u16> {
        self.now
            .ignored_ports
            .get(id)
            .into_iter()
            .flatten()
            .copied()
    }

    pub(crate) fn ignored_port(&self, id: &str, port: u16) -> bool {
        self.now
            .ignored_ports
            .get(id)
            .is_some_and(|ports| ports.contains(&port))
    }

    pub(crate) fn ignore_port(&mut self, id: &str, port: u16) {
        if self
            .now
            .ignored_ports
            .entry(id.into())
            .or_default()
            .insert(port)
        {
            self.save(Change::IgnorePort(id.into(), port));
        }
    }

    pub fn refresh(&mut self) -> bool {
        let Some(file) = &self.file else { return false };
        let stamp = stamp(file);
        if stamp == self.stamp || stamp.is_none() || self.pending.writing() {
            return false;
        }
        let Some(mut saved) = file::read(file) else {
            return false;
        };
        saved
            .settings
            .seen_films
            .append(&mut self.now.settings.seen_films);
        self.now = saved;
        self.stamp = stamp;
        true
    }

    pub fn get(&self) -> &Settings {
        &self.now.settings
    }

    pub(crate) fn data_folder(&self) -> Option<&Path> {
        self.file.as_ref()?.parent()
    }

    pub fn icons(&self) -> &crate::identity::Icons {
        &self.now.icons
    }

    pub fn set_icon(
        &mut self,
        target: &crate::identity::Target,
        art: Option<crate::identity::Art>,
    ) -> std::io::Result<()> {
        let art = art.filter(|a| *a != target.default);
        if let Some(file) = &self.file {
            file::icons(
                file,
                crate::identity::Edit::Set(target.key.clone(), art.clone()),
            )?;
        }
        self.now.icons.set(&target.key, art);
        Ok(())
    }

    pub(crate) fn forget_icons(&mut self, vm: &str) -> std::io::Result<()> {
        if let Some(file) = &self.file {
            file::icons(file, crate::identity::Edit::Forget(vm.to_owned()))?;
        }
        self.now.icons.forget(vm);
        Ok(())
    }

    pub fn ai(&self) -> &crate::ai::Settings {
        &self.now.ai
    }

    pub(crate) fn disk_ai(&self) -> Option<crate::ai::Settings> {
        // A write can finish and leave the queue while we are reading the old file.
        let pending = self.pending.rights();
        let mut settings = file::read(self.file.as_ref()?)?.ai;
        settings.rights.extend(pending.rights);
        Some(settings)
    }

    pub(crate) fn set_endpoint(&mut self, key: String, value: Option<String>) {
        if let Some(url) = &value {
            self.now.ai.endpoints.insert(key.clone(), url.clone());
        } else {
            self.now.ai.endpoints.remove(&key);
        }
        self.save(Change::Endpoint(key, value));
    }

    pub fn set_ai_rights(&mut self, vm: &str, rights: crate::ai::Rights) {
        self.now.ai.rights.insert(vm.into(), rights);
        self.save(Change::Rights(vm.into(), rights));
    }

    pub fn language(&self) -> Choice {
        self.temporary
            .or_else(|| {
                self.now
                    .language
                    .as_deref()
                    .and_then(Choice::of)
                    .filter(|choice| !matches!(choice, Choice::Lang(lang) if !lang.installed()))
            })
            .unwrap_or_default()
    }

    pub fn use_language(&mut self, choice: Option<Choice>) {
        self.temporary = choice;
    }

    pub fn words(&self) -> Words {
        Words {
            lang: self.language().lang(),
        }
    }

    pub fn terminal_words(&self) -> (Words, bool) {
        let words = self.words();
        if words.lang == Lang::Ar && self.temporary != Some(Choice::Lang(Lang::Ar)) {
            (Words::EN, true)
        } else {
            (words, false)
        }
    }

    pub(crate) fn last_sandbox(&self) -> Option<String> {
        self.now.last_sandbox.clone()
    }

    pub(crate) fn remember_sandbox(&self, id: &str) {
        self.save(Change::Sandbox(id.to_owned()));
    }

    pub fn set_language(&mut self, choice: Choice) {
        self.temporary = None;
        self.now.language = Some(choice.tag().into());
        self.save(Change::Language(choice));
    }

    pub fn pictures(&self) -> Pictures {
        self.now.pictures
    }

    pub fn set_pictures(&mut self, pictures: Pictures) {
        self.now.pictures = pictures;
        self.save(Change::Pictures(pictures));
    }

    pub(crate) fn advance_tip(&mut self) {
        self.now.settings.next_tip = self.now.settings.next_tip.wrapping_add(1);
        self.save(Change::Tip);
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.now.settings.clone();
        change(&mut self.now.settings);
        self.now
            .settings
            .seen_films
            .extend(before.seen_films.iter().cloned());
        let width = &mut self.now.settings.chat_width;
        *width = (*width).clamp(crate::nav::CHAT_MIN, crate::nav::CHAT_MAX);
        let sidebar = &mut self.now.settings.sidebar;
        sidebar.width = sidebar.width.clamp(WIDTH_MIN, WIDTH_MAX);
        if before != self.now.settings {
            self.save(Change::Preferences(before, self.now.settings.clone()));
        }
    }

    fn save(&self, change: Change) {
        let Some(file) = &self.file else { return };
        self.pending.push(change);
        if let Some(send) = self.writer.as_ref().and_then(|writer| writer.send.as_ref()) {
            if send.send(()).is_ok() {
                return;
            }
        } else if self.pending.save(file).is_ok() {
            return;
        }
        eprintln!("{}", self.words().t("settings.save_failed"));
    }
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let data = file.metadata().ok()?;
    Some((data.modified().ok()?, data.len()))
}

/// Where programs keep their settings on this system.
pub fn folder() -> Option<PathBuf> {
    let var = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library").join("Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_marker_never_turns_a_custom_read_only_row_into_full_access() {
        use crate::ai::{Preset, Reach, Rule};
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut own = Preset::Ask.rights();
        own[Reach::Screen] = Rule::Ask;
        let data = json!({"ai":{"screenRule":3,"rights":{"custom":own}}});
        std::fs::write(&file, data.to_string()).unwrap();
        let mut store = Store::at(file.clone());
        assert_eq!(store.disk_ai().unwrap().rights["custom"], own);
        store.set_ai_rights("other", Preset::All.rights());
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["ai"]["screenRule"], 3);
        assert_eq!(saved["ai"]["rights"]["custom"], json!(own));
    }

    #[test]
    fn the_first_rights_write_upgrades_every_old_row_and_two_writers_keep_custom_view_only() {
        use crate::ai::{Preset, Reach, Rule};
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut old = Preset::Ask.rights();
        old[Reach::Screen] = Rule::Ask;
        let mut custom = old;
        custom[Reach::File] = Rule::Allow;
        let look = Preset::LookOnly.rights();
        let data =
            json!({"ai":{"rights":{"look":look,"ask":old,"custom":custom,"future":["unknown"]}}});
        std::fs::write(&file, data.to_string()).unwrap();
        let mut first = Store::at(file.clone());
        let mut second = Store::at(file.clone());
        let initial = first.disk_ai().unwrap();
        assert_eq!(initial.rights["ask"], Preset::Ask.rights());
        assert_eq!(initial.rights["look"], look);
        assert_eq!(initial.rights["custom"][Reach::Screen], Rule::Allow);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), data.to_string());
        first.set_ai_rights("personal", custom);
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["ai"]["screenRule"], 2);
        assert_eq!(saved["ai"]["rights"]["custom"][0], "Allow");
        assert_eq!(saved["ai"]["rights"]["future"], json!(["unknown"]));
        second.set_ai_rights("second", old);
        let final_rows = Store::at(file).disk_ai().unwrap().rights;
        assert_eq!(final_rows["personal"], custom);
        assert_eq!(final_rows["second"], old);
        assert_eq!(final_rows["look"], look);
        assert_eq!(final_rows["ask"], Preset::Ask.rights());
    }

    #[test]
    fn queued_rights_win_over_the_file_even_after_a_write_fails() {
        use crate::ai::Preset;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut store = Store::at(file.clone());
        store.set_ai_rights("1", Preset::All.rights());
        store
            .pending
            .push(Change::Rights("1".into(), Preset::Approve.rights()));
        store
            .pending
            .push(Change::Rights("1".into(), Preset::LookOnly.rights()));
        let mut other = Store::at(file.clone());
        other.set_ai_rights("2", Preset::Approve.rights());
        let check = || {
            let settings = store.disk_ai().unwrap();
            assert_eq!(settings.rights["1"], Preset::LookOnly.rights());
            assert_eq!(settings.rights["2"], Preset::Approve.rights());
        };
        check();
        assert!(store.pending.save(&file.join("unwritable")).is_err());
        check();
        store.pending.save(&file).unwrap();
        assert!(!store.pending.writing());
        check();
    }

    fn place(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("firecrab-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder.join("deep").join("settings.json")
    }

    #[test]
    fn old_settings_gain_the_sidebar_and_remember_the_first_showing() {
        let file = place("sidebar");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"guided":true}"#).unwrap();
        let mut store = Store::at(file.clone());
        assert!(store.get().films);
        assert_eq!(store.get().sidebar, Sidebar::default());
        store.change(|s| {
            s.seen_films.insert("vm start".into());
            s.manage_more = true;
            s.command_line = true;
            s.sidebar = Sidebar {
                width: 12,
                narrow: true,
            };
        });
        let mut next = Store::at(file);
        assert!(!next.get().autoplay("vm start"));
        assert_eq!(
            next.get().sidebar,
            Sidebar {
                width: 180,
                narrow: true
            }
        );
        assert!(next.get().manage_more);
        assert!(next.get().command_line);
        next.change(|s| s.films = false);
        assert!(!next.get().autoplay("vm stop"));
        for (value, width) in [(-1, 180), (299, 299), (90000, 320)] {
            let sidebar: Sidebar =
                serde_json::from_value(serde_json::json!({"width":value})).unwrap();
            assert_eq!(sidebar.width, width);
            assert!(!sidebar.narrow);
        }
    }

    #[test]
    fn preferences_from_a_newer_version_survive_a_change() {
        let file = place("future");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"future":{"value":12},"language":"ko"}"#).unwrap();
        Store::at(file.clone()).change(|s| s.guided = true);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved["future"]["value"], 12);
        assert_eq!(saved["language"], "ko");
    }

    #[test]
    fn the_next_start_remembers() {
        let file = place("remembers");
        let mut store = Store::at(file.clone());
        assert_eq!(store.get(), &Settings::default());
        store.change(|now| now.guided = true);
        // Another face changes something else in between.
        Store::at(file.clone()).change(|now| now.tips = false);
        store.change(|now| now.next_tip = 3);
        let last = Settings {
            guided: true,
            tips: false,
            next_tip: 3,
            ..Settings::default()
        };
        assert_eq!(Store::at(file.clone()).get(), &last);
        let mut files: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "settings.json",
                #[cfg(windows)]
                "settings.lock",
            ]
        );
    }

    #[test]
    fn the_picture_choice_survives_another_view_and_unknown_choices_use_auto() {
        let file = place("pictures");
        let mut store = Store::at(file.clone());
        for (mode, word) in [
            (Pictures::Text, "text"),
            (Pictures::Graphics, "graphics"),
            (Pictures::Auto, "auto"),
        ] {
            store.set_pictures(mode);
            Store::at(file.clone()).change(|now| now.guided = true);
            assert_eq!(Store::at(file.clone()).pictures(), mode);
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            assert_eq!(json["pictures"], word);
        }
        std::fs::write(&file, r#"{"guided":true,"pictures":"other"}"#).unwrap();
        let mut next = Store::at(file.clone());
        assert!(next.get().guided);
        assert_eq!(next.pictures(), Pictures::Auto);
        next.set_language(Choice::Lang(Lang::Ko));
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved["pictures"], "other");
    }

    #[test]
    fn a_broken_file_survives_the_automatic_tip_update() {
        let file = place("preserved");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        for data in ["", "{broken", r#"{"language":{},"future":{"flag":true}}"#] {
            std::fs::write(&file, data).unwrap();
            let store = Store::at(file.clone());
            assert_eq!(store.language(), Choice::System);
            let _ = crate::hints::Hints::new(store);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), data);
        }
    }

    #[test]
    fn a_missing_dictionary_uses_the_system_and_keeps_the_saved_tag() {
        let file = place("unavailable");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        for lang in [Lang::Ja, Lang::Ar, Lang::Vi] {
            let tag = lang.tag();
            std::fs::write(&file, serde_json::json!({"language":tag}).to_string()).unwrap();
            let mut store = Store::at(file.clone());
            let available = Lang::available().any(|l| l == lang);
            assert_eq!(
                store.language(),
                if available {
                    Choice::Lang(lang)
                } else {
                    Choice::System
                }
            );
            store.set_pictures(Pictures::Text);
            let data: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            assert_eq!(data["language"], tag);
            store.use_language(Some(Choice::Lang(lang)));
            assert_eq!(store.words().lang, lang);
        }
    }

    #[test]
    fn a_mistyped_setting_does_not_reset_the_other_preferences() {
        let file = place("mistyped");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"guided":true,"language":"ko","sidebar":{"width":267,"narrow":"future","extra":9},"tips":"sometimes","nextTip":5,"future":1}"#).unwrap();
        let mut store = Store::at(file.clone());
        assert!(store.get().guided);
        assert_eq!(store.language(), Choice::Lang(Lang::Ko));
        assert_eq!(store.get().sidebar.width, 267);
        assert!(store.get().tips);
        store.change(|s| s.sidebar.width = 238);
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(
            data,
            serde_json::json!({"guided":true,"language":"ko","sidebar":{"width":238,"narrow":"future","extra":9},"tips":"sometimes","nextTip":5,"future":1})
        );
    }

    #[test]
    fn choosing_a_language_preserves_a_broken_file_and_its_previous_backups() {
        let file = place("backup");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let old = file.with_extension("json.bak");
        let older = file.with_extension("json.bak.1");
        std::fs::write(&old, "old").unwrap();
        std::fs::write(&older, "older").unwrap();
        std::fs::write(&file, "{incomplete").unwrap();
        let mut store = Store::at(file.clone());
        store.set_language(Choice::Lang(Lang::Ko));
        assert_eq!(Store::at(file.clone()).language(), Choice::Lang(Lang::Ko));
        assert_eq!(std::fs::read_to_string(old).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(older).unwrap(), "older");
        assert_eq!(
            std::fs::read_to_string(file.with_extension("json.bak.2")).unwrap(),
            "{incomplete"
        );
    }

    #[test]
    fn an_empty_file_accepts_the_first_choice_without_a_backup() {
        let file = place("empty");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        Store::at(file.clone()).set_pictures(Pictures::Text);
        assert_eq!(Store::at(file.clone()).pictures(), Pictures::Text);
        assert!(!file.with_extension("json.bak").exists());
    }

    #[test]
    fn a_broken_file_is_a_first_start_and_an_older_one_is_not() {
        let file = place("broken");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\"guided\": tr").unwrap();
        assert_eq!(Store::at(file.clone()).get(), &Settings::default());
        std::fs::write(&file, "{\"guided\": true, \"color\": \"red\"}").unwrap();
        let store = Store::at(file);
        assert!(store.get().guided && store.get().tips);
    }

    #[test]
    fn a_failed_save_reaches_the_face_in_its_own_language() {
        use crate::session::{Jobs, Msg, News, Session};
        use std::sync::{Arc, mpsc};

        let file = place("notify");
        std::fs::create_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
        std::fs::write(file.parent().unwrap(), "").unwrap();
        let (tx, rx) = mpsc::channel();
        let jobs = Jobs::Threads {
            send: Arc::new(move |message| {
                let _ = tx.send(message);
            }),
            refresh: mpsc::channel().0,
        };
        let mut store = Store::at(file).for_jobs(&jobs);
        store.set_language(Choice::Lang(Lang::Ko));
        assert_eq!(store.language(), Choice::Lang(Lang::Ko));
        drop(store);
        let failure = rx.try_recv().unwrap();
        assert!(matches!(failure, Msg::SaveFailed));
        let mut session = Session::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Words::KO,
        );
        let notices = session.apply(failure);
        assert!(
            matches!(notices.as_slice(), [News::Said(text, true)] if text == "선택을 저장하지 못했습니다.")
        );
    }

    #[test]
    fn two_views_keep_their_own_languages_and_each_others_seen_guides() {
        let file = place("views");
        let mut a = Store::at(file.clone());
        let mut b = Store::at(file.clone());
        a.set_language(Choice::Lang(Lang::En));
        b.set_language(Choice::Lang(Lang::Ko));
        for (view, guide) in [(&mut a, "scene.acct"), (&mut b, "scene.all")] {
            view.change(|s| {
                s.seen_films.insert(guide.into());
            });
        }
        assert_eq!(a.words(), Words::EN);
        let saved = Store::at(file);
        assert_eq!(saved.words(), Words::KO);
        assert_eq!(saved.get().seen_films.len(), 2);
    }

    #[test]
    fn folding_a_card_keeps_the_choices_of_the_other_view() {
        let file = place("folds");
        let mut first = Store::at(file.clone());
        let mut second = Store::at(file.clone());
        first.change(|s| s.fold("scene.network".into(), true));
        second.change(|s| s.fold("scene.volume".into(), true));
        first.change(|s| s.fold("scene.network".into(), false));
        let saved = Store::at(file);
        assert_eq!(saved.get().folded_films, ["scene.volume".into()].into());
        assert!(saved.get().seen_films.is_empty());
    }

    #[test]
    fn the_app_works_where_nothing_can_be_written() {
        let file = place("closed");
        std::fs::create_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
        // A file where the folder should be.
        std::fs::write(file.parent().unwrap(), "").unwrap();
        let mut store = Store::at(file);
        store.change(|now| now.guided = true);
        assert!(store.get().guided);
    }
}

#[cfg(test)]
mod sharing;
