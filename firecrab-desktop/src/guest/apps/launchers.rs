//! Native launchers and their allow-list live under a caller-supplied menu folder.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::super::shell::{Lack, Place, clean, nonce, quote};
use super::{App, Apps, Problem, valid_id};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Menu {
    Linux,
    Mac,
    Windows,
}

impl Menu {
    pub fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Launcher {
    #[serde(default)]
    key: Option<String>,
    #[serde(skip)]
    name_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_id: Option<String>,
    pub vm: String,
    pub id: String,
    pub name: String,
    pub package: Option<String>,
}

pub(super) fn key(vm: &str, id: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{vm}\0{id}")))[..16].into()
}

impl Launcher {
    pub(super) fn belongs_to(&self, vm: &Place) -> bool {
        self.vm_id
            .as_ref()
            .map_or(self.vm == vm.name, |id| *id == vm.id)
    }

    fn target(&self) -> &str {
        self.vm_id.as_deref().unwrap_or(&self.vm)
    }

    pub(super) fn key(&self) -> String {
        if let Some(key) = &self.key {
            return key.clone();
        }
        let target = if self.name_key {
            &self.vm
        } else {
            self.target()
        };
        key(target, &self.id)
    }

    fn title(&self) -> String {
        let name: String = clean(&self.name)
            .chars()
            .take(60)
            .map(|c| if r#"/\:*?"<>|"#.contains(c) { ' ' } else { c })
            .collect();
        let name = name.trim_matches(['.', ' ']);
        let vm: String = self.vm.chars().take(32).collect();
        format!("{name} ({vm})")
    }

    fn file(&self, menu: Menu) -> String {
        let key = self.key();
        match menu {
            Menu::Linux => format!("firecrab-{key}.desktop"),
            Menu::Mac => format!("{}-{key}.app", self.title()),
            Menu::Windows => format!("{}-{key}.lnk", self.title()),
        }
    }
}

pub struct Launchers {
    root: PathBuf,
    exe: PathBuf,
    menu: Menu,
}

fn io(error: io::Error) -> Problem {
    Lack::from(error).into()
}

fn if_present<T>(result: io::Result<T>) -> Result<Option<T>, Problem> {
    match result {
        Ok(item) => Ok(Some(item)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io(err)),
    }
}

// A single unreadable menu entry must not hide the rest of the launchers.
fn readable<T>(entry: io::Result<T>) -> Option<T> {
    match entry {
        Ok(item) => Some(item),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            eprintln!(
                "firecrab-desktop: {}: {err}",
                crate::words::Words::EN.t("word.menu")
            );
            None
        }
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), Problem> {
    let mut new = OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        new.mode(0o600);
    }
    let mut f = new.open(path).map_err(io)?;
    if let Err(err) = f.write_all(bytes).and_then(|_| f.sync_all()) {
        let _ = fs::remove_file(path);
        return Err(io(err));
    }
    Ok(())
}

fn plain(path: &Path, folder: bool) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() })
}

fn desktop_value(text: &str) -> String {
    text.replace('\\', "\\\\")
}
fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl Launchers {
    pub fn new(root: PathBuf, exe: PathBuf, menu: Menu) -> Result<Self, Problem> {
        let path = exe.to_str().ok_or(Problem::Invalid)?;
        if !root.is_absolute()
            || !exe.is_absolute()
            || path.chars().any(char::is_control)
            || path.contains("/AppTranslocation/")
        {
            return Err(Problem::Invalid);
        }
        fs::create_dir_all(&root).map_err(io)?;
        if !plain(&root, true) {
            return Err(Problem::Invalid);
        }
        Ok(Self { root, exe, menu })
    }

    fn record(&self, item: &Launcher) -> PathBuf {
        self.root.join(format!(".firecrab-{}.json", item.key()))
    }

    fn present(&self, item: &Launcher) -> bool {
        plain(
            &self.root.join(item.file(self.menu)),
            self.menu == Menu::Mac,
        )
    }

    pub fn list(&self) -> Result<Vec<Launcher>, Problem> {
        let mut items = self.records()?;
        items.retain(|item| self.present(item));
        Ok(items)
    }

    fn records(&self) -> Result<Vec<Launcher>, Problem> {
        if !plain(&self.root, true) {
            return Err(Problem::Invalid);
        }
        let mut rows = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(io)? {
            let Some(entry) = readable(entry) else {
                continue;
            };
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if !(file.starts_with(".firecrab-")
                && file.ends_with(".json")
                && readable(entry.metadata())
                    .is_some_and(|meta| meta.is_file() && meta.len() <= 8192))
            {
                continue;
            }
            let Some(data) = readable(fs::read(entry.path())) else {
                continue;
            };
            let Ok(mut row) = serde_json::from_slice::<Launcher>(&data) else {
                continue;
            };
            // Older records used the name even when they already carried an ID.
            if let Some(key) = &row.key {
                if key.len() != 16 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    continue;
                }
            } else {
                row.name_key = entry.path() != self.record(&row);
            }
            if valid_id(&row.id)
                && valid_id(&row.vm)
                && valid_id(row.target())
                && entry.path() == self.record(&row)
            {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| (&a.vm, &a.id).cmp(&(&b.vm, &b.id)));
        Ok(rows)
    }

    pub fn resolve(&self, vm: &str, id: &str) -> Result<Launcher, Problem> {
        if !valid_id(vm) || !valid_id(id) {
            return Err(Problem::Invalid);
        }
        let list = self.list()?;
        let mut matches = list.into_iter().filter(|p| {
            p.id == id && (p.target() == vm || p.vm == vm || p.previous.as_deref() == Some(vm))
        });
        let item = matches.next().ok_or(Problem::Missing)?;
        if matches.next().is_some() {
            return Err(Problem::Missing);
        }
        Ok(item)
    }

    fn lock(&self) -> Result<fs::File, Problem> {
        super::super::lock_file(&self.root.join(".firecrab-menu.lock")).map_err(io)
    }

    fn open_for(&self, vm: &Place, id: &str) -> Result<Launcher, Problem> {
        let _lock = self.lock()?;
        let item = self
            .list()?
            .into_iter()
            .find(|p| p.id == id && p.belongs_to(vm))
            .ok_or(Problem::Missing)?;
        self.refresh(&item, vm)
    }

    pub(crate) fn open_from(
        &self,
        name: &str,
        candidates: &[Place],
        id: &str,
    ) -> Result<Launcher, Problem> {
        let _lock = self.lock()?;
        let item = self.resolve(name, id)?;
        let mut matches = candidates.iter().filter(|vm| item.belongs_to(vm));
        let vm = matches.next().ok_or(Problem::Missing)?;
        if matches.next().is_some() || vm.id.is_empty() {
            return Err(Problem::Missing);
        }
        self.refresh(&item, vm)
    }

    pub(crate) fn repair(&self, vms: &[Place]) -> Result<(), Problem> {
        if self.list()?.is_empty() {
            return Ok(());
        }
        let _lock = self.lock()?;
        // An interrupted migration can leave both records. Keep a real pin
        // first, preferring the original name-based pin when both still exist.
        let mut items = self.records()?;
        items.sort_by_cached_key(|item| (!self.present(item), !item.name_key));
        let mut kept = std::collections::HashSet::new();
        for item in items {
            let mut matches = vms.iter().filter(|vm| item.belongs_to(vm));
            let Some(vm) = matches.next() else {
                continue;
            };
            if matches.next().is_some() {
                continue;
            }
            let present = self.present(&item);
            let identity = (&vm.id, item.id.clone());
            let result = if kept.contains(&identity) {
                if present {
                    self.remove_entry(&item)
                } else {
                    if_present(fs::remove_file(self.record(&item))).map(drop)
                }
            } else if present {
                self.refresh(&item, vm).map(|_| {
                    kept.insert(identity);
                })
            } else {
                continue;
            };
            if let Err(error) = result {
                eprintln!(
                    "firecrab-desktop: {}: {}",
                    item.id,
                    crate::words::Words::EN.t(error.key().unwrap_or("guest.failed"))
                );
            }
        }
        Ok(())
    }

    fn refresh(&self, old: &Launcher, vm: &Place) -> Result<Launcher, Problem> {
        if !valid_id(&vm.id) || !valid_id(&vm.name) {
            return Err(Problem::Invalid);
        }
        if old.vm_id.is_some() && old.key.is_some() && old.vm == vm.name {
            return Ok(old.clone());
        }
        let mut item = old.clone();
        item.key = Some(old.key());
        item.name_key = false;
        item.vm_id = Some(vm.id.clone());
        if old.vm != vm.name {
            item.previous = Some(old.vm.clone());
            item.vm.clone_from(&vm.name);
        }
        let mut app = App::default();
        let path = self.root.join(old.file(self.menu));
        if self.menu == Menu::Linux {
            let text = fs::read_to_string(&path).map_err(io)?;
            app.categories = text
                .lines()
                .find_map(|line| line.strip_prefix("Categories="))
                .unwrap_or_default()
                .split(';')
                .filter(|s| valid_id(s))
                .map(str::to_owned)
                .collect();
        }
        self.install(&item, &app, Some(old))?;
        if self.menu == Menu::Windows && old.file(self.menu) != item.file(self.menu) {
            self.remove_file(old)?;
        }
        Ok(item)
    }

    pub fn put(&self, vm: &Place, app: &App) -> Result<(), Problem> {
        if !valid_id(&vm.name)
            || !valid_id(&vm.id)
            || !valid_id(&app.id)
            || !plain(&self.root, true)
        {
            return Err(Problem::Invalid);
        }
        let _lock = self.lock()?;
        let mut item = Launcher {
            key: None,
            name_key: false,
            previous: None,
            vm: vm.name.clone(),
            vm_id: Some(vm.id.clone()),
            id: app.id.clone(),
            name: clean(&app.name),
            package: app.package.clone(),
        };
        item.key = Some(item.key());
        if let Some(old) = self
            .list()?
            .into_iter()
            .find(|p| (p.belongs_to(vm) || p.vm == item.vm) && p.id == item.id)
        {
            if old.belongs_to(vm) {
                return self.refresh(&old, vm).map(drop);
            }
            self.remove_entry(&old)?;
        }
        self.install(&item, app, None)
    }

    fn install(&self, item: &Launcher, app: &App, old: Option<&Launcher>) -> Result<(), Problem> {
        let record = self.record(item);
        let target = self.root.join(item.file(self.menu));
        let same_file = old.is_some_and(|o| o.file(self.menu) == item.file(self.menu));
        let same_record = old.is_some_and(|o| o.key() == item.key());
        if !same_record && record.try_exists().map_err(io)?
            || !same_file && target.try_exists().map_err(io)?
        {
            return Err(Problem::Busy);
        }
        let data = serde_json::to_vec(item).map_err(|_| Problem::Invalid)?;
        let temp = record.with_extension(nonce()?);
        write(&temp, &data)?;
        if self.menu == Menu::Mac
            && let Some(old) = old
        {
            // Dock bookmarks track the bundle directory. Move that directory
            // first and replace only its script and plist.
            let previous = self.root.join(old.file(self.menu));
            let result = (|| {
                if !same_file {
                    fs::rename(&previous, &target).map_err(io)?;
                }
                let updated = self
                    .mac(&target, item, true)
                    .and_then(|()| fs::rename(&temp, &record).map_err(io));
                if updated.is_err() && !same_file {
                    let _ = fs::rename(&target, &previous);
                }
                updated
            })();
            if result.is_err() {
                let _ = fs::remove_file(temp);
            }
            return result;
        }
        let tmp = self.root.join(format!(
            ".{}.{}",
            nonce()?,
            match self.menu {
                Menu::Mac => "app",
                Menu::Windows => "lnk",
                Menu::Linux => "tmp",
            }
        ));
        let result = match self.menu {
            Menu::Linux => self.linux(&tmp, item, app),
            Menu::Mac => self.mac(&tmp, item, false),
            Menu::Windows => self.windows(&tmp, item),
        }
        .and_then(|()| fs::rename(&tmp, &target).map_err(io));
        if let Err(e) = result {
            self.discard(&tmp);
            let _ = fs::remove_file(temp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&temp, &record) {
            let _ = fs::remove_file(temp);
            if !same_file {
                self.discard(&target);
            }
            return Err(io(e));
        }
        Ok(())
    }

    fn discard(&self, path: &Path) {
        if self.menu == Menu::Mac {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }

    pub fn remove(&self, vm: &Place, id: &str) -> Result<(), Problem> {
        let _lock = self.lock()?;
        for item in self
            .list()?
            .iter()
            .filter(|item| item.id == id && item.belongs_to(vm))
        {
            self.remove_entry(item)?;
        }
        Ok(())
    }

    fn remove_entry(&self, item: &Launcher) -> Result<(), Problem> {
        self.remove_file(item)?;
        if_present(fs::remove_file(self.record(item)))?;
        Ok(())
    }

    fn remove_file(&self, item: &Launcher) -> Result<(), Problem> {
        let target = self.root.join(item.file(self.menu));
        if_present(match self.menu {
            Menu::Mac => fs::remove_dir_all(target),
            _ => fs::remove_file(target),
        })?;
        Ok(())
    }

    pub fn remove_sandbox(&self, vm: &Place) -> Result<(), Problem> {
        for p in self.list()?.into_iter().filter(|p| p.belongs_to(vm)) {
            self.remove(vm, &p.id)?;
        }
        Ok(())
    }

    pub(super) fn remove_package(&self, vm: &Place, package: &str) -> Result<(), Problem> {
        for p in self
            .list()?
            .into_iter()
            .filter(|p| p.belongs_to(vm) && p.package.as_deref() == Some(package))
        {
            self.remove(vm, &p.id)?;
        }
        Ok(())
    }

    fn linux(&self, path: &Path, item: &Launcher, app: &App) -> Result<(), Problem> {
        let exe = self.exe.to_str().ok_or(Problem::Invalid)?;
        let quoted = desktop_value(
            &exe.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('`', "\\`")
                .replace('$', "\\$")
                .replace('%', "%%"),
        );
        let name = desktop_value(&item.title());
        let categories = app
            .categories
            .iter()
            .filter(|c| valid_id(c))
            .take(32)
            .map(|c| format!("{c};"))
            .collect::<String>();
        let (vm, id) = (item.target(), &item.id);
        let text = format!(
            "[Desktop Entry]\nType=Application\nVersion=1.5\nName={name}\nExec=\"{quoted}\" --open-app {vm} {id}\nTryExec={}\nStartupWMClass=firecrab-{}\nTerminal=false\nCategories={categories}\nX-Firecrab-Sandbox={vm}\nX-Firecrab-App={id}\n",
            desktop_value(exe),
            item.key()
        );
        write(path, text.as_bytes())
    }

    fn mac(&self, path: &Path, item: &Launcher, existing: bool) -> Result<(), Problem> {
        let contents = path.join("Contents");
        let bin = contents.join("MacOS");
        for dir in [path, &contents, &bin] {
            if !existing {
                fs::create_dir(dir).map_err(io)?;
            } else if !plain(dir, true) {
                return Err(Problem::Invalid);
            }
        }
        let script = bin.join(nonce()?);
        let exe = quote(self.exe.to_str().ok_or(Problem::Invalid)?);
        write(
            &script,
            format!(
                "#!/bin/sh\nexec {exe} --open-app '{}' '{}'\n",
                item.target(),
                item.id
            )
            .as_bytes(),
        )?;
        let title = xml(&item.title());
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>launch</string>
<key>CFBundleIdentifier</key><string>io.github.steelcrab.firecrab.launcher.{}</string>
<key>CFBundleName</key><string>{title}</string>
<key>CFBundleDisplayName</key><string>{title}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleShortVersionString</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>LSUIElement</key><true/>
<key>FirecrabSandbox</key><string>{}</string>
<key>FirecrabApp</key><string>{}</string>
</dict></plist>"#,
            item.key(),
            item.vm,
            item.id
        );
        let info = contents.join(nonce()?);
        let result = (|| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).map_err(io)?;
            }
            write(&info, plist.as_bytes())?;
            fs::rename(&script, bin.join("launch")).map_err(io)?;
            fs::rename(&info, contents.join("Info.plist")).map_err(io)
        })();
        if result.is_err() {
            let _ = fs::remove_file(script);
            let _ = fs::remove_file(info);
        }
        result
    }

    fn windows(&self, path: &Path, item: &Launcher) -> Result<(), Problem> {
        let mut cmd = Command::new("powershell.exe");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd
            .args(["-NoProfile", "-NonInteractive", "-Command", SHORTCUT])
            .env("FC_LNK", path)
            .env("FC_TARGET", &self.exe)
            .env(
                "FC_ARGS",
                format!("--open-app {} {}", item.target(), item.id),
            )
            .env("FC_DIR", self.exe.parent().ok_or(Problem::Invalid)?)
            .env("FC_DESC", item.title())
            .output()
            .map_err(io)?;
        if !output.status.success() || !plain(path, false) {
            return Err(Problem::Program(super::query::last_lines(
                &String::from_utf8_lossy(&output.stderr),
            )));
        }
        Ok(())
    }
}

const SHORTCUT: &str = r#"$ErrorActionPreference='Stop'
$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:FC_LNK)
$s.TargetPath=$env:FC_TARGET
$s.Arguments=$env:FC_ARGS
$s.WorkingDirectory=$env:FC_DIR
$s.Description=$env:FC_DESC
$s.Save()"#;

impl Apps<'_> {
    pub fn launcher(&self, app: &App, put: bool) -> Result<(), Problem> {
        let store = self.launchers.as_ref().ok_or(Problem::Missing)?;
        if put {
            store.put(&self.vm, app)
        } else {
            store.remove(&self.vm, &app.id)
        }
    }
    pub fn registered(&self, id: &str) -> Result<Launcher, Problem> {
        self.launchers
            .as_ref()
            .ok_or(Problem::Missing)?
            .open_for(&self.vm, id)
    }
}

#[cfg(test)]
fn sandbox(name: &str) -> Place {
    Place {
        name: name.into(),
        id: format!("id-{name}"),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_menu_lock_can_read_and_write_without_truncating() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let store =
            Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
        let mut lock = store.lock().unwrap();
        lock.write_all(b"test").unwrap();
        drop(lock);
        let mut data = String::new();
        store.lock().unwrap().read_to_string(&mut data).unwrap();
        assert_eq!(data, "test");
    }

    #[test]
    fn a_new_sandbox_can_replace_a_stale_launcher_with_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
        let mut vm = sandbox("dev");
        let app = App {
            id: "draw".into(),
            name: "Draw".into(),
            ..Default::default()
        };
        store.put(&vm, &app).unwrap();
        vm.id = "replacement".into();
        store.put(&vm, &app).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(
            store.resolve("dev", "draw").unwrap().vm_id.as_deref(),
            Some("replacement")
        );
    }

    #[test]
    fn a_legacy_launcher_binds_once_and_refuses_a_reused_sandbox_name() {
        let tmp = tempfile::tempdir().unwrap();
        let store =
            Launchers::new(tmp.path().into(), tmp.path().join("desktop"), Menu::Linux).unwrap();
        let app = App {
            id: "draw".into(),
            name: "Draw".into(),
            ..App::default()
        };
        let mut vm = crate::guest::Place {
            name: "dev".into(),
            id: "old".into(),
            ..Default::default()
        };
        store.put(&vm, &app).unwrap();
        let other = Place {
            id: "first".into(),
            ..vm.clone()
        };
        let both = [other, vm.clone()];
        let bound = store.open_from(&vm.name, &both, &app.id).unwrap();
        assert_eq!(bound.vm_id.as_deref(), Some("old"));
        let mut legacy = store.resolve(&vm.name, &app.id).unwrap();
        assert_eq!(legacy.vm_id.as_deref(), Some("old"));
        let old = legacy.clone();
        legacy.vm_id = None;
        fs::rename(
            tmp.path().join(old.file(Menu::Linux)),
            tmp.path().join(legacy.file(Menu::Linux)),
        )
        .unwrap();
        fs::remove_file(store.record(&old)).unwrap();
        fs::write(store.record(&legacy), serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert!(matches!(
            store.open_from(&vm.name, &both, &app.id),
            Err(Problem::Missing)
        ));
        assert!(store.resolve(&vm.name, &app.id).unwrap().vm_id.is_none());
        store.open_for(&vm, &app.id).unwrap();
        vm.id = "new".into();
        assert!(matches!(
            store.open_for(&vm, &app.id),
            Err(Problem::Missing)
        ));
        store.remove_sandbox(&vm).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        vm.id = "old".into();
        store.remove_sandbox(&vm).unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn only_registered_ids_can_open_and_the_store_cannot_write_a_second_command() {
        for menu in [Menu::Linux, Menu::Mac] {
            let tmp = tempfile::tempdir().unwrap();
            let store =
                Launchers::new(tmp.path().into(), tmp.path().join("Pete's $app %F"), menu).unwrap();
            let mut app = App {
                id: "org.example.Draw".into(),
                name: "../../&\nExec=extra".into(),
                package: Some("draw".into()),
                categories: vec!["Art".into(), "bad\nExec=x".into()],
                ..App::default()
            };
            assert!(store.resolve("dev", &app.id).is_err());
            store.put(&sandbox("dev"), &app).unwrap();
            let pin = store.resolve("dev", &app.id).unwrap();
            let path = tmp.path().join(pin.file(menu));
            match menu {
                Menu::Linux => {
                    let text = fs::read_to_string(path).unwrap();
                    assert_eq!(text.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
                    assert!(text.contains("%%F"));
                    assert!(text.contains(&format!("\nStartupWMClass=firecrab-{}\n", pin.key())));
                }
                Menu::Mac => {
                    assert!(
                        fs::read_to_string(path.join("Contents/Info.plist"))
                            .unwrap()
                            .contains("&amp;")
                    );
                    assert!(
                        fs::read_to_string(path.join("Contents/MacOS/launch"))
                            .unwrap()
                            .contains("'\\''")
                    );
                }
                _ => unreachable!(),
            }
            store.put(&sandbox("other"), &app).unwrap();
            store.remove_package(&sandbox("dev"), "draw").unwrap();
            assert_eq!(store.list().unwrap().len(), 1);
            store.remove_sandbox(&sandbox("other")).unwrap();
            assert!(store.list().unwrap().is_empty());
            for bad in ["../x", "-c", "draw\n", "a/b", "", &"a".repeat(129)] {
                app.id = bad.into();
                assert!(store.put(&sandbox("dev"), &app).is_err());
            }
        }
    }
}

#[test]
fn a_second_observer_can_finish_cleaning_the_same_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let store = Launchers::new(dir.path().into(), dir.path().join("desktop"), Menu::Linux).unwrap();
    let app = App {
        id: "draw".into(),
        name: "Draw".into(),
        package: Some("draw".into()),
        ..App::default()
    };
    store.put(&sandbox("dev"), &app).unwrap();
    let row = store.resolve("dev", "draw").unwrap();
    store.remove_package(&sandbox("dev"), "draw").unwrap();
    store.remove(&sandbox(&row.vm), &row.id).unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn a_menu_follows_the_id_when_the_display_name_is_reused_and_rewrites_the_native_title() {
    for menu in [Menu::Linux, Menu::Mac] {
        let dir = tempfile::tempdir().unwrap();
        let store = Launchers::new(dir.path().into(), dir.path().join("program"), menu).unwrap();
        let app = App {
            id: "draw".into(),
            name: "Draw".into(),
            categories: vec!["Art".into()],
            ..Default::default()
        };
        let old = sandbox("dev");
        store.put(&old, &app).unwrap();
        let renamed = Place {
            name: "work".into(),
            ..old.clone()
        };
        let replacement = Place {
            id: "different".into(),
            ..old.clone()
        };
        let old_item = store.list().unwrap().remove(0);
        assert!(old_item.belongs_to(&renamed));
        let candidates = [replacement.clone(), renamed.clone()];
        let item = store.open_from("dev", &candidates, "draw").unwrap();
        assert_eq!(item.vm_id.as_deref(), Some("id-dev"));
        store.repair(&candidates).unwrap();
        let item = store.open_for(&renamed, "draw").unwrap();
        assert_eq!(item.key(), old_item.key());
        assert_eq!(item.vm, "work");
        assert_eq!(store.list().unwrap().len(), 1);
        let file = dir.path().join(item.file(menu));
        let title = fs::read_to_string(if menu == Menu::Mac {
            file.join("Contents/Info.plist")
        } else {
            file
        })
        .unwrap();
        assert!(title.contains("Draw (work)"));
        if menu == Menu::Linux {
            assert!(title.contains("Categories=Art;"));
        }
        assert!(store.open_for(&replacement, "draw").is_err());
        store.remove_sandbox(&renamed).unwrap();
        assert!(store.list().unwrap().is_empty());
    }
}

#[test]
fn seeing_a_unique_pair_upgrades_a_legacy_launcher_before_the_first_rename() {
    let dir = tempfile::tempdir().unwrap();
    let store = Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
    let old = sandbox("dev");
    let mut item: Launcher =
        serde_json::from_str(r#"{"id":"app","name":"Draw","vm":"dev","package":null}"#).unwrap();
    write(&store.record(&item), &serde_json::to_vec(&item).unwrap()).unwrap();
    write(
        &dir.path().join(item.file(Menu::Linux)),
        b"[Desktop Entry]\nName=Draw (dev)\n",
    )
    .unwrap();
    store
        .repair(&[
            old.clone(),
            Place {
                id: "different".into(),
                ..old.clone()
            },
        ])
        .unwrap();
    assert!(store.list().unwrap()[0].vm_id.is_none());
    store.repair(std::slice::from_ref(&old)).unwrap();
    item = store.list().unwrap().remove(0);
    assert_eq!(item.vm_id.as_deref(), Some("id-dev"));
    let renamed = Place {
        name: "work".into(),
        ..old
    };
    store.repair(std::slice::from_ref(&renamed)).unwrap();
    assert_eq!(store.open_for(&renamed, "app").unwrap().vm, "work");
}

#[cfg(test)]
fn old_launcher(store: &Launchers, vm: &Place, id: &str) -> (PathBuf, PathBuf) {
    // 0.5.2 stored the UUID but used the name in both the file key and the command.
    let key = format!("{:x}", Sha256::digest(format!("{}\0{id}", vm.name)))[..16].to_string();
    let record = store.root.join(format!(".firecrab-{key}.json"));
    let value =
        serde_json::json!({"vm_id":vm.id,"vm":vm.name,"id":id,"name":"Draw","package":null});
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    let file = match store.menu {
        Menu::Linux => {
            let file = store.root.join(format!("firecrab-{key}.desktop"));
            let text = format!(
                "[Desktop Entry]\nName=Draw ({0})\nExec=firecrab --open-app {0} {id}\nCategories=Art;\n",
                vm.name
            );
            fs::write(&file, text).unwrap();
            file
        }
        Menu::Mac => {
            let file = store.root.join(format!("Draw ({})-{key}.app", vm.name));
            fs::create_dir_all(file.join("Contents/MacOS")).unwrap();
            fs::write(
                file.join("Contents/MacOS/launch"),
                format!("exec firecrab --open-app '{}' '{id}'\n", vm.name),
            )
            .unwrap();
            fs::write(file.join("Contents/Info.plist"), "Draw (dev)").unwrap();
            fs::write(file.join("pin"), "pinned").unwrap();
            file
        }
        Menu::Windows => unreachable!(),
    };
    (record, file)
}

#[test]
fn an_existing_pin_keeps_its_key_and_bundle_through_upgrade_and_rename() {
    for menu in [Menu::Linux, Menu::Mac] {
        let dir = tempfile::tempdir().unwrap();
        let store = Launchers::new(dir.path().into(), dir.path().join("program"), menu).unwrap();
        let mut vm = sandbox("dev");
        let (record, file) = old_launcher(&store, &vm, "draw");
        store.repair(std::slice::from_ref(&vm)).unwrap();
        assert!(file.exists() && record.exists());
        let key = store.resolve("dev", "draw").unwrap().key();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
        assert_eq!(saved["key"], key);
        vm.name = "work".into();
        store.repair(std::slice::from_ref(&vm)).unwrap();
        for name in ["id-dev", "dev"] {
            let row = store
                .open_from(name, std::slice::from_ref(&vm), "draw")
                .unwrap();
            assert_eq!(row.key(), key);
            assert_eq!(row.vm, "work");
        }
        let rows = store.list().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(store.record(&rows[0]), record);
        let after = dir.path().join(rows[0].file(menu));
        if menu == Menu::Linux {
            assert_eq!(file, after);
            let text = fs::read_to_string(&file).unwrap();
            assert!(
                text.contains("Draw (work)")
                    && text.contains("--open-app id-dev draw")
                    && text.contains("Categories=Art;")
            );
        } else {
            assert!(!file.exists());
            assert_eq!(fs::read_to_string(after.join("pin")).unwrap(), "pinned");
            assert!(
                fs::read_to_string(after.join("Contents/Info.plist"))
                    .unwrap()
                    .contains("Draw (work)")
            );
            assert!(
                fs::read_to_string(after.join("Contents/MacOS/launch"))
                    .unwrap()
                    .contains("--open-app 'id-dev' 'draw'")
            );
        }
    }
}

#[test]
fn a_broken_launcher_does_not_block_repairs_and_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let store = Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
    let mut vm = sandbox("dev");
    let (_, broken) = old_launcher(&store, &vm, "a");
    old_launcher(&store, &vm, "b");
    fs::write(&broken, [0xff]).unwrap();
    vm.name = "work".into();
    store.repair(std::slice::from_ref(&vm)).unwrap();
    assert_eq!(store.resolve("id-dev", "b").unwrap().vm, "work");
    fs::write(&broken, "[Desktop Entry]\n").unwrap();
    store.repair(&[vm]).unwrap();
    assert_eq!(store.resolve("id-dev", "a").unwrap().vm, "work");
}

#[test]
fn interrupted_refresh_keeps_one_record_and_the_remaining_launcher() {
    for missing in [None, Some(0), Some(1)] {
        let dir = tempfile::tempdir().unwrap();
        let store =
            Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
        let vm = sandbox("dev");
        store
            .put(
                &vm,
                &App {
                    id: "draw".into(),
                    name: "Draw".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let new = dir.path().join(store.list().unwrap()[0].file(Menu::Linux));
        let (_, old) = old_launcher(&store, &vm, "draw");
        let files = [old, new];
        if let Some(i) = missing {
            fs::remove_file(&files[i]).unwrap();
        }
        store.repair(&[vm]).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        assert!(store.resolve("id-dev", "draw").is_ok());
        assert!(store.resolve("dev", "draw").is_ok());
        assert_eq!(files.iter().filter(|p| p.is_file()).count(), 1);
        if let Some(i) = missing {
            assert!(files[1 - i].exists());
        }
        assert_eq!(
            fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
                .count(),
            1
        );
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_record_does_not_block_the_other_repairs() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let store = Launchers::new(dir.path().into(), dir.path().join("program"), Menu::Linux).unwrap();
    let mut vm = sandbox("dev");
    let (record, _) = old_launcher(&store, &vm, "a");
    old_launcher(&store, &vm, "b");
    fs::set_permissions(&record, fs::Permissions::from_mode(0o000)).unwrap();
    vm.name = "work".into();
    store.repair(std::slice::from_ref(&vm)).unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(store.resolve("id-dev", "b").unwrap().vm, "work");
    store.repair(&[vm]).unwrap();
    assert_eq!(store.resolve("id-dev", "a").unwrap().vm, "work");
}
