//! Remove interrupted attempts under the update lock. Leave unfamiliar entries alone.
use super::{File, Path, fs, version};

pub(super) fn temporary(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(unix)]
pub(super) fn ours(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid takes no arguments and returns the effective user of this process.
    let uid = unsafe { nix::libc::geteuid() };
    path.symlink_metadata()
        .is_ok_and(|m| !m.is_symlink() && m.uid() == uid)
}

#[cfg(windows)]
pub(super) fn ours(path: &Path) -> bool {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use std::ptr::{from_mut, null_mut};
    use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, SECURITY_MAX_SID_SIZE,
        TOKEN_OWNER, TOKEN_USER, TokenOwner, TokenUser,
    };
    // A junction is a reparse point but not necessarily a symlink.
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
    {
        return false;
    }
    #[repr(C)]
    struct TokenInfo<T> {
        info: T,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let mut user = TokenInfo {
        info: TOKEN_USER::default(),
        sid: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut default_owner = TokenInfo {
        info: TOKEN_OWNER::default(),
        sid: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut length = 0;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // Elevated processes can create files owned by the token's default owner.
    let token = -4isize as HANDLE;
    // SAFETY: -4 is the current process token pseudo-handle. Each buffer starts
    // with the requested structure and has room for its SID. Both buffers and
    // the security descriptor stay alive through the comparisons.
    unsafe {
        if GetTokenInformation(
            token,
            TokenUser,
            from_mut(&mut user).cast(),
            size_of_val(&user) as u32,
            &mut length,
        ) == 0
            || GetTokenInformation(
                token,
                TokenOwner,
                from_mut(&mut default_owner).cast(),
                size_of_val(&default_owner) as u32,
                &mut length,
            ) == 0
            || GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            ) != 0
        {
            return false;
        }
        let same = !owner.is_null()
            && (EqualSid(owner, user.info.User.Sid) != 0
                || EqualSid(owner, default_owner.info.Owner) != 0);
        LocalFree(descriptor);
        same
    }
}

fn asset(name: &str) -> bool {
    if matches!(
        name,
        "install.sh" | "firecrab" | "firecrab.exe" | "firecrab-micromanager-macos" | "lock"
    ) {
        return true;
    }
    if ["aarch64", "x86_64"].iter().any(|arch| {
        ["gnu", "musl"].iter().any(|libc| {
            name == format!("firecrab-host-{arch}-{libc}.tar.gz")
                || name == format!("firecrab-cli-{arch}-linux-{libc}.tar.gz")
        }) || name == format!("firecrab-cli-{arch}-windows.zip")
            || name == format!("firecrab-cli-{arch}-macos.tar.gz")
    }) {
        return true;
    }
    if matches!(
        name,
        "firecrab-desktop-aarch64-macos.dmg" | "firecrab-desktop-x86_64-windows.msi"
    ) {
        return true;
    }
    ["_amd64.deb", "_arm64.deb"].iter().any(|suffix| {
        name.strip_prefix("firecrab-desktop_")
            .and_then(|s| s.strip_suffix(suffix))
            .and_then(version)
            .is_some()
    }) || ["-1.x86_64.rpm", "-1.aarch64.rpm"].iter().any(|suffix| {
        name.strip_prefix("firecrab-desktop-")
            .and_then(|s| s.strip_suffix(suffix))
            .and_then(version)
            .is_some()
    })
}

pub(super) fn idle(dir: &Path) -> Option<Option<File>> {
    let path = dir.join("lock");
    if !path.try_exists().ok()? {
        return Some(None);
    }
    if !ours(&path) || !path.is_file() {
        return None;
    }
    let file = File::options().read(true).write(true).open(path).ok()?;
    file.try_lock().ok()?;
    Some(Some(file))
}

fn prune(dir: &Path, keep_complete: bool) {
    if !ours(dir) || !dir.is_dir() {
        return;
    }
    let Some(guard) = idle(dir) else { return };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !ours(&path) {
            continue;
        }
        let tmp = temporary(name, ".tmp");
        if tmp && path.is_dir() {
            prune(&path, false);
        } else if path.is_file() && (tmp || (!keep_complete && asset(name))) {
            let _ = fs::remove_file(path);
        }
    }
    // Windows keeps a deleted lock file in the folder until its handle closes.
    drop(guard);
    if !keep_complete {
        let _ = fs::remove_dir(dir);
    }
}

pub(super) fn finished(dir: &Path) {
    prune(dir, false)
}

pub(super) fn attempts(root: &Path, tag: &str) {
    let Some(current) = version(tag) else { return };
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(v) = name
            .strip_prefix('v')
            .filter(|s| !s.starts_with('v'))
            .and_then(version)
        {
            if v <= current {
                prune(&path, v == current)
            }
        } else if name
            .strip_prefix("bootstrap-")
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            prune(&path, false);
        } else if uuid::Uuid::parse_str(name)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == name)
            && ours(&path)
            && path.metadata().is_ok_and(|m| m.is_file() && m.len() <= 32)
            && fs::read_to_string(&path)
                .ok()
                .is_some_and(|s| s.is_empty() || version(&s).is_some())
        {
            let _ = fs::remove_file(path);
        }
    }
}
