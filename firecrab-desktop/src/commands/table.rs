use std::path::Path;

use serde::Deserialize;

use super::{At, Catalog, Choice, Form, NAMES, Value};
use crate::host::{Host, Vm, VmState, short_path};
use crate::words::{Text, Words};

impl Value {
    pub fn list(self) -> Option<&'static str> {
        Some(match self {
            Self::Vm | Self::VmOrText => "vm list",
            Self::ConnectedFolder => "folder list",
            Self::Image => "image list",
            Self::Network => "network list",
            Self::Volume => "volume list",
            Self::Pool => "pool list",
            Self::Lease => "pool leases",
            Self::Schedule => "schedule list",
            Self::Host => "host list",
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: String,
    pub key: bool,
    pub less: bool,
    pub code: bool,
    title: Option<Text>,
    format: &'static str,
}

impl Column {
    fn new(path: &str, name: &str) -> Self {
        let heading = NAMES
            .tables
            .get(path)
            .and_then(|cols| cols.iter().find(|h| h.column == name));
        let kind = heading.map_or("less", |h| h.kind.as_str());
        Self {
            name: name.into(),
            key: kind == "key",
            less: kind.starts_with("less"),
            code: kind.ends_with("code"),
            title: heading.and_then(|h| h.title.as_deref()),
            format: kind.trim_start_matches("less").trim(),
        }
    }

    pub fn title(&self, words: Words) -> &str {
        self.title.map(|t| words.of(t)).unwrap_or(&self.name)
    }

    pub fn show(&self, words: Words, value: &str, vms: &[Vm]) -> String {
        if value.is_empty() {
            return String::new();
        }
        let number = value.parse::<u32>().ok();
        let lower = value.to_ascii_lowercase();
        match (self.format, number) {
            ("state", _) => {
                let state = VmState::deserialize(serde_json::Value::String(lower))
                    .unwrap_or(VmState::Unknown);
                words.vm_state(state).into()
            }
            ("vm", _) => vms
                .iter()
                .find(|vm| vm.id == value)
                .map_or_else(|| value.chars().take(8).collect(), |vm| vm.name.clone()),
            ("word" | "yes", _) => NAMES.cells.get(&lower).map_or(value, |n| words.t(n)).into(),
            ("star", _) if value == "*" => "★".into(),
            ("time", _) if value.as_bytes().get(10) == Some(&b'T') => {
                value.chars().take(16).collect::<String>().replace('T', " ")
            }
            ("path", _) => short_path(Path::new(value)),
            ("MiB", Some(n)) => words.memory(n),
            ("version", _) if value.starts_with("sha256:") => value[7..].chars().take(12).collect(),
            ("installed", _) => match lower.as_str() {
                "yes" | "true" | "installed" => words.t("column.image list.INSTALLED").into(),
                "no" | "false" | "not installed" => words.t("column.image list.PACKAGE").into(),
                _ => value.into(),
            },
            ("disk", Some(0)) => "—".into(),
            ("GiB" | "disk", Some(n)) => words.gb(n),
            ("seconds", Some(n)) => words.seconds(n),
            _ => value.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Value,
    pub choice: Choice,
    pub cells: Vec<String>,
}

impl Item {
    pub fn alias(&self) -> Option<&str> {
        (self.distro()?.name != self.choice.value).then_some(self.choice.value.as_str())
    }

    pub fn distro(&self) -> Option<crate::distro::Distro> {
        (self.kind == Value::Image).then(|| crate::distro::Distro::of(&self.choice.value))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    // The program and forms still use all the original fields in their original order.
    fields: Vec<String>,
    pub columns: Vec<Column>,
    pub items: Vec<Item>,
    pub warning: String,
}

impl Table {
    pub(crate) fn known(path: &str) -> bool {
        NAMES.tables.contains_key(path)
    }

    pub fn read(path: &str, output: &str, warning: &str) -> Result<Self, String> {
        let mut table = Table {
            warning: warning.trim_end().into(),
            ..Self::default()
        };
        if path == "folder list" {
            #[derive(Deserialize)]
            struct Document {
                folders: Vec<Row>,
            }
            #[derive(Deserialize)]
            struct Row {
                folder: String,
                #[serde(default)]
                sandbox: String,
                text: String,
            }
            let document: Document = serde_json::from_str(output).map_err(|e| e.to_string())?;
            table.head(path, "FOLDER\tSANDBOX\tSTATE");
            for row in document.folders {
                table.push(path, vec![row.folder, row.sandbox, row.text]);
            }
        } else {
            let mut lines = output.lines().filter(|line| !line.is_empty());
            let head = lines.next().unwrap_or_default();
            if path == "host list" && head.starts_with("no saved hosts") {
                table.head(path, "NAME\tURL\tCURRENT");
                return Ok(table);
            }
            table.head(path, head);
            for line in lines {
                let cells = line
                    .split('\t')
                    .map(|s| if s == "-" { String::new() } else { s.into() })
                    .collect();
                table.push(path, cells);
            }
        }
        if path == "image list" {
            let mut items = std::mem::take(&mut table.items);
            items.sort_by_cached_key(|item| {
                let installed = matches!(
                    table.get(item, "INSTALLED").to_ascii_lowercase().as_str(),
                    "yes" | "true" | "installed"
                );
                (
                    !installed,
                    crate::distro::Distro::of(&item.choice.value)
                        .name
                        .to_lowercase(),
                )
            });
            table.items = items;
        }
        Ok(table)
    }

    fn head(&mut self, path: &str, head: &str) {
        self.fields = head
            .split('\t')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        self.columns = if path == "image list" {
            NAMES.tables[path]
                .iter()
                .map(|c| Column::new(path, &c.column))
                .collect()
        } else {
            self.fields.iter().map(|s| Column::new(path, s)).collect()
        };
    }

    pub(crate) fn current_url(&self) -> &str {
        self.items
            .iter()
            .find(|item| self.get(item, "CURRENT") == "*")
            .map_or("http://127.0.0.1:5523", |item| self.get(item, "URL"))
    }

    pub fn get<'a>(&self, item: &'a Item, name: &str) -> &'a str {
        self.fields
            .iter()
            .position(|c| c == name)
            .and_then(|i| item.cells.get(i))
            .map_or("", String::as_str)
    }

    pub fn row(&self, item: &Item, words: Words, vms: &[Vm]) -> Vec<String> {
        self.columns
            .iter()
            .map(|column| column.show(words, self.get(item, &column.name), vms))
            .collect()
    }

    pub(crate) fn push(&mut self, path: &str, mut cells: Vec<String>) {
        cells.resize(self.fields.len(), String::new());
        let mut item = Item {
            kind: Value::Text,
            choice: Choice::default(),
            cells,
        };
        let get = |name: &str| self.get(&item, name);
        let (kind, value, name, detail) = match path {
            "vm list" => (
                Value::Vm,
                get("ID"),
                get("NAME"),
                get("TEMPLATE").to_owned(),
            ),
            "network list" => (Value::Network, get("ID"), get("NAME"), get("SUBNET").into()),
            "volume list" => (
                Value::Volume,
                get("ID"),
                get("NAME"),
                get("SIZE_GIB")
                    .parse::<u32>()
                    .map(|n| format!("{n} GB"))
                    .unwrap_or_default(),
            ),
            "pool list" => (Value::Pool, get("ID"), get("NAME"), get("IMAGE").into()),
            "pool leases" => (Value::Lease, get("ID"), get("VM"), get("IPV4").into()),
            "schedule list" => (Value::Schedule, get("ID"), get("NAME"), get("VM").into()),
            "image list" => (Value::Image, get("ALIAS"), get("ALIAS"), String::new()),
            "host list" => (Value::Host, get("NAME"), get("NAME"), get("URL").into()),
            "folder list" => (
                Value::ConnectedFolder,
                get("FOLDER"),
                get("FOLDER"),
                get("SANDBOX").into(),
            ),
            _ => (Value::Text, "", "", String::new()),
        };
        let name = if name.is_empty() {
            value.into()
        } else if kind == Value::ConnectedFolder {
            short_path(Path::new(name))
        } else {
            name.into()
        };
        item.choice = Choice {
            value: value.into(),
            name,
            detail,
        };
        item.kind = kind;
        self.items.push(item);
    }
}

impl Catalog {
    pub(crate) fn this_computer(&self) -> bool {
        self.api.is_none() && self.current.is_none()
    }

    pub fn destinations(&mut self, api: Option<String>, hosts: &Table) {
        self.api = api.filter(|a| !a.trim().is_empty());
        self.current = hosts
            .items
            .iter()
            .find(|item| hosts.get(item, "CURRENT") == "*")
            .map(|i| i.choice.clone());
        self.hosts = hosts.items.iter().map(|item| item.choice.clone()).collect();
        let remote = !self.this_computer();
        for command in self.groups.iter_mut().flat_map(|group| &mut group.commands) {
            if !command.alone {
                continue;
            }
            for field in &mut command.fields {
                if remote && field.takes(Value::Vm) {
                    field.local_vm = Some(field.kind);
                    field.kind = Value::Text;
                } else if !remote && let Some(kind) = field.local_vm.take() {
                    field.kind = kind;
                }
            }
        }
    }
}

pub(crate) fn choices(
    host: &(impl Host + ?Sized),
    kind: Value,
    at: &At,
    form: &Form,
) -> Result<(Vec<Choice>, Option<Table>), String> {
    let Some(path) = kind.list() else {
        return Ok((Vec::new(), None));
    };
    if path == "vm list" && form.command.alone && !form.fields().iter().any(|f| f.takes(Value::Vm))
    {
        return Ok((Vec::new(), None));
    }
    let table = if kind == Value::Lease {
        let pool = form.value("<POOL>");
        if pool.is_empty() {
            return Ok((Vec::new(), None));
        }
        host.leases(pool, at)?
    } else {
        host.table(path, at)?
    };
    let installed = kind == Value::Image
        && matches!(
            form.command.path.as_str(),
            "vm create" | "vm run" | "pool create"
        );
    let mut choices: Vec<_> = table
        .items
        .iter()
        .filter(|item| {
            !item.choice.value.is_empty()
                && (!installed
                    || matches!(
                        table.get(item, "INSTALLED").to_ascii_lowercase().as_str(),
                        "yes" | "true" | "installed"
                    ))
        })
        .map(|item| item.choice.clone())
        .collect();
    if installed {
        choices.sort_by_cached_key(|choice| crate::distro::Distro::order(&choice.value));
    }
    Ok((choices, Some(table)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_images_show_four_columns_and_keep_the_full_command_values() {
        let list = "ALIAS\tVERSION\tINSTALLED\tMIN_DISK_GIB\tPACKAGE\n\
            alpine\t3.20\tno\t1\tavailable\n\
            ubuntu-26.04\t26.04\tyes\t3\tstaged\n\
            demo\tsha256:41496c33df82abcf\tyes\t0\tstaged\n\
            local\t1\tother\t7\t-";
        let table = Table::read("image list", list, "").unwrap();
        assert_eq!(
            table
                .columns
                .iter()
                .map(|c| c.title(Words::EN))
                .collect::<Vec<_>>(),
            ["Name", "Version", "Smallest disk", "State"]
        );
        assert_eq!(
            table
                .items
                .iter()
                .map(|item| item.choice.value.as_str())
                .collect::<Vec<_>>(),
            ["demo", "ubuntu-26.04", "alpine", "local"]
        );
        let first = &table.items[0];
        assert_eq!(first.alias(), None);
        assert_eq!(table.items[1].alias(), Some("ubuntu-26.04"));
        assert_eq!(
            table.row(first, Words::EN, &[]),
            ["demo", "41496c33df82", "—", "Installed"]
        );
        assert_eq!(table.get(first, "VERSION"), "sha256:41496c33df82abcf");
        assert_eq!(table.get(first, "PACKAGE"), "staged");
        assert_eq!(table.get(first, "INSTALLED"), "yes");
        assert_eq!(
            table.row(&table.items[2], Words::KO, &[])[3],
            "내려받을 수 있음"
        );
        assert_eq!(table.row(&table.items[3], Words::EN, &[])[3], "other");
    }
}
