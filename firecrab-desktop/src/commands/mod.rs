//! Commands and forms come from the installed program. Names only describe what was found.

mod form;
mod help;
mod output;
mod run;
pub mod search;
mod table;
mod text;
pub(crate) use run::{STOP_LIMIT, run};
pub(crate) use table::choices;

pub use crate::session::{CommandNews as News, Run};
#[cfg(windows)]
pub(crate) use form::windows_argument;
pub use form::{At, Form, Line};
pub use output::Output;
pub use run::{End, Exit, Stop};
pub use table::{Column, Item, Table};

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::words::{Text, Words, label};

#[derive(Deserialize)]
struct Names {
    groups: Vec<Section>,
    commands: Vec<Title>,
    options: Vec<OptionName>,
    tables: HashMap<String, Vec<Heading>>,
    cells: HashMap<String, String>,
    alone: Vec<String>,
}

#[derive(Deserialize)]
struct Section {
    key: String,
    commands: Vec<String>,
    title: String,
    about: String,
}

#[derive(Deserialize)]
struct Title {
    path: String,
    title: String,
    about: String,
    kind: Kind,
    warning: Option<String>,
}

#[derive(Deserialize)]
struct OptionName {
    name: String,
    title: String,
    help: Option<String>,
    required: bool,
    kind: Value,
}

#[derive(Deserialize)]
struct Heading {
    column: String,
    title: Option<String>,
    kind: String,
}

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    serde_json::from_str(include_str!("names.json")).expect("invalid command names")
});

fn option(mut path: &str, name: &str) -> Option<&'static OptionName> {
    loop {
        let key = format!("{path}:{name}");
        if let Some(found) = NAMES.options.iter().find(|o| o.name == key) {
            return Some(found);
        }
        let Some((parent, _)) = path.rsplit_once(' ') else {
            return NAMES.options.iter().find(|o| o.name == name);
        };
        path = parent;
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Read,
    #[default]
    Change,
    Danger,
    Terminal,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Value {
    #[default]
    Text,
    Number,
    Flag,
    #[serde(rename = "danger flag")]
    DangerFlag,
    Choice,
    List,
    Words,
    Folder,
    #[serde(rename = "connected folder")]
    ConnectedFolder,
    Vm,
    #[serde(rename = "vm or text")]
    VmOrText,
    Image,
    Network,
    Volume,
    Pool,
    Lease,
    Schedule,
    Host,
}

impl Value {
    pub fn flag(self) -> bool {
        matches!(self, Self::Flag | Self::DangerFlag)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub name: String,
    pub detail: String,
}

impl Choice {
    pub fn shown(&self) -> String {
        if self.detail.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.detail)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    /// As in the help, e.g. `--vm`, `<VM>` or `[NAME]`.
    pub name: String,
    pub short: Option<String>,
    pub placeholder: String,
    pub kind: Value,
    pub required: bool,
    pub default: Option<String>,
    pub choices: Vec<Choice>,
    pub value: String,
    pub problem: Option<Text>,
    pub error: Option<String>,
    pub loading: bool,
    title: Option<Text>,
    help: Option<Text>,
    raw_help: String,
    local_vm: Option<Value>,
}

impl Field {
    pub fn label(&self, words: Words) -> &str {
        self.title
            .map(|title| words.of(title))
            .unwrap_or(&self.name)
    }

    pub fn help(&self, words: Words) -> &str {
        if self.local_vm.is_some() {
            return words.of(label::LOCAL_VM);
        }
        if self.title.is_some() {
            return self.help.map_or("", |text| words.of(text));
        }
        &self.raw_help
    }

    pub fn argument(&self) -> bool {
        !self.name.starts_with('-')
    }

    pub fn takes(&self, kind: Value) -> bool {
        self.kind == kind || (kind == Value::Vm && self.kind == Value::VmOrText)
    }
}

#[derive(Clone, Debug)]
pub struct Command {
    pub path: String,
    pub kind: Kind,
    pub fields: Vec<Field>,
    pub one_of: Vec<Vec<String>>,
    pub error: Option<String>,
    pub alone: bool,
    pub group: &'static str,
    title: Option<Text>,
    about: Option<Text>,
    raw_about: String,
    warning: Option<Text>,
    extra_warning: Option<Text>,
    pub(crate) save_files: bool,
    linux: bool,
    macos: bool,
    yes: bool,
    first: usize,
}

impl Command {
    pub(crate) fn configure(&mut self, abilities: crate::host::Abilities, save_files: bool) {
        if matches!(self.path.as_str(), "vm stop" | "vm restart" | "vm update")
            || self.macos
                && matches!(
                    self.path.as_str(),
                    "service stop"
                        | "service restart"
                        | "service repair"
                        | "service reinstall"
                        | "service uninstall"
                        | "service resorce"
                        | "service resource"
                )
        {
            self.extra_warning = (!abilities.orderly_stop).then_some(label::STOP_WARNING);
            self.save_files = !abilities.orderly_stop && save_files;
        } else if self.macos && self.path == "vm delete" {
            self.extra_warning = abilities.folder.then_some(label::FOLDER_LOSS);
        } else if self.path == "shell"
            && let Some(name) = self.fields.iter_mut().find(|field| field.name == "[NAME]")
        {
            name.help = Some(if abilities.folder {
                "option.shell:[NAME].help"
            } else {
                "option.shell:[NAME].help_plain"
            });
        }
    }

    pub(crate) fn display_path(&self) -> &str {
        match self.path.as_str() {
            "service resorce" => "service resource",
            path => path,
        }
    }

    pub fn name(&self, words: Words) -> &str {
        self.title
            .map(|title| words.of(title))
            .unwrap_or(&self.path)
    }

    pub fn about(&self, words: Words) -> &str {
        self.about
            .map(|key| words.of(key))
            .unwrap_or(&self.raw_about)
    }

    pub fn deletes(&self) -> bool {
        self.path.split_whitespace().next_back() == Some("delete")
    }

    pub fn confirm(&self, words: Words) -> &'static str {
        words.of(if self.deletes() {
            label::DELETE
        } else {
            label::RUN
        })
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub key: &'static str,
    pub name: Text,
    pub about: Text,
    pub commands: Vec<Command>,
}

impl Group {
    pub fn empty(&self, words: Words) -> &'static str {
        if self.key == "host" {
            words.t("command.none_yet.host")
        } else {
            words.of(label::NONE_YET)
        }
    }

    /// Groups such as Checks span several top-level commands.
    pub fn path(&self) -> Option<&str> {
        let mut roots = self
            .commands
            .iter()
            .filter_map(|c| c.path.split_whitespace().next());
        let root = roots.next()?;
        roots.all(|name| name == root).then_some(root)
    }

    pub fn list(&self) -> Option<&str> {
        self.commands
            .iter()
            .map(|c| c.path.as_str())
            .find(|path| path.ends_with(" list") && NAMES.tables.contains_key(*path))
    }

    pub fn menu(&self, item: &Item) -> Vec<&Command> {
        let mut commands: Vec<_> = self
            .commands
            .iter()
            .filter(|c| c.fields.iter().any(|f| f.takes(item.kind)))
            .collect();
        commands.sort_by_key(|c| c.kind == Kind::Danger || c.warning.is_some());
        commands
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub groups: Vec<Group>,
    pub hosts: Vec<Choice>,
    pub current: Option<Choice>,
    pub api: Option<String>,
}

impl Catalog {
    pub(crate) fn configure(&mut self, abilities: crate::host::Abilities, save_files: bool) {
        if !abilities.folder {
            self.groups.retain(|group| group.key != "folder");
        }
        for command in self.groups.iter_mut().flat_map(|g| &mut g.commands) {
            command.configure(abilities, save_files);
        }
    }

    pub fn group(&self, key: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.key == key)
    }

    pub fn command(&self, path: &str) -> Option<&Command> {
        self.groups
            .iter()
            .flat_map(|g| &g.commands)
            .find(|c| c.path == path)
    }

    pub fn elsewhere(&self, path: &str, at: &At) -> Option<Choice> {
        let local = match self.command(path) {
            Some(command) => command.alone,
            None => self.group(path)?.commands.iter().all(|cmd| cmd.alone),
        };
        if local {
            return None;
        }
        for (name, url) in [
            ("--api", Some(&at.api)),
            ("FIRECRAB_API", self.api.as_ref()),
        ] {
            if let Some(url) = url.filter(|url| !url.is_empty()) {
                return Some(Choice {
                    value: url.clone(),
                    name: name.into(),
                    detail: url.clone(),
                });
            }
        }
        if !at.host.is_empty() {
            return self.hosts.iter().find(|host| host.name == at.host).cloned();
        }
        self.current.clone()
    }

    pub fn find(&self, words: Words, text: &str) -> Vec<&Command> {
        let query = text.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let other = if words == Words::EN {
            Words::KO
        } else {
            Words::EN
        };
        let mut found = Vec::new();
        for command in self.groups.iter().flat_map(|g| &g.commands) {
            let names = format!("{} {}", command.name(words), command.name(other));
            let about = format!("{} {}", command.about(words), command.about(other));
            let places = [
                names.to_lowercase(),
                command.display_path().to_lowercase(),
                command.path.to_lowercase(),
                about.to_lowercase(),
            ];
            let score: Option<usize> = terms
                .iter()
                .map(|term| places.iter().position(|place| place.contains(term)))
                .sum();
            if let Some(score) = score {
                found.push((score, command));
            }
        }
        found.sort_by_key(|(score, _)| *score);
        found.into_iter().map(|(_, command)| command).collect()
    }
}
