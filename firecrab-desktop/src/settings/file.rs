//! Read preferences independently. Only the fields the person changed are ours to write.

use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Choice, Pictures, Saved, Settings, Sidebar};

type Object = Map<String, Value>;

#[derive(Clone)]
pub(super) enum Change {
    IgnorePort(String, u16),
    KernelNotice(String, Option<u64>),
    Tip,
    Sandbox(String),
    Language(Choice),
    Pictures(Pictures),
    Rights(String, crate::ai::Rights),
    Icons(crate::identity::Edit),
    Endpoint(String, Option<String>),
    Preferences(Settings, Settings),
}

fn field<'a, T: Deserialize<'a>>(value: &'a Value, key: &str) -> Option<T> {
    T::deserialize(value.get(key)?).ok()
}

fn saved_rights(value: &Value, current: bool) -> Option<crate::ai::Rights> {
    use crate::ai::{Preset, Reach, Rights, Rule};
    let mut rules = Rights::deserialize(value).ok()?;
    if !current && rules[Reach::Screen] == Rule::Ask && rules != Preset::LookOnly.rights() {
        rules[Reach::Screen] = Rule::Allow;
    }
    Some(rules)
}

pub(super) fn read(file: &Path) -> Option<Saved> {
    let data: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let sidebar = &data["sidebar"];
    let width = field::<f64>(sidebar, "width")
        .map(super::width)
        .unwrap_or_else(|| Sidebar::default().width);
    let mut saved = Saved {
        settings: Settings {
            guided: field(&data, "guided").unwrap_or(false),
            tips: field(&data, "tips").unwrap_or(true),
            next_tip: field(&data, "nextTip").unwrap_or_default(),
            chat_width: field::<u16>(&data, "chatWidth")
                .unwrap_or(crate::nav::CHAT_MIN)
                .clamp(crate::nav::CHAT_MIN, crate::nav::CHAT_MAX),
            sidebar: Sidebar {
                width,
                narrow: field(sidebar, "narrow").unwrap_or(false),
            },
            manage_more: field(&data, "manageMore").unwrap_or_default(),
            command_line: field(&data, "commandLine").unwrap_or_default(),
            films: field(&data, "films").unwrap_or(true),
            seen_films: field(&data, "seenFilms").unwrap_or_default(),
            open_films: field(&data, "openFilms").unwrap_or_default(),
            folded_films: field(&data, "foldedFilms").unwrap_or_default(),
        },
        pictures: field(&data, "pictures").unwrap_or_default(),
        language: field(&data, "language"),
        dismissed_kernels: field(&data, "dismissedKernels").unwrap_or_default(),
        ignored_ports: field(&data, "ignoredPorts").unwrap_or_default(),
        edits: field(&data, "edits").unwrap_or_default(),
        last_sandbox: field(&data, "lastSandbox"),
        ai: Default::default(),
        icons: crate::identity::Icons::read(&data["icons"], file.parent()?),
    };
    if let Some(rights) = data["ai"]["rights"].as_object() {
        for (vm, value) in rights {
            if let Some(rules) = saved_rights(value, data["ai"].get("screenRule").is_some()) {
                saved.ai.rights.insert(vm.clone(), rules);
            }
        }
    }
    saved.ai.endpoints = field(&data["ai"], "endpoints").unwrap_or_default();
    Some(saved)
}

fn nested(data: &mut Object, key: &str) -> Object {
    match data.remove(key) {
        Some(Value::Object(values)) => values,
        _ => Object::new(),
    }
}

fn preferences(data: &mut Object, before: Settings, after: Settings) {
    if before.guided != after.guided {
        data.insert("guided".into(), after.guided.into());
    }
    if before.tips != after.tips {
        data.insert("tips".into(), after.tips.into());
    }
    if before.next_tip != after.next_tip {
        data.insert("nextTip".into(), after.next_tip.into());
    }
    if before.manage_more != after.manage_more {
        data.insert("manageMore".into(), after.manage_more.into());
    }
    if before.command_line != after.command_line {
        data.insert("commandLine".into(), after.command_line.into());
    }
    if before.films != after.films {
        data.insert("films".into(), after.films.into());
    }
    if before.chat_width != after.chat_width {
        data.insert("chatWidth".into(), after.chat_width.into());
    }
    if before.sidebar != after.sidebar {
        let mut sidebar = nested(data, "sidebar");
        if before.sidebar.width != after.sidebar.width {
            sidebar.insert("width".into(), after.sidebar.width.into());
        }
        if before.sidebar.narrow != after.sidebar.narrow {
            sidebar.insert("narrow".into(), after.sidebar.narrow.into());
        }
        data.insert("sidebar".into(), Value::Object(sidebar));
    }
    guides(data, "openFilms", &before.open_films, &after.open_films);
    guides(data, "seenFilms", &BTreeSet::new(), &after.seen_films);
    guides(
        data,
        "foldedFilms",
        &before.folded_films,
        &after.folded_films,
    );
}

fn guides(data: &mut Object, field: &str, before: &BTreeSet<String>, after: &BTreeSet<String>) {
    if before == after {
        return;
    }
    // Another view may have changed a different guide since this one opened.
    let mut entries = match data.remove(field) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    entries.retain(|v| {
        v.as_str()
            .is_none_or(|key| !before.contains(key) || after.contains(key))
    });
    for key in after.difference(before) {
        if !entries.iter().any(|v| v == key) {
            entries.push(key.clone().into());
        }
    }
    data.insert(field.into(), Value::Array(entries));
}

#[derive(Default)]
pub(super) struct Pending(Mutex<VecDeque<Change>>);

impl Pending {
    pub fn rights(&self) -> crate::ai::Settings {
        let mut pending = crate::ai::Settings::default();
        let changes = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for change in changes.iter() {
            if let Change::Rights(vm, rights) = change {
                pending.rights.insert(vm.clone(), *rights);
            }
        }
        pending
    }

    pub fn writing(&self) -> bool {
        !self.0.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub fn push(&self, change: Change) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(change);
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        // Keep failed writes in order without blocking a face while the disk is busy.
        loop {
            let next = self
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .front()
                .cloned();
            let Some(change) = next else { return Ok(()) };
            save(file, change)?;
            self.0.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        }
    }
}

static WRITING: Mutex<()> = Mutex::new(());

pub(super) fn icons(file: &Path, edit: crate::identity::Edit) -> io::Result<()> {
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    save(file, Change::Icons(edit))
}

fn lock_settings(folder: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    let lock = fs::File::open(folder)?;
    #[cfg(windows)]
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("settings.lock"))?;
    lock.lock()?;
    Ok(lock)
}

// Compare and replace under the same interprocess lock used by all other preferences.
pub(super) fn replace_edit(
    file: &Path,
    id: &str,
    before: Option<&super::edits::Entry>,
    after: Option<&super::edits::Entry>,
) -> io::Result<bool> {
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let _lock = lock_settings(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let mut data = match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Object::new(),
        Err(e) => return Err(e),
        Ok(bytes) => serde_json::from_slice(&bytes)?,
    };
    let mut edits = nested(&mut data, "edits");
    let current = edits
        .get(id)
        .map(super::edits::Entry::deserialize)
        .transpose()?;
    if current.as_ref() != before {
        return Ok(false);
    }
    if let Some(entry) = after {
        edits.insert(id.into(), json!(entry));
    } else {
        edits.remove(id);
    }
    data.insert("edits".into(), edits.into());
    write(file, &data, false)?;
    Ok(true)
}

fn save(file: &Path, change: Change) -> io::Result<()> {
    let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let _lock = lock_settings(folder)?;
    let auto = matches!(
        change,
        Change::Tip
            | Change::Sandbox(_)
            | Change::KernelNotice(_, None)
            | Change::Icons(crate::identity::Edit::Forget(_))
    );
    let (mut data, backup) = match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Object::new(), false),
        Err(error) => return Err(error),
        Ok(bytes) => match serde_json::from_slice::<Object>(&bytes) {
            Ok(data) => (data, false),
            Err(_) if auto => return Ok(()),
            Err(_) => (Object::new(), !bytes.iter().all(u8::is_ascii_whitespace)),
        },
    };
    let mut unused = vec![];
    match change {
        Change::Icons(edit) => {
            let mut icons = nested(&mut data, "icons");
            let before = icons.len();
            unused = edit.apply(folder, &mut icons)?;
            if auto && icons.len() == before {
                return Ok(());
            }
            data.insert("icons".into(), Value::Object(icons));
        }
        Change::Tip => {
            if !matches!(
                data.get("language"),
                None | Some(Value::Null | Value::String(_))
            ) {
                return Ok(());
            }
            let n = data.get("nextTip").and_then(Value::as_u64).unwrap_or(0);
            data.insert("nextTip".into(), n.wrapping_add(1).into());
        }
        Change::KernelNotice(id, at) => {
            let mut closed = nested(&mut data, "dismissedKernels");
            if let Some(at) = at {
                closed.insert(id, at.into());
            } else {
                closed.remove(&id);
            }
            if !closed.is_empty() {
                data.insert("dismissedKernels".into(), closed.into());
            }
        }
        Change::IgnorePort(id, port) => {
            let mut ignored = nested(&mut data, "ignoredPorts");
            let mut ports: BTreeSet<u16> = ignored
                .get(&id)
                .and_then(|v| BTreeSet::deserialize(v).ok())
                .unwrap_or_default();
            ports.insert(port);
            ignored.insert(id, json!(ports));
            data.insert("ignoredPorts".into(), ignored.into());
        }
        Change::Sandbox(id) => {
            data.insert("lastSandbox".into(), id.into());
        }
        Change::Language(choice) => {
            data.insert("language".into(), choice.tag().into());
        }
        Change::Pictures(mode) => {
            data.insert("pictures".into(), json!(mode));
        }
        Change::Endpoint(key, url) => {
            let mut ai = nested(&mut data, "ai");
            let mut endpoints = nested(&mut ai, "endpoints");
            if let Some(url) = url {
                endpoints.insert(key, url.into());
            } else {
                endpoints.remove(&key);
            }
            ai.insert("endpoints".into(), Value::Object(endpoints));
            data.insert("ai".into(), Value::Object(ai));
        }
        Change::Rights(vm, rules) => {
            let mut ai = nested(&mut data, "ai");
            let mut rights = nested(&mut ai, "rights");
            if !ai.contains_key("screenRule") {
                for value in rights.values_mut() {
                    if let Some(row) = saved_rights(value, false) {
                        *value = json!(row);
                    }
                }
                ai.insert("screenRule".into(), json!(2));
            }
            rights.insert(vm, json!(rules));
            ai.insert("rights".into(), Value::Object(rights));
            data.insert("ai".into(), Value::Object(ai));
        }
        Change::Preferences(before, after) => preferences(&mut data, before, after),
    }
    write(file, &data, backup)?;
    for old in unused {
        crate::identity::Picture::remove(folder, &old);
    }
    Ok(())
}

fn write(file: &Path, data: &Object, backup: bool) -> io::Result<()> {
    let unique = getrandom::u64().map_err(|_| io::ErrorKind::Other)?;
    let next = file.with_extension(format!("{}.{unique:x}.tmp", std::process::id()));
    let mut out = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&next)?;
    let result = (|| {
        out.write_all(&serde_json::to_vec_pretty(&data)?)?;
        drop(out);
        if backup {
            preserve(file)?;
        }
        fs::rename(&next, file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(next);
    }
    result
}

fn preserve(file: &Path) -> io::Result<()> {
    let mut backup = file.as_os_str().to_owned();
    backup.push(".bak");
    let mut index = 0;
    loop {
        let mut name = backup.clone();
        if index > 0 {
            name.push(format!(".{index}"));
        }
        match OpenOptions::new().write(true).create_new(true).open(&name) {
            Ok(reservation) => {
                drop(reservation);
                return fs::rename(file, &name).inspect_err(|_| {
                    let _ = fs::remove_file(name);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => index += 1,
            Err(e) => return Err(e),
        }
    }
}
