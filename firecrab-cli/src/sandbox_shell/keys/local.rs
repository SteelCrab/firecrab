use super::*;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

use base64::{Engine, engine::general_purpose::STANDARD};
use firecrab_api_types::{ShellAccessVm, VmState};
use tempfile::NamedTempFile;
use uuid::Uuid;

const INCLUDE: &str = "Include ~/.firecrab/ssh/config";
const MARK: &str = "# Firecrab";
const INVALID: Error = Error("invalid", "This file is not a public key.");
const CONFIG: Error = Error(
    "config",
    "Could not change ~/.ssh/config. Add this line at the top by hand: Include ~/.firecrab/ssh/config",
);
const NAME: Error = Error(
    "name",
    "Use a file name without line breaks or folder names.",
);
const TOOL: Error = Error("keygen", "Install OpenSSH with ssh-keygen and try again.");

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self(
            "files",
            "Could not read or save SSH files. Check their permissions.",
        )
    }
}

pub(super) struct Files {
    pub ssh: PathBuf,
    pub dir: PathBuf,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct State {
    pub keys: BTreeMap<PathBuf, String>,
    created_config: bool,
    #[serde(default)]
    added_include: bool,
    #[serde(default)]
    pub granted: std::collections::BTreeSet<uuid::Uuid>,
    #[serde(default)]
    pub accounts: Accounts,
    #[serde(default)]
    pub names: BTreeMap<Uuid, String>,
}

// An earlier config could already have supplied a login by name before the
// proxy reads the current inventory. Keep these aliases for that check only.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, String>")]
pub(super) struct Accounts {
    #[serde(flatten)]
    pub by_id: BTreeMap<Uuid, String>,
    #[serde(skip)]
    legacy: BTreeMap<String, String>,
}

impl From<BTreeMap<String, String>> for Accounts {
    fn from(entries: BTreeMap<String, String>) -> Self {
        let mut accounts = Self::default();
        for (key, login) in entries {
            if let Ok(id) = Uuid::parse_str(&key) {
                accounts.by_id.insert(id, login);
            } else {
                accounts.legacy.insert(key.to_ascii_lowercase(), login);
            }
        }
        accounts
    }
}

impl State {
    pub fn stale_login(&self, vm: &ShellAccessVm, user: &str) -> bool {
        if self
            .accounts
            .legacy
            .get(&vm.name.to_ascii_lowercase())
            .is_some_and(|login| login == user)
            && self
                .accounts
                .by_id
                .get(&vm.id)
                .is_none_or(|login| login != user)
        {
            return true;
        }
        self.names.iter().any(|(id, name)| {
            *id != vm.id
                && name.eq_ignore_ascii_case(&vm.name)
                && self
                    .accounts
                    .by_id
                    .get(id)
                    .is_some_and(|login| login == user)
        })
    }

    pub fn record(&mut self, vm: &ShellAccessVm, account: String, default: &str) {
        if self.keys.is_empty() {
            return;
        }
        if account == default {
            self.accounts.by_id.remove(&vm.id);
        } else {
            self.accounts.by_id.insert(vm.id, account);
        }
        if self.accounts.by_id.contains_key(&vm.id) || self.granted.contains(&vm.id) {
            self.names.entry(vm.id).or_insert_with(|| vm.name.clone());
        }
    }
}

pub(super) struct VmLock<'a> {
    files: &'a Files,
    path: PathBuf,
    file: Option<File>,
}

impl Drop for VmLock<'_> {
    fn drop(&mut self) {
        // Opening and unlinking must agree on one inode even with three waiters.
        if let Ok(_lock) = self.files.lock() {
            drop(self.file.take());
            let _ = fs::remove_file(&self.path);
            let _ = fs::remove_dir(&self.files.dir);
        }
    }
}

#[derive(Serialize)]
pub(super) struct Key {
    pub name: String,
    pub path: PathBuf,
    pub kind: String,
    pub comment: String,
    fingerprint: String,
    pub on: bool,
    pub problem: Option<&'static str>,
}

pub(super) fn mkdir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    Ok(builder.recursive(true).create(path)?)
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

pub(super) fn replace(path: &Path, bytes: &[u8], mode: Option<fs::Permissions>) -> Result<()> {
    replace_with(path, bytes, mode, File::sync_all)
}

pub(super) fn replace_with(
    path: &Path,
    bytes: &[u8],
    mode: Option<fs::Permissions>,
    mut sync: impl FnMut(&File) -> io::Result<()>,
) -> Result<()> {
    let parent = path.parent().ok_or(NAME)?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    if let Some(mode) = mode {
        file.as_file().set_permissions(mode)?;
    }
    sync(file.as_file())?;
    file.persist(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    sync(&File::open(parent)?)?;
    Ok(())
}

pub(super) fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        bytes => serde_json::from_slice(&bytes?)
            .map_err(|_| Error("files", "The saved SSH settings are damaged.")),
    }
}

pub(super) fn save_json(path: &Path, data: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(data).map_err(io::Error::other)?;
    replace(path, &bytes, None)
}

fn valid_path(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !s.contains("${"))
        .ok_or(NAME)
}

fn key_name(path: &Path) -> Result<&str> {
    valid_path(path)?
        .strip_suffix(".pub")
        .and_then(|_| path.file_stem()?.to_str())
        .filter(|n| !matches!(*n, "." | ".."))
        .ok_or(NAME)
}

pub(super) fn read_public(path: &Path) -> Result<String> {
    key_name(path)?;
    let meta = fs::metadata(path)?;
    if path.is_symlink()
        && fs::canonicalize(path.with_extension(""))
            .is_ok_and(|private| fs::canonicalize(path).is_ok_and(|target| target == private))
    {
        return Err(INVALID);
    }
    if !meta.is_file() || meta.len() > 16384 {
        return Err(INVALID);
    }
    let mut text = String::new();
    File::open(path)?
        .take(16385)
        .read_to_string(&mut text)
        .map_err(|_| INVALID)?;
    if text.len() > 16384 {
        return Err(INVALID);
    }
    let line = text.strip_suffix('\n').unwrap_or(&text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.chars().any(|c| c.is_control() && c != '\t') || line.contains("PRIVATE KEY") {
        return Err(INVALID);
    }
    Ok(line.to_owned())
}

fn keygen() -> Command {
    Command::new(if cfg!(windows) {
        "ssh-keygen.exe"
    } else {
        "ssh-keygen"
    })
}

/// Only one bare key can reach ssh-keygen. It never receives a file name to probe.
pub(super) fn inspect(line: &str) -> Result<(String, String, String)> {
    let (algorithm, rest) = line.split_once([' ', '\t']).ok_or(INVALID)?;
    if !matches!(
        algorithm,
        "ssh-ed25519"
            | "ssh-rsa"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521"
            | "sk-ssh-ed25519@openssh.com"
            | "sk-ecdsa-sha2-nistp256@openssh.com"
    ) {
        return Err(INVALID);
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    let (data, comment) = rest.split_once([' ', '\t']).unwrap_or((rest, ""));
    let bytes = STANDARD.decode(data).map_err(|_| INVALID)?;
    if bytes.get(4..4 + algorithm.len()) != Some(algorithm.as_bytes())
        || comment.chars().any(|c| c.is_control() && c != '\t')
    {
        return Err(INVALID);
    }
    let mut child = keygen()
        .args(["-l", "-E", "sha256", "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| TOOL)?;
    let sent = writeln!(child.stdin.take().ok_or(TOOL)?, "{algorithm} {data}");
    let out = child.wait_with_output()?;
    if !out.status.success() || sent.is_err() {
        return Err(INVALID);
    }
    let text = String::from_utf8(out.stdout).map_err(|_| INVALID)?;
    let mut words = text.split_whitespace();
    let bits = words
        .next()
        .and_then(|n| n.parse::<u32>().ok())
        .ok_or(INVALID)?;
    let fingerprint = words
        .next()
        .filter(|s| s.starts_with("SHA256:"))
        .ok_or(INVALID)?;
    let kind = match algorithm {
        "ssh-rsa" if bits < 2048 => return Err(INVALID),
        "ssh-rsa" => format!("RSA {bits}"),
        "ssh-ed25519" => "ED25519".into(),
        "sk-ssh-ed25519@openssh.com" => "ED25519-SK".into(),
        "sk-ecdsa-sha2-nistp256@openssh.com" => "ECDSA-SK".into(),
        _ => format!("ECDSA {bits}"),
    };
    Ok((kind, comment.trim().to_owned(), fingerprint.to_owned()))
}

impl Files {
    pub fn new(home: PathBuf) -> Self {
        Self {
            ssh: home.join(".ssh"),
            dir: home.join(".firecrab/ssh"),
        }
    }

    pub fn lock(&self) -> Result<File> {
        let parent = self.dir.parent().ok_or(NAME)?;
        mkdir(parent)?;
        #[cfg(unix)]
        let file = File::open(parent)?;
        #[cfg(windows)]
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join("ssh.lock"))?;
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(file)
    }

    pub fn try_lock_vm(&self, id: Uuid) -> Result<Option<VmLock<'_>>> {
        let _lock = self.lock()?;
        mkdir(&self.dir)?;
        let path = self.dir.join(format!("{id}.lock"));
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(Some(VmLock {
                files: self,
                path,
                file: Some(file),
            })),
            Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn lock_vm(&self, id: Uuid) -> Result<VmLock<'_>> {
        loop {
            if let Some(lock) = self.try_lock_vm(id)? {
                return Ok(lock);
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }

    pub fn state(&self) -> Result<State> {
        let mut state: State = read_json(&self.dir.join("keys.json"))?;
        if state.keys.is_empty() {
            let grants: BTreeMap<Uuid, String> = read_json(&self.dir.join("grants.json"))?;
            state.granted.extend(grants.keys().copied());
            state.names = grants;
        }
        Ok(state)
    }

    pub fn path(&self, key: &str) -> Result<PathBuf> {
        let path = Path::new(key);
        if key.ends_with(".pub") {
            key_name(path)?;
            return Ok(if path.file_name() == Some(path.as_os_str()) {
                self.ssh.join(key)
            } else {
                std::path::absolute(path)?
            });
        }
        if path.file_name() != Some(path.as_os_str()) {
            return Err(NAME);
        }
        valid_path(path)?;
        Ok(self.ssh.join(format!("{key}.pub")))
    }

    pub fn generate(&self, name: &str) -> Result<PathBuf> {
        let path = Path::new(name);
        if path.file_name() != Some(path.as_os_str())
            || name.ends_with(".pub")
            || name.eq_ignore_ascii_case("config")
        {
            return Err(NAME);
        }
        valid_path(path)?;
        mkdir(&self.ssh)?;
        let temp = tempfile::tempdir_in(&self.ssh)?;
        let pair = temp.path().join("pair");
        let output = keygen()
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "firecrab", "-f"])
            .arg(&pair)
            .stdin(Stdio::null())
            .output()
            .map_err(|_| TOOL)?;
        if !output.status.success() {
            return Err(TOOL);
        }
        // Link both files without ever opening the private half or replacing a name.
        for i in 1..=10000 {
            let base = if i == 1 {
                name.to_owned()
            } else {
                format!("{name}-{i}")
            };
            let private = self.ssh.join(&base);
            let public = self.ssh.join(format!("{base}.pub"));
            match fs::hard_link(&pair, &private) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                other => other?,
            }
            match fs::hard_link(pair.with_extension("pub"), &public) {
                Ok(()) => return Ok(public),
                Err(e) => {
                    remove(&private)?;
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e.into());
                    }
                }
            }
        }
        Err(NAME)
    }

    pub fn list(&self, state: &State) -> Result<Vec<Key>> {
        let mut paths = state
            .keys
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        if self.ssh.try_exists()? {
            for entry in fs::read_dir(&self.ssh)? {
                let path = entry?.path();
                if key_name(&path).is_ok() {
                    paths.insert(path);
                }
            }
        }
        let mut list = Vec::new();
        for path in paths {
            let name = key_name(&path)?.to_owned();
            let saved = state.keys.get(&path);
            let public = read_public(&path);
            let (kind, comment, fingerprint, problem) =
                match public.as_deref().map_err(|e| *e).and_then(inspect) {
                    Ok((k, c, f)) => (
                        k,
                        c,
                        f,
                        saved
                            .filter(|s| Some(*s) != public.as_ref().ok())
                            .map(|_| "changed"),
                    ),
                    Err(TOOL) => return Err(TOOL),
                    Err(_) => (
                        String::new(),
                        String::new(),
                        String::new(),
                        Some(if saved.is_some() {
                            "changed"
                        } else {
                            "invalid"
                        }),
                    ),
                };
            list.push(Key {
                name,
                path,
                kind,
                comment,
                fingerprint,
                on: saved.is_some() && problem.is_none(),
                problem,
            });
        }
        Ok(list)
    }

    pub fn active(&self, state: &State) -> BTreeMap<PathBuf, String> {
        state
            .keys
            .iter()
            .filter(|(p, line)| {
                read_public(p).as_ref().ok() == Some(*line) && inspect(line).is_ok()
            })
            .map(|(p, line)| (p.clone(), line.clone()))
            .collect()
    }

    pub fn switch(&self, state: &mut State, path: &Path, on: bool) -> Result<bool> {
        let mut next = state.clone();
        if on {
            let line = read_public(path)?;
            inspect(&line)?;
            next.keys.insert(path.to_path_buf(), line);
        } else if next.keys.remove(path).is_none() {
            return Ok(false);
        }
        let enabled = !next.keys.is_empty();
        if enabled {
            mkdir(&self.ssh)?;
        }
        let path = self.ssh.join("config");
        let path = if path.is_symlink() {
            fs::canonicalize(path).map_err(|_| CONFIG)?
        } else {
            path
        };
        let metadata = match fs::metadata(&path) {
            Ok(m) if m.is_file() => Some(m),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            _ => return Err(CONFIG),
        };
        let before = if metadata.is_some() {
            fs::read(&path).map_err(|_| CONFIG)?
        } else {
            vec![]
        };
        let after = if enabled || state.added_include {
            include(&before, enabled)
        } else {
            before.clone()
        };
        let changed = before != after;
        if changed
            && metadata
                .as_ref()
                .is_some_and(|m| m.permissions().readonly())
        {
            return Err(CONFIG);
        }
        if enabled && changed {
            next.added_include = true;
        }
        if enabled && metadata.is_none() {
            next.created_config = true;
        }
        self.save(&next)?;
        if changed {
            let update = if !enabled && after.is_empty() && state.created_config {
                remove(&path)
            } else {
                replace(&path, &after, metadata.map(|m| m.permissions()))
            };
            if update.is_err() {
                self.save(state)?;
                return Err(CONFIG);
            }
        }
        *state = if enabled { next } else { self.state()? };
        Ok(changed && enabled)
    }

    pub fn save(&self, state: &State) -> Result<()> {
        if state.keys.is_empty() {
            let path = self.dir.join("grants.json");
            if state.granted.is_empty() {
                remove(&path)?;
            } else {
                mkdir(&self.dir)?;
                let grants = state
                    .granted
                    .iter()
                    .map(|id| {
                        (
                            *id,
                            state
                                .names
                                .get(id)
                                .cloned()
                                .unwrap_or_else(|| id.to_string()),
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                save_json(&path, &grants)?;
            }
            for file in ["config", "keys.json", "known_hosts"] {
                remove(&self.dir.join(file))?;
            }
            let _ = fs::remove_dir(&self.dir);
            return Ok(());
        }
        mkdir(&self.dir)?;
        self.repair(state)?;
        save_json(&self.dir.join("keys.json"), state)?;
        remove(&self.dir.join("grants.json"))
    }

    pub fn refresh(&self, id: Uuid, new_name: &str) -> Result<()> {
        if !self.dir.try_exists()? {
            return Ok(());
        }
        if !super::super::choose::valid_vm_name(new_name) {
            return Err(NAME);
        }
        let _lock = self.lock()?;
        let mut state = self.state()?;
        if (state.names.contains_key(&id)
            || state.granted.contains(&id)
            || state.accounts.by_id.contains_key(&id))
            && state.names.get(&id).is_none_or(|name| name != new_name)
        {
            if let Some(old) = state.names.insert(id, new_name.into()) {
                self.forget_hosts(&[old])?;
            }
            self.save(&state)?;
        }
        Ok(())
    }

    fn forget_hosts(&self, old: &[String]) -> Result<()> {
        if old.is_empty() {
            return Ok(());
        }
        let path = self.dir.join("known_hosts");
        let content = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut keep = String::new();
        for line in content.lines() {
            let host = line
                .split_whitespace()
                .next()
                .and_then(|name| name.strip_suffix(".firecrab"));
            if !host.is_some_and(|name| old.iter().any(|n| n.eq_ignore_ascii_case(name))) {
                keep.push_str(line);
                keep.push('\n');
            }
        }
        if keep != content {
            replace(&path, keep.as_bytes(), None)?;
        }
        Ok(())
    }

    pub fn inventory(&self, state: &mut State, vms: &[ShellAccessVm]) -> Result<()> {
        let current = vms.iter().map(|vm| (vm.id, vm)).collect::<BTreeMap<_, _>>();
        let mut old = Vec::new();
        for (id, name) in &state.names {
            match current.get(id) {
                None => old.extend([id.to_string(), name.clone()]),
                Some(vm) if !vm.name.eq_ignore_ascii_case(name) => old.push(name.clone()),
                Some(_) => {}
            }
        }
        self.forget_hosts(&old)?;
        let count = state.granted.len() + state.accounts.by_id.len() + state.accounts.legacy.len();
        state.accounts.legacy.clear();
        state
            .accounts
            .by_id
            .retain(|id, _| current.contains_key(id));
        state.granted.retain(|id| {
            current
                .get(id)
                .is_some_and(|vm| vm.state != VmState::Stopped)
        });
        let names = vms
            .iter()
            .filter(|v| {
                state.names.contains_key(&v.id)
                    || state.granted.contains(&v.id)
                    || state.accounts.by_id.contains_key(&v.id)
            })
            .map(|v| (v.id, v.name.clone()))
            .collect();
        if state.names != names || count != state.granted.len() + state.accounts.by_id.len() {
            state.names = names;
            self.save(state)?;
        } else {
            self.repair(state)?;
        }
        Ok(())
    }

    pub fn repair(&self, state: &State) -> Result<()> {
        if state.keys.is_empty() {
            return Ok(());
        }
        let mut body = String::new();
        for (id, user) in &state.accounts.by_id {
            if !super::super::choose::valid_account(user) {
                continue;
            }
            if let Some(name) = state
                .names
                .get(id)
                .filter(|name| super::super::choose::valid_vm_name(name))
            {
                let host = name.to_ascii_lowercase();
                body.push_str(&format!("Host {host}.firecrab\n  User {user}\n"));
            }
            body.push_str(&format!("Host {id}.firecrab\n  User {user}\n"));
        }
        let exe = std::env::current_exe()?;
        let exe = option_path(&exe)?
            .replace('$', "\\$")
            .replace('\x60', "\\\x60");
        body.push_str(&format!(
            "Host *.firecrab\n  User {}\n  ProxyCommand \"{exe}\" ssh-proxy %n %r\n",
            wanted()
        ));
        let mut count = 0;
        for public in self.active(state).keys() {
            let private = public.with_extension("");
            let identity = if private.is_file() { &private } else { public };
            body.push_str(&format!("  IdentityFile \"{}\"\n", option_path(identity)?));
            count += 1;
        }
        if count == 0 {
            body.push_str("  IdentityFile none\n");
        }
        let known = option_path(&self.dir.join("known_hosts"))?;
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        body.push_str(&format!("  IdentitiesOnly yes\n  UserKnownHostsFile \"{known}\"\n  GlobalKnownHostsFile {null}\n  StrictHostKeyChecking yes\n"));
        let path = self.dir.join("config");
        if fs::read(&path).ok().as_deref() != Some(body.as_bytes()) {
            replace(&path, body.as_bytes(), None)?;
        }
        Ok(())
    }
}

fn option_path(path: &Path) -> Result<String> {
    let name = valid_path(path)?;
    #[cfg(windows)]
    let name = name
        .strip_prefix(r"\\?\")
        .unwrap_or(name)
        .replace('\\', "/");
    Ok(name
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%"))
}

pub(super) fn include(bytes: &[u8], enabled: bool) -> Vec<u8> {
    let eol = if bytes
        .split(|b| *b == b'\n')
        .next()
        .is_some_and(|l| l.ends_with(b"\r"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let block = format!("{MARK}{eol}{INCLUDE}{eol}");
    if !enabled {
        return bytes
            .strip_prefix(block.as_bytes())
            .unwrap_or(bytes)
            .to_owned();
    }
    for line in String::from_utf8_lossy(bytes).lines() {
        let mut parts = line.split([' ', '\t', '=']).filter(|s| !s.is_empty());
        let Some(word) = parts.next() else { continue };
        if word.eq_ignore_ascii_case("include")
            && parts
                .take_while(|p| !p.starts_with('#'))
                .any(|p| p.trim_matches(['"', '\'']) == "~/.firecrab/ssh/config")
        {
            return bytes.to_owned();
        }
    }
    [block.as_bytes(), bytes].concat()
}
