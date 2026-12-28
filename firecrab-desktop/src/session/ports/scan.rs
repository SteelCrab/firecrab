use super::*;

const LISTENERS: &str = r#"
if command -v ss >/dev/null 2>&1 && ss -H -ltnp 2>/dev/null; then
    exit 0
fi
awk '$4=="0A" {print $1,$2,$3,$4}' /proc/net/tcp /proc/net/tcp6 2>/dev/null
"#;

#[derive(Default)]
pub(super) struct Server {
    pub program: String,
    pub local: Option<&'static str>,
    pub free: Option<u16>,
}

fn socket(line: &str) -> Option<(u16, Server)> {
    let mut fields = line.split_ascii_whitespace();
    let first = fields.next()?;
    let (address, port, program) = if first == "LISTEN" {
        let local = fields.nth(2)?;
        let (address, port) = local.rsplit_once(':')?;
        let program = line
            .split_once("users:((\"")
            .and_then(|(_, p)| p.split_once('"'))
            .map_or("", |(p, _)| p);
        (
            address.trim_matches(['[', ']']),
            port.parse().ok()?,
            program,
        )
    } else {
        let (address, port) = fields.next()?.split_once(':')?;
        if fields.nth(1)? != "0A" {
            return None;
        }
        (address, u16::from_str_radix(port, 16).ok()?, "")
    };
    if matches!(port, 0 | 22 | 5523 | 5524 | 47101)
        || program.starts_with("firecrab")
        || matches!(
            program,
            "sshd" | "docker-proxy" | "podbag" | "rootlesskit" | "rootlessport"
        )
    {
        return None;
    }
    let local = match address {
        "127.0.0.1" | "0100007F" | "::ffff:127.0.0.1" | "0000000000000000FFFF00000100007F" => {
            Some("127.0.0.1")
        }
        "::1" | "00000000000000000000000001000000" => Some("::1"),
        _ => None,
    };
    let program = program
        .chars()
        .take(32)
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    Some((
        port,
        Server {
            program,
            local,
            free: None,
        },
    ))
}

pub(super) fn parse(lines: &str) -> BTreeMap<u16, Server> {
    let mut result = BTreeMap::new();
    for (port, server) in lines.lines().filter_map(socket) {
        let entry = result.entry(port).or_insert_with(|| Server {
            local: server.local,
            ..Server::default()
        });
        if server.local.is_none() {
            entry.local = None;
        }
        if !server.program.is_empty() {
            entry.program = server.program;
        }
    }
    result
}

pub(super) fn free_port(from: u16, reserved: &HashSet<u16>) -> Option<u16> {
    (from..=u16::MAX).chain(1..from).find(|&n| {
        n != 0 && !reserved.contains(&n) && TcpListener::bind((Ipv4Addr::LOCALHOST, n)).is_ok()
    })
}

// An SSH relay accepts before the other end answers. A close or reset at this
// point is a failed connection. A quiet service may wait for its own protocol.
pub(super) fn probe(port: u16) -> Option<bool> {
    ask_http(connect(port)?, port)
}

fn connect(port: u16) -> Option<TcpStream> {
    let timeout = Duration::from_millis(350);
    let stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    Some(stream)
}

fn ask_http(mut stream: TcpStream, port: u16) -> Option<bool> {
    let request = format!("HEAD / HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut bytes = [0; 5];
    match stream.read_exact(&mut bytes) {
        Ok(()) => Some(&bytes == b"HTTP/"),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            Some(false)
        }
        Err(_) => None,
    }
}

pub(super) fn scan(
    host: &dyn crate::host::Host,
    vm: &Vm,
    reserved: &HashSet<u16>,
    skip: &HashSet<u16>,
    known: &HashMap<Rule, Option<bool>>,
) -> Option<Scan> {
    use crate::guest::shell::{Limit, Shell};
    let guests = host.guests();
    let sample = host.sample_listeners().is_some();
    let mut servers = if let Some(listeners) = host.sample_listeners() {
        parse(listeners)
    } else {
        let limit = Limit {
            time: Duration::from_secs(3),
            bytes: 128 * 1024,
            ..Limit::READ
        };
        let out = guests
            .access()?
            .run(&vm.into(), LISTENERS, &[], limit)
            .ok()?;
        parse(&String::from_utf8_lossy(&out.out))
    };
    let http = scan_http(&vm.port_forwards, sample, known);
    for (&port, s) in servers
        .iter_mut()
        .filter(|(n, _)| {
            !skip.contains(n)
                && !vm
                    .port_forwards
                    .iter()
                    .any(|r| r.guest == **n && r.protocol == Protocol::Tcp)
        })
        .take(6)
    {
        s.free = if sample {
            Some(port)
        } else {
            free_port(port, reserved)
        };
    }
    Some(Scan { servers, http })
}

pub(super) fn scan_http(
    rules: &[Rule],
    sample: bool,
    known: &HashMap<Rule, Option<bool>>,
) -> HashMap<Rule, Option<bool>> {
    let mut http = HashMap::new();
    for &rule in rules {
        if rule.protocol != Protocol::Tcp {
            continue;
        }
        let answer = if let Some(&answer) = known.get(&rule) {
            answer
        } else if sample {
            Some(matches!(rule.guest, 80 | 3000 | 8080))
        } else if let Some(stream) = connect(rule.host) {
            // A database can close on HEAD. Never repeat it for this mapping.
            ask_http(stream, rule.host)
        } else {
            continue;
        };
        http.insert(rule, answer);
    }
    http
}
