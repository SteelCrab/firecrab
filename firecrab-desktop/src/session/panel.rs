//! The status above the commands on management pages.
use super::{Msg, Session, Trouble};
use crate::commands::{Catalog, Form};
use crate::words::Words;
use serde::Serialize;
use serde_json::Value;

pub(crate) mod update;
pub use update::Line;

#[derive(Default)]
pub(super) struct State {
    serial: u64,
    reading: bool,
    version: Option<String>,
    resources: Option<Value>,
    update: update::Check,
}

pub enum Reply {
    Version(String),
    Update(Result<update::Release, String>),
    Service {
        serial: u64,
        version: Option<String>,
        resources: Option<Value>,
    },
}

#[derive(Serialize)]
pub struct Button {
    pub key: char,
    pub label: String,
    pub path: &'static str,
}

impl Button {
    pub fn form(&self, catalog: &Catalog) -> Option<Form> {
        let mut form = Form::new(catalog.command(self.path)?);
        if self.path == "update" {
            form.flag("--apply", true);
        }
        Some(form)
    }
}

#[derive(Serialize, Default)]
pub struct Card {
    pub on: Option<bool>,
    pub title: String,
    pub detail: String,
    pub note: String,
    pub buttons: Vec<Button>,
    pub notes: Vec<Line>,
}

impl Card {
    fn button(&mut self, key: char, label: &str, path: &'static str) {
        self.buttons.push(Button {
            key,
            label: label.into(),
            path,
        });
    }
}

impl State {
    pub(super) fn service_opened(&self) -> bool {
        self.serial != 0
    }
}

impl Session {
    pub(super) fn receive_panel(&mut self, reply: Reply) {
        let panel = &mut self.panel;
        match reply {
            Reply::Version(version) => panel.version = Some(version),
            Reply::Update(result) => {
                if !panel.update.again
                    && let Ok(update::Release::Version {
                        current,
                        latest,
                        report,
                        ..
                    }) = &result
                {
                    self.updates
                        .checked(current, latest.as_deref(), report, self.words)
                }
                if matches!(result, Ok(update::Release::OlderCopy(_))) {
                    self.updates.latest = None;
                }
                let again = panel.update.receive(result);
                self.sync_abilities();
                if again {
                    self.panel.version = None;
                    self.check_update(true);
                } else if std::mem::take(&mut self.updates.from_command)
                    && self.update_work().is_none()
                {
                    self.start_update(false);
                }
            }
            Reply::Service {
                serial,
                version,
                resources,
            } if panel.serial == serial => {
                panel.reading = false;
                panel.resources = resources;
                panel.version = version;
            }
            _ => {}
        }
    }

    fn destination(&self) -> (bool, String, String) {
        let catalog = self.commands.catalog();
        let Some(catalog) = catalog else {
            return (false, String::new(), String::new());
        };
        let current = catalog.current.as_ref();
        let api = catalog.api.as_deref();
        let url = api
            .or_else(|| current.map(|c| c.detail.as_str()))
            .unwrap_or("http://127.0.0.1:5523");
        let parsed = url::Url::parse(url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some());
        let local = catalog.this_computer();
        let address = parsed
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();
        let name = if local {
            let mac = self
                .panel
                .resources
                .as_ref()
                .and_then(|v| v["os"].as_str())
                .map_or(cfg!(target_os = "macos"), |s| s == "macos");
            self.words
                .t(if mac {
                    "scene.app.mac"
                } else {
                    "scene.network.local"
                })
                .into()
        } else {
            current
                .filter(|_| api.is_none())
                .map(|c| {
                    c.name
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(80)
                        .collect()
                })
                .unwrap_or_default()
        };
        (local, name, address)
    }

    pub(crate) fn retry_service(&mut self) {
        let _ = self.refresh();
        self.open_panel("service");
    }

    pub fn open_panel(&mut self, page: &str) {
        if page == "update" {
            if self.updates.editions.is_empty() {
                self.updates.reload(self.words)
            }
            self.updates.manual = false;
            if !self.updates.done {
                self.check_update(false);
            }
        }
        if page != "service" {
            return;
        }
        self.panel.serial += 1;
        let serial = self.panel.serial;
        self.panel.reading = self.destination().0;
        if self.panel.reading {
            let _ = self.job(move |host| {
                Msg::Panel(Reply::Service {
                    serial,
                    version: host.version(),
                    resources: host.resources(),
                })
            });
        }
    }

    pub fn panel(&self, page: &str) -> Option<Card> {
        if page == "update" {
            return Some(self.update_card());
        }
        if page != "service" {
            return None;
        }
        let w = self.words;
        let (local, name, address) = self.destination();
        let mut card = Card::default();
        let mut parts = vec![];
        match self.state() {
            Some(Ok(_)) => {
                parts.push(w.t("scene.service.on"));
                card.on = Some(true);
            }
            Some(Err(Trouble::ServiceOff)) => {
                parts.push(w.t("scene.service.off"));
                card.on = Some(false);
            }
            Some(Err(_)) => {
                parts.push(w.t("cell.failed"));
                card.button('c', w.t("word.try_again"), "retry");
            }
            None => parts.push(w.t("guest.checking")),
        }
        parts.extend([name.as_str(), address.as_str()]);
        if local && let Some(version) = &self.panel.version {
            parts.push(version);
        }
        card.title = parts
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        if !local {
            if self.commands.catalog().is_some() {
                card.note = w.t("service.remote").into();
            }

            return Some(card);
        }
        let catalog = self.commands.catalog();
        let has = |path: &str| catalog.is_some_and(|c| c.command(path).is_some());
        if card.on == Some(true) {
            if has("service restart") {
                card.button('r', w.t("containers.restart"), "service restart");
            }
            if has("service stop") {
                card.button('s', w.t("command.stop"), "service stop");
            }
        } else if card.on == Some(false) && !self.is_busy(super::SERVICE) {
            card.button('s', w.t("power.on"), "start");
        }
        if self.panel.reading {
            card.detail = w.t("guest.checking").into();
        } else if let Some(data) = &self.panel.resources {
            let current = &data["current"];
            let settings = &data["settings"];
            let sizes = resources(
                w,
                if current.is_null() && card.on == Some(false) {
                    settings
                } else {
                    current
                },
            );
            let configured = resources(w, settings);
            card.detail = sizes
                .iter()
                .filter_map(Option::as_deref)
                .collect::<Vec<_>>()
                .join(" · ");
            let changed = configured
                .iter()
                .zip(&sizes)
                .filter_map(|(next, now)| next.as_deref().filter(|_| now.is_some() && next != now))
                .collect::<Vec<_>>();
            if !changed.is_empty() {
                card.note = w.fill("service.changed", &[("values", &changed.join(", "))]);
            } else if data["pending"] == true || data["pendingRestart"] == true {
                card.note = w.t("service.pending").into();
            }
            if !card.detail.is_empty()
                && let Some(path) = ["service resorce", "service resource"]
                    .into_iter()
                    .find(|p| has(p))
            {
                card.button('e', w.t("word.change"), path);
            }
        }
        Some(card)
    }
}

fn resources(w: Words, data: &Value) -> [Option<String>; 3] {
    let value = |k: &str| u32::try_from(data[k].as_u64()?).ok().filter(|n| *n > 0);
    [
        value("cpu").map(|n| format!("{} {}", w.t("field.cpu"), w.cpus(n))),
        value("memoryMib").map(|n| {
            let n = format!("{:.1}", f64::from(n) / 1024.);
            let amount = w.amount("unit.gb", n.trim_end_matches(".0"));
            format!("{} {amount}", w.t("field.memory"))
        }),
        value("diskGib").map(|n| format!("{} {}", w.t("field.disk"), w.gb(n))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock::Mock, session::Jobs};
    use std::sync::{Arc, atomic::Ordering};

    pub(super) fn open(mock: Mock) -> (Arc<Mock>, Session) {
        let host = Arc::new(mock);
        let mut s = Session::new(host.clone(), Jobs::Inline, Words::EN);
        let _ = s.refresh();
        s.load_catalog();
        (host, s)
    }

    #[test]
    fn opening_a_remote_service_never_reads_local_resources_or_offers_local_actions() {
        let (host, mut s) = open(Mock::sample());
        let cat = s.commands.catalog.as_mut().unwrap().as_mut().unwrap();
        cat.current = Some(crate::commands::Choice {
            value: "remote".into(),
            name: "office".into(),
            detail: "https://office.example.com:8822".into(),
        });
        s.open_panel("service");
        let card = s.panel("service").unwrap();
        assert!(
            card.title
                .contains("office · https://office.example.com:8822")
        );
        assert!(card.buttons.is_empty() && card.detail.is_empty() && !card.note.is_empty());
        assert_eq!(host.resource_reads.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_tunnel_and_an_unknown_host_have_no_local_service_controls() {
        for saved in [true, false] {
            let (host, mut s) = open(Mock::sample());
            if saved {
                s.commands
                    .catalog
                    .as_mut()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .current = Some(crate::commands::Choice {
                    value: "tunnel".into(),
                    name: "office".into(),
                    detail: "http://127.0.0.1:9000".into(),
                });
            } else {
                s.commands.catalog = Some(Err("unavailable".into()));
            }
            s.open_panel("service");
            let card = s.panel("service").unwrap();
            assert_eq!(host.resource_reads.load(Ordering::Relaxed), 0);
            assert!(card.buttons.is_empty());
            assert_eq!(card.title.contains("office"), saved);
            assert!(!card.title.contains("5523"));
        }
    }

    #[test]
    fn a_service_that_does_not_answer_can_be_tried_again() {
        let (_, mut s) = open(Mock::sample());
        let _ = s.apply(Msg::Snapshot(Err(Trouble::Other("offline".into()))));
        let card = s.panel("service").unwrap();
        assert!(card.title.contains(Words::EN.t("cell.failed")));
        assert!(card.buttons.iter().any(|b| b.path == "retry"));
    }

    #[test]
    fn the_service_shows_only_reported_sizes_and_the_changes_for_next_time() {
        let mut mock = Mock::sample();
        mock.resources = Some(
            serde_json::json!({"current":{"cpu":2,"memoryMib":8000},"settings":{"cpu":8,"memoryMib":16384}}),
        );
        let (host, mut s) = open(mock);
        s.open_panel("service");
        let _ = s.refresh();
        let card = s.panel("service").unwrap();
        assert!(card.detail.contains("7.8 GB") && !card.detail.contains("Disk"));
        assert!(card.note.contains('8') && card.note.contains("16 GB"));
        assert_eq!(host.resource_reads.load(Ordering::Relaxed), 1);
        for flag in ["pending", "pendingRestart"] {
            s.panel.resources = Some(serde_json::json!({flag:true}));
            assert!(!s.panel("service").unwrap().note.is_empty());
        }
        s.panel.resources = None;
        let card = s.panel("service").unwrap();
        assert!(card.detail.is_empty() && card.note.is_empty());
        assert!(card.buttons.iter().all(|b| b.key != 'e'));
    }
}
