use std::fs;
use std::io;
#[cfg(target_os = "macos")]
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(any(target_os = "windows", target_os = "linux", test))]
pub(crate) mod container;
pub(crate) mod instance;
mod ports;
pub(super) mod session;

pub(super) const GUEST_SCRIPT: &str =
    include_str!("../../../scripts/micromanager/dev-macos-guest.sh");
// Include the workspace manifests and compile-time resources, not the whole
// checkout: local configs, credentials, nested checkouts and build output stay home.
const SOURCE_INPUTS: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "firecrab-api",
    "firecrab-api-types",
    "firecrab-cli",
    "firecrab-helper-protocol",
    "firecrab-helper",
    "scripts/firecracker-menual",
    "scripts/micromanager/dev-macos-guest.sh",
    "scripts/micromanager/dev-session.sh",
    "assets/firecrab-motd",
    "packaging/m2images.json",
    "packaging/pipe-engines.json",
    "packaging/systemd/firecrab-ingress.service",
    "packaging/systemd/firecrab-tunnel.service",
];
// Older checkouts predate these resources and remain valid development sources.
const OPTIONAL_SOURCE_INPUTS: &[&str] = &[
    "scripts/micromanager/dev-container.Dockerfile",
    "scripts/micromanager/dev-container-bootstrap.sh",
    "scripts/micromanager/dev-container-entrypoint.sh",
    "scripts/micromanager/dev-container-publish.sh",
    "scripts/install-firecracker.sh",
    "install.sh",
    "scripts/firecrab-release.sh",
    "scripts/build-ingress.sh",
    "scripts/build-host-kernel.sh",
    "scripts/build-guest-console.sh",
    "packaging/guest-console",
    "packaging/firecrab-ui.sh",
    "scripts/verify-release-binary.sh",
    "packaging/ingress-sources.json",
    "firecrab-stack",
    "firecrab-pki",
    "examples/stacks/basic.yaml",
    "packaging/micromanager.toml",
    "packaging/systemd/firecrab-quick-tunnel.service",
    // Only 0.4 checkouts still have these two; they do not build without them.
    "firecrab-tunnel",
    "packaging/systemd/firecrab-address-updater.service",
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[cfg(target_os = "macos")]
    #[error(transparent)]
    Manifest(#[from] super::manifest::Error),
    #[error("invalid Firecrab checkout {path}: {detail}")]
    Checkout { path: PathBuf, detail: String },
    #[error("could not {action}: {source}")]
    Io {
        action: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("{0} failed; see the command output above")]
    Command(&'static str),
    #[cfg(target_os = "macos")]
    #[error("management VM is not ready; inspect `firecrab service debug --logs`")]
    GuestNotReady,
    #[cfg(target_os = "macos")]
    #[error(
        "management VM SSH at {ip} is not ready: {detail}; inspect `firecrab service debug --logs` before retrying (source upload was not attempted)"
    )]
    GuestSshUnavailable { ip: IpAddr, detail: String },
    #[cfg(target_os = "macos")]
    #[error("management VM filesystem is unhealthy: {0}; inspect `firecrab service debug --logs`")]
    GuestFilesystemUnhealthy(String),
    #[cfg(target_os = "macos")]
    #[error("management SSH failed during {0}; inspect `firecrab service debug --logs`")]
    GuestSshInterrupted(&'static str),
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    #[error(
        "guest services are ready but the localhost API is unavailable; inspect `firecrab service debug --logs`"
    )]
    LocalApiUnavailable,
}

// The 0.5.3 launcher recorded a capability, not a PID. Never signal a process by port.
fn stop_legacy_session(path: &Path) -> io::Result<()> {
    use hmac::{Hmac, KeyInit, Mac};
    use serde_json::Value;
    use uuid::Uuid;

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let Ok(record) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(());
    };
    let Some(key) = record["session"]
        .as_str()
        .filter(|s| Uuid::parse_str(s).is_ok())
    else {
        return Ok(());
    };
    let Some(port) = record["port"].as_u64().and_then(|p| u16::try_from(p).ok()) else {
        return Ok(());
    };
    let control = format!("http://127.0.0.1:{port}/__firecrab_dev/");
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(1))
        .build()
        .map_err(io::Error::other)?;

    // A reused port must not receive the previous session's credential.
    let challenge = Uuid::new_v4().to_string();
    let Ok(reply) = client.get(format!("{control}ready/{challenge}")).send() else {
        return Ok(());
    };
    let Some(proof) = reply
        .headers()
        .get("x-firecrab-ready")
        .and_then(|v| hex::decode(v.as_bytes()).ok())
    else {
        return Ok(());
    };
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).map_err(io::Error::other)?;
    mac.update(challenge.as_bytes());
    if !reply.status().is_success() || mac.verify_slice(&proof).is_err() {
        return Ok(());
    }
    let header = "X-Firecrab-Dev-Session";
    let owner = client
        .get(&control)
        .header(header, key)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<Value>())
        .map_err(io::Error::other)?;
    if owner == record {
        let reply = client
            .post(format!("{control}stop"))
            .header(header, key)
            .send()
            .map_err(io::Error::other)?;
        if !reply.status().is_success() {
            return Err(io::Error::other(
                "could not stop the old development session",
            ));
        }
    }
    Ok(())
}

/// Clean up only files created by earlier development sessions.
pub(super) fn clean_legacy_files(home: &Path) -> io::Result<()> {
    let runtime = home.join("runtime");
    let lock = match fs::OpenOptions::new()
        .write(true)
        .open(runtime.join("dev-dashboard.lock"))
    {
        Ok(lock) => {
            fs2::FileExt::try_lock_exclusive(&lock)?;
            Some(lock)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    for name in ["dev-dashboard.json", "dev-dashboard-connected.json"] {
        stop_legacy_session(&runtime.join(name))?;
    }
    drop(lock);
    for name in [
        "dev-dashboard.json",
        "dev-dashboard-connected.json",
        "dev-dashboard.mjs",
        "dev-dashboard.log",
        "dev-dashboard.lock",
    ] {
        match fs::remove_file(runtime.join(name)) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub struct Checkout {
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    pub(super) root: PathBuf,
    pub(super) channel: String,
    pub(super) archive: tempfile::NamedTempFile,
}

impl Checkout {
    pub fn prepare(path: &Path) -> Result<Self, Error> {
        let root =
            fs::canonicalize(path).map_err(|error| checkout_error(path, error.to_string()))?;
        let channel = validate_checkout(&root)?;
        let archive = tempfile::NamedTempFile::new()
            .map_err(|source| io_error("create source archive", source))?;
        let output = archive
            .reopen()
            .map_err(|source| io_error("open source archive output", source))?;
        // Windows tar uses narrow strings for -C/-f paths. Let Rust pass the
        // working directory through CreateProcessW and the archive as a handle
        // so Unicode checkout and TEMP directories do not cross that boundary.
        let status = Command::new(tar_program())
            .args(["--no-xattrs", "-cf", "-"])
            .current_dir(&root)
            .stdout(Stdio::from(output))
            .args([
                "--exclude=.git",
                "--exclude=target",
                "--exclude=node_modules",
                "--exclude=.DS_Store",
                "--exclude=.env",
                "--exclude=.env.*",
            ])
            .args(SOURCE_INPUTS)
            .args(
                OPTIONAL_SOURCE_INPUTS
                    .iter()
                    .filter(|input| root.join(input).exists()),
            )
            .env("COPYFILE_DISABLE", "1")
            .status()
            .map_err(|source| io_error("archive checkout sources", source))?;
        if !status.success() {
            return Err(Error::Command("source archive"));
        }
        Ok(Self {
            #[cfg(any(target_os = "macos", target_os = "windows", test))]
            root,
            channel,
            archive,
        })
    }
}

fn validate_checkout(root: &Path) -> Result<String, Error> {
    for input in SOURCE_INPUTS.iter().chain(
        OPTIONAL_SOURCE_INPUTS
            .iter()
            .filter(|input| root.join(input).exists()),
    ) {
        let path = root.join(input);
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| checkout_error(root, format!("{input}: {error}")))?;
        if metadata.is_symlink() || (!metadata.is_file() && !metadata.is_dir()) {
            return Err(checkout_error(
                root,
                format!("{input} must be a regular file or directory"),
            ));
        }
    }
    let manifest = read_toml(root, "Cargo.toml")?;
    let members = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| checkout_error(root, "workspace members are missing"))?;
    // Cargo resolves every member's manifest even when only selected packages build.
    for required in SOURCE_INPUTS
        .iter()
        .filter(|input| input.starts_with("firecrab-"))
    {
        if !members
            .iter()
            .any(|member| member.as_str() == Some(required))
        {
            return Err(checkout_error(
                root,
                format!("workspace member {required} is missing"),
            ));
        }
    }
    if members.iter().any(|member| {
        member.as_str().is_none_or(|name| {
            !SOURCE_INPUTS.contains(&name)
                && !(OPTIONAL_SOURCE_INPUTS.contains(&name)
                    && name.starts_with("firecrab-")
                    && root.join(name).is_dir())
        })
    }) {
        return Err(checkout_error(
            root,
            "development archive contains an unsupported workspace member",
        ));
    }
    let toolchain = read_toml(root, "rust-toolchain.toml")?;
    let channel = toolchain
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(toml::Value::as_str)
        .filter(|channel| {
            !channel.is_empty()
                && channel
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
        })
        .ok_or_else(|| checkout_error(root, "Rust toolchain channel is missing or invalid"))?;
    Ok(channel.to_string())
}

fn read_toml(root: &Path, name: &str) -> Result<toml::Value, Error> {
    let text = fs::read_to_string(root.join(name))
        .map_err(|error| checkout_error(root, format!("{name}: {error}")))?;
    toml::from_str(&text).map_err(|error| checkout_error(root, format!("{name}: {error}")))
}

fn tar_program() -> &'static str {
    if cfg!(target_os = "windows") {
        "tar.exe"
    } else {
        "/usr/bin/tar"
    }
}

/// LF-only even when the CLI was built from a Windows checkout with CRLF.
pub(super) fn guest_script(isolated: bool) -> Result<std::fs::File, Error> {
    use std::io::{Seek, Write};
    let mut script =
        tempfile::tempfile().map_err(|source| io_error("create guest build script", source))?;
    writeln!(script, "FIRECRAB_DEV_ISOLATED={}", u8::from(isolated))
        .map_err(|source| io_error("write guest development scope", source))?;
    script
        .write_all(GUEST_SCRIPT.replace("\r\n", "\n").as_bytes())
        .and_then(|_| script.rewind())
        .map_err(|source| io_error("write guest build script", source))?;
    Ok(script)
}

fn checkout_error(path: &Path, detail: impl Into<String>) -> Error {
    Error::Checkout {
        path: path.to_owned(),
        detail: detail.into(),
    }
}

pub(super) fn io_error(action: &'static str, source: io::Error) -> Error {
    Error::Io { action, source }
}

#[cfg(test)]
pub(super) mod tests {
    #[tokio::test]
    async fn clean_only_stops_the_recorded_development_session() {
        use axum::{
            Json, Router,
            extract::Path,
            http::HeaderMap,
            routing::{get, post},
        };
        use hmac::{Hmac, KeyInit, Mac};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        for (owner, same_source) in [(true, true), (false, true), (true, false)] {
            let home = tempfile::tempdir().unwrap();
            let runtime = home.path().join("runtime");
            fs::create_dir(&runtime).unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let session = uuid::Uuid::new_v4();
            let state = serde_json::json!({
                "source": home.path(), "session": session, "port": listener.local_addr().unwrap().port(),
                "api_port": 5523, "resource_port": 5524, "isolated": false,
            });
            let record = runtime.join("dev-dashboard.json");
            fs::write(&record, state.to_string()).unwrap();
            let mut response = state;
            if !same_source {
                response["source"] = serde_json::json!(runtime);
            }
            let stops = Arc::new(AtomicUsize::new(0));
            let count = stops.clone();
            let server = Router::new()
                .route(
                    "/__firecrab_dev/ready/{id}",
                    get(move |Path(id): Path<String>| async move {
                        let key = if owner { session } else { uuid::Uuid::new_v4() };
                        let mut mac =
                            Hmac::<sha2::Sha256>::new_from_slice(key.to_string().as_bytes())
                                .unwrap();
                        mac.update(id.as_bytes());
                        [("x-firecrab-ready", hex::encode(mac.finalize().into_bytes()))]
                    }),
                )
                .route(
                    "/__firecrab_dev/",
                    get(move || async move { Json(response) }),
                )
                .route(
                    "/__firecrab_dev/stop",
                    post(move |headers: HeaderMap| async move {
                        if record.exists()
                            && headers["x-firecrab-dev-session"] == session.to_string()
                        {
                            count.fetch_add(1, Ordering::SeqCst);
                        }
                    }),
                );
            let task = tokio::spawn(axum::serve(listener, server).into_future());
            tokio::task::spawn_blocking(move || {
                clean_legacy_files(home.path()).unwrap();
                clean_legacy_files(home.path()).unwrap();
                assert!(!runtime.join("dev-dashboard.json").exists());
            })
            .await
            .unwrap();
            task.abort();
            assert_eq!(
                stops.load(Ordering::SeqCst),
                usize::from(owner && same_source)
            );
        }
    }

    #[test]
    fn cleaning_old_sessions_is_idempotent_and_preserves_other_files() {
        let home = tempfile::tempdir().unwrap();
        let runtime = home.path().join("runtime");
        std::fs::create_dir(&runtime).unwrap();
        for suffix in ["json", "mjs", "log", "lock"] {
            std::fs::write(runtime.join(format!("dev-dashboard.{suffix}")), "old").unwrap();
        }
        std::fs::write(runtime.join("dev-dashboard-connected.json"), "old").unwrap();
        std::fs::write(runtime.join("other.log"), "keep").unwrap();
        super::clean_legacy_files(home.path()).unwrap();
        super::clean_legacy_files(home.path()).unwrap();
        assert_eq!(std::fs::read_dir(&runtime).unwrap().count(), 1);
        assert!(runtime.join("other.log").exists());
    }
    use super::*;

    pub(crate) fn checkout_fixture() -> tempfile::TempDir {
        let directory = tempfile::Builder::new()
            .prefix("firecrab dev 소스 ")
            .tempdir()
            .unwrap();
        for input in SOURCE_INPUTS {
            let path = directory.path().join(input);
            if input.starts_with("firecrab-") || *input == "scripts/firecracker-menual" {
                fs::create_dir_all(&path).unwrap();
            } else {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, "").unwrap();
            }
        }
        fs::write(directory.path().join("Cargo.toml"), r#"
[workspace]
members = ["firecrab-api", "firecrab-api-types", "firecrab-cli", "firecrab-helper-protocol", "firecrab-helper"]
"#).unwrap();
        fs::write(
            directory.path().join("rust-toolchain.toml"),
            "[toolchain]\nchannel = '1.97.1'\n",
        )
        .unwrap();
        directory
    }

    #[test]
    fn legacy_sources_work_without_toml_and_new_sources_include_it_in_the_archive() {
        let directory = checkout_fixture();
        Checkout::prepare(directory.path()).unwrap();
        let manifest = directory.path().join("packaging/micromanager.toml");
        fs::write(&manifest, "schema_version = 1\n").unwrap();
        let checkout = Checkout::prepare(directory.path()).unwrap();
        let output = Command::new(tar_program())
            .args(["-xOf", "-", "packaging/micromanager.toml"])
            .stdin(Stdio::from(checkout.archive.reopen().unwrap()))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"schema_version = 1\n");
    }

    #[test]
    fn source_archive_contains_edited_sources_and_compile_time_resources_only() {
        let directory = checkout_fixture();
        let source = directory.path().join("firecrab-api/src/main.rs");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(source, "edited local source").unwrap();
        for name in [
            "config.toml",
            "firecrab-api/.env",
            "firecrab-api/target/old-binary",
            "firecrab-api/.git/config",
        ] {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "must stay on the host").unwrap();
        }
        let checkout = Checkout::prepare(directory.path()).unwrap();
        let output = Command::new(tar_program())
            .args(["-tf", "-"])
            .stdin(Stdio::from(checkout.archive.reopen().unwrap()))
            .output()
            .unwrap();
        assert!(output.status.success());
        let names = String::from_utf8(output.stdout).unwrap();
        assert!(names.lines().any(|name| name == "firecrab-api/src/main.rs"));
        assert!(names.lines().any(|name| name == "packaging/m2images.json"));
        assert!(names.lines().any(|name| name == "assets/firecrab-motd"));
        assert!(
            !names
                .lines()
                .any(|name| name == "config.toml" || name.starts_with("firecrab/"))
        );
        assert!(!names.lines().any(|name| {
            name.split('/')
                .any(|part| matches!(part, ".git" | "target" | "node_modules" | ".env"))
        }));
        let output = Command::new(tar_program())
            .args(["-xOf", "-"])
            .stdin(Stdio::from(checkout.archive.reopen().unwrap()))
            .arg("firecrab-api/src/main.rs")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"edited local source");
    }

    #[test]
    fn source_archive_preserves_pipe_compile_time_resources() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let checkout = Checkout::prepare(root).unwrap();
        let unpacked = tempfile::tempdir().unwrap();
        let status = Command::new(tar_program())
            .args(["-xf", "-"])
            .current_dir(unpacked.path())
            .stdin(Stdio::from(checkout.archive.reopen().unwrap()))
            .status()
            .unwrap();
        assert!(status.success());
        for input in [
            "install.sh",
            "scripts/firecrab-release.sh",
            "scripts/build-ingress.sh",
            "scripts/build-host-kernel.sh",
            "scripts/verify-release-binary.sh",
            "packaging/ingress-sources.json",
            "packaging/pipe-engines.json",
            "packaging/systemd/firecrab-ingress.service",
            "packaging/systemd/firecrab-tunnel.service",
            "packaging/systemd/firecrab-quick-tunnel.service",
            "firecrab-stack/Cargo.toml",
            "firecrab-stack/src/lib.rs",
            "firecrab-pki/Cargo.toml",
            "firecrab-pki/src/lib.rs",
            "examples/stacks/basic.yaml",
        ] {
            assert_eq!(
                fs::read(unpacked.path().join(input)).expect(input),
                fs::read(root.join(input)).unwrap(),
                "source archive changed {input}"
            );
        }
    }

    #[test]
    fn missing_checkout_fails_before_starting_a_vm() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(
            Checkout::prepare(directory.path()),
            Err(Error::Checkout { .. })
        ));
    }

    #[test]
    fn malformed_workspace_and_toolchain_are_errors_instead_of_panics() {
        let directory = checkout_fixture();
        fs::write(
            directory.path().join("Cargo.toml"),
            "[package]\nname = 'other'\n",
        )
        .unwrap();
        assert!(matches!(
            Checkout::prepare(directory.path()),
            Err(Error::Checkout { .. })
        ));
        let directory = checkout_fixture();
        fs::write(
            directory.path().join("rust-toolchain.toml"),
            "[toolchain]\nchannel = 'stable; echo injected'\n",
        )
        .unwrap();
        assert!(matches!(
            Checkout::prepare(directory.path()),
            Err(Error::Checkout { .. })
        ));
    }
}
