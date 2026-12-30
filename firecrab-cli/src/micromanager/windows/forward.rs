//! WSL mirrors listening sockets. The management guest publishes a port by
//! DNAT, so Windows needs its own loopback listener for that rule.
use std::collections::{BTreeSet, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use firecrab_api_types::{PortForward, PortProtocol, VmState};
use serde::Deserialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vm {
    state: VmState,
    #[serde(default)]
    port_forwards: Vec<PortForward>,
}

fn ports(vms: Vec<Vm>) -> BTreeSet<u16> {
    vms.into_iter()
        .filter(|vm| vm.state == VmState::Running)
        .flat_map(|vm| vm.port_forwards)
        .filter(|rule| rule.protocol == PortProtocol::Tcp && rule.host_port != 0)
        .map(|rule| rule.host_port)
        .collect()
}

async fn serve(listener: TcpListener, to: SocketAddr) {
    // Dropping the set closes the existing connections when a rule disappears.
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = clients.join_next(), if !clients.is_empty() => {}
            accepted = listener.accept() => {
                let Ok((mut local, _)) = accepted else { return; };
                clients.spawn(async move {
                    let Ok(mut upstream) = TcpStream::connect(to).await else {return;};
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut upstream).await;
                });
            }
        }
    }
}

fn uplink(home: PathBuf) -> Option<Ipv4Addr> {
    use super::wsl;
    let _guard = super::super::resource::lock(&home).ok()?;
    if !wsl::is_running(wsl::DISTRO_NAME) {
        return None;
    }
    let address = wsl::root_shell(
        "ip -4 -o addr show dev eth0 scope global | awk 'NR==1 {split($4,a,\"/\"); print a[1]}'",
    )
    .ok()?;
    address
        .trim()
        .parse::<Ipv4Addr>()
        .ok()
        .filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}

async fn wanted(client: &reqwest::Client, url: &str) -> Result<BTreeSet<u16>, reqwest::Error> {
    let reply = client.get(url).send().await?.error_for_status()?;
    Ok(ports(reply.json().await?))
}

#[derive(Default)]
struct Relays {
    active: HashMap<u16, JoinHandle<()>>,
    address: Option<Ipv4Addr>,
    last_error: Option<String>,
}

impl Relays {
    async fn poll(&mut self, home: &std::path::Path, client: &reqwest::Client, url: &str) {
        let rules = match wanted(client, url).await {
            Ok(rules) => rules,
            Err(error) => {
                let error = error.to_string();
                if self.last_error.as_ref() != Some(&error) {
                    eprintln!("port-forward: GET {url}: {error}");
                    self.last_error = Some(error);
                }
                return;
            }
        };
        self.last_error = None;
        self.active.retain(|port, task| {
            if rules.contains(port) && !task.is_finished() {
                return true;
            }
            task.abort();
            false
        });
        if rules.is_empty() {
            self.address = None;
        } else if self.address.is_none() {
            let home = home.to_owned();
            self.address = tokio::task::spawn_blocking(move || uplink(home))
                .await
                .ok()
                .flatten();
        }
        if let Some(ip) = self.address {
            for port in rules {
                if self.active.contains_key(&port) {
                    continue;
                }
                if let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                    self.active
                        .insert(port, tokio::spawn(serve(listener, (ip, port).into())));
                }
            }
        }
    }
}

pub async fn run(home: PathBuf) {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return;
    };
    let mut relays = Relays::default();
    loop {
        // Avoid the controller's public socket. A poll must never wake a sleeping guest.
        let port = if home.join("runtime/controlled").is_file() {
            super::super::sleepy::GUEST_PORT
        } else {
            5523
        };
        let url = format!("http://127.0.0.1:{port}/api/vms");
        relays.poll(&home, &client, &url).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn a_failed_poll_keeps_the_active_listener_and_uplink() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        use axum::{Json, Router, http::StatusCode, routing::get};
        let endpoint = listener.local_addr().unwrap();
        let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let api = Router::new()
            .route("/failed", get(async || StatusCode::SERVICE_UNAVAILABLE))
            .route("/slow", get(std::future::pending::<StatusCode>))
            .route("/empty", get(async || Json(Vec::<u16>::new())));
        let service = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}", service.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(service, api).await.unwrap() });
        let mut relays = Relays {
            address: Some(Ipv4Addr::LOCALHOST),
            ..Default::default()
        };
        let relay = serve(listener, target.local_addr().unwrap());
        relays.active.insert(endpoint.port(), tokio::spawn(relay));
        let mut browser = TcpStream::connect(endpoint).await.unwrap();
        let (mut guest, _) = target.accept().await.unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(300))
            .build()
            .unwrap();
        let home = std::path::Path::new(".");
        for page in ["failed", "failed", "slow"] {
            relays.poll(home, &client, &format!("{base}/{page}")).await;
            assert!(relays.active.contains_key(&endpoint.port()));
            assert_eq!(relays.address, Some(Ipv4Addr::LOCALHOST));
            guest.write_all(b"x").await.unwrap();
            assert_eq!(browser.read_u8().await.unwrap(), b'x');
        }
        relays.poll(home, &client, &format!("{base}/empty")).await;
        assert!(relays.active.is_empty());
        assert!(relays.address.is_none() && relays.last_error.is_none());
        server.abort();
    }

    #[test]
    fn only_tcp_rules_of_running_sandboxes_get_a_listener() {
        let vms=serde_json::from_str(r#"[
          {"state":"running","portForwards":[{"hostPort":8443,"guestPort":443},{"hostPort":6778,"guestPort":53,"protocol":"udp"}]},
          {"state":"stopped","portForwards":[{"hostPort":9222,"guestPort":22}]},
          {"state":"running"}
        ]"#).unwrap();
        assert_eq!(ports(vms), BTreeSet::from([8443]));
    }

    #[tokio::test]
    async fn a_windows_loopback_client_and_a_guest_can_both_send_bytes() {
        let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(serve(listener, target.local_addr().unwrap()));
        let mut client = TcpStream::connect(address).await.unwrap();
        client.write_all(b"hello").await.unwrap();
        client.shutdown().await.unwrap();
        let (mut guest, _) = target.accept().await.unwrap();
        let mut bytes = Vec::new();
        guest.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes, b"hello");
        guest.write_all(b"reply").await.unwrap();
        guest.shutdown().await.unwrap();
        bytes.clear();
        client.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes, b"reply");
        task.abort();
        let _ = task.await;
        // Another listener can already have the old port.
        if let Ok(_probe) = TcpStream::connect(address).await {
            assert!(
                tokio::time::timeout(Duration::from_secs(1), target.accept())
                    .await
                    .is_err()
            );
        }
    }
}
