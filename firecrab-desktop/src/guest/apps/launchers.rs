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
        self.vm == vm.name && self.vm_id.as_ref().is_none_or(|id| *id == vm.id)
    }

    fn key(&self) -> String {
        key(&self.vm, &self.id)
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

    pub fn list(&self) -> Result<Vec<Launcher>, Problem> {
        if !plain(&self.root, true) {
            return Err(Problem::Invalid);
        }
        let mut rows = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(io)? {
            let Some(entry) = if_present(entry)? else {
                continue;
            };
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if !(file.starts_with(".firecrab-")
                && file.ends_with(".json")
                && if_present(entry.metadata())?
                    .is_some_and(|meta| meta.is_file() && meta.len() <= 8192))
            {
                continue;
            }
            let Some(data) = if_present(fs::read(entry.path()))? else {
                continue;
            };
            let Ok(row) = serde_json::from_slice::<Launcher>(&data) else {
                continue;
            };
            if valid_id(&row.id)
                && valid_id(&row.vm)
                && entry.path() == self.record(&row)
                && plain(&self.root.join(row.file(self.menu)), self.menu == Menu::Mac)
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
        self.list()?
            .into_iter()
            .find(|p| p.vm == vm && p.id == id)
            .ok_or(Problem::Missing)
    }

    fn lock(&self) -> Result<fs::File, Problem> {
        super::super::lock_file(&self.root.join(".firecrab-menu.lock")).map_err(io)
    }

    fn open_for(&self, vm: &Place, id: &str) -> Result<Launcher, Problem> {
        self.open_from(&vm.name, std::slice::from_ref(vm), id)
    }

    pub(crate) fn open_from(
        &self,
        name: &str,
        candidates: &[Place],
        id: &str,
    ) -> Result<Launcher, Problem> {
        let _lock = self.lock()?;
        let mut item = self.resolve(name, id)?;
        let mut matches = candidates.iter().filter(|vm| item.belongs_to(vm));
        let vm = matches.next().ok_or(Problem::Missing)?;
        if matches.next().is_some() || vm.id.is_empty() {
            return Err(Problem::Missing);
        }
        if item.vm_id.is_none() {
            item.vm_id = Some(vm.id.clone());
            let record = self.record(&item);
            let temp = record.with_extension(nonce()?);
            write(
                &temp,
                &serde_json::to_vec(&item).map_err(|_| Problem::Invalid)?,
            )?;
            if let Err(err) = fs::rename(&temp, &record) {
                let _ = fs::remove_file(temp);
                return Err(io(err));
            }
        }
        Ok(item)
    }

    pub fn put(&self, vm: &Place, app: &App) -> Result<(), Problem> {
        if !valid_id(&vm.name) || vm.id.is_empty() || !valid_id(&app.id) || !plain(&self.root, true)
        {
            return Err(Problem::Invalid);
        }
        let _lock = self.lock()?;
        let item = Launcher {
            vm: vm.name.clone(),
            vm_id: Some(vm.id.clone()),
            id: app.id.clone(),
            name: clean(&app.name),
            package: app.package.clone(),
        };
        if let Some(old) = self
            .list()?
            .into_iter()
            .find(|p| p.vm == item.vm && p.id == item.id)
        {
            if old == item {
                return Ok(());
            }
            if !old.belongs_to(vm) {
                self.remove_entry(&old)?;
            }
        }
        let record = self.record(&item);
        let target = self.root.join(item.file(self.menu));
        if record.try_exists().map_err(io)? || target.try_exists().map_err(io)? {
            return Err(Problem::Busy);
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
            Menu::Linux => self.linux(&tmp, &item, app),
            Menu::Mac => self.mac(&tmp, &item),
            Menu::Windows => self.windows(&tmp, &item),
        }
        .and_then(|()| fs::rename(&tmp, &target).map_err(io));
        if let Err(e) = result {
            self.discard(&tmp);
            return Err(e);
        }
        if let Err(e) = write(
            &record,
            &serde_json::to_vec(&item).map_err(|_| Problem::Invalid)?,
        ) {
            self.discard(&target);
            return Err(e);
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
        let item = match self.resolve(&vm.name, id) {
            Err(Problem::Missing) => return Ok(()),
            result => result?,
        };
        if !item.belongs_to(vm) {
            return Ok(());
        }
        self.remove_entry(&item)
    }

    fn remove_entry(&self, item: &Launcher) -> Result<(), Problem> {
        let target = self.root.join(item.file(self.menu));
        if_present(match self.menu {
            Menu::Mac => fs::remove_dir_all(target),
            _ => fs::remove_file(target),
        })?;
        if_present(fs::remove_file(self.record(item)))?;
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
        let (vm, id) = (&item.vm, &item.id);
        let text = format!(
            "[Desktop Entry]\nType=Application\nVersion=1.5\nName={name}\nExec=\"{quoted}\" --open-app {vm} {id}\nTryExec={}\nStartupWMClass=firecrab-{}\nTerminal=false\nCategories={categories}\nX-Firecrab-Sandbox={vm}\nX-Firecrab-App={id}\n",
            desktop_value(exe),
            item.key()
        );
        write(path, text.as_bytes())
    }

    fn mac(&self, path: &Path, item: &Launcher) -> Result<(), Problem> {
        let contents = path.join("Contents");
        let bin = contents.join("MacOS");
        fs::create_dir(path).map_err(io)?;
        fs::create_dir(&contents).map_err(io)?;
        fs::create_dir(&bin).map_err(io)?;
        let script = bin.join("launch");
        let exe = quote(self.exe.to_str().ok_or(Problem::Invalid)?);
        write(
            &script,
            format!(
                "#!/bin/sh\nexec {exe} --open-app '{}' '{}'\n",
                item.vm, item.id
            )
            .as_bytes(),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).map_err(io)?;
        }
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
        write(&contents.join("Info.plist"), plist.as_bytes())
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
            .env("FC_ARGS", format!("--open-app {} {}", item.vm, item.id))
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
        legacy.vm_id = None;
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
