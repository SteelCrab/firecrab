use super::Failure;
#[cfg(not(target_os = "linux"))]
use super::absolute;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "linux")]
pub fn installed() -> Option<PathBuf> {
    let path = crate::update::resolve_layout().bindir.join("firecrab");
    path.is_absolute().then_some(path)
}

#[cfg(not(target_os = "linux"))]
pub fn installed() -> Option<PathBuf> {
    if cfg!(windows) {
        Some(
            absolute("LOCALAPPDATA")
                .map(|p| p.join("Programs/firecrab/bin"))
                .or_else(|| absolute("USERPROFILE").map(|p| p.join("firecrab/bin")))?
                .join("firecrab.exe"),
        )
    } else {
        Some(absolute("HOME")?.join(".local/bin/firecrab"))
    }
}

pub fn owned(exe: &Path) -> bool {
    installed().is_some_and(|path| {
        !path.is_symlink()
            && !exe.is_symlink()
            && path
                .canonicalize()
                .ok()
                .zip(exe.canonicalize().ok())
                .is_some_and(|(a, b)| a == b)
    })
}

pub fn prepare(archive: &Path, dir: &Path, names: &[&str], latest: &str) -> Result<(), Failure> {
    let mut tar = Command::new(if cfg!(windows) {
        "tar.exe"
    } else {
        "/usr/bin/tar"
    });
    let status = tar
        .args(["-xf"])
        .arg(archive)
        .arg("-C")
        .arg(dir)
        .args(names)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !status.is_ok_and(|status| status.success())
        || names
            .iter()
            .any(|name| !dir.join(name).symlink_metadata().is_ok_and(|m| m.is_file()))
    {
        return Err("invalid");
    }
    let out = Command::new(dir.join(names[0]))
        .arg("--version")
        .output()
        .map_err(|_| "invalid")?;
    if !out.status.success()
        || String::from_utf8_lossy(&out.stdout).trim() != format!("firecrab {latest}")
    {
        return Err("invalid");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
const PAIR: &str = ".firecrab-pending-pair";

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn finish_previous() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(bin) = exe.parent() else { return };
    #[cfg(windows)]
    if bin.join(".firecrab-previous.exe").is_file() && owned(&exe) {
        let _ = fs::remove_file(bin.join(".firecrab-previous.exe"));
    }
    #[cfg(target_os = "macos")]
    if bin.join(PAIR).is_file()
        && owned(&exe)
        && let Ok(_lock) = super::cache().and_then(|dir| super::lock(&dir))
    {
        let _ = recover_pair(bin);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mark_pair(bin: &Path, stage: &Path) -> Result<(), Failure> {
    use std::io::Write;
    let name = stage.file_name().and_then(|s| s.to_str()).ok_or("folder")?;
    if !stage.join("firecrab-micromanager-macos.old").exists() {
        fs::write(stage.join("missing"), []).map_err(|_| "space")?;
    }
    let mut marker = tempfile::NamedTempFile::new_in(bin).map_err(|_| "folder")?;
    marker
        .write_all(name.as_bytes())
        .and_then(|_| marker.as_file().sync_all())
        .map_err(|_| "space")?;
    marker
        .persist_noclobber(bin.join(PAIR))
        .map_err(|_| "folder")?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn recover_pair(bin: &Path) -> Result<(), Failure> {
    let marker = bin.join(PAIR);
    if !marker.exists() {
        return Ok(());
    }
    if marker.is_symlink()
        || !marker
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 64)
    {
        return Err("restore");
    }
    let name = fs::read_to_string(&marker).map_err(|_| "restore")?;
    if !name
        .strip_prefix(".firecrab-")
        .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err("restore");
    }
    let stage = bin.join(name);
    if stage.is_symlink() {
        return Err("restore");
    }
    let helper = "firecrab-micromanager-macos";
    let previous = stage.join("firecrab-micromanager-macos.old");
    // The command moves last. Its presence here means the pair did not commit.
    if stage.join("firecrab").is_file() && !stage.join(helper).exists() {
        if previous.is_symlink() {
            return Err("restore");
        }
        if previous.is_file() {
            fs::rename(&previous, bin.join(helper)).map_err(|_| "restore")?;
        } else if stage.join("missing").is_file() && bin.join(helper).is_file() {
            fs::remove_file(bin.join(helper)).map_err(|_| "restore")?;
        }
    }
    fs::remove_file(marker).map_err(|_| "restore")?;
    for file in [
        "firecrab",
        "firecrab.old",
        helper,
        "firecrab-micromanager-macos.old",
        "missing",
    ] {
        let _ = fs::remove_file(stage.join(file));
    }
    let _ = fs::remove_dir(stage);
    Ok(())
}

pub fn replace(bin: &Path, dir: &Path, names: &[&str]) -> Result<(), Failure> {
    let stage = tempfile::Builder::new()
        .prefix(".firecrab-")
        .tempdir_in(bin)
        .map_err(|_| "folder")?;
    for name in names {
        let dest = bin.join(name);
        if dest.is_symlink() {
            return Err("folder");
        }
        let next = stage.path().join(name);
        fs::copy(dir.join(name), &next).map_err(|_| "folder")?;
        fs::File::open(&next)
            .and_then(|f| f.sync_all())
            .map_err(|_| "space")?;
    }
    // The command is the commit point. Keep hard links until both renames succeed.
    for name in names.iter().rev() {
        let old = bin.join(name);
        let backup = stage.path().join(format!("{name}.old"));
        if old.exists() {
            #[cfg(not(windows))]
            fs::hard_link(&old, &backup).map_err(|_| "folder")?;
            #[cfg(windows)]
            fs::rename(&old, &backup).map_err(|_| "folder")?;
        }
    }
    #[cfg(target_os = "macos")]
    mark_pair(bin, stage.path())?;
    for (i, name) in names.iter().enumerate().rev() {
        if fs::rename(stage.path().join(name), bin.join(name)).is_err() {
            for restore in &names[i..] {
                let backup = stage.path().join(format!("{restore}.old"));
                let old = bin.join(restore);
                if backup.exists() {
                    if fs::rename(backup, old).is_err() {
                        let _ = stage.keep();
                        return Err("restore");
                    }
                } else if restore != name {
                    let _ = fs::remove_file(old);
                }
            }
            #[cfg(target_os = "macos")]
            let _ = fs::remove_file(bin.join(PAIR));
            return Err("folder");
        }
    }
    #[cfg(target_os = "macos")]
    let _ = fs::remove_file(bin.join(PAIR));
    #[cfg(windows)]
    {
        let previous = bin.join(".firecrab-previous.exe");
        let _ = fs::remove_file(&previous);
        if fs::rename(stage.path().join("firecrab.exe.old"), previous).is_err() {
            let _ = stage.keep();
        }
    }
    Ok(())
}
