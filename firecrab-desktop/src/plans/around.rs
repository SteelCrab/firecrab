use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::commands::{Choice, Field, Form, Item, Table, Value};
use crate::distro::Distro;
use crate::host::{Folder, Purpose, Vm, VmState};
use crate::words::Words;

/// Inputs already read by the caller for this host. No plan does I/O.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub vms: Vec<Vm>,
    pub tables: BTreeMap<String, Table>,
    pub time_zone: String,
    pub words: Option<Words>,
    /// A row for options whose help says "text", such as [PATHS] in folder resolve.
    pub row: Option<Item>,
    pub folders: Vec<Folder>,
    /// One "pool leases" table per pool ID.
    pub leases: BTreeMap<String, Table>,
    /// Latest status per alias, newest first.
    pub imports: Vec<Import>,
    /// A schedule list in JSON includes the timing. The table omits it.
    pub schedules: Vec<Schedule>,
    /// The "current" part of service resorce --json.
    pub resources: Option<Resources>,
    pub used_networks: BTreeSet<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Import {
    pub alias: String,
    pub status: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    pub cpu: u32,
    pub memory_mib: u32,
    pub disk_gib: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub vm_id: String,
    pub action: String,
    pub enabled: bool,
    pub timing: Timing,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Timing {
    Once {
        at: String,
    },
    Cron {
        expression: String,
        #[serde(rename = "timeZone")]
        time_zone: String,
    },
}

fn fits(path: &str, state: VmState) -> bool {
    match path {
        "vm start" | "vm delete" | "volume attach" => state.can_start(),
        "vm stop" | "vm pause" | "vm console" => state == VmState::Running,
        "vm resume" => state == VmState::Paused,
        "shell" | "folder add" => state.can_start() || state == VmState::Running,
        _ => true,
    }
}

fn vm_state(table: &Table, item: &Item) -> VmState {
    VmState::deserialize(serde_json::Value::String(
        table.get(item, "STATE").to_ascii_lowercase(),
    ))
    .unwrap_or(VmState::Unknown)
}

fn plain(value: &str) -> Choice {
    Choice {
        name: value.into(),
        value: value.into(),
        detail: String::new(),
    }
}

impl Around {
    /// Logo and live state beside a sandbox choice.
    pub fn sandbox(&self, id: &str) -> Option<(Distro, VmState)> {
        if let Some(table) = self.tables.get("vm list") {
            let item = table.items.iter().find(|item| item.choice.value == id)?;
            return Some((
                Distro::of(table.get(item, "TEMPLATE")),
                vm_state(table, item),
            ));
        }
        let vm = self.vms.iter().find(|vm| vm.id == id)?;
        Some((Distro::of(&vm.template), vm.state))
    }

    fn fits_row(&self, path: &str, table: &Table, item: &Item) -> bool {
        let get = |name| table.get(item, name);
        match item.kind {
            Value::Vm => fits(path, vm_state(table, item)),
            Value::Image => matches!(
                get("INSTALLED").to_ascii_lowercase().as_str(),
                "yes" | "true" | "installed"
            ),
            Value::Volume => match path {
                "volume attach" | "volume delete" => {
                    get("VM").is_empty() && get("STATE").eq_ignore_ascii_case("available")
                }
                "volume detach" => {
                    get("STATE").eq_ignore_ascii_case("attached")
                        && self
                            .sandbox(get("VM"))
                            .is_none_or(|(_, state)| state.can_start())
                }
                _ => true,
            },
            Value::Schedule => match path {
                "schedule enable" => get("ENABLED").eq_ignore_ascii_case("false"),
                "schedule disable" => get("ENABLED").eq_ignore_ascii_case("true"),
                _ => true,
            },
            Value::Network if path == "network delete" => {
                !self.used_networks.contains(&item.choice.value)
            }
            Value::Pool if matches!(path, "pool update" | "pool delete" | "pool acquire") => {
                !item.choice.name.ends_with(" (deleting)")
                    && match path {
                        "pool delete" => get("LEASED") == "0",
                        "pool acquire" => get("READY/MIN")
                            .split('/')
                            .next()
                            .is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n > 0)),
                        _ => true,
                    }
            }
            Value::Lease => get("STATE").eq_ignore_ascii_case("active"),
            _ => true,
        }
    }

    fn choices(&self, path: &str, field: &Field) -> Option<Vec<Choice>> {
        if path == "image import-status" && field.name == "<ALIAS>" {
            let mut active: Vec<_> = self
                .imports
                .iter()
                .filter(|i| i.status.eq_ignore_ascii_case("running"))
                .map(|i| plain(&i.alias))
                .collect();
            if active.is_empty()
                && let Some(last) = self.imports.first()
            {
                active.push(plain(&last.alias));
            }
            return Some(active);
        }
        if field.kind == Value::Lease && !self.leases.is_empty() {
            return Some(
                self.leases
                    .values()
                    .flat_map(|table| {
                        table
                            .items
                            .iter()
                            .filter(|item| self.fits_row(path, table, item))
                            .map(|i| i.choice.clone())
                    })
                    .collect(),
            );
        }
        if field.kind == Value::Schedule && !self.schedules.is_empty() {
            return Some(
                self.schedules
                    .iter()
                    .filter(|s| match path {
                        "schedule enable" => !s.enabled,
                        "schedule disable" => s.enabled,
                        _ => true,
                    })
                    .map(|s| Choice {
                        value: s.id.clone(),
                        name: s.name.clone(),
                        detail: s.vm_id.clone(),
                    })
                    .collect(),
            );
        }
        if field.takes(Value::Vm) && !self.tables.contains_key("vm list") {
            if self.vms.is_empty() && (field.loading || field.error.is_some()) {
                return None;
            }
            return Some(
                self.vms
                    .iter()
                    .filter(|vm| vm.purpose == Purpose::Instance && fits(path, vm.state))
                    .map(|vm| Choice {
                        value: vm.id.clone(),
                        name: vm.name.clone(),
                        detail: vm.template.clone(),
                    })
                    .collect(),
            );
        }
        let folders = field.kind == Value::ConnectedFolder
            || path == "folder resolve" && field.name == "[PATHS]";
        if folders && !self.folders.is_empty() {
            return Some(
                self.folders
                    .iter()
                    .filter(|f| {
                        path != "folder resolve" || !f.conflicts.is_empty() || f.more_conflicts > 0
                    })
                    .filter_map(|f| {
                        Some(Choice {
                            value: f.folder.to_str()?.into(),
                            name: f.folder.to_str()?.into(),
                            detail: f.vm_id.clone(),
                        })
                    })
                    .collect(),
            );
        }
        let list = if folders {
            "folder list"
        } else {
            field.kind.list()?
        };
        let table = self.tables.get(list)?;
        let mut choices: Vec<_> = table
            .items
            .iter()
            .filter(|item| self.fits_row(path, table, item))
            .map(|item| item.choice.clone())
            .collect();
        if field.kind == Value::Image {
            choices.sort_by_cached_key(|choice| Distro::order(&choice.value));
        }
        Some(choices)
    }

    pub(super) fn lists(&self, form: &mut Form, touched: &BTreeSet<String>) {
        let path = form.command.path.as_str();
        for field in &mut form.command.fields {
            if field.name == "--host" {
                continue;
            }
            if path == "service resorce"
                && field.name == "--disk"
                && let Some(current) = &self.resources
            {
                field.default = Some(current.disk_gib.to_string());
            }
            if path == "folder resolve" && field.name == "--keep" {
                field.required = true;
            }
            if let Some(mut choices) = self.choices(path, field) {
                choices.retain(|c| !c.value.is_empty());
                field.choices = choices;
                field.loading = false;
                field.error = None;
            }
            if touched.contains(&field.name) {
                continue;
            }
            if path == "image import-status"
                && field.name == "<ALIAS>"
                && self.row.is_none()
                && !field.choices.iter().any(|c| c.value == field.value)
            {
                field.value.clear();
            }
            if !field.value.is_empty() {
                continue;
            }
            if let Some(row) = &self.row
                && (field.takes(row.kind)
                    || field.name == "[PATHS]" && row.kind == Value::ConnectedFolder
                    || field.name == "<ALIAS>" && row.kind == Value::Image)
            {
                field.value.clone_from(&row.choice.value);
                continue;
            }
            if field.name == "--sandbox" && path != "folder add" {
                continue;
            }
            let first = matches!(
                (path, field.name.as_str()),
                ("vm create" | "vm run" | "pool create", "--template")
                    | ("volume attach" | "volume inspect", "<TARGET>")
                    | ("image import-status", "<ALIAS>")
            );
            if let Some(choice) = field.choices.first()
                && (first || field.choices.len() == 1)
                && (field.kind.list().is_some()
                    || matches!(field.name.as_str(), "[PATHS]" | "<ALIAS>"))
            {
                field.value.clone_from(&choice.value);
            }
        }
        if matches!(path, "folder remove" | "folder resolve") {
            folder_target(form, touched);
        }
    }
}

/// The same path can be connected to several sandboxes.
fn folder_target(form: &mut Form, touched: &BTreeSet<String>) {
    let Some(folder) = form.field("<PATH>").or_else(|| form.field("[PATHS]")) else {
        return;
    };
    let targets: Vec<_> = folder
        .choices
        .iter()
        .filter(|c| c.value == folder.value)
        .map(|c| c.detail.clone())
        .collect();
    if let Some(vm) = form
        .command
        .fields
        .iter_mut()
        .find(|f| f.name == "--sandbox" && f.kind == Value::Vm)
    {
        vm.choices
            .retain(|c| targets.contains(&c.name) || targets.contains(&c.value));
        vm.required = vm.choices.len() > 1;
        if !touched.contains("--sandbox") {
            vm.value = match &vm.choices[..] {
                [only] => only.value.clone(),
                _ => String::new(),
            };
        }
    }
}
