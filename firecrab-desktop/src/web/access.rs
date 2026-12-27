use std::collections::VecDeque;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use subtle::{ConditionallySelectable, ConstantTimeEq};

use crate::words::Words;

const MINUTE: Duration = Duration::from_secs(60);

pub(super) struct Access {
    secret: String,
    keys: VecDeque<String>,
    failures: VecDeque<Instant>,
    blocked: Option<Instant>,
}

fn random() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

#[cfg(any(target_os = "linux", test))]
fn peer_uid(table: &str, mapped: bool, peer: std::net::SocketAddrV4, port: u16) -> Option<u32> {
    // procfs prints IPv4 addresses as native-endian words, but ports as numbers.
    let mut prefix = String::new();
    if mapped {
        prefix = format!("{:016X}{:08X}", 0, u32::from_ne_bytes([0, 0, 255, 255]));
    }
    let local = format!(
        "{prefix}{:08X}:{:04X}",
        u32::from_ne_bytes(peer.ip().octets()),
        peer.port()
    );
    let server = u32::from_ne_bytes(std::net::Ipv4Addr::LOCALHOST.octets());
    let remote = format!("{prefix}{server:08X}:{port:04X}");
    table.lines().find_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        if fields.nth(1)? != local || fields.next()? != remote || fields.next()? != "01" {
            return None;
        }
        fields.nth(3)?.parse().ok()
    })
}

#[cfg(any(target_os = "linux", test))]
fn owns(
    tcp: Option<&str>,
    tcp6: Option<&str>,
    peer: std::net::SocketAddrV4,
    port: u16,
    user: u32,
) -> bool {
    let (Some(tcp), Some(tcp6)) = (tcp, tcp6) else {
        return false;
    };
    peer_uid(tcp, false, peer, port).or_else(|| peer_uid(tcp6, true, peer, port)) == Some(user)
}

#[cfg(any(target_os = "linux", test))]
fn socket_table(read: std::io::Result<String>) -> Option<String> {
    match read {
        Ok(table) => Some(table),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
    }
}

#[cfg(target_os = "linux")]
pub(super) fn allowed(peer: std::net::SocketAddr, port: u16) -> bool {
    let std::net::SocketAddr::V4(peer) = peer else {
        return false;
    };
    let tcp = socket_table(std::fs::read_to_string("/proc/net/tcp"));
    let tcp6 = socket_table(std::fs::read_to_string("/proc/net/tcp6"));
    // SAFETY: geteuid has no arguments or preconditions.
    let user = unsafe { libc::geteuid() };
    owns(tcp.as_deref(), tcp6.as_deref(), peer, port, user)
}

impl Access {
    pub fn new(words: Words) -> Result<Self, String> {
        let secret = random().map_err(|_| words.t("web.key_failed"))?;
        Ok(Self {
            secret,
            keys: VecDeque::new(),
            failures: VecDeque::new(),
            blocked: None,
        })
    }

    pub fn issue(&mut self) -> String {
        let Ok(key) = random() else {
            return String::new();
        };
        if self.keys.len() == 8 {
            self.keys.pop_front();
        }
        self.keys.push_back(key.clone());
        key
    }

    pub fn open(&mut self, key: &str, allowed: bool, now: Instant) -> Result<&str, u16> {
        let mut found = u8::MAX;
        for (i, saved) in self.keys.iter().enumerate() {
            let matches = key.as_bytes().ct_eq(saved.as_bytes());
            found.conditional_assign(&(i as u8), matches);
        }
        if allowed && found != u8::MAX {
            self.keys.remove(usize::from(found));
            return Ok(&self.secret);
        }
        if self.blocked.is_some_and(|until| now < until) {
            return Err(429);
        }
        self.failures.retain(|at| now.duration_since(*at) < MINUTE);
        self.failures.push_back(now);
        if self.failures.len() == 20 {
            self.failures.clear();
            self.blocked = Some(now + MINUTE);
        }
        Err(401)
    }

    pub fn accepts(&self, secret: &str) -> bool {
        same(&self.secret, secret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_is_on_the_browser_side_of_the_connection() {
        let table =
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid
  0: 0100007F:1F90 0200007F:BEEF 01 00000000:00000000 00:00000000 00000000 1001 0
  1: 0200007F:BEEF 0100007F:2000 01 00000000:00000000 00:00000000 00000000 1002 0
  2: 0200007F:BEEF 0100007F:1F90 01 00000000:00000000 00:00000000 00000000 1003 0";
        let table = if cfg!(target_endian = "big") {
            table
                .replace("0100007F", "7F000001")
                .replace("0200007F", "7F000002")
        } else {
            table.into()
        };
        let peer = "127.0.0.2:48879".parse().unwrap();
        assert_eq!(peer_uid(&table, false, peer, 8080), Some(1003));
        assert_eq!(peer_uid(&table, false, peer, 9000), None);
        assert_eq!(peer_uid("", false, peer, 8080), None);
    }

    #[test]
    fn only_an_established_connection_of_this_user_can_open_the_page() {
        let peer = "127.0.0.1:48879".parse().unwrap();
        let ip = u32::from_ne_bytes([127, 0, 0, 1]);
        let prefix = format!("{:016X}{:08X}", 0, u32::from_ne_bytes([0, 0, 255, 255]));
        let row = |prefix: &str, state: &str, uid: u32| {
            format!("0: {prefix}{ip:08X}:BEEF {prefix}{ip:08X}:1F90 {state} 0:0 0:0 0 {uid} 0")
        };
        let closed = row("", "06", 10);
        assert_eq!(peer_uid(&closed, false, peer, 8080), None);
        let v4 = row("", "01", 10);
        let v6 = row(&prefix, "01", 10);
        for (tcp, tcp6) in [(&v4, ""), (&closed, v6.as_str())] {
            assert!(owns(Some(tcp), Some(tcp6), peer, 8080, 10));
            assert!(!owns(Some(tcp), Some(tcp6), peer, 8080, 11));
            assert!(!owns(Some(tcp), Some(tcp6), peer, 8080, 0));
        }
        let root = row(&prefix, "01", 0);
        assert!(owns(Some(""), Some(&root), peer, 8080, 0));
        assert!(!owns(Some(""), Some(&root), peer, 8080, 10));
        assert!(!owns(Some(""), Some(""), peer, 8080, 10));
        assert!(!owns(Some(&v4), None, peer, 8080, 10));
        assert!(!owns(None, Some(&v6), peer, 8080, 10));
    }

    #[test]
    fn disabling_ipv6_keeps_ipv4_available_but_read_errors_still_refuse_access() {
        use std::io::ErrorKind::{NotFound, PermissionDenied};

        let peer = "127.0.0.1:48879".parse().unwrap();
        let ip = u32::from_ne_bytes([127, 0, 0, 1]);
        let row = format!("0: {ip:08X}:BEEF {ip:08X}:1F90 01 0:0 0:0 0 10 0");
        let missing = socket_table(Err(NotFound.into()));
        let denied = socket_table(Err(PermissionDenied.into()));
        let tcp = socket_table(Ok(row));
        assert!(owns(tcp.as_deref(), missing.as_deref(), peer, 8080, 10));
        assert!(!owns(tcp.as_deref(), denied.as_deref(), peer, 8080, 10));
        assert!(!owns(
            missing.as_deref(),
            missing.as_deref(),
            peer,
            8080,
            10
        ));
    }

    #[test]
    fn another_user_cannot_use_up_a_good_key() {
        let mut access = Access::new(Words::EN).unwrap();
        let key = access.issue();
        let now = Instant::now();
        assert!(matches!(access.open(&key, false, now), Err(401)));
        assert!(access.open(&key, true, now).is_ok());
    }

    #[test]
    fn after_a_minute_a_bad_key_is_counted_again() {
        let mut access = Access::new(Words::EN).unwrap();
        let now = Instant::now();
        for _ in 0..20 {
            assert_eq!(access.open("wrong", true, now), Err(401));
        }
        assert_eq!(
            access.open("wrong", true, now + Duration::from_secs(59)),
            Err(429)
        );
        assert_eq!(access.open("wrong", true, now + MINUTE), Err(401));
    }
}
