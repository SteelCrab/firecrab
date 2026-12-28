//! Read only the extra inputs used by the open command. They may arrive after the form.

use crate::commands::At;
use crate::host::Snapshot;
use crate::plans::Around;

use super::{Msg, Session, try_job};

pub struct Answer {
    id: u64,
    path: String,
    at: At,
    extra: Around,
}

impl Session {
    pub fn around(&self) -> &Around {
        &self.around
    }

    pub(super) fn remember_snapshot(&mut self, snapshot: Option<&Snapshot>) {
        self.around.vms.clear();
        self.around.folders.clear();
        if let Some(snapshot) = snapshot
            && self
                .commands
                .form
                .as_ref()
                .is_none_or(|f| f.at() == At::default())
        {
            self.around.vms.clone_from(&snapshot.vms);
            self.around.folders.clone_from(&snapshot.folders);
        }
    }

    pub(super) fn load_around(&mut self) {
        self.around_id += 1;
        let id = self.around_id;
        let Some(form) = &self.commands.form else {
            return;
        };
        let at = form.at();
        let path = form.command.path.clone();
        let mut known = Around {
            words: Some(self.words),
            ..Around::default()
        };
        if at == At::default()
            && let Some(snapshot) = self.snapshot()
        {
            known.vms.clone_from(&snapshot.vms);
            known.folders.clone_from(&snapshot.folders);
        }
        for (name, result) in &self.commands.tables {
            if let Ok(table) = result
                && self
                    .commands
                    .table_at
                    .get(name)
                    .cloned()
                    .unwrap_or_default()
                    == at
            {
                known.tables.insert(name.clone(), table.clone());
            }
        }
        self.around = known;
        let Some(catalog) = self.commands.catalog() else {
            return;
        };
        let available = |name: &str| catalog.command(name).is_some();
        let list = match path.as_str() {
            "network create" => Some("network list"),
            "volume create" => Some("volume list"),
            "pool create" | "pool update" | "pool release" => Some("pool list"),
            "host add" => Some("host list"),
            _ => None,
        };
        let extra = match path.as_str() {
            "pool release" => available("pool leases") && available("pool list"),
            "image import-status" => available("image list"),
            "schedule create" => true,
            "schedule update" | "schedule get" | "schedule delete" | "schedule runs"
            | "schedule enable" | "schedule disable" => available("schedule list"),
            "network delete" => available("vm list"),
            "service resorce" => available(&path),
            _ => false,
        };
        if let Some(list) = list
            && available(list)
            && !self.around.tables.contains_key(list)
            && !form
                .command
                .fields
                .iter()
                .any(|f| f.kind.list() == Some(list))
            && !(path == "pool release" && extra)
        {
            let path = path.clone();
            let at = at.clone();
            self.job(move |host| {
                let mut extra = Around::default();
                if let Ok(Ok(table)) = try_job(|| host.table(list, &at)) {
                    extra.tables.insert(list.into(), table);
                }
                Msg::Around(Box::new(Answer {
                    id,
                    path,
                    at,
                    extra,
                }))
            });
        }
        if extra {
            self.job(move |host| {
                let extra = try_job(|| {
                    if path == "pool release" {
                        return leases(host, &at);
                    }
                    host.details(&path, &at)
                })
                .unwrap_or_default();
                Msg::Around(Box::new(Answer {
                    id,
                    path,
                    at,
                    extra,
                }))
            });
        }
    }

    pub(super) fn remember_around(&mut self, answer: Answer) {
        if self.around_id != answer.id
            || !self
                .commands
                .form
                .as_ref()
                .is_some_and(|f| f.command.path == answer.path && f.at() == answer.at)
        {
            return;
        }
        let extra = answer.extra;
        self.around.tables.extend(extra.tables);
        self.around.leases.extend(extra.leases);
        self.around.imports.extend(extra.imports);
        self.around.schedules.extend(extra.schedules);
        self.around.used_networks.extend(extra.used_networks);
        if extra.resources.is_some() {
            self.around.resources = extra.resources;
        }
        if !extra.time_zone.is_empty() {
            self.around.time_zone = extra.time_zone;
        }
    }
}

fn leases(host: &dyn crate::host::Host, at: &At) -> Around {
    let mut extra = Around::default();
    let Ok(pools) = host.table("pool list", at) else {
        return extra;
    };
    for row in &pools.items {
        let id = &row.choice.value;
        if let Ok(table) = host.leases(id, at) {
            extra.leases.insert(id.clone(), table);
        }
    }
    extra.tables.insert("pool list".into(), pools);
    extra
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Form;
    use crate::host::Host;
    use crate::mock::Mock;
    use crate::session::Jobs;
    use crate::words::Words;
    use std::sync::{Arc, mpsc::channel};

    fn open(session: &mut Session, path: &str) {
        let command = session.commands.catalog().unwrap().command(path).unwrap();
        session.open_form(Form::new(command));
    }

    #[test]
    fn only_the_open_command_gets_its_extra_defaults() {
        let host = Arc::new(Mock::sample());
        let mut session = Session::new(host, Jobs::Inline, Words::KO);
        let _ = session.refresh();
        session.load_catalog();
        assert_eq!(session.around().vms.len(), 3);
        assert_eq!(session.around().folders.len(), 2);
        assert_eq!(session.around().words, Some(Words::KO));
        open(&mut session, "pool release");
        assert_eq!(session.around().leases["p1"].items.len(), 1);
        open(&mut session, "schedule update");
        assert!(session.around().leases.is_empty());
        assert_eq!(session.around().schedules[0].id, "s1");
        assert!(!session.around().time_zone.is_empty());
        open(&mut session, "network delete");
        assert!(session.around().used_networks.contains("n1"));
        assert!(session.around().schedules.is_empty());
        open(&mut session, "image import-status");
        assert!(!session.around().imports.is_empty());
        open(&mut session, "service resorce");
        assert_eq!(session.around().resources.as_ref().unwrap().cpu, 8);
        open(&mut session, "vm create");
        assert!(session.around().resources.is_none());
        assert!(session.around().tables.contains_key("image list"));
        session.load_table("network list", At::default());
        assert_eq!(session.around().tables["network list"].items.len(), 2);
    }

    #[test]
    fn a_slow_list_never_blocks_typing_or_overwrites_a_later_form() {
        let mock = Arc::new(Mock::sample());
        let (tx, rx) = channel();
        let mut session = Session::new(
            mock.clone(),
            Jobs::Threads {
                send: Arc::new(move |msg| {
                    let _ = tx.send(msg);
                }),
                refresh: channel().0,
            },
            Words::EN,
        );
        session.commands.catalog = Some(mock.catalog());
        let lock = mock.tables.lock().unwrap();
        open(&mut session, "network create");
        session.set_field("[NAME]", "typed");
        assert!(session.around().tables.is_empty());
        assert_eq!(
            session.commands.form.as_ref().unwrap().value("[NAME]"),
            "typed"
        );
        open(&mut session, "vm start");
        drop(lock);
        loop {
            let msg = rx.recv().unwrap();
            let late = matches!(msg, Msg::Around(_));
            let _ = session.apply(msg);
            if late {
                break;
            }
        }
        assert!(!session.around().tables.contains_key("network list"));
    }

    #[test]
    fn a_local_refresh_cannot_fill_a_form_for_another_host() {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        session.load_catalog();
        let _ = session.refresh();
        open(&mut session, "volume delete");
        session.set_field("--host", "office");
        let _ = session.refresh();
        session.load_table("network list", At::default());
        assert!(session.around().vms.is_empty());
        assert!(session.around().folders.is_empty());
        assert!(!session.around().tables.contains_key("network list"));
    }

    #[test]
    fn a_failed_list_leaves_the_form_usable() {
        let mock = Arc::new(Mock::sample());
        let mut session = Session::new(mock.clone(), Jobs::Inline, Words::EN);
        session.load_catalog();
        mock.tables.lock().unwrap().remove("pool list");
        open(&mut session, "pool release");
        assert!(session.around().leases.is_empty());
        assert!(!session.around().tables.contains_key("pool list"));
        session.set_field("<LEASE>", "known-id");
        assert_eq!(
            session.commands.form.as_ref().unwrap().value("<LEASE>"),
            "known-id"
        );
    }
}
