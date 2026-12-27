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
    let input = input.trim();
    if input.is_empty() || input.len() > 4096 || input.contains(['\\', '\n', '\r', '\t']) {
        return None;
    }
    let authority = input.split(['/', '?', '#']).next()?;
    let url = if authority.ends_with(':') && input[authority.len()..].starts_with("//") {
        Url::parse(input).ok()?
    } else {
        if authority.is_empty() {
            return None;
        }
        let local = authority
            .split(':')
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("localhost") || s == "127.0.0.1")
            || authority == "[::1]"
            || authority.starts_with("[::1]:");
        let scheme = if local { "http" } else { "https" };
        Url::parse(&format!("{scheme}://{input}")).ok()?
    };
    (matches!(url.scheme(), "http" | "https") && url.has_host() && url.as_str().len() <= 4096)
        .then_some(url)
}

pub fn address(input: &str) -> Option<Url> {
    let url = parse(input)?;
    (url.username().is_empty() && url.password().is_none()).then_some(url)
}

pub fn opening_host(input: &str) -> Option<String> {
    let url = parse(input)?;
    let typed = input.trim();
    let authority = typed.split(['/', '?', '#']).next()?;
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
        if self.windows.count == 0
            && self.windows.opening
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
