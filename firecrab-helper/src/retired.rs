//! Removes what the retired fixed-address service left on this host.
//!
//! Earlier releases installed a unit that runs `firecrab pipe firecrab-sync`.
//! The command is gone, so the unit would fail and restart every five seconds.
//! They also made Quick Tunnels for the addresses, which would keep the apps
//! public at temporary URLs that the user never asked for.
//! The helper does this instead of `install.sh` because every update restarts
//! the helper, while a self-update only replaces binaries.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use firecrab_helper_protocol::network::HelperFailure;
use firecrab_helper_protocol::pipe::{
    Config, Operation, QuickTunnelRequest, QuickTunnelTarget, Snapshot,
};
use serde_json::Value;
use tokio::process::Command;
use uuid::Uuid;

/// Unit that kept the registered addresses up to date.
const UNIT: &str = "firecrab-address-updater.service";

/// Tries for one connector, a second apart, while another Pipe change runs.
/// Such a change may wait 30 seconds for a connector to stop.
const ATTEMPTS: u32 = 30;

/// Cleans up once; after a failure the next helper start tries again.
pub async fn remove_fixed_addresses() {
    let directory = |name: &str, default: &str| {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| default.into()))
    };
    let unitdir = directory("UNITDIR", "/etc/systemd/system");
    let confdir = directory("CONFDIR", "/etc/firecrab");
    if let Err(error) = remove(&unitdir, &confdir, systemctl, crate::pipe::run).await {
        tracing::warn!(%error, "could not remove the retired fixed addresses");
    }
}

/// Runs `systemctl` and turns a non-zero exit into an error with its message.
async fn systemctl(args: &[&str]) -> io::Result<()> {
    let output = Command::new("systemctl").args(args).output().await?;
    if output.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "systemctl {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

/// Removes the unit, then the connectors, and the file that names them last.
async fn remove(
    unitdir: &Path,
    confdir: &Path,
    systemctl: impl AsyncFn(&[&str]) -> io::Result<()>,
    pipe: impl AsyncFn(Operation) -> Result<Snapshot, HelperFailure>,
) -> io::Result<()> {
    let unit = unitdir.join(UNIT);
    if unit.is_file() {
        // A running updater writes the address file again, so it has to stop first.
        systemctl(&["disable", "--now", UNIT]).await?;
        fs::remove_file(&unit)?;
        systemctl(&["daemon-reload"]).await?;
        tracing::info!("removed the retired {UNIT}");
    }
    let addresses = confdir.join("pipe/firecrab-addresses.json");
    let file = fs::read(&addresses);
    let saved = file.as_ref().ok().and_then(|data| {
        serde_json::from_slice(data)
            .map_err(|error| {
                tracing::warn!(%error, "could not read the retired fixed addresses");
            })
            .ok()
    });
    remove_connectors(&confdir.join("pipe/manifest.json"), saved.as_ref(), pipe)
        .await
        .map_err(io::Error::other)?;
    match file {
        Ok(_) => fs::remove_file(&addresses),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Deletes the connectors that Firecrab made for an address. Earlier releases
/// also did this when the address was deleted. A Quick Tunnel that the user made
/// and then selected for an address stays.
async fn remove_connectors(
    manifest: &Path,
    saved: Option<&Value>,
    pipe: impl AsyncFn(Operation) -> Result<Snapshot, HelperFailure>,
) -> Result<(), HelperFailure> {
    let owned: Vec<(Uuid, String)> = saved
        .and_then(|value| value["bindings"].as_array())
        .into_iter()
        .flatten()
        .filter(|binding| binding["ownedConnector"] == true)
        .filter_map(|binding| {
            let id = binding["connectorId"].as_str()?.parse().ok()?;
            Some((id, format!("Firecrab: {}", binding["subdomain"].as_str()?)))
        })
        .collect();
    // Avoid a privileged snapshot on every later startup. The live snapshot
    // still decides what to delete if the manifest changed while we read it.
    if owned.is_empty()
        && (!manifest.is_file()
            || Config::read(manifest).is_ok_and(|config| {
                config
                    .quick_tunnels
                    .iter()
                    .all(|entry| !matches!(entry.target, QuickTunnelTarget::Service { .. }))
            }))
    {
        return Ok(());
    }
    for tunnel in pipe(Operation::Inspect).await?.quick_tunnels {
        // After a failed cleanup the user may have given it another use and name.
        if matches!(tunnel.target, QuickTunnelTarget::Service { .. })
            || owned
                .iter()
                .any(|(id, name)| *id == tunnel.id && *name == tunnel.name)
        {
            delete(tunnel.id, &pipe).await?;
            tracing::info!(name = %tunnel.name, "removed the connector of a retired fixed address");
        }
    }
    Ok(())
}

/// Deletes one connector. The CLI refuses while another Pipe change runs, for
/// example when the API publishes its services after the same update.
async fn delete(
    id: Uuid,
    pipe: &impl AsyncFn(Operation) -> Result<Snapshot, HelperFailure>,
) -> Result<(), HelperFailure> {
    let mut attempt = 1;
    loop {
        let request = QuickTunnelRequest::Delete { id };
        match pipe(Operation::ManageQuickTunnel { request }).await {
            Err(HelperFailure::Internal { detail })
                if attempt < ATTEMPTS && detail.contains("another pipe change is running") =>
            {
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            result => return result.map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    /// An installation with the old unit, its address file and an unrelated Pipe file.
    fn installation(addresses: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let (unitdir, confdir) = (root.path().join("units"), root.path().join("conf"));
        fs::create_dir_all(&unitdir).unwrap();
        fs::create_dir_all(confdir.join("pipe")).unwrap();
        fs::write(unitdir.join(UNIT), "[Service]\n").unwrap();
        fs::write(confdir.join("pipe/firecrab-addresses.json"), addresses).unwrap();
        fs::write(confdir.join("pipe/manifest.json"), r#"{"routes":[]}"#).unwrap();
        (root, unitdir, confdir)
    }

    /// The part of a saved address that the cleanup reads, and its secret.
    fn address(subdomain: &str, connector: u128, owned: bool) -> Value {
        json!({"subdomain": subdomain, "connectorId": Uuid::from_u128(connector).to_string(),
               "ownedConnector": owned, "token": "secret"})
    }

    /// Live Pipe state with these connectors.
    fn snapshot(connectors: &[(u128, &str)]) -> Snapshot {
        let connectors: Vec<_> = connectors
            .iter()
            .map(|(id, name)| {
                json!({"id": Uuid::from_u128(*id).to_string(), "name": name,
                       "target": {"type": "apps", "upstreams": ["127.0.0.1:9000"]},
                       "unit": {"unit": "", "loadState": "", "activeState": "", "subState": "", "mainPid": 0}})
            })
            .collect();
        serde_json::from_value(json!({"config": null, "units": [], "nginxAvailable": true,
                                      "cloudflaredAvailable": true, "quickTunnels": connectors}))
        .unwrap()
    }

    fn failure(detail: &str) -> HelperFailure {
        HelperFailure::Internal {
            detail: detail.into(),
        }
    }

    async fn no_systemctl_error(_: &[&str]) -> io::Result<()> {
        Ok(())
    }

    async fn no_pipe_change(operation: Operation) -> Result<Snapshot, HelperFailure> {
        panic!("unexpected {operation:?}")
    }

    #[tokio::test]
    async fn a_044_service_is_retired_once_even_without_a_readable_address_file() {
        for file in ["valid", "missing", "invalid", "unreadable"] {
            let (_root, unitdir, confdir) = installation(r#"{"bindings":[]}"#);
            let addresses = confdir.join("pipe/firecrab-addresses.json");
            match file {
                "missing" => fs::remove_file(&addresses).unwrap(),
                "invalid" => fs::write(&addresses, "{").unwrap(),
                "unreadable" => {
                    fs::remove_file(&addresses).unwrap();
                    fs::create_dir(&addresses).unwrap();
                }
                _ => {}
            }
            let manifest = confdir.join("pipe/manifest.json");
            fs::write(
                &manifest,
                include_bytes!(
                    "../../firecrab-helper-protocol/tests/fixtures/v0.4.4-quick-tunnels.json"
                ),
            )
            .unwrap();
            let mut config = Config::read(&manifest).unwrap();
            let retired = config.quick_tunnels.remove(0);
            let pipe = async |operation| match operation {
                Operation::Inspect => {
                    let mut live = snapshot(&[(1, "Renamed"), (2, "App"), (3, "Routes")]);
                    for (row, entry) in live
                        .quick_tunnels
                        .iter_mut()
                        .zip(Config::read(&manifest).unwrap().quick_tunnels)
                    {
                        row.id = entry.id;
                        row.target = entry.target;
                    }
                    Ok(live)
                }
                Operation::ManageQuickTunnel {
                    request: QuickTunnelRequest::Delete { id },
                } => {
                    assert_eq!(id, retired.id);
                    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
                    Ok(snapshot(&[]))
                }
                other => panic!("unexpected {other:?}"),
            };
            let result = remove(&unitdir, &confdir, no_systemctl_error, pipe).await;
            assert_eq!(Config::read(&manifest).unwrap(), config);
            if file == "unreadable" {
                assert!(result.is_err());
                fs::remove_dir(&addresses).unwrap();
            } else {
                result.unwrap();
            }
            remove(&unitdir, &confdir, no_systemctl_error, no_pipe_change)
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn stops_the_updater_before_deleting_its_unit_and_tokens() {
        let (_root, unitdir, confdir) = installation("{}");
        let tokens = confdir.join("pipe/firecrab-addresses.json");
        let calls = RefCell::new(Vec::new());
        let systemctl = async |args: &[&str]| {
            if args[0] == "disable" {
                assert!(unitdir.join(UNIT).exists() && tokens.exists());
            }
            calls.borrow_mut().push(args.join(" "));
            Ok(())
        };
        // A second start finds nothing and leaves systemd alone.
        for _ in 0..2 {
            remove(&unitdir, &confdir, systemctl, no_pipe_change)
                .await
                .unwrap();
        }
        assert_eq!(
            *calls.borrow(),
            [&format!("disable --now {UNIT}"), "daemon-reload"]
        );
        assert!(!unitdir.join(UNIT).exists() && !tokens.exists());
        assert!(confdir.join("pipe/manifest.json").exists());
    }

    #[tokio::test]
    async fn keeps_everything_for_the_next_start_when_the_updater_does_not_stop() {
        let addresses = json!({"bindings": [address("alpha", 1, true)]}).to_string();
        let (_root, unitdir, confdir) = installation(&addresses);
        let no_bus = async |_: &[&str]| Err(io::Error::other("no bus"));
        remove(&unitdir, &confdir, no_bus, no_pipe_change)
            .await
            .unwrap_err();
        assert!(unitdir.join(UNIT).exists());
        assert!(confdir.join("pipe/firecrab-addresses.json").exists());
    }

    #[tokio::test]
    async fn deletes_only_the_connectors_that_were_made_for_an_address() {
        let addresses = json!({"bindings": [
            address("alpha", 1, true),
            address("renamed", 2, true),
            address("selected", 3, false),
            address("already-gone", 4, true),
        ]});
        let (_root, unitdir, confdir) = installation(&addresses.to_string());
        let deletes = RefCell::new(Vec::new());
        let pipe = async |operation| match operation {
            Operation::Inspect => Ok(snapshot(&[
                (1, "Firecrab: alpha"),
                (2, "Shop"),
                (3, "Firecrab: selected"),
                (5, "Firecrab: other"),
            ])),
            Operation::ManageQuickTunnel {
                request: QuickTunnelRequest::Delete { id },
            } => {
                deletes.borrow_mut().push(id.as_u128());
                // The first try meets another change.
                if deletes.borrow().len() == 1 {
                    return Err(failure("[ERROR] another pipe change is running\n"));
                }
                Ok(snapshot(&[]))
            }
            other => panic!("unexpected {other:?}"),
        };
        remove(&unitdir, &confdir, no_systemctl_error, pipe)
            .await
            .unwrap();
        assert_eq!(*deletes.borrow(), [1, 1]);
        assert!(!confdir.join("pipe/firecrab-addresses.json").exists());
    }

    #[tokio::test]
    async fn keeps_the_address_file_until_every_connector_is_deleted() {
        let addresses = json!({"bindings": [address("alpha", 1, true), address("beta", 2, true)]});
        let (_root, unitdir, confdir) = installation(&addresses.to_string());
        let tokens = confdir.join("pipe/firecrab-addresses.json");
        let left = RefCell::new(vec![(1, "Firecrab: alpha"), (2, "Firecrab: beta")]);
        let broken = RefCell::new(true);
        let pipe = async |operation| {
            if let Operation::ManageQuickTunnel {
                request: QuickTunnelRequest::Delete { id },
            } = operation
            {
                if id.as_u128() == 2 && *broken.borrow() {
                    return Err(failure("cloudflared is unavailable"));
                }
                left.borrow_mut().retain(|(left, _)| *left != id.as_u128());
            }
            Ok(snapshot(&left.borrow()))
        };
        let error = remove(&unitdir, &confdir, no_systemctl_error, pipe)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("cloudflared is unavailable"));
        assert!(tokens.exists() && left.borrow().len() == 1);

        // The next start skips the deleted connector and finishes.
        *broken.borrow_mut() = false;
        remove(&unitdir, &confdir, no_systemctl_error, pipe)
            .await
            .unwrap();
        assert!(!tokens.exists() && left.borrow().is_empty());
    }

    #[tokio::test]
    async fn deletes_an_address_file_that_it_cannot_read() {
        let (_root, unitdir, confdir) = installation("{\"bindings\": [");
        remove(&unitdir, &confdir, no_systemctl_error, no_pipe_change)
            .await
            .unwrap();
        assert!(!confdir.join("pipe/firecrab-addresses.json").exists());
    }
}
