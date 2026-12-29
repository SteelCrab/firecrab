//! The page belongs to a browser tab. Settings and the sandbox list are shared.
use std::collections::VecDeque;
use std::time::Instant;

use crate::nav::{Nav, Page, Section};
use serde::Deserialize;
use serde_json::{Value, json};

use super::State;

#[derive(Deserialize)]
#[serde(tag = "page", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Destination {
    Usage {},
    Sandbox { vm: String, tab: Option<String> },
    Manage { key: String },
    Updates {},
    Updater { action: String },
    CheckUpdate {},
    RetryService {},
    Search {},
    Command { path: String },
    Back {},
}

#[derive(Default)]
pub(super) struct Tabs(VecDeque<(String, Nav, Instant)>);

impl Tabs {
    pub(super) fn open(&mut self, tab: String) -> &mut Nav {
        let nav = self
            .0
            .iter()
            .position(|(key, ..)| *key == tab)
            .and_then(|i| self.0.remove(i))
            .map(|(_, nav, _)| nav)
            .unwrap_or_default();
        self.0.truncate(95);
        self.0.push_front((tab, nav, Instant::now()));
        &mut self.0[0].1
    }

    pub(super) fn touch(&mut self, tab: &str, now: Instant) {
        if let Some((_, _, seen)) = self.0.iter_mut().find(|(key, ..)| key == tab) {
            *seen = now;
        }
    }

    pub(super) fn images_visible(&self, now: Instant) -> bool {
        self.0.iter().any(|(_, nav, seen)| {
            matches!(nav.page(), Page::Manage(key) if key == "image")
                && now.saturating_duration_since(*seen) < super::inside::EXPIRY
        })
    }

    pub fn keep(&mut self, catalog: &crate::commands::Catalog) {
        for (_, nav, _) in &mut self.0 {
            nav.keep(|page| page.exists(catalog));
        }
    }

    pub fn forget(&mut self, id: &str) {
        for (_, nav, _) in &mut self.0 {
            nav.forget(id);
        }
    }
}

impl State {
    pub fn navigate(&mut self, tab: String, to: Destination) -> Result<Value, u16> {
        let nav = self.tabs.open(tab);
        let catalog = self.session.commands.catalog();
        match to {
            Destination::Usage {} => nav.usage(),
            Destination::Sandbox { vm, tab } => {
                self.session.vm(&vm).ok_or(409_u16)?;
                match tab.as_deref() {
                    None => nav.open_sandbox(&vm),
                    Some("overview") => nav.show(&vm, Section::Overview),
                    Some("terminal") => nav.show(&vm, Section::Terminal),
                    Some("containers") => nav.show(&vm, Section::Containers),
                    Some("images") => nav.show(&vm, Section::Images),
                    Some("apps") => nav.show(&vm, Section::Apps),
                    _ => return Err(400),
                }
                self.session.choose(vm);
            }
            Destination::Manage { key } if key == "kernel" => {
                nav.manage(key);
                self.session.open_kernels();
                self.publish();
                return Ok(json!({"page":"kernel"}));
            }
            Destination::Manage { key } if key == "image" => {
                nav.manage(key);
                self.session.open_images();
                self.publish();
                return Ok(json!({"page":"image"}));
            }
            Destination::Manage { key } if key == "ssh" => {
                nav.manage(key);
                self.session.ssh_act(crate::session::ssh::Act::List);
                self.publish();
                return Ok(json!({"page":"ssh"}));
            }
            Destination::Manage { key }
                if catalog.is_some_and(|c| c.groups.iter().any(|g| g.key == key)) =>
            {
                nav.manage(&key);
                if matches!(key.as_str(), "service" | "update") {
                    self.session.open_panel(&key);
                    self.publish();
                    return Ok(json!({"page":key}));
                }
            }
            Destination::RetryService {} if matches!(nav.page(),Page::Manage(key) if key=="service") =>
            {
                self.session.retry_service();
                self.publish();
                return Ok(json!({"page":"service"}));
            }
            Destination::Updates {} => {
                let editions = self
                    .session
                    .updates
                    .editions
                    .iter()
                    .map(|edition| {
                        let mut data = json!(edition);
                        if let Some((_, notes)) = crate::news::changelog(&edition.version)
                            .and_then(|s| s.split_once('\n'))
                        {
                            data["notes"] = json!(crate::session::panel::update::notes(notes));
                        }
                        data
                    })
                    .collect::<Vec<_>>();
                return Ok(json!(editions));
            }
            Destination::Updater { action } => {
                if action == "later" {
                    self.session.updates.later(crate::session::updates::now());
                } else if matches!(nav.page(),Page::Manage(key) if key=="update") {
                    match action.as_str() {
                        "install" | "wait" => self.session.start_update(action == "wait"),
                        "cancel" => self.session.cancel_update(),
                        "on" | "off" => self.session.set_automatic(action == "on"),
                        _ => return Err(400),
                    }
                } else {
                    return Err(400);
                }
                self.publish();
                return Ok(json!({"page":"update"}));
            }
            Destination::CheckUpdate {} if matches!(nav.page(),Page::Manage(key) if key=="update") =>
            {
                self.session.check_update(true);
                self.publish();
                return Ok(json!({"page":"update"}));
            }
            Destination::Command { path } if catalog.and_then(|c| c.command(&path)).is_some() => {
                nav.command(path)
            }
            Destination::Search {} => nav.search(),
            Destination::Back {} => nav.back(),
            _ => return Err(400),
        }
        let current = nav.origin().unwrap_or(nav.page());
        Ok(match current {
            Page::Usage => json!({"page":"usage"}),
            Page::Sandbox => {
                let vm = self.session.chosen().ok_or(409_u16)?;
                let tab = match nav.section(&vm.id) {
                    Section::Terminal => "terminal",
                    Section::Overview => "overview",
                    Section::Containers => "containers",
                    Section::Images => "images",
                    Section::Apps => "apps",
                };
                json!({"page":"sandbox","vm":vm.id,"tab":tab})
            }
            Page::Containers(_) => json!({"page":"containers","vm":nav.filter()}),
            Page::Apps(_) => json!({"page":"apps","vm":nav.filter()}),
            Page::Manage(key) => json!({"page":key}),
            Page::Search | Page::Command { .. } => json!({"page":"search"}),
        })
    }
}
