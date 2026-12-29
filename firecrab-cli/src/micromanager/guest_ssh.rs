//! SSH to a MicroVM with a pinned host key. On macOS it goes through the
//! management VM, on Windows through WSL.
use std::fs;
use std::io::{self, Read};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::resource_error::Error;

#[cfg(all(test, unix))]
mod tests;

/// How long an ssh waits for a link that is asleep, and whether it shares the
/// management VM connection.
#[derive(Clone, Copy)]
pub(crate) enum Link {
    /// A short command. On macOS it shares the connection that carries the API
    /// tunnel, when connections are reused.
    Job,
    /// A user's shell. It has its own connection to the management VM, because a
    /// reconnect of the API tunnel ends every session that shares it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Session,
}

#[derive(Clone)]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
struct Proxies {
    job: String,
    session: String,
}

#[derive(Clone)]
pub(crate) struct Target {
    pub id: Uuid,
    pub directory: PathBuf,
    address: IpAddr,
    key: PathBuf,
    known: PathBuf,
    /// `None` where the API and the VMs run on this computer.
    proxy: Option<Proxies>,
    program: PathBuf,
}

pub(crate) struct Output {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Target {
    /// Saves the operator key and the pinned host key under
    /// `<home>/runtime/agents/microvms/<id>`.
    pub fn open(
        home: &Path,
        id: Uuid,
        address: IpAddr,
        host_key: &str,
        operator_key: &str,
    ) -> Result<Self, Error> {
        let fields = host_key.split_whitespace().take(2).collect::<Vec<_>>();
        if fields.len() != 2
            || fields[0] != "ssh-ed25519"
            || !fields[1]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
        {
            return Err(invalid("The MicroVM has no valid pinned SSH host key."));
        }
        if operator_key.len() > 16384
            || !operator_key.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
        {
            return Err(invalid("Invalid MicroVM operator key"));
        }
        let directory = home.join("runtime/agents/microvms").join(id.to_string());
        fs::create_dir_all(&directory)?;
        let key = directory.join("operator-key");
        private_write(&key, operator_key.as_bytes())?;
        let known = directory.join("known_hosts");
        private_write(
            &known,
            format!("firecrab-microvm-{id} {} {}\n", fields[0], fields[1]).as_bytes(),
        )?;
        let proxy = proxies(home)?;
        Ok(Self {
            id,
            directory,
            address,
            key,
            known,
            proxy,
            program: PathBuf::from(if cfg!(windows) {
                "ssh.exe"
            } else {
                "/usr/bin/ssh"
            }),
        })
    }

    #[cfg(all(test, unix))]
    pub fn fixture(directory: PathBuf, id: Uuid, address: IpAddr, program: PathBuf) -> Self {
        Self {
            id,
            key: directory.join("operator-key"),
            known: directory.join("known_hosts"),
            directory,
            address,
            proxy: None,
            program,
        }
    }

    /// The options every connection uses. The caller adds the login and the remote
    /// command. A job's stdin is closed; a session keeps the caller's.
    pub fn ssh(&self, link: Link) -> Command {
        let mut command = Command::new(&self.program);
        command.args(["-F", "none"]);
        if matches!(link, Link::Job) {
            command.arg("-T");
        }
        let (interval, count) = match link {
            Link::Job => ("ServerAliveInterval=5", "ServerAliveCountMax=2"),
            Link::Session => ("ServerAliveInterval=15", "ServerAliveCountMax=4"),
        };
        command
            .args([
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
                interval,
                "-o",
                count,
                "-o",
                "LogLevel=ERROR",
            ])
            .arg("-o")
            .arg(ssh_path("UserKnownHostsFile", &self.known))
            .arg("-o")
            .arg(format!("HostKeyAlias=firecrab-microvm-{}", self.id));
        if let Some(proxy) = &self.proxy {
            let proxy = match link {
                Link::Job => &proxy.job,
                Link::Session => &proxy.session,
            };
            command.arg("-o").arg(format!("ProxyCommand={proxy}"));
        }
        command.arg("-i").arg(&self.key);
        if matches!(link, Link::Job) {
            command.stdin(Stdio::null());
        }
        command
    }

    /// Forward only bytes. The management SSH process has its own connection,
    /// so reconnecting the API tunnel does not close an editor's terminal.
    pub fn relay(&self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        let status = {
            let proxy = self
                .proxy
                .as_ref()
                .ok_or_else(|| io::Error::other("missing relay"))?;
            let command = proxy
                .session
                .replace("%h:%p", &format!("{}:22", self.address))
                .replace("%%", "%");
            Command::new("/bin/sh")
                .args(["-c", &format!("exec {command}")])
                .status()?
        };
        #[cfg(windows)]
        let status = Command::new("wsl.exe")
            .args([
                "-d",
                "firecrab-debian",
                "-u",
                "root",
                "--exec",
                "/bin/bash",
                "-c",
                WSL_RELAY,
                "--",
                &self.address.to_string(),
                "22",
            ])
            .status()?;
        #[cfg(any(target_os = "macos", windows))]
        if !status.success() {
            return Err(io::Error::other("SSH relay closed"));
        }
        #[cfg(target_os = "linux")]
        {
            use std::net::{Shutdown, TcpStream};
            let mut socket =
                TcpStream::connect_timeout(&(self.address, 22).into(), Duration::from_secs(5))?;
            socket.set_nodelay(true)?;
            let mut writer = socket.try_clone()?;
            std::thread::spawn(move || {
                let _ = io::copy(&mut io::stdin().lock(), &mut writer);
                let _ = writer.shutdown(Shutdown::Both);
            });
            use std::io::Write;
            let mut out = io::stdout().lock();
            let mut buf = [0; 65536];
            loop {
                let n = socket.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                out.flush()?;
            }
        }
        Ok(())
    }

    pub fn host_key(&self) -> io::Result<String> {
        let line = fs::read_to_string(&self.known)?;
        line.trim_end()
            .split_once(' ')
            .map(|(_, key)| key.to_owned())
            .ok_or_else(|| io::Error::other("missing host key"))
    }

    pub fn login(&self, user: &str) -> String {
        format!("{user}@{}", self.address)
    }

    /// Runs `remote` as `user` and keeps up to `capacity` bytes of stdout. A
    /// command that runs longer than `limit` is ended.
    pub fn run(
        &self,
        user: &str,
        remote: &str,
        input: Option<&[u8]>,
        limit: Duration,
        capacity: u64,
    ) -> Result<Output, Error> {
        let mut command = self.ssh(Link::Job);
        command
            .arg("-o")
            .arg("ClearAllForwardings=yes")
            .arg(self.login(user))
            .arg(remote);
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // A writer thread keeps a large input from deadlocking against unread output.
        let writer = input.map(|bytes| {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            let bytes = zeroize::Zeroizing::new(bytes.to_vec());
            std::thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            })
        });
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let read = move |mut stream: Box<dyn Read + Send>, capacity: u64| {
            let mut data = Vec::new();
            let _ = stream.by_ref().take(capacity).read_to_end(&mut data);
            let _ = io::copy(&mut stream, &mut io::sink());
            data
        };
        let output = std::thread::spawn(move || read(Box::new(out), capacity));
        let errors = std::thread::spawn(move || read(Box::new(err), 65536));
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = child.try_wait()? {
                if let Some(writer) = writer {
                    let _ = writer.join();
                }
                return Ok(Output {
                    code: status.code(),
                    stdout: output.join().unwrap_or_default(),
                    stderr: errors.join().unwrap_or_default(),
                });
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(invalid(
                    "The MicroVM command timed out. Check its terminal before retrying.",
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub(crate) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn private_write(path: &Path, data: &[u8]) -> Result<(), Error> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(invalid("Invalid private SSH file"));
    }
    if fs::read(path).is_ok_and(|old| old == data) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        return Ok(());
    }
    let temporary = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    use std::io::Write;
    file.write_all(data)?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(windows)]
const WSL_RELAY: &str = "exec 3<>/dev/tcp/$1/$2 || exit; exec 4<&0; cat <&3 & reader=$!; cat <&4 >&3 & writer=$!; wait -n; kill $reader $writer 2>/dev/null || :; wait";

fn proxies(home: &Path) -> Result<Option<Proxies>, Error> {
    #[cfg(target_os = "macos")]
    {
        use super::macos::ssh::Session;
        let runtime = home.join("runtime");
        let marker = fs::read_to_string(runtime.join("manager-ready")).map_err(|_| {
            invalid("The Firecrab management connection is unavailable. Reconnect service dev.")
        })?;
        let ip: IpAddr = marker
            .lines()
            .find_map(|l| l.strip_prefix("ip="))
            .ok_or_else(|| invalid("The management VM is not ready."))?
            .parse()
            .map_err(|_| invalid("Invalid management VM address"))?;
        let proxy = |session| -> Result<String, Error> {
            let settings = super::macos::management_ssh_arguments(home, session)?;
            let mut args = vec![
                "/usr/bin/ssh".to_owned(),
                "-F".into(),
                "none".into(),
                "-i".into(),
                runtime
                    .join("manager_ed25519")
                    .to_string_lossy()
                    .into_owned(),
                "-o".into(),
                ssh_path("UserKnownHostsFile", &runtime.join("known_hosts")),
                "-o".into(),
                "StrictHostKeyChecking=yes".into(),
                "-o".into(),
                "BatchMode=yes".into(),
            ];
            args.extend(
                settings
                    .into_iter()
                    .map(|s| s.to_string_lossy().into_owned()),
            );
            args.extend(["-W".into(), "%h:%p".into(), format!("root@{ip}")]);
            Ok(args
                .iter()
                .map(|s| {
                    if s == "%h:%p" {
                        quote(s)
                    } else {
                        quote(&s.replace('%', "%%"))
                    }
                })
                .collect::<Vec<_>>()
                .join(" "))
        };
        Ok(Some(Proxies {
            job: proxy(Session::Command)?,
            session: proxy(Session::Forward)?,
        }))
    }
    #[cfg(target_os = "windows")]
    {
        if super::dev::instance::load(home)?.is_some() {
            return Err(invalid(
                "MicroVM CLI access is unavailable in this container development instance.",
            ));
        }
        let relay = format!(
            r#"wsl.exe -d firecrab-debian -u root --exec /bin/bash -c "{WSL_RELAY}" -- %h %p"#
        );
        Ok(Some(Proxies {
            job: relay.clone(),
            session: relay,
        }))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = home;
        Ok(None)
    }
}

fn ssh_path(name: &str, path: &Path) -> String {
    format!(
        "{name}=\"{}\"",
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('\"', "\\\"")
    )
}
