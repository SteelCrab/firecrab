use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::{Around, Timing, When};
use crate::commands::{Form, Item, Table};
use crate::host::valid_name;
use crate::words::label;

/// A subnet on either side can be wider than the other.
fn overlaps(address: Ipv4Addr, cidr: &str) -> Option<bool> {
    let (other, bits) = cidr.split_once('/')?;
    let other = other.parse::<Ipv4Addr>().ok()?;
    let bits = bits.parse::<u32>().ok().filter(|n| *n <= 32)?;
    let mask = u32::MAX.checked_shl(32 - bits.min(24)).unwrap_or(0);
    Some(u32::from(address) & mask == u32::from(other) & mask)
}

fn subnet(table: Option<&Table>) -> String {
    for n in 241..=255 {
        let address = Ipv4Addr::new(172, 31, n, 0);
        if table.is_none_or(|t| {
            t.items
                .iter()
                .all(|i| overlaps(address, t.get(i, "SUBNET")) == Some(false))
        }) {
            return format!("{address}/24");
        }
    }
    String::new()
}

fn host(address: &str) -> &str {
    let address = address.trim();
    let authority = address
        .split_once("://")
        .map_or(address, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let name = authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split([':', '.'])
        .next()
        .unwrap_or_default();
    if valid_name(name) && name.chars().any(|c| c.is_ascii_alphabetic()) {
        name
    } else {
        "office"
    }
}

fn free(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

impl Around {
    fn free_name(&self, path: &str, base: &str) -> String {
        let group = path.split_whitespace().next().unwrap_or_default();
        let table = self.tables.get(&format!("{group} list"));
        free(base, |name| {
            group == "vm" && self.vms.iter().any(|vm| vm.name == name)
                || table.is_some_and(|t| t.items.iter().any(|i| i.choice.name == name))
        })
    }

    fn mount(&self, form: &Form) -> String {
        let vm = form.value("--vm");
        let Some(table) = self.tables.get("volume list") else {
            return "/data".into();
        };
        let taken = |path: &str| {
            table
                .items
                .iter()
                .any(|i| table.get(i, "VM") == vm && table.get(i, "MOUNT") == path)
        };
        if vm.is_empty() || !taken("/data") {
            return "/data".into();
        }
        let volume = form.value("<TARGET>");
        let name = table
            .items
            .iter()
            .find(|v| v.choice.value == volume)
            .map_or("data", |i| &i.choice.name);
        free(&format!("/{name}"), taken)
    }

    fn item(&self, list: &str, id: &str) -> Option<(&Table, &Item)> {
        let table = self.tables.get(list)?;
        let row = table.items.iter().find(|i| i.choice.value == id)?;
        Some((table, row))
    }

    pub(super) fn default_value(
        &self,
        form: &Form,
        field: &str,
        rule: &str,
        touched: &BTreeSet<String>,
    ) -> Option<String> {
        if let Some(base) = rule.strip_prefix("free:") {
            return Some(self.free_name(&form.command.path, base));
        }
        let once = !form.value("--at").is_empty();
        Some(match rule {
            "sentence" => return None,
            "current" => return self.current(form, field, touched),
            "zone" if once => String::new(),
            "zone" => self.time_zone.clone(),
            "network" => {
                if !form.value("--network").is_empty() {
                    return None;
                }
                let choices = &form.field("--network")?.choices;
                choices
                    .iter()
                    .find(|c| c.name == "sandbox")
                    .or_else(|| choices.first())?
                    .value
                    .clone()
            }
            "disk" => {
                let size = self
                    .item("image list", form.value("--template"))
                    .and_then(|(t, i)| t.get(i, "MIN_DISK_GIB").parse::<u32>().ok());
                size.unwrap_or(0).max(16).to_string()
            }
            "mount" => self.mount(form),
            "subnet" => subnet(self.tables.get("network list")),
            "address" => self.free_name("host add", host(form.value("<URL>"))),
            "allocation" => {
                let r = self.resources.as_ref()?;
                match field {
                    "--cpu" => r.cpu,
                    "--ram" => r.memory_mib,
                    "--disk" => r.disk_gib,
                    _ => return None,
                }
                .to_string()
            }
            "READY/MIN" | "MEMBERS/MAX" => {
                let (t, row) = self.item("pool list", form.value("<POOL>"))?;
                t.get(row, rule).split_once('/')?.1.into()
            }
            "owner" => {
                let lease = form.value("<LEASE>");
                let (id, _) = self
                    .leases
                    .iter()
                    .find(|(_, t)| t.items.iter().any(|i| i.choice.value == lease))?;
                id.clone()
            }
            _ if field == "--cron" && once => String::new(),
            value => value.to_owned(),
        })
    }

    /// The list's next run cannot tell a recurring schedule from a one-time one.
    fn current(&self, form: &Form, field: &str, touched: &BTreeSet<String>) -> Option<String> {
        let id = form.value("<ID>");
        if matches!(field, "--cron" | "--at" | "--time-zone")
            && (touched.contains("--cron") || touched.contains("--at"))
        {
            return Some(
                if field == "--time-zone" && !form.value("--cron").is_empty() {
                    if form.value(field).is_empty() {
                        self.time_zone.clone()
                    } else {
                        form.value(field).into()
                    }
                } else {
                    String::new()
                },
            );
        }
        if let Some(s) = self.schedules.iter().find(|s| s.id == id) {
            return Some(match (field, &s.timing) {
                ("--name", _) => s.name.clone(),
                ("--vm", _) => s.vm_id.clone(),
                ("--action", _) => s.action.to_ascii_lowercase(),
                ("--disabled", _) if !s.enabled => "true".into(),
                ("--cron", Timing::Cron { expression, .. }) => expression.clone(),
                ("--time-zone", Timing::Cron { time_zone, .. }) => time_zone.clone(),
                ("--at", Timing::Once { at }) => at.clone(),
                _ => String::new(),
            });
        }
        let (t, row) = self.item("schedule list", id)?;
        Some(match field {
            "--name" => row.choice.name.clone(),
            "--vm" => t.get(row, "VM").into(),
            "--action" => t.get(row, "ACTION").to_ascii_lowercase(),
            "--disabled" if t.get(row, "ENABLED").eq_ignore_ascii_case("false") => "true".into(),
            _ => String::new(),
        })
    }

    pub(super) fn schedule_name(&self, form: &Form) -> String {
        let vm = form.value("--vm");
        let vm = form
            .field("--vm")
            .and_then(|f| f.choices.iter().find(|c| c.value == vm))
            .map_or(vm, |c| &c.name);
        let action = match (self.words, form.value("--action")) {
            (Some(words), "start") => words.of(label::TURN_ON),
            (Some(words), "stop") => words.of(label::TURN_OFF),
            (_, value) => value,
        };
        let timing = if let Some(when) = When::read(form) {
            if let Some(cron) = when.cron() {
                let days = cron.split_whitespace().next_back().unwrap_or_default();
                format!("{} {days}", when.time)
            } else {
                form.value("--at").into()
            }
        } else {
            form.value("--cron").into()
        };
        let mut name = format!("{vm} {action} {timing}").trim().to_owned();
        name.truncate(name.floor_char_boundary(64));
        name
    }
}
