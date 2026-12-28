//! An older command cannot update itself. Start the installer from this app's release.
use super::*;
use sha2::{Digest, Sha256};

const LIMIT: u64 = 256_000_000;

fn asset() -> String {
    let arch = std::env::consts::ARCH;
    if cfg!(windows) {
        format!("firecrab-cli-{arch}-windows.zip")
    } else if cfg!(target_os = "macos") {
        format!("firecrab-cli-{arch}-macos.tar.gz")
    } else {
        let libc = if cfg!(target_env = "musl") {
            "musl"
        } else {
            "gnu"
        };
        format!("firecrab-cli-{arch}-linux-{libc}.tar.gz")
    }
}

pub(super) fn size(meta: &Value, name: &str) -> Option<u64> {
    if meta["tag_name"] != format!("v{CURRENT}")
        || meta["draft"] == true
        || meta["prerelease"] == true
    {
        return None;
    }
    let mut files = meta["assets"]
        .as_array()?
        .iter()
        .filter(|file| file["name"] == name);
    let size = files.next()?["size"].as_u64()?;
    (files.next().is_none() && (1..=LIMIT).contains(&size)).then_some(size)
}

pub(super) fn digest(sums: &str, name: &str) -> Option<String> {
    let mut matches = sums.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let hash = fields.next()?;
        let entry = fields.next()?.trim_start_matches('*');
        (entry.strip_prefix("./").unwrap_or(entry) == name).then_some(hash)
    });
    let hash = matches.next()?;
    (matches.next().is_none() && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

fn endpoint(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.into())
}

fn tool(name: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| r"C:\Windows".into());
        let mut cmd = Command::new(system.join("System32").join(format!("{name}.exe")));
        cmd.creation_flags(0x08000000);
        cmd
    }
    #[cfg(not(windows))]
    Command::new(Path::new("/usr/bin").join(name))
}

type Failure = &'static str;

fn transfer(
    url: &str,
    limit: u64,
    mut write: impl FnMut(&[u8]) -> Result<(), Failure>,
) -> Result<u64, Failure> {
    let address = url::Url::parse(url).map_err(|_| "invalid")?;
    let protocol = match (address.scheme(), address.host_str()) {
        ("https", Some(_)) => "=https",
        ("http", Some("127.0.0.1" | "localhost" | "[::1]")) => "=http",
        _ => return Err("invalid"),
    };
    let mut child = tool("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            protocol,
            "--proto-redir",
            protocol,
            "--connect-timeout",
            "5",
            "--max-time",
            if limit <= 2_000_000 { "15" } else { "600" },
            "--max-filesize",
            &limit.to_string(),
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "network")?;
    let read = (|| {
        let mut stream = child.stdout.take().ok_or("network")?;
        let mut buffer = [0; 65536];
        let mut received = 0;
        loop {
            let n = stream.read(&mut buffer).map_err(|_| "network")?;
            if n == 0 {
                return Ok(received);
            }
            received += n as u64;
            if received > limit {
                return Err("invalid");
            }
            write(&buffer[..n])?;
        }
    })();
    if read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    let received = read?;
    if !status.is_ok_and(|s| s.success()) {
        return Err("network");
    }
    Ok(received)
}

fn small(url: &str, limit: u64) -> Result<String, Failure> {
    let mut bytes = vec![];
    transfer(url, limit, |chunk| {
        bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    String::from_utf8(bytes).map_err(|_| "invalid")
}

fn published_size(name: &str) -> Option<u64> {
    let api = endpoint(
        "FIRECRAB_RELEASE_API",
        "https://api.github.com/repos/SteelCrab/firecrab/releases/latest",
    );
    let url = api
        .strip_suffix("/latest")
        .map(|path| format!("{path}/tags/v{CURRENT}"))
        .unwrap_or(api);
    size(
        &serde_json::from_str(&small(&url, 2_000_000).ok()?).ok()?,
        name,
    )
}

pub(crate) fn managed(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    let installed = crate::first::service_command();
    #[cfg(not(target_os = "linux"))]
    let installed = crate::first::folder().map(|p| {
        p.join(if cfg!(windows) {
            "firecrab.exe"
        } else {
            "firecrab"
        })
    });
    installed.is_some_and(|p| {
        !p.is_symlink()
            && !path.is_symlink()
            && p.canonicalize()
                .ok()
                .zip(path.canonicalize().ok())
                .is_some_and(|(a, b)| a == b)
    })
}

pub(crate) fn report(path: &Path, version: &str) -> Option<Value> {
    if news::number(version)? >= news::number(CURRENT)? || !managed(path) {
        return None;
    }
    let name = asset();
    let size = published_size(&name);
    Some(
        json!({"legacy":true,"serviceOnly":size.is_none(),"commandManaged":true,
        "versions":{"command":version,"app":CURRENT},"current":version,
        "latest":CURRENT,"updateAvailable":true,"total":size.unwrap_or_default()}),
    )
}

pub(super) fn hint() -> String {
    if cfg!(windows) {
        format!(r".\install-cli.ps1 -Version v{CURRENT}")
    } else if cfg!(target_os = "linux") {
        "sudo firecrab update --apply".into()
    } else {
        format!("sh install-cli.sh --version v{CURRENT}")
    }
}

pub(super) struct Stage {
    dir: PathBuf,
    pub exe: PathBuf,
    lock: Option<File>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.lock.take();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn prepare(
    path: &Path,
    input: &Mutex<Cancel>,
    send: &dyn Fn(Event),
) -> Result<Stage, Failure> {
    if !managed(path) {
        return Err("folder");
    }
    let root = cache().ok_or("folder")?;
    let lock = root.join("lock");
    if lock.is_symlink() {
        return Err("folder");
    }
    let guard = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(lock)
        .map_err(|_| "folder")?;
    guard.try_lock().map_err(|_| "busy")?;
    let name = asset();
    let total = published_size(&name).ok_or("network")?;
    let base = endpoint(
        "FIRECRAB_RELEASE_BASE",
        "https://github.com/SteelCrab/firecrab/releases",
    );
    let base = format!("{}/download/v{CURRENT}", base.trim_end_matches('/'));
    let sums = small(&format!("{base}/SHA256SUMS"), 1_000_000)?;
    let expected = digest(&sums, &name).ok_or("invalid")?;
    let dir = root.join(format!(
        "bootstrap-{:016x}",
        getrandom::u64().map_err(|_| "folder")?
    ));
    let builder = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(|_| "folder")?;
    let member = if cfg!(windows) {
        "firecrab.exe"
    } else {
        "firecrab"
    };
    let mut stage = Stage {
        exe: dir.join(member),
        dir,
        lock: None,
    };
    let lock = File::create_new(stage.dir.join("lock")).map_err(|_| "folder")?;
    lock.try_lock().map_err(|_| "busy")?;
    stage.lock = Some(lock);
    let archive = stage.dir.join(&name);
    let mut file = File::create_new(&archive).map_err(|_| "folder")?;
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let cancelled = || input.lock().map_or(true, |c| c.requested);
    if cancelled() {
        return Err("cancelled");
    }
    transfer(&format!("{base}/{name}"), total, |chunk| {
        if cancelled() {
            return Err("cancelled");
        }
        file.write_all(chunk).map_err(|_| "space")?;
        hash.update(chunk);
        bytes += chunk.len() as u64;
        send(Event {
            event: "progress".into(),
            step: "fetch".into(),
            bytes,
            total,
            error: None,
        });
        Ok(())
    })?;
    drop(file);
    if bytes != total || format!("{:x}", hash.finalize()) != expected {
        return Err("invalid");
    }
    if !tool("tar")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&stage.dir)
        .arg(member)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
        || !stage.exe.symlink_metadata().is_ok_and(|m| m.is_file())
        || crate::cli::version(&stage.exe, Words::EN).as_deref() != Some(CURRENT)
    {
        return Err("invalid");
    }
    if cancelled() {
        return Err("cancelled");
    }
    // The command rechecks the archive against the pinned release before replacing the pair.
    let slot = root.join(format!("v{CURRENT}"));
    fs::create_dir_all(&slot).map_err(|_| "folder")?;
    if slot.is_symlink() {
        return Err("folder");
    }
    #[cfg(not(target_os = "linux"))]
    fs::rename(&archive, slot.join(name)).map_err(|_| "folder")?;
    Ok(stage)
}
