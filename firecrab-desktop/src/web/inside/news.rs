use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, TryRecvError};

use serde_json::{Value, json};

use crate::guest::podbag;
use crate::session::inside::{Key, News, Pages, Plan, Question};
use crate::words::Words;

use super::{Event, Inside, rows};

pub(super) fn hits(rows: &[crate::guest::apps::Found]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            let mut item = rows::package(&row.package);
            item["package"] = row.package.name.clone().into();
            if let Some((key, title)) = &row.shelf {
                item["key"] = key.clone().into();
                item["name"] = title.clone().into();
            }
            item["about"] = row.about.clone().into();
            item["hasWindow"] = row.has_window.into();
            item["snap"] = row.snap.into();
            item
        })
        .collect()
}

fn podbag_changes(p: &podbag::Plan, words: Words) -> Value {
    let goes = p
        .goes
        .iter()
        .map(|row| {
            let kind = row.kind.singular(words);
            json!({"kind":kind, "name":row.name,"id":row.id,"bytes":row.bytes})
        })
        .collect::<Vec<_>>();
    let comes = p
        .comes
        .iter()
        .map(|name| json!({"name":name}))
        .collect::<Vec<_>>();
    let mut kept = Vec::new();
    let mut rebuild = Vec::new();
    for row in &p.kept {
        if let Some(service) = &row.rebuild {
            rebuild.push(json!({"name":service,"container":row.name}));
        } else {
            kept.push(json!({"name":row.name}));
        }
    }
    json!({"kind":"podbag","goes":goes,"losesData":p.data,"bytes":p.bytes,
                "comes":comes,"kept":kept,"rebuild":rebuild})
}

fn changes(plan: &Plan, question: &Question, ticket: u64, words: Words) -> Value {
    let mut value = match plan {
        Plan::Podbag(p) => podbag_changes(p, words),
        Plan::Apps(p) => {
            let changes = &p.changes;
            let goes = changes
                .goes
                .iter()
                .map(|row| {
                    let mut item = rows::package(row);
                    item["kind"] = p.removed_kind(words, row).into();
                    item
                })
                .collect::<Vec<_>>();
            json!({"kind":"apps","download":changes.download,"disk":changes.disk,
                "free":p.free,"packages":changes.packages.iter().map(rows::package).collect::<Vec<_>>(),
                "goes":goes})
        }
    };
    value["type"] = "plan".into();
    value["ticket"] = ticket.into();
    value["install"] = json!(question.install);
    value["title"] = question.heading(words).into();
    value["text"] = question.message(words).into();
    value["deleting"] = question.deleting().into();
    value["setup"] = matches!(plan, Plan::Podbag(p) if p.setup.is_some()).into();
    value["confirm"] = question.button(words, plan).into();
    value["changed"] = question.changed.into();
    value["data"] = question.data.into();
    value
}

impl Event {
    pub(super) fn view(&self, pages: &Pages, words: Words) -> Value {
        let key = &self.key;
        let mut value = if self.answer.is_null() {
            if let Some(line) = pages.installing(&key.vm, Some(&key.name)) {
                json!({"type":"busy","text":line.text,"install":line})
            } else if matches!(
                pages.busy(&key.vm, &key.name),
                Some((_, crate::guest::Step::Account))
            ) {
                json!({"type":"busy","text":words.t("term.account"),"account":true})
            } else {
                json!({"type":"busy","text":rows::progress(pages,&key.vm,&key.name,words)})
            }
        } else {
            self.answer.clone()
        };
        value["id"] = self.id.into();
        value["vm"] = key.vm.clone().into();
        value["name"] = key.target().into();
        value["busyName"] = key.name.clone().into();
        value
    }
}

impl Inside {
    fn answer(&mut self, key: &Key, value: Value) {
        if value["type"] == "done" || value["type"] == "found" {
            self.events
                .retain(|event| event.key.vm != key.vm || event.answer["type"] != "failed");
        }
        if let Some(event) = self
            .events
            .iter_mut()
            .find(|event| event.key == *key && event.answer.is_null())
        {
            event.answer = value;
        } else if value["type"] == "notice" {
            // The person can cancel the ticket before the create result arrives.
            self.serial += 1;
            self.events.push_back(Event {
                owner: None,
                window: false,
                id: self.serial,
                key: key.clone(),
                answer: value,
            });
        }
    }

    fn shell(&mut self, vm: &str, container: &str, command: Command, words: Words) {
        let Some(event) = self.events.iter_mut().find(|e| {
            e.answer.is_null()
                && e.key.vm == vm
                && e.key.name.strip_prefix("terminal:") == Some(container)
        }) else {
            return;
        };
        if !event.window {
            // Answered in `view`, where the terminals are.
            self.wanted.push((event.id, vm.into(), container.into()));
            return;
        }
        if self.sample {
            event.answer = json!({"type":"done"});
            return;
        }
        let (send, receive) = mpsc::channel();
        let title = container.to_owned();
        std::thread::spawn(move || {
            let args = command
                .get_args()
                .map(|s| s.to_os_string())
                .collect::<Vec<_>>();
            let result = crate::terminal::open(
                Path::new(command.get_program()),
                &args,
                command.get_current_dir(),
                &title,
                false,
                words,
            );
            let _ = send.send(result);
        });
        self.shells.push((event.id, receive));
    }

    pub(super) fn opened(&mut self, words: Words) -> bool {
        let mut changed = false;
        self.shells.retain(|(id, reply)| {
            let result = match reply.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err(words.t("guest.failed").into()),
            };
            if let Some(event) = self.events.iter_mut().find(|event| event.id == *id) {
                event.answer = match result {
                    Ok(()) => json!({"type":"done"}),
                    Err(text) => json!({"type":"failed","text":text}),
                };
                changed = true;
            }
            false
        });
        changed
    }

    pub(super) fn hear(&mut self, pages: &mut Pages, words: Words) {
        for news in pages.news() {
            match news {
                News::Secret { .. } => {}
                News::Shell {
                    vm,
                    container,
                    command,
                } => self.shell(&vm, &container, command, words),
                News::Plan { key, plan } => {
                    let Some(question) = pages.question(&key) else {
                        continue;
                    };
                    // A changed plan comes back under a fresh key for the same pending action.
                    if let Some(event) = self.events.iter_mut().find(|e| {
                        e.answer.is_null() && e.key.vm == key.vm && e.key.name == key.name
                    }) {
                        self.serial += 1;
                        event.answer = changes(&plan, question, self.serial, words);
                        event.key = key;
                    }
                }
                News::Address {
                    key,
                    address,
                    browser,
                } => self.answer(
                    &key,
                    json!({"type":"address","address":address,"browser":browser}),
                ),
                News::Processes { key, lines } => {
                    self.answer(&key, json!({"type":"processes","lines":lines}))
                }
                News::Found { key, rows } => {
                    let items = hits(&rows);
                    self.answer(&key, json!({"type":"found","rows":items}));
                }
                News::Done {
                    key,
                    notice: Some(("inside.created_after_stop", _)),
                    ..
                } => self.answer(
                    &key,
                    json!({"type":"notice","text":words.t("inside.created_after_stop")}),
                ),
                News::Done { key, notice, .. } => {
                    let installed = matches!(notice, Some(("install.done", _)));
                    let notice = notice.map(|n| pages.notice(&key, n));
                    self.answer(
                        &key,
                        json!({"type":"done","notice":notice,"installed":installed}),
                    );
                }
                News::Failed {
                    key,
                    text,
                    details,
                    lack,
                } => {
                    let mut value = lack
                        .as_ref()
                        .map(|l| rows::lack(l, words))
                        .unwrap_or_default();
                    value["type"] = "failed".into();
                    value["text"] = text.into();
                    value["details"] = details.into();
                    self.answer(&key, value);
                }
            }
        }
        while self.events.len() > 64 {
            let Some(index) = self
                .events
                .iter()
                .position(|e| !e.answer.is_null() && e.answer["type"] != "plan")
            else {
                break;
            };
            if let Some(event) = self.events.remove(index) {
                pages.dismiss(&event.key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compose_plan_shows_services_without_its_private_fingerprint() {
        let plan = podbag::Plan {
            comes: vec!["api".into()],
            kept: vec![
                podbag::Kept {
                    name: "db".into(),
                    rebuild: None,
                },
                podbag::Kept {
                    name: "shop-web-1".into(),
                    rebuild: Some("web".into()),
                },
            ],
            print: "internal".into(),
            ..podbag::Plan::default()
        };
        let shown = podbag_changes(&plan, Words::EN);
        assert_eq!(shown["comes"][0]["name"], "api");
        assert_eq!(shown["kept"][0]["name"], "db");
        assert_eq!(shown["kept"].as_array().unwrap().len(), 1);
        assert_eq!(shown["rebuild"][0]["name"], "web");
        assert_eq!(shown["rebuild"][0]["container"], "shop-web-1");
        assert!(!shown.to_string().contains("internal"));
    }
}

#[cfg(test)]
mod completion {
    use super::*;
    use crate::guest::{apps, podbag};
    use crate::mock::Mock;
    use crate::session::{Jobs, Session};

    fn sample() -> Pages {
        let mut session =
            Session::new(std::sync::Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = session.refresh();
        session.inside
    }

    #[test]
    fn a_late_notice_survives_removal_of_the_cancelled_ticket() {
        let mut pages = sample();
        let mut draft = pages.draft("1");
        draft.typed("postgres");
        let key = pages.act("1", draft.finish().unwrap()).unwrap();
        let mut inside = Inside::default();
        inside.answer(
            &key,
            json!({"type":"notice","text":Words::EN.t("inside.created_after_stop")}),
        );
        assert_eq!(inside.events.len(), 1);
        let event = inside.events[0].view(&pages, Words::EN);
        assert_eq!(event["text"], Words::EN.t("inside.created_after_stop"));
        assert!(event.get("secret").is_none());
    }

    #[test]
    fn a_container_request_stays_inside_even_if_the_service_becomes_unavailable() {
        let mut pages = sample();
        let mut inside = Inside {
            sample: true,
            ..Inside::default()
        };
        inside.events.push_back(Event {
            owner: Some("tab".into()),
            window: false,
            id: 1,
            key: pages.terminal("1", "web").unwrap(),
            answer: Value::Null,
        });
        inside.shell("1", "web", Command::new("unused"), Words::EN);
        assert_eq!(inside.wanted, [(1, "1".to_owned(), "web".to_owned())]);
    }

    #[test]
    fn a_failure_reaches_the_browser_as_one_sentence_with_its_lines() {
        let mut pages = sample();
        let lines: Vec<String> = (1..=20).map(|n| format!("Gtk-WARNING {n}")).collect();
        let problem = apps::Problem::Program(lines.clone());
        let key = pages.fail_launch("1", "org.gnome.Calculator", problem);
        let mut inside = Inside::default();
        inside.events.push_back(Event {
            owner: None,
            window: false,
            id: 1,
            key,
            answer: Value::Null,
        });
        inside.hear(&mut pages, Words::EN);
        let event = inside.events[0].view(&pages, Words::EN);
        assert_eq!(event["type"], "failed");
        assert_eq!(event["text"], "The task did not finish.");
        assert_eq!(event["details"], json!(lines));
    }

    #[test]
    fn an_app_and_a_container_can_have_the_same_name_in_the_browser() {
        let mut pages = sample();
        let app = pages.act("1", apps::Act::Launch("web".into())).unwrap();
        let container = pages.act("1", podbag::Act::Start("web".into())).unwrap();
        let view = |key| {
            Event {
                owner: None,
                window: false,
                id: 1,
                key,
                answer: Value::Null,
            }
            .view(&pages, Words::EN)
        };
        let (one, two) = (view(app), view(container));
        assert_eq!(one["name"], two["name"]);
        assert_ne!(one["busyName"], two["busyName"]);
    }
}
