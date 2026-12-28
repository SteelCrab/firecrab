use super::{Failure, app_version, older};
use nix::libc;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(not(test))]
const ID: &str = "io.github.steelcrab.firecrab.desktop";
#[cfg(test)]
const ID: &str = "io.github.steelcrab.firecrab.updater-sample";

fn location(exe: &Path) -> Result<PathBuf, Failure> {
    let app = exe.ancestors().nth(3).ok_or("download")?;
    if app.extension().is_none_or(|s| s != "app")
        || app.is_symlink()
        || exe != app.join("Contents/MacOS/firecrab-desktop")
        || exe
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
        || exe.starts_with("/Volumes")
        || app.parent().is_none_or(|p| !p.is_dir())
    {
        return Err("download");
    }
    Ok(app.to_owned())
}

fn field(app: &Path, key: &str) -> Result<String, Failure> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .map_err(|_| "invalid")?;
    if !output.status.success() {
        return Err("invalid");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

pub fn supported(exe: &Path) -> bool {
    location(exe).is_ok_and(|app| {
        field(&app, "CFBundleIdentifier").as_deref() == Ok(ID)
            && app
                .parent()
                .is_some_and(|p| nix::unistd::access(p, nix::unistd::AccessFlags::W_OK).is_ok())
    })
}

fn success(process: &mut Command) -> bool {
    process
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn bundled_file(app: &Path, relative: &str) -> bool {
    let path = app.join(relative);
    path.is_file()
        && path
            .ancestors()
            .take_while(|p| *p != app)
            .all(|p| !p.is_symlink())
}

fn verify(app: &Path, next: &str) -> Result<(), Failure> {
    let exe = app.join("Contents/MacOS/firecrab-desktop");
    let viewer = app.join("Contents/Helpers/Firecrab App.app");
    if app.is_symlink()
        || !bundled_file(app, "Contents/MacOS/firecrab-desktop")
        || !bundled_file(app, "Contents/Info.plist")
        || !bundled_file(app, "Contents/Frameworks/Firecrab.dylib")
        || !bundled_file(
            app,
            "Contents/Helpers/Firecrab App.app/Contents/MacOS/firecrab-app",
        )
        || !bundled_file(app, "Contents/Helpers/Firecrab App.app/Contents/Info.plist")
        || field(&viewer, "CFBundleIdentifier")? != format!("{ID}.app")
        || field(&viewer, "CFBundleShortVersionString")? != next
        || field(&viewer, "CFBundleVersion")? != next
        || field(&viewer, "CFBundleExecutable")? != "firecrab-app"
        || !success(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(app),
        )
        || field(app, "CFBundleIdentifier")? != ID
        || field(app, "CFBundleShortVersionString")? != next
        || field(app, "CFBundleVersion")? != next
        || field(app, "CFBundleExecutable")? != "firecrab-desktop"
        || app_version(&exe).as_deref() != Some(next)
    {
        return Err("invalid");
    }
    Ok(())
}

struct Image(tempfile::TempDir);
impl Drop for Image {
    fn drop(&mut self) {
        if !success(
            Command::new("/usr/bin/hdiutil")
                .args(["detach", "-quiet"])
                .arg(self.0.path()),
        ) {
            let _ = success(
                Command::new("/usr/bin/hdiutil")
                    .args(["detach", "-quiet", "-force"])
                    .arg(self.0.path()),
            );
        }
    }
}

pub fn prepare(image: &Path, exe: &Path, current: &str, next: &str) -> Result<Exchange, Failure> {
    if !older(Some(current), next) {
        return Err("invalid");
    }
    if !supported(exe) {
        return Err("download");
    }
    let change = Exchange::new(location(exe)?)?;
    let mount = tempfile::tempdir_in(image.parent().ok_or("folder")?).map_err(|_| "folder")?;
    if !success(
        Command::new("/usr/bin/hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"])
            .arg(mount.path())
            .arg(image),
    ) {
        return Err("image");
    }
    let mounted = Image(mount);
    let source = mounted.0.path().join("Firecrab.app");
    verify(&source, next)?;
    if !success(Command::new("/usr/bin/ditto").arg(source).arg(&change.next)) {
        return Err("space");
    }
    drop(mounted);
    verify(&change.next, next)?;
    Ok(change)
}

fn owned_tree(path: &Path) -> bool {
    super::cleanup::ours(path)
        && (!path.is_dir()
            || fs::read_dir(path)
                .is_ok_and(|mut list| list.all(|e| e.is_ok_and(|e| owned_tree(&e.path())))))
}

pub(super) fn cleanup(exe: &Path) {
    let Ok(app) = location(exe) else { return };
    let Some(parent) = app.parent() else { return };
    let Ok(list) = fs::read_dir(parent) else {
        return;
    };
    for entry in list.flatten() {
        let dir = entry.path();
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|n| super::cleanup::temporary(n, ".Firecrab-"))
            || !super::cleanup::ours(&dir)
            || !dir.is_dir()
        {
            continue;
        }
        let Some(guard) = super::cleanup::idle(&dir) else {
            continue;
        };
        let staged = dir.join("Firecrab.app");
        let origin = dir.join(".firecrab-update");
        let marked = super::cleanup::ours(&origin)
            && origin
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == ID.len() as u64)
            && fs::read_to_string(&origin)
                .as_deref()
                .is_ok_and(|id| id == ID);
        let bundle = staged.is_dir() && owned_tree(&staged);
        // An interrupted copy from an older installer has no marker or lock.
        if !marked
            && (guard.is_some()
                || !bundle
                || field(&staged, "CFBundleIdentifier").as_deref() != Ok(ID))
        {
            continue;
        }
        if bundle && fs::remove_dir_all(staged).is_err() {
            continue;
        }
        if marked {
            let _ = fs::remove_file(origin);
        }
        if guard.is_some() {
            let _ = fs::remove_file(dir.join("lock"));
        }
        let _ = fs::remove_dir(dir);
    }
}

pub struct Exchange {
    _guard: super::Lock,
    app: PathBuf,
    next: PathBuf,
    stage: Option<tempfile::TempDir>,
    unconfirmed: bool,
}

impl Exchange {
    fn new(app: PathBuf) -> Result<Self, Failure> {
        let stage = tempfile::Builder::new()
            .prefix(".Firecrab-")
            .tempdir_in(app.parent().ok_or("download")?)
            .map_err(|_| "download")?;
        let guard = super::lock(stage.path())?;
        fs::write(stage.path().join(".firecrab-update"), ID).map_err(|_| "folder")?;
        Ok(Self {
            _guard: guard,
            app,
            next: stage.path().join("Firecrab.app"),
            stage: Some(stage),
            unconfirmed: false,
        })
    }
    // Even if the machine stops in the middle, the usual name always exists.
    pub fn swap(&mut self) -> Result<(), Failure> {
        let path = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| "folder");
        let app = path(&self.app)?;
        let next = path(&self.next)?;
        // SAFETY: both NUL-terminated paths stay live for the entire synchronous call.
        if unsafe { libc::renamex_np(app.as_ptr(), next.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err("folder");
        }
        self.unconfirmed = !self.unconfirmed;
        Ok(())
    }
    pub fn rollback(mut self) -> Result<(), PathBuf> {
        if self.swap().is_ok() {
            return Ok(());
        }
        // Keep the original bundle launchable even if its parent became read-only.
        self.unconfirmed = false;
        if let Some(dir) = self.stage.take() {
            let _ = dir.keep();
        }
        Err(self.next.join("Contents/MacOS/firecrab-desktop"))
    }
    pub fn confirm(&mut self) {
        self.unconfirmed = false
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        if self.unconfirmed
            && self.swap().is_err()
            && let Some(stage) = self.stage.take()
        {
            let _ = stage.keep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applications_on_an_image_or_translocated_cannot_be_replaced() {
        for file in [
            "/Volumes/Firecrab/Firecrab.app/Contents/MacOS/firecrab-desktop",
            "/private/var/folders/root/AppTranslocation/u/d/Firecrab.app/Contents/MacOS/firecrab-desktop",
            "/bin/firecrab-desktop",
        ] {
            assert!(location(Path::new(file)).is_err());
        }
    }

    #[test]
    fn cleanup_only_removes_abandoned_staging_directories() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("Firecrab.app");
        fs::create_dir(&app).unwrap();
        let exe = app.join("Contents/MacOS/firecrab-desktop");
        let mut stage = Exchange::new(app.clone()).unwrap();
        let path = stage.stage.take().unwrap().keep();
        let unrelated = root.path().join(".Firecrab-abc123");
        fs::create_dir(&unrelated).unwrap();
        fs::create_dir(unrelated.join("Firecrab.app")).unwrap();
        fs::write(unrelated.join("lock"), "private").unwrap();
        fs::write(unrelated.join("Firecrab.app/notes"), "hello").unwrap();
        cleanup(&exe);
        assert!(path.exists());
        drop(stage);
        cleanup(&exe);
        assert!(!path.exists());
        assert!(unrelated.join("Firecrab.app/notes").is_file());
        assert!(unrelated.join("lock").is_file());
        assert!(app.is_dir());
    }

    #[test]
    fn a_failed_rollback_keeps_the_old_executable_available_for_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Firecrab.app");
        let exe = app.join("Contents/MacOS/firecrab-desktop");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(exe, "old").unwrap();
        let mut change = Exchange::new(app.clone()).unwrap();
        fs::create_dir(&change.next).unwrap();
        change.swap().unwrap();
        fs::rename(&app, dir.path().join("moved")).unwrap();
        let original = change.rollback().unwrap_err();
        assert_eq!(fs::read_to_string(original).unwrap(), "old");
    }

    #[test]
    fn the_old_app_survives_every_interrupted_exchange() {
        for stop in ["copy", "verify", "rename", "launch", "report", "success"] {
            let root = tempfile::tempdir().unwrap();
            let app = root.path().join("Firecrab.app");
            fs::create_dir(&app).unwrap();
            fs::write(app.join("version"), "old").unwrap();
            {
                let mut change = Exchange::new(app.clone()).unwrap();
                fs::create_dir(&change.next).unwrap();
                if stop != "copy" {
                    fs::write(change.next.join("version"), "new").unwrap();
                }
                if !matches!(stop, "copy" | "verify") {
                    change.swap().unwrap();
                    assert_eq!(fs::read_to_string(app.join("version")).unwrap(), "new");
                    if stop == "success" {
                        change.confirm()
                    }
                }
            }
            let expected = if stop == "success" { "new" } else { "old" };
            assert_eq!(fs::read_to_string(app.join("version")).unwrap(), expected);
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        }
    }

    #[test]
    #[ignore = "requires a private signed sample bundle and disk image"]
    fn a_signed_sample_can_be_installed_and_rolled_back_without_opening_a_window() {
        let root = PathBuf::from(std::env::var_os("FC_SAMPLE_DIR").unwrap());
        let app = root.join("Firecrab.app");
        let image = root.join("sample.dmg");
        let exe = app.join("Contents/MacOS/firecrab-desktop");
        assert_eq!(field(&app, "CFBundleIdentifier").unwrap(), ID);
        assert_eq!(app_version(&exe).as_deref(), Some("0.5.1"));
        assert!(supported(&exe));
        // An old installation can be replaced, but cannot be the new payload.
        assert!(verify(&app, "0.5.1").is_err());
        for (old, next) in [("0.5.2", "0.5.2"), ("0.5.4", "0.5.2"), ("0.5.1", "0.5.3")] {
            assert!(prepare(&image, &exe, old, next).is_err());
        }
        for confirm in [false, true] {
            let mut app_change = prepare(&image, &exe, "0.5.1", "0.5.2").unwrap();
            app_change.swap().unwrap();
            assert_eq!(field(&app, "CFBundleVersion").unwrap(), "0.5.2");
            assert_eq!(super::super::app_version(&exe).as_deref(), Some("0.5.2"));
            if confirm {
                app_change.confirm()
            }
            drop(app_change);
            assert_eq!(
                field(&app, "CFBundleVersion").unwrap(),
                if confirm { "0.5.2" } else { "0.5.1" }
            );
        }
    }
}
