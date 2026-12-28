use super::State;
use serde_json::Value;
use std::time::{Duration, Instant};
use url::Url;

#[derive(Clone)]
pub struct Windows {
    pub count: u32,
    pub opening: bool,
    pub host: Option<String>,
    /// `None` from a helper that can neither list windows nor open an app by its id.
    pub list: Option<Vec<WindowRow>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRow {
    pub id: u64,
    pub app: String,
    pub title: String,
    pub focused: bool,
}

impl Default for Windows {
    fn default() -> Self {
        // Older helpers send a picture with no window information.
        Self {
            count: 1,
            opening: false,
            host: None,
            list: None,
        }
    }
}

/// The helper limits the list too; a guest may still send anything.
fn rows(list: &Value) -> Option<Vec<WindowRow>> {
    let rows = list.as_array()?.iter().filter_map(|row| {
        let app = row["app"].as_str().unwrap_or_default();
        let title: String = row["title"].as_str()?.chars().take(256).collect();
        Some(WindowRow {
            id: row["id"].as_u64().filter(|id| *id > 0)?,
            app: if crate::guest::apps::valid_id(app) {
                app.to_owned()
            } else {
                String::new()
            },
            title: crate::guest::shell::clean(&title)
                .chars()
                .take(60)
                .collect(),
            focused: row["focused"] == true,
        })
    });
    Some(rows.take(24).collect())
}

fn parse(input: &str) -> Option<Url> {
    if input.is_empty()
        || input.len() > 4096
        || input.contains('\\')
        || input.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let authority = input.split(['/', '?', '#']).next()?;
    let explicit = authority.ends_with(':') && input[authority.len()..].starts_with("//");
    let url = if explicit {
        if input[authority.len() + 2..].starts_with(['/', '?', '#']) {
            return None;
        }
        Url::parse(input).ok()?
    } else {
        if authority.is_empty() || authority.ends_with(':') && !authority.ends_with("::") {
            return None;
        }
        if let Ok(ip) = authority.parse::<std::net::Ipv6Addr>() {
            Url::parse(&format!("http://[{ip}]{}", &input[authority.len()..])).ok()?
        } else {
            let probe = Url::parse(&format!("http://{input}")).ok()?;
            let host = probe.host_str()?;
            // URL parsing expands a bare number into an IPv4 address.
            if !authority.contains(['.', ':']) && !host.eq_ignore_ascii_case("localhost") {
                return None;
            }
            if host.eq_ignore_ascii_case("localhost")
                || matches!(probe.host()?, url::Host::Ipv4(_) | url::Host::Ipv6(_))
            {
                probe
            } else {
                Url::parse(&format!("https://{input}")).ok()?
            }
        }
    };
    let host = url.host_str()?;
    (matches!(url.scheme(), "https" | "http")
        && !host.starts_with('.')
        && !host.contains("..")
        && url.as_str().len() <= 4096)
        .then_some(url)
}

pub fn address(input: &str) -> Option<Url> {
    let url = parse(input)?;
    (url.username().is_empty() && url.password().is_none()).then_some(url)
}

pub struct Matches {
    pub apps: Vec<usize>,
    pub address: Option<Url>,
}

impl Matches {
    // The address row comes first visually. An app still wins on Enter.
    pub fn first(&self) -> usize {
        usize::from(self.address.is_some() && !self.apps.is_empty())
    }
    pub fn count(&self) -> usize {
        self.apps.len() + usize::from(self.address.is_some())
    }
}

pub fn choices<'a>(input: &str, apps: impl Iterator<Item = (&'a str, &'a str)>) -> Matches {
    let needle = input.to_lowercase();
    let mut first = Vec::new();
    let mut rest = Vec::new();
    for (i, (id, name)) in apps.enumerate() {
        let name = name.to_lowercase();
        if name.starts_with(&needle) {
            first.push(i);
        } else if name.contains(&needle) || id.to_lowercase().contains(&needle) {
            rest.push(i);
        }
    }
    first.extend(rest);
    Matches {
        apps: first,
        address: address(input),
    }
}

pub fn opening_host(input: &str) -> Option<String> {
    let url = parse(input)?;
    let typed = input.trim();
    let authority = typed.split(['/', '?', '#']).next()?;
    if let Ok(ip) = authority.parse::<std::net::Ipv6Addr>() {
        return Some(format!("[{ip}]"));
    }
    let typed = if authority.ends_with(':') && typed[authority.len()..].starts_with("//") {
        &typed[authority.len() + 2..]
    } else {
        typed
    };
    let authority = typed.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = if authority.starts_with('[') {
        &authority[..=authority.find(']')?]
    } else {
        authority.split(':').next()?
    };
    let host = if host.is_empty() {
        url.host_str()?
    } else {
        host
    };
    let host = crate::guest::shell::clean(host);
    let len = host.chars().count();
    if len <= 40 {
        return Some(host);
    }
    let start: String = host.chars().take(20).collect();
    let end: String = host.chars().skip(len - 19).collect();
    Some(format!("{start}…{end}"))
}

impl State {
    pub(super) fn failed_open(&self) -> super::Text {
        if self.opening_app {
            "screen.app_failed"
        } else {
            "screen.input_failed"
        }
    }

    pub(super) fn windows_changed(&mut self, message: &Value, now: Instant) {
        self.awaiting_state = false;
        let empty = self.windows.count == 0;
        self.windows.count = message["windows"]
            .as_u64()
            .and_then(|n| n.try_into().ok())
            .unwrap_or(1);
        // Pixels may have arrived behind the empty sheet before the count changed.
        if empty
            && self.windows.count > 0
            && let super::View::On { picture, .. } = &mut self.view
        {
            picture.all();
        }
        self.windows.list = rows(&message["list"]);
        self.windows.opening = message["opening"].as_bool().unwrap_or(false);
        if self.windows.opening {
            self.opening_since.get_or_insert(now);
            self.expire_open(now);
        } else {
            self.clear_open();
        }
    }

    pub(super) fn clear_open(&mut self) {
        self.opening_app = false;
        self.opening_since = None;
        self.windows.host = None;
        self.windows.opening = false;
    }

    pub(super) fn expire_open(&mut self, now: Instant) {
        if self.windows.opening
            && self
                .opening_since
                .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(35))
        {
            self.problem = Some(self.failed_open());
            self.clear_open();
            self.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_bare_address_uses_https_except_for_local_servers() {
        for (input, expected) in [
            ("example.com", "https://example.com/"),
            ("localhost:3000", "http://localhost:3000/"),
            ("localhost:443/x", "http://localhost:443/x"),
            (
                "example.com/?to=https://example.org",
                "https://example.com/?to=https://example.org",
            ),
            ("[::1]:8000/x", "http://[::1]:8000/x"),
            ("https://localhost:3000", "https://localhost:3000/"),
        ] {
            assert_eq!(address(input).unwrap().as_str(), expected);
        }
        assert!(address("https://user@example.com/x").is_none());
        assert!(address("file:///test").is_none());
    }

    #[test]
    fn the_opening_caption_keeps_the_typed_host_and_cuts_on_character_boundaries() {
        for (url, host) in [
            ("https://한글.Example:8443/one?q=two", "한글.Example"),
            ("예시.한국/?to=https://example.org", "예시.한국"),
            ("[::1]:8000/x", "[::1]"),
            ("2001:db8::2/path", "[2001:db8::2]"),
            ("https://person@한글.example:81/path", "한글.example"),
        ] {
            assert_eq!(opening_host(url).as_deref(), Some(host));
        }
        let url = format!("{}.{}.example", "가".repeat(21), "나".repeat(20));
        let shown = opening_host(&url).unwrap();
        assert_eq!(shown.chars().count(), 40);
        assert!(shown.starts_with(&"가".repeat(20)) && shown.ends_with(".example"));
    }

    #[test]
    fn opening_only_names_the_host_and_shortens_it_in_the_middle() {
        assert_eq!(
            opening_host("https://reader@example.com:8080/path?q=a#b").as_deref(),
            Some("example.com")
        );
        let url = format!("{}.example.com/long?q=1", "a".repeat(55));
        let host = opening_host(&url).unwrap();
        assert_eq!(host.chars().count(), 40);
        assert!(host.contains('…') && host.ends_with(".example.com"));
    }

    #[test]
    fn an_empty_screen_stops_waiting_after_thirty_five_seconds() {
        let mut s = State::default();
        let now = Instant::now();
        s.windows_changed(&json!({"windows":0,"opening":true}), now);
        s.expire_open(now + Duration::from_secs(34));
        assert!(s.windows.opening);
        s.expire_open(now + Duration::from_secs(35));
        assert!(!s.windows.opening);
        assert_eq!(s.problem, Some("screen.input_failed"));
        s.windows_changed(&json!({"windows":1,"opening":false}), now);
        assert_eq!(s.windows.count, 1);
    }
}

#[test]
fn the_new_tab_accepts_hosts_and_ports_but_never_a_word_spaces_or_credentials() {
    for (typed, full) in [
        ("http://intranet", "http://intranet/"),
        ("https://host", "https://host/"),
        ("dev:8080/x", "https://dev:8080/x"),
        ("10.1.2.3", "http://10.1.2.3/"),
        ("[2001:db8::2]:81/a", "http://[2001:db8::2]:81/a"),
        ("2001:db8::2", "http://[2001:db8::2]/"),
        ("localhost", "http://localhost/"),
        ("example.com", "https://example.com/"),
    ] {
        assert_eq!(
            address(typed).as_ref().map(Url::as_str),
            Some(full),
            "{typed}"
        );
    }
    for typed in [
        "name",
        "name/a.b",
        "123",
        "123/old",
        "example.com/a b",
        " localhost",
        "x:",
        "mailto:user@example.org",
        "a@b.com",
        "ftp://site.com",
        "http:///missing",
        "javascript:alert(0)",
        "..",
        "a..b",
    ] {
        assert!(address(typed).is_none(), "{typed}");
    }
}

#[test]
fn app_names_beat_addresses_and_prefixes_beat_id_matches() {
    let m = choices(
        "Example.COM",
        [
            ("org.example.com", "Other"),
            ("app", "example.com"),
            ("web", "My Example.com"),
        ]
        .into_iter(),
    );
    assert_eq!(m.apps, [1, 0, 2]);
    assert_eq!(m.first(), 1);
    assert_eq!(m.address.as_ref().unwrap().as_str(), "https://example.com/");
    assert_eq!(m.count(), 4);
}
