//! Short commands share an SSH connection. A terminal or forward owns its transport.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[cfg(unix)]
use sha2::{Digest, Sha256};

use super::shell::{
    End, Lack, Limit, Line, Output, Place, Shell, Stop, available, clean, collect, nonce, quote,
    remote_script, stream,
};

pub(crate) const FIRST_START: Duration = Duration::from_secs(300);

type Forwards = Mutex<Vec<Weak<Mutex<Child>>>>;
static FORWARDS: Forwards = Mutex::new(Vec::new());

pub struct Access {
    retired: AtomicBool,
    forwards: Forwards,
    #[cfg(unix)]
    restarting: Mutex<HashMap<String, Arc<std::sync::OnceLock<()>>>>,
    root: PathBuf,
    service: SocketAddr,
    starts: Mutex<HashMap<String, Instant>>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn endpoint(url: &str) -> Result<SocketAddr, Lack> {
    let host = url.strip_prefix("http://").ok_or(Lack::Elsewhere)?;
    let host = host.strip_suffix('/').unwrap_or(host);
    let addr = if host == "localhost" || host.starts_with("localhost:") {
        let port = host
            .strip_prefix("localhost:")
            .unwrap_or("80")
            .parse()
            .map_err(|_| Lack::Elsewhere)?;
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    } else {
        host.parse::<SocketAddr>()
            .or_else(|_| {
                host.strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(host)
                    .parse()
                    .map(|ip| SocketAddr::new(ip, 80))
            })
            .map_err(|_| Lack::Elsewhere)?
    };
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return Err(Lack::Elsewhere);
    }
    Ok(addr)
}

fn left(end: Instant) -> Result<Duration, Lack> {
    end.checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or(Lack::Timeout)
}

fn get(service: SocketAddr, id: &str, what: &str, end: Instant) -> Result<Vec<u8>, Lack> {
    let mut stream = TcpStream::connect_timeout(&service, left(end)?)?;
    stream.set_write_timeout(Some(left(end)?))?;
    write!(
        stream,
        "GET /api/vms/{id}/{what} HTTP/1.0\r\nHost: {service}\r\nConnection: close\r\n\r\n"
    )?;
    let mut raw = Vec::new();
    let mut buf = [0; 4096];
    loop {
        stream.set_read_timeout(Some(left(end)?))?;
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if raw.len() + n > 32768 {
            return Err(Lack::TooLarge);
        }
        raw.extend_from_slice(&buf[..n]);
    }
    response(&raw, what)
}

fn response(raw: &[u8], what: &str) -> Result<Vec<u8>, Lack> {
    let split = raw
        .windows(4)
        .position(|p| p == b"\r\n\r\n")
        .ok_or(Lack::Invalid)?;
    let header = std::str::from_utf8(&raw[..split]).map_err(|_| Lack::Invalid)?;
    let mut lines = header.lines();
    let mut status = lines.next().ok_or(Lack::Invalid)?.split_ascii_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err(Lack::Invalid);
    }
    match status.next() {
        Some("200") => (),
        Some("404") if what == "ssh-host-key" => return Err(Lack::Starting),
        _ => return Err(Lack::Invalid),
    }
    let body = &raw[split + 4..];
    for line in lines {
        let (key, n) = line.split_once(':').ok_or(Lack::Invalid)?;
        if key.eq_ignore_ascii_case("transfer-encoding")
            || key.eq_ignore_ascii_case("content-length")
                && n.trim().parse::<usize>() != Ok(body.len())
        {
            return Err(Lack::Invalid);
        }
    }
    Ok(body.to_vec())
}

pub(super) fn private_dir(path: &Path) -> Result<(), Lack> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path)?;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(Lack::Invalid);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(Lack::Invalid);
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn unchanged(path: &Path, bytes: &[u8]) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != bytes.len() as u64 {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o777 != 0o600 {
            return false;
        }
    }
    fs::read(path).is_ok_and(|old| old == bytes)
}

pub(super) fn store(path: &Path, bytes: &[u8]) -> Result<(), Lack> {
    if unchanged(path, bytes) {
        return Ok(());
    }
    let temp = path.with_extension(nonce()?);
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&temp, path)) {
        let _ = fs::remove_file(temp);
        if !unchanged(path, bytes) {
            return Err(e.into());
        }
    }
    Ok(())
}

fn ssh_path(name: &str, path: &Path) -> String {
    let path = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("{name}=\"{path}\"")
}

#[cfg(target_os = "macos")]
fn proxy(cmd: &mut Command) -> Result<(), Lack> {
    let home = std::env::var_os("FIRECRAB_MICROMANAGER_HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("FIRECRAB_HOME").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|p| PathBuf::from(p).join("Library/Application Support/Firecrab/micromanager"))
        })
        .ok_or(Lack::Invalid)?;
    let dir = std::path::absolute(home)?.join("runtime");
    let info = fs::read_to_string(dir.join("manager-ready"))?;
    relay(cmd, &dir, &info)
}

#[cfg(any(test, target_os = "macos"))]
fn relay(cmd: &mut Command, dir: &Path, info: &str) -> Result<(), Lack> {
    let ip = info
        .lines()
        .find_map(|s| s.strip_prefix("ip="))
        .and_then(|s| s.parse::<IpAddr>().ok())
        .ok_or(Lack::Starting)?;
    let known = ssh_path("UserKnownHostsFile", &dir.join("known_hosts"));
    let key = ssh_path("IdentityFile", &dir.join("manager_ed25519"));
    let relay = [
        "/usr/bin/ssh",
        "-F",
        "none",
        "-o",
        &key,
        "-o",
        &known,
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "GlobalKnownHostsFile=/dev/null",
        "-o",
        "BatchMode=yes",
        "-o",
        "IdentitiesOnly=yes",
        "-o",
        "IdentityAgent=none",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "ServerAliveInterval=5",
        "-o",
        "ServerAliveCountMax=2",
        "-W",
        "%h:%p",
        &format!("root@{ip}"),
    ]
    .iter()
    .map(|s| {
        if *s == "%h:%p" {
            quote(s)
        } else {
            quote(&s.replace('%', "%%"))
        }
    })
    .collect::<Vec<_>>()
    .join(" ");
    cmd.arg("-o").arg(format!("ProxyCommand={relay}"));
    Ok(())
}

#[cfg(windows)]
fn proxy(cmd: &mut Command) -> Result<(), Lack> {
    cmd.arg("-o").arg(r#"ProxyCommand=wsl.exe -d firecrab-debian -u root --exec /bin/bash -c "exec 3<>/dev/tcp/$1/$2 || exit; cat <&3 & reader=$!; cat >&3; kill $reader 2>/dev/null || :; wait $reader 2>/dev/null || :" -- %h %p"#);
    Ok(())
}

fn with_proxy(mut cmd: Command) -> Result<Command, Lack> {
    cmd.env("LC_ALL", "C");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(any(target_os = "macos", windows))]
    proxy(&mut cmd)?;
    Ok(cmd)
}

impl Access {
    /// Pass the application's private SSH directory under local user data.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, Lack> {
        let url = match std::env::var("FIRECRAB_API") {
            Ok(url) => url,
            Err(std::env::VarError::NotPresent) => "http://127.0.0.1:5523".into(),
            Err(_) => return Err(Lack::Elsewhere),
        };
        Self::at(root, &url)
    }

    pub fn at(root: impl Into<PathBuf>, url: &str) -> Result<Self, Lack> {
        let root = root.into();
        if !root.is_absolute() {
            return Err(Lack::Invalid);
        }
        Ok(Self {
            root,
            service: endpoint(url)?,
            retired: Default::default(),
            forwards: Mutex::default(),
            #[cfg(unix)]
            restarting: Mutex::default(),
            starts: Mutex::default(),
        })
    }

    pub(crate) fn serves(&self, url: &str) -> bool {
        endpoint(url) == Ok(self.service)
    }
    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
        end_forwards(&self.forwards);
    }

    /// Set on the transition to running, or from the host's reported uptime.
    pub fn started(&self, vm: &Place, age: Duration) {
        #[cfg(unix)]
        self.restart(vm, Command::new("/usr/bin/ssh"));
        self.wait_for_ssh(vm, age);
    }

    pub(crate) fn wait_for_ssh(&self, vm: &Place, age: Duration) {
        if let Ok(mut starts) = self.starts.lock() {
            starts.remove(&vm.id);
            if age < FIRST_START {
                starts.insert(vm.id.clone(), Instant::now() + (FIRST_START - age));
            }
        }
    }

    fn starting(&self, vm: &Place) -> bool {
        self.starts
            .lock()
            .is_ok_and(|s| s.get(&vm.id).is_some_and(|end| *end > Instant::now()))
    }

    /// `waits`: the caller asks again until its own deadline, so a sandbox without its address or
    /// SSH key yet is one that starts. Others hear that only inside the window of a start.
    fn connect(
        &self,
        vm: &Place,
        shared: bool,
        end: Instant,
        waits: bool,
    ) -> Result<Command, Lack> {
        let starting = || waits || self.starting(vm);
        if self.retired.load(Ordering::Acquire) {
            return Err(Lack::Elsewhere);
        }
        if !vm.on {
            return Err(Lack::Off);
        }
        if !valid_id(&vm.id) {
            return Err(Lack::Invalid);
        }
        #[cfg(unix)]
        if shared {
            self.wait_for_master(vm);
        }
        vm.address.parse::<IpAddr>().map_err(|_| {
            if starting() {
                Lack::Starting
            } else {
                Lack::Invalid
            }
        })?;
        let host = match get(self.service, &vm.id, "ssh-host-key", end) {
            Err(Lack::Starting) if !starting() => return Err(Lack::Invalid),
            other => other?,
        };
        let host: serde_json::Value = serde_json::from_slice(&host).map_err(|_| Lack::Invalid)?;
        let mut fields = host["publicKey"]
            .as_str()
            .ok_or(Lack::Invalid)?
            .split_ascii_whitespace();
        if fields.next() != Some("ssh-ed25519") {
            return Err(Lack::Invalid);
        }
        let public = fields.next().ok_or(Lack::Invalid)?;
        if !public
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
        {
            return Err(Lack::Invalid);
        }
        let key = get(self.service, &vm.id, "ssh-key", end)?;
        if key.len() > 16384
            || !key.starts_with(b"-----BEGIN OPENSSH PRIVATE KEY-----")
            || !key
                .trim_ascii_end()
                .ends_with(b"-----END OPENSSH PRIVATE KEY-----")
        {
            return Err(Lack::Invalid);
        }
        self.pinned(vm, shared, public, &key).and_then(with_proxy)
    }

    pub(crate) fn ssh_files(&self, vm: &Place) -> (PathBuf, PathBuf) {
        let dir = self.root.join(&vm.id);
        (dir.join("operator"), dir.join("known_hosts"))
    }

    pub(super) fn pinned(
        &self,
        vm: &Place,
        shared: bool,
        public: &str,
        key: &[u8],
    ) -> Result<Command, Lack> {
        let dir = self.root.join(&vm.id);
        private_dir(&self.root)?;
        private_dir(&dir)?;
        let alias = format!("firecrab-microvm-{}", vm.id);
        let pinned = format!("{alias} ssh-ed25519 {public}\n");
        let (identity, known) = self.ssh_files(vm);
        store(&known, pinned.as_bytes())?;
        store(&identity, key)?;
        let mut cmd = Command::new(if cfg!(windows) {
            "ssh.exe"
        } else {
            "/usr/bin/ssh"
        });
        cmd.args([
            "-F",
            "none",
            "-o",
            "BatchMode=yes",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "IdentityAgent=none",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            if cfg!(windows) {
                "GlobalKnownHostsFile=NUL"
            } else {
                "GlobalKnownHostsFile=/dev/null"
            },
            "-o",
            "ForwardAgent=no",
            "-o",
            "ConnectTimeout=5",
            "-o",
            "LogLevel=ERROR",
            "-o",
            if shared {
                "ServerAliveInterval=5"
            } else {
                "ServerAliveInterval=15"
            },
            "-o",
            if shared {
                "ServerAliveCountMax=2"
            } else {
                "ServerAliveCountMax=4"
            },
        ])
        .arg("-o")
        .arg(ssh_path("UserKnownHostsFile", &known))
        .arg("-o")
        .arg(format!("HostKeyAlias={alias}"))
        .arg("-o")
        .arg(ssh_path("IdentityFile", &identity));
        #[cfg(unix)]
        if shared {
            // Short relative paths fit sockaddr_un even in long user directories.
            let socket = format!("{:x}", Sha256::digest(format!("{pinned}{}", vm.address)));
            cmd.current_dir(&dir).args([
                "-o",
                "ControlMaster=auto",
                "-o",
                "ControlPersist=60",
                "-o",
                &format!("ControlPath=./c-{}", &socket[..32]),
            ]);
        }
        Ok(cmd)
    }

    /// Options before the login, for a caller with its own socket forwarding.
    pub fn ssh(&self, vm: &Place) -> Result<Command, Lack> {
        self.connect(vm, false, Instant::now() + Limit::READ.time, false)
    }

    fn run_for(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        mut limit: Limit,
        waits: bool,
    ) -> Result<Output, Lack> {
        let end = Instant::now()
            .checked_add(limit.time)
            .ok_or(Lack::Invalid)?;
        let mut cmd = self.job(vm, args, end.min(Instant::now() + Limit::READ.time), waits)?;
        let read = limit.time <= Limit::READ.time;
        limit.time = left(end)?;
        let script = remote_script(script, read, Some(limit.time))?;
        let output = collect(&mut cmd, &script, limit, false)?;
        if read && output.code == 124 {
            return Err(Lack::Timeout);
        }
        if output.code != 255 {
            if let Ok(mut starts) = self.starts.lock() {
                starts.remove(&vm.id);
            }
            return Ok(output);
        }
        let error = String::from_utf8_lossy(&output.err);
        Err(failed(waits || self.starting(vm), &error))
    }

    fn job(&self, vm: &Place, args: &[&str], end: Instant, waits: bool) -> Result<Command, Lack> {
        let mut cmd = self.connect(vm, true, end, waits)?;
        cmd.args(["-T", "-o", "ClearAllForwardings=yes"])
            .arg(format!("root@{}", vm.address))
            .arg(remote(&["sh", "-s", "--"], args));
        Ok(cmd)
    }

    fn local_port(&self, vm: &Place, port: u16) -> Result<SocketAddr, Lack> {
        if !valid_id(&vm.id) || port == 0 {
            return Err(Lack::Invalid);
        }
        private_dir(&self.root)?;
        // Keep the lock separate from the file that is replaced on each change.
        let _lock = super::lock_file(&self.root.join("ports.lock"))?;
        let path = self.root.join("ports.json");
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
            Err(_) => None,
        };
        let mut ports: std::collections::BTreeMap<u16, (String, u16)> = data.unwrap_or_else(|| {
            eprintln!("firecrab-desktop: cannot read ports.json, rebuilding port assignments");
            Default::default()
        });
        let owner = (vm.id.clone(), port);
        let previous = ports
            .iter()
            .filter_map(|(&local, saved)| (saved == &owner).then_some(local));
        let local = port_for(previous.chain([port]), |p| {
            ports.get(&p).is_none_or(|saved| saved == &owner)
        })?;
        if let std::collections::btree_map::Entry::Vacant(entry) = ports.entry(local.port()) {
            entry.insert(owner);
            store(
                &path,
                &serde_json::to_vec(&ports).map_err(|_| Lack::Invalid)?,
            )?;
        }
        Ok(local)
    }

    pub fn forward(&self, vm: &Place, port: u16) -> Result<Forward, Lack> {
        self.loopback(vm, port, false)
    }

    pub(crate) fn loopback(&self, vm: &Place, port: u16, ipv6: bool) -> Result<Forward, Lack> {
        let target = if ipv6 { "[::1]" } else { "127.0.0.1" };
        if port == 0 {
            return Err(Lack::Invalid);
        }
        let end = Instant::now() + Limit::READ.time;
        let mut cmd = self.connect(vm, false, end, false)?;
        let local = self.local_port(vm, port)?;
        let ready = nonce()?;
        cmd.args([
            "-T",
            "-o",
            "ExitOnForwardFailure=yes",
            "-L",
            &format!("{local}:{target}:{port}"),
            &format!("root@{}", vm.address),
            &format!("printf '%s\\n' {ready}; exec cat >/dev/null"),
        ]);
        let forward = open_forward(cmd, local, end, &ready)?;
        register(&self.forwards, &forward.child)?;
        if self.retired.load(Ordering::Acquire) {
            return Err(Lack::Elsewhere);
        }
        Ok(forward)
    }
}

fn port_for(
    preferred: impl IntoIterator<Item = u16>,
    allowed: impl Fn(u16) -> bool,
) -> Result<SocketAddr, Lack> {
    for requested in preferred.into_iter().chain([0; 32]) {
        let Ok(socket) = TcpListener::bind((Ipv4Addr::LOCALHOST, requested)) else {
            continue;
        };
        let local = socket.local_addr()?;
        drop(socket);
        // The CLI version does not identify the running service. Older services own 8080.
        if local.port() == 8080 || !allowed(local.port()) {
            continue;
        }
        // Probe separately: a dual-stack wildcard can cover both families.
        if TcpListener::bind((Ipv4Addr::UNSPECIFIED, local.port())).is_ok()
            && TcpListener::bind((std::net::Ipv6Addr::UNSPECIFIED, local.port())).is_ok()
        {
            return Ok(local);
        }
    }
    Err(Lack::Busy)
}

fn open_forward(
    mut cmd: Command,
    local: SocketAddr,
    end: Instant,
    ready: &str,
) -> Result<Forward, Lack> {
    let child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let link = Forward {
        port: local.port(),
        child: Arc::new(Mutex::new(child)),
    };
    register(&FORWARDS, &link.child)?;
    let mut out = link
        .child
        .lock()
        .map_err(|_| Lack::Invalid)?
        .stdout
        .take()
        .ok_or(Lack::Invalid)?;
    #[cfg(unix)]
    super::shell::nonblocking(&out)?;
    let expected = format!("{ready}\n");
    let mut buf = vec![0; expected.len()];
    let mut count = 0;
    while Instant::now() < end {
        count += available(&mut out, &mut buf[count..])?;
        if !link.alive() {
            return Err(Lack::Invalid);
        }
        if count == buf.len() {
            if buf != expected.as_bytes() {
                return Err(Lack::Invalid);
            }
            return Ok(link);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(Lack::Timeout)
}

fn remote(prefix: &[&str], args: &[&str]) -> String {
    let words = prefix
        .iter()
        .chain(args)
        .map(|s| quote(s))
        .collect::<Vec<_>>()
        .join(" ");
    format!("LC_ALL=C {words}")
}

pub struct Forward {
    pub port: u16,
    child: Arc<Mutex<Child>>,
}
impl Forward {
    pub fn alive(&self) -> bool {
        self.child
            .lock()
            .is_ok_and(|mut child| matches!(child.try_wait(), Ok(None)))
    }
}
impl Drop for Forward {
    fn drop(&mut self) {
        end_forward(&self.child);
    }
}

fn register(list: &Forwards, child: &Arc<Mutex<Child>>) -> Result<(), Lack> {
    let mut active = list.lock().map_err(|_| Lack::Busy)?;
    active.retain(|link| link.strong_count() > 0);
    active.push(Arc::downgrade(child));
    Ok(())
}

/// What ssh says when nothing listens yet. On macOS the relay of the manager just closes, so
/// ssh says nothing at all. A refused key or a changed host is never this.
pub(crate) fn not_listening(error: &str) -> bool {
    let error = error.trim();
    if ["Permission denied", "Host key verification failed"]
        .iter()
        .any(|s| error.contains(s))
    {
        return false;
    }
    error.is_empty()
        || [
            "Connection refused",
            "Connection timed out",
            "No route to host",
            "Connection closed",
            "Connection reset",
        ]
        .iter()
        .any(|s| error.contains(s))
}

/// The failure of a job that ended with 255: a sandbox that is still starting waits.
fn failed(starting: bool, error: &str) -> Lack {
    if starting && not_listening(error) {
        return Lack::Starting;
    }
    Lack::NoAnswer(clean(error))
}

pub fn end_all_forwards() {
    end_forwards(&FORWARDS);
}

fn end_forwards(list: &Forwards) {
    let pending = std::mem::take(&mut *list.lock().unwrap_or_else(|e| e.into_inner()));
    for child in pending.into_iter().filter_map(|link| link.upgrade()) {
        end_forward(&child);
    }
}

fn end_forward(child: &Mutex<Child>) {
    let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
    let _ = child.kill();
    let _ = child.wait();
}

impl Shell for Access {
    fn command(&self, vm: &Place, args: &[&str], terminal: bool) -> Result<Command, Lack> {
        let mut cmd = self.connect(vm, !terminal, Instant::now() + Limit::READ.time, false)?;
        #[cfg(windows)]
        if terminal {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0);
        }
        cmd.args([
            if terminal { "-tt" } else { "-T" },
            "-o",
            "ClearAllForwardings=yes",
        ])
        .arg(format!("root@{}", vm.address));
        if !args.is_empty() {
            cmd.arg(remote(&[], args));
        }
        Ok(cmd)
    }

    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        self.run_for(vm, script, args, limit, false)
    }

    fn run_waiting(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        limit: Limit,
    ) -> Result<Output, Lack> {
        self.run_for(vm, script, args, limit, true)
    }

    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        if stop.asked() {
            return End::Stopped;
        }
        let script = match remote_script(script, true, None) {
            Ok(script) => script,
            Err(e) => return End::Failed(e),
        };
        match self.job(vm, args, Instant::now() + Limit::READ.time, false) {
            Ok(mut cmd) => stream(&mut cmd, &script, stop, line, false),
            Err(e) => End::Failed(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_port_table_starts_again_and_remembers_the_next_choice() {
        let dir = tempfile::tempdir().unwrap();
        let access = Access::at(dir.path(), "http://127.0.0.1").unwrap();
        let vm = Place {
            id: "one".into(),
            ..Default::default()
        };
        fs::write(dir.path().join("ports.json"), b"{").unwrap();
        let local = access.local_port(&vm, 8080).unwrap();
        assert_eq!(access.local_port(&vm, 8080).unwrap(), local);
    }

    #[test]
    fn the_port_lock_can_read_and_write_without_truncating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ports.lock");
        let mut lock = super::super::lock_file(&path).unwrap();
        lock.write_all(b"test").unwrap();
        drop(lock);
        let mut data = String::new();
        super::super::lock_file(&path)
            .unwrap()
            .read_to_string(&mut data)
            .unwrap();
        assert_eq!(data, "test");
    }

    #[test]
    fn an_unshared_connection_uses_the_two_pinned_files() {
        let dir = tempfile::tempdir().unwrap();
        let access = Access::at(dir.path().join("%h fixture"), "http://127.0.0.1").unwrap();
        let vm = Place {
            id: "dev".into(),
            ..Default::default()
        };
        let command = access.pinned(&vm, false, "fixture", b"sample").unwrap();
        assert!(!command.get_args().any(|a| a == "-i"));
        let (identity, known) = access.ssh_files(&vm);
        assert!(fs::read(identity).unwrap() == b"sample");
        assert!(fs::read(known).unwrap() == b"firecrab-microvm-dev ssh-ed25519 fixture\n");
    }

    #[test]
    fn unchanged_connection_files_keep_their_modification_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture");
        store(&path, b"one").unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(123456))
            .unwrap();
        let before = file.metadata().unwrap().modified().unwrap();
        store(&path, b"one").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        drop(file);
        store(&path, b"two").unwrap();
        assert!(fs::read(path).unwrap() == b"two");
    }

    #[test]
    fn a_forward_keeps_its_origin_across_restarts_and_sandbox_names() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Access::at(dir.path(), "http://127.0.0.1").unwrap();
        let mut vm = Place {
            id: "a".into(),
            name: "dev".into(),
            ..Default::default()
        };
        let local = open().local_port(&vm, 8080).unwrap().port();
        assert_ne!(local, 8080);
        assert_eq!(open().local_port(&vm, 8080).unwrap().port(), local);
        vm.id = "b".into();
        assert_ne!(open().local_port(&vm, local).unwrap().port(), local);
    }

    #[cfg(unix)]
    #[test]
    fn an_unrelated_listener_cannot_confirm_a_failed_login() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep .1; exit 1"]);
        assert!(
            open_forward(
                cmd,
                listener.local_addr().unwrap(),
                Instant::now() + Limit::READ.time,
                "ready"
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_the_remote_ready_line_confirms_the_forward() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo ready; read -r wait"]);
        let forward = open_forward(
            cmd,
            port_for([0], |_| true).unwrap(),
            Instant::now() + Limit::READ.time,
            "ready",
        )
        .unwrap();
        assert!(forward.alive());
        let mut child = forward.child.lock().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        drop(child);
        assert!(!forward.alive());
    }

    #[test]
    fn a_wildcard_listener_reserves_the_port() {
        let listener = TcpListener::bind(("::", 0)).unwrap();
        let busy = listener.local_addr().unwrap().port();
        assert_ne!(port_for([busy], |_| true).unwrap().port(), busy);
    }

    #[test]
    fn malformed_or_partial_responses_return_no_body() {
        for reply in [
            "HTTP/1.0 200 OK\r\nContent-Length: 7\r\n\r\nx",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nx",
            "HTTP/1.0 307 Redirect\r\n\r\nx",
            "bad 200\r\n\r\nx",
        ] {
            assert!(matches!(
                response(reply.as_bytes(), "ssh-key"),
                Err(Lack::Invalid)
            ));
        }
        assert!(matches!(
            response(b"HTTP/1.1 404 Missing\r\n\r\n", "ssh-host-key"),
            Err(Lack::Starting)
        ));
        assert!(response(b"HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\nx", "ssh-key").is_ok());
    }

    #[test]
    fn manager_paths_are_quoted_and_only_numeric_addresses_are_accepted() {
        let mut cmd = Command::new("ssh");
        let dir = Path::new("/Application Support/it's %h");
        assert!(relay(&mut cmd, dir, "ip=192.0.2.1; false").is_err());
        relay(&mut cmd, dir, "ip=192.0.2.1\n").unwrap();
        let args = cmd.get_args().last().unwrap().to_string_lossy();
        // Windows joins paths with a backslash, which ssh reads as two.
        #[cfg(windows)]
        let args = args.replace(r"\\", "/");
        assert!(args.contains("'\\''") && args.contains("%%h") && args.contains("'%h:%p'"));
        assert!(args.contains("StrictHostKeyChecking=yes"));
        for name in [
            r#"IdentityFile="/Application Support/it's %%%%h/manager_ed25519""#,
            r#"UserKnownHostsFile="/Application Support/it's %%%%h/known_hosts""#,
        ] {
            assert!(args.contains(&format!(" '-o' {} ", quote(name))));
        }
    }

    #[test]
    fn only_short_jobs_share_a_private_socket_bound_to_the_host_pin() {
        let dir = std::env::temp_dir().join(format!("%h {}", nonce().unwrap()));
        let access = Access::at(&dir, "http://127.0.0.1").unwrap();
        let vm = Place {
            id: "one".into(),
            address: "192.0.2.1".into(),
            ..Place::default()
        };
        let command = |pin, shared| {
            let cmd = access.pinned(&vm, shared, pin, b"fixture-content").unwrap();
            cmd.get_args()
                .map(|s| s.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let first = command("one", true);
        let rotated = command("two", true);
        let session = command("two", false);
        #[cfg(unix)]
        let permissions = {
            use std::os::unix::fs::PermissionsExt;
            let mode = |name| fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
            [mode("one"), mode("one/operator"), mode("one/known_hosts")]
        };
        fs::remove_dir_all(&dir).unwrap();
        assert!(first.iter().any(|a| a == "StrictHostKeyChecking=yes"));
        assert!(
            first
                .iter()
                .any(|a| a == "HostKeyAlias=firecrab-microvm-one")
        );
        assert!(!first.iter().any(|a| a.contains("fixture-content")));
        let exact = format!(
            r#"IdentityFile="{}""#,
            dir.join("one")
                .join("operator")
                .to_string_lossy()
                .replace('\\', "\\\\")
                .replace('%', "%%")
        );
        assert!(first.windows(2).any(|args| args == ["-o", &exact]));
        assert!(!session.iter().any(|a| a.contains("ControlMaster")));
        #[cfg(unix)]
        {
            assert_eq!(permissions, [0o700, 0o600, 0o600]);
            assert!(first.iter().any(|a| a == "ControlPersist=60"));
            assert_ne!(first, rotated);
        }
        #[cfg(windows)]
        assert_eq!(first, rotated);
    }
}

#[cfg(unix)]
mod master;

#[cfg(all(test, unix))]
mod cleanup;

#[test]
fn silence_or_a_closed_connection_means_a_start_but_a_refused_key_never_does() {
    for error in [
        "",
        "  \n",
        "ssh: connect to host 10.0.0.2 port 22: Connection refused",
        "kex_exchange_identification: Connection closed by remote host",
        "Connection reset by 10.0.0.2 port 22",
        "ssh: connect to host 10.0.0.2 port 22: Connection timed out",
        "ssh: connect to host 10.0.0.2 port 22: No route to host",
    ] {
        assert!(not_listening(error), "{error:?}");
        assert_eq!(failed(true, error), Lack::Starting);
    }
    assert_eq!(failed(false, ""), Lack::NoAnswer(String::new()));
    for error in [
        "root@10.0.0.2: Permission denied (publickey).",
        "Host key verification failed.\nConnection closed",
        "sh: 1: podbag: not found",
    ] {
        assert!(!not_listening(error), "{error:?}");
        assert!(matches!(failed(true, error), Lack::NoAnswer(_)));
    }
}

#[test]
fn a_terminal_that_waits_on_an_old_sandbox_leaves_the_answers_of_others_alone() {
    use crate::terminals::{Kind, Size, State, Terminals};

    let dir = tempfile::tempdir().unwrap();
    let access = Arc::new(Access::at(dir.path(), "http://127.0.0.1:5523").unwrap());
    // On for hours as far as the app knows, and without an address: no question leaves here.
    let vm = Place {
        id: "guest".into(),
        name: "guest".into(),
        on: true,
        ..Place::default()
    };
    let shell = access.clone();
    let mut terminals = Terminals::new(
        Arc::new(move || Ok(shell.clone() as Arc<dyn Shell>)),
        Arc::new(|| {}),
    );
    let key = terminals
        .open(&vm, Kind::Shell, Size { rows: 24, cols: 80 })
        .unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while terminals.rows(&vm.id)[0].state != State::Waiting {
        assert!(Instant::now() < end, "{:?}", terminals.rows(&vm.id));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!access.starting(&vm));
    let answer = Shell::run(&*access, &vm, "exit 0", &[], Limit::READ);
    assert!(matches!(answer, Err(Lack::Invalid)), "{:?}", answer.err());
    terminals.close(key);
}

#[test]
fn ssh_can_become_ready_after_three_minutes_on_the_first_boot() {
    let dir = tempfile::tempdir().unwrap();
    let access = Access::at(dir.path(), "http://127.0.0.1:5523").unwrap();
    let vm = Place {
        id: "guest".into(),
        on: true,
        ..Place::default()
    };
    access.started(&vm, Duration::from_secs(181));
    assert!(access.starting(&vm));
    access.started(&vm, Duration::from_secs(300));
    assert!(!access.starting(&vm));
    #[cfg(unix)]
    access.wait_for_master(&vm);
}
