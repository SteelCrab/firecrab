use super::*;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::mpsc::Receiver;

pub(crate) struct Tunnel {
    pub argument: String,
    pub config: Value,
}

// Only check the two standard listeners when the person opens the address row.
// Fetch model data only for the address they submit.
pub(crate) fn suggestions() -> Vec<&'static str> {
    ["http://127.0.0.1:11434/v1", "http://127.0.0.1:1234/v1"]
        .into_iter()
        .filter(|url| {
            address(url).is_ok_and(|(server, _)| {
                TcpStream::connect_timeout(&server, Duration::from_millis(50)).is_ok()
            })
        })
        .collect()
}

fn address(value: &str) -> Result<(SocketAddr, String), ()> {
    let value = value.trim();
    let url = url::Url::parse(&if value.contains("://") {
        value.to_owned()
    } else {
        format!("http://{value}")
    })
    .map_err(|_| ())?;
    if url.scheme() != "http"
        || url.password().is_some()
        || !url.username().is_empty()
        || url.query().is_some()
        || url.fragment().is_some()
        || value.contains(['{', '}'])
        || value.chars().any(char::is_control)
    {
        return Err(());
    }
    let ip = match url.host().ok_or(())? {
        url::Host::Domain("localhost") => IpAddr::from([127, 0, 0, 1]),
        url::Host::Ipv4(ip) => IpAddr::V4(ip),
        url::Host::Ipv6(ip) => IpAddr::V6(ip),
        _ => return Err(()),
    };
    if !ip.is_loopback() {
        return Err(());
    }
    let port = url.port_or_known_default().filter(|n| *n != 0).ok_or(())?;
    let path = url.path().trim_end_matches('/');
    Ok((
        SocketAddr::new(ip, port),
        if path.is_empty() {
            "/v1".into()
        } else {
            path.into()
        },
    ))
}
fn discover(server: SocketAddr, path: &str) -> Result<Value, ()> {
    let timeout = Some(Duration::from_secs(4));
    let mut socket = TcpStream::connect_timeout(&server, Duration::from_secs(2)).map_err(|_| ())?;
    socket.set_read_timeout(timeout).map_err(|_| ())?;
    socket.set_write_timeout(timeout).map_err(|_| ())?;
    write!(socket,"GET {path}/models HTTP/1.0\r\nHost: {server}\r\nAccept: application/json\r\nConnection: close\r\n\r\n").map_err(|_|())?;
    let mut bytes = vec![];
    socket
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    let header = bytes.windows(4).position(|w| w == b"\r\n\r\n").ok_or(())?;
    if !bytes.starts_with(b"HTTP/1.1 200 ") && !bytes.starts_with(b"HTTP/1.0 200 ") {
        return Err(());
    }
    let value: Value = serde_json::from_slice(&bytes[header + 4..]).map_err(|_| ())?;
    let mut models = serde_json::Map::new();
    for row in driver::list(&value["data"]).iter().take(4096) {
        if let Some(id) = row["id"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 512
                && !s.chars().any(|c| c.is_control() || matches!(c, '{' | '}'))
        }) {
            models.insert(id.to_owned(), json!({"name":id}));
        }
    }
    if models.is_empty() {
        return Err(());
    }
    Ok(Value::Object(models))
}
pub(super) fn connect(
    host: &dyn Host,
    vm: &str,
    p: Provider,
    value: &str,
    stop: &Receiver<()>,
) -> Result<bool, ()> {
    let (server, path) = address(value)?;
    discover(server, &path)?;
    let line = remote_line(
        "/root",
        &format!(
            "sh -c {}",
            quote(&format!(
                r#"{}[ ! -e "$base/connected" ]
printf '%s\n' local > "$base/connected""#,
                account::prefix(p)
            ))
        ),
    );
    let (_, forward) = forward(server)?;
    let wire = host
        .open_tunnel(vm, &line, Some(&forward))
        .and_then(Wire::child)
        .map_err(|_| ())?;
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until
        && matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
    {
        for got in wire.take(8) {
            if let Got::Ended { code, .. } = got {
                if code != Some(0) {
                    return Err(());
                }
                host.save_endpoint(vm, p, Some(format!("http://{server}{path}")));
                return Ok(true);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(())
}

fn forward(server: SocketAddr) -> Result<(u32, String), ()> {
    let port = 49152 + getrandom::u32().map_err(|_| ())? % 16384;
    Ok((port, format!("127.0.0.1:{port}:{server}")))
}

pub(crate) fn tunnel(host: &dyn Host, vm: &str, p: Provider) -> std::io::Result<Option<Tunnel>> {
    if p.first() != Provider::Local {
        return Ok(None);
    }
    let fail = || std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    let endpoint = host.endpoint(vm, p).ok_or_else(fail)?;
    let (server, path) = address(&endpoint).map_err(|_| fail())?;
    let models = discover(server, &path).map_err(|_| fail())?;
    let (port, argument) = forward(server).map_err(|_| fail())?;
    let config = providers(server.port(), &path, port, models);
    Ok(Some(Tunnel { argument, config }))
}

fn providers(port: u16, path: &str, guest: u32, models: Value) -> Value {
    let url = format!("http://127.0.0.1:{guest}{path}");
    match (port, path) {
        (11434, "/v1") => json!({"ollama":{"settings":{"baseURL":url}}}),
        (1234, "/v1") => json!({"lmstudio":{"settings":{"baseURL":url}}}),
        _ => json!({"local":{
            "name":"Local","package":"@opencode/ai/providers/openai-compatible",
            "settings":{"baseURL":url},"models":models
        }}),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_model_endpoint_cannot_redirect_ssh_or_include_credentials() {
        for bad in [
            "http://key@localhost:1234",
            "127.0.0.1:0",
            "http://remote.invalid:80",
            "file:///etc/hosts",
            "http://localhost:8080/v1?key=a",
        ] {
            assert!(address(bad).is_err());
        }
        let (server, path) = address("localhost:11434").unwrap();
        assert_eq!(server.to_string(), "127.0.0.1:11434");
        assert_eq!(path, "/v1");
    }
    #[test]
    fn standard_local_servers_use_their_own_discovery_through_the_tunnel() {
        for (port, id) in [(11434, "ollama"), (1234, "lmstudio")] {
            let cfg = providers(port, "/v1", 50123, json!({}));
            assert_eq!(cfg[id]["settings"]["baseURL"], "http://127.0.0.1:50123/v1");
        }
        let cfg = providers(11434, "/custom", 50123, json!({"test":{"name":"test"}}));
        assert_eq!(
            cfg["local"]["settings"]["baseURL"],
            "http://127.0.0.1:50123/custom"
        );
        assert_eq!(cfg["local"]["models"]["test"]["name"], "test");
    }
    fn model_server() -> (SocketAddr, thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut header = String::new();
            while !header.ends_with("\r\n\r\n") {
                assert!(std::io::BufRead::read_line(&mut reader, &mut header).unwrap() > 0)
            }
            assert!(header.starts_with("GET /custom/models HTTP/1.0"));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\n\r\n{\"data\":[{\"id\":\"test\"}]}")
                .unwrap();
        });
        (server, worker)
    }

    #[test]
    fn discovery_reads_only_the_chosen_server_and_path() {
        let (server, worker) = model_server();
        assert_eq!(discover(server, "/custom").unwrap()["test"]["name"], "test");
        worker.join().unwrap();
    }

    #[test]
    fn a_guest_that_refuses_forwarding_cannot_save_a_local_account() {
        use std::io;
        use std::process::Child;
        use std::sync::atomic::{AtomicBool, Ordering};

        struct Guest(SocketAddr, AtomicBool);
        impl Host for Guest {
            fn open(&self, _: &str, _: &str) -> io::Result<Child> {
                panic!("a plain connection would save the account without testing forwarding")
            }
            fn open_tunnel(&self, _: &str, _: &str, forward: Option<&str>) -> io::Result<Child> {
                let argument = forward.unwrap().strip_prefix("127.0.0.1:").unwrap();
                let (port, destination) = argument.split_once(':').unwrap();
                assert!(port.parse::<u16>().unwrap() >= 49152);
                assert_eq!(destination, self.0.to_string());
                self.1.store(true, Ordering::Relaxed);
                Err(io::ErrorKind::PermissionDenied.into())
            }
            fn save_endpoint(&self, _: &str, _: Provider, _: Option<String>) {
                panic!("the guest refused forwarding")
            }
            fn on(&self, _: &str) -> bool {
                true
            }
            fn rights(&self, _: &str) -> Rights {
                unreachable!()
            }
            fn save_rights(&self, _: &str, _: Rights) {
                unreachable!()
            }
        }

        let (server, worker) = model_server();
        let guest = Guest(server, AtomicBool::new(false));
        let (_cancel, stop) = std::sync::mpsc::channel();
        assert!(
            connect(
                &guest,
                "guest",
                Provider::Local,
                &format!("{server}/custom"),
                &stop
            )
            .is_err()
        );
        assert!(guest.1.load(Ordering::Relaxed));
        worker.join().unwrap();
    }
}
