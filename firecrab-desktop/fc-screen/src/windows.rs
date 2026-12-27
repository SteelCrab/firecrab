//! The windows of the screen, as sway reports them and as a viewer may list them.
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const ROWS: usize = 24;
const TITLE: usize = 60;

pub fn collect(node: &Value, out: &mut Vec<Value>) {
    if matches!(node["type"].as_str(), Some("con" | "floating_con")) && !node["pid"].is_null() {
        let app = node["app_id"]
            .as_str()
            .or_else(|| node["window_properties"]["class"].as_str())
            .unwrap_or_default();
        out.push(json!({
            "id": node["id"],
            "app": app.chars().take(128).collect::<String>(),
            "title": node["name"].as_str().unwrap_or_default().chars().take(512).collect::<String>(),
            "focused": node["focused"],
            "visible": node["visible"] == true,
        }));
    }
    for k in ["nodes", "floating_nodes"] {
        if let Some(children) = node[k].as_array() {
            for child in children {
                collect(child, out);
            }
        }
    }
}

/// What a viewer may show: few windows, short titles, and only app ids that can name an app.
pub fn rows(windows: &[Value]) -> Vec<Value> {
    windows
        .iter()
        .filter_map(|w| {
            let app = w["app"].as_str().unwrap_or_default();
            let app = if app.len() <= 64
                && app
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                app
            } else {
                ""
            };
            let title: String = w["title"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(TITLE)
                .collect();
            Some(json!({"id":w["id"].as_u64()?,"app":app,"title":title,"focused":w["focused"] == true}))
        })
        .take(ROWS)
        .collect()
}

/// An empty workspace hides windows that still run. Bring one back.
#[derive(Default)]
pub struct Keeper {
    hidden: Option<Instant>,
    last: Option<u64>,
    tried: Option<Instant>,
}

impl Keeper {
    /// The window to show after a second with windows but none on the screen.
    pub fn check(&mut self, windows: &[Value], now: Instant) -> Option<u64> {
        let id = |w: &Value| w["id"].as_u64();
        let mut seen = windows.iter().filter(|w| w["visible"] == true);
        if let Some(shown) = seen
            .clone()
            .find(|w| w["focused"] == true)
            .or_else(|| seen.next())
        {
            self.last = id(shown);
            self.hidden = None;
            return None;
        }
        let Some(fallback) = windows.iter().rev().find_map(id) else {
            self.hidden = None;
            return None;
        };
        let second = Duration::from_secs(1);
        let since = *self.hidden.get_or_insert(now);
        if now.saturating_duration_since(since) < second
            || self
                .tried
                .is_some_and(|t| now.saturating_duration_since(t) < second)
        {
            return None;
        }
        self.tried = Some(now);
        Some(
            self.last
                .filter(|last| windows.iter().any(|w| id(w) == Some(*last)))
                .unwrap_or(fallback),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, visible: bool) -> Value {
        json!({"id":id,"app":"a","title":"t","focused":false,"visible":visible})
    }

    #[test]
    fn sway_windows_name_their_app_and_whether_they_are_seen() {
        let tree = json!({"type":"root","nodes":[{"type":"workspace","nodes":[
            {"type":"con","id":4,"pid":10,"app_id":"org.gnome.Nautilus","name":"Home","focused":true,"visible":true},
            {"type":"con","id":5,"pid":11,"app_id":null,"window_properties":{"class":"XTerm"},"name":"term","focused":false}
        ],"floating_nodes":[{"type":"floating_con","id":6,"pid":12,"app_id":"calc","name":"Calc","focused":false,"visible":false}]}]});
        let mut out = vec![];
        collect(&tree, &mut out);
        let apps: Vec<_> = out.iter().map(|w| (&w["app"], &w["visible"])).collect();
        assert_eq!(
            apps,
            [
                (&json!("org.gnome.Nautilus"), &json!(true)),
                (&json!("XTerm"), &json!(false)),
                (&json!("calc"), &json!(false))
            ]
        );
    }

    #[test]
    fn the_list_for_viewers_is_short_and_free_of_control_characters() {
        let long = json!({"id":1,"app":"x/../y","title":format!("a\u{1b}[2J{}", "한".repeat(100)),"focused":true});
        let many: Vec<_> = (0..40).map(|_| long.clone()).collect();
        let shown = rows(&many);
        assert_eq!(shown.len(), ROWS);
        assert_eq!(shown[0]["app"], "");
        let title = shown[0]["title"].as_str().unwrap();
        assert_eq!(title.chars().count(), TITLE);
        assert!(title.starts_with("a[2J한"));
        // Far below the 16 KB that a client reads, with the focused title beside it.
        let worst: Vec<_> = (0..40)
            .map(|i| json!({"id":u64::MAX - i,"app":"a".repeat(64),"title":"\"".repeat(100),"focused":true}))
            .collect();
        let state = json!({"holder":"nobody","mine":false,"title":"🙂".repeat(512),"windows":40,"opening":false,"list":rows(&worst)});
        assert!(
            state.to_string().len() < 10 * 1024,
            "{}",
            state.to_string().len()
        );
    }

    #[test]
    fn a_hidden_window_returns_after_a_second_and_not_before() {
        let t = Instant::now();
        let mut keep = Keeper::default();
        assert_eq!(keep.check(&[window(1, false), window(2, true)], t), None);
        let hidden = [window(1, false), window(2, false), window(3, false)];
        for ms in [0, 500, 999] {
            assert_eq!(keep.check(&hidden, t + Duration::from_millis(ms)), None);
        }
        assert_eq!(
            keep.check(&hidden, t + Duration::from_millis(1000)),
            Some(2)
        );
        assert_eq!(keep.check(&hidden, t + Duration::from_millis(1500)), None);
        assert_eq!(
            keep.check(&hidden[..1], t + Duration::from_millis(2000)),
            Some(1)
        );
        assert_eq!(keep.check(&[], t + Duration::from_secs(9)), None);
        let mut fresh = Keeper::default();
        fresh.check(&hidden, t);
        assert_eq!(fresh.check(&hidden, t + Duration::from_secs(1)), Some(3));
    }
}
