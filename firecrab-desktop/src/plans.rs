//! A short form over the fields of the installed command. The caller keeps the names
//! of edited fields, including those the user emptied, across asynchronous list reads.

mod around;
mod defaults;
mod when;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::commands::{Field, Form, Value};
use crate::distro::Distro;
use crate::words::{Words, label};
pub use around::{Around, Import, Resources, Schedule, Timing};
pub use when::{Days, Weekday, When};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    Cards,
    Chips,
    List,
    Search,
    Folder,
    Text,
    When,
}

#[derive(Debug, Deserialize)]
pub struct Ask {
    pub field: String,
    #[serde(rename = "as")]
    pub control: Control,
    #[serde(default)]
    pub of: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub ask: Vec<Ask>,
    pub fill: BTreeMap<String, String>,
}

fn plans() -> &'static BTreeMap<String, Plan> {
    static PLANS: OnceLock<BTreeMap<String, Plan>> = OnceLock::new();
    PLANS.get_or_init(|| {
        serde_json::from_str(include_str!("plans/plans.json")).expect("invalid command plans")
    })
}

pub fn plan(path: &str) -> &'static Plan {
    static EMPTY: OnceLock<Plan> = OnceLock::new();
    plans()
        .get(path)
        .unwrap_or_else(|| EMPTY.get_or_init(Plan::default))
}

#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub field: &'a Field,
    pub control: Control,
    /// Chip values. Lists and cards use the field's own choices.
    pub of: &'a [String],
}

impl<'a> Asked<'a> {
    /// The choice already includes its unit. Typed values keep their raw command unit.
    pub fn unit(&self, words: Words) -> Option<String> {
        if !self.other() {
            return None;
        }
        match self.field.name.as_str() {
            "--ram" => Some("MiB".into()),
            "--disk" | "--size" => Some(words.amount("unit.gb", "").trim().into()),
            _ => None,
        }
    }

    pub fn label(&self, words: Words) -> &'a str {
        if self.other() {
            summary_label(self.field, words)
        } else {
            self.field.label(words)
        }
    }

    pub fn chip(&self, value: &str, words: Words) -> String {
        match (self.field.name.as_str(), value, value.parse::<u32>()) {
            ("--action", "start", _) => words.of(label::TURN_ON).into(),
            ("--action", "stop", _) => words.of(label::TURN_OFF).into(),
            ("--keep", "mac", _) => words.t("conflict.here").into(),
            ("--keep", "sandbox", _) => words.t("conflict.there").into(),
            ("--ram", _, Ok(n)) => words.memory(n),
            ("--size" | "--disk", _, Ok(n)) => words.gb(n),
            _ => self
                .field
                .choices
                .iter()
                .find(|c| c.value == value)
                .map_or_else(|| value.to_owned(), |c| c.name.clone()),
        }
    }

    /// Numeric chips also offer a custom value. A closed set, such as start/stop, cannot.
    pub fn other(&self) -> bool {
        self.control == Control::Chips && self.field.kind == Value::Number
    }
}

fn question(field: &Field) -> Asked<'_> {
    let control = match field.kind {
        Value::Image => Control::Cards,
        Value::Folder => Control::Folder,
        kind if kind.list().is_some() || !field.choices.is_empty() => Control::List,
        _ => Control::Text,
    };
    Asked {
        field,
        control,
        of: &[],
    }
}

fn resolve<'a>(form: &'a Form, ask: &'static Ask) -> Option<Asked<'a>> {
    let mut control = ask.control;
    let name = match ask.field.as_str() {
        "<VM>" if form.field("<VM>").is_none() => "<ID>",
        "--name" if form.field("[NAME]").is_some() => "[NAME]",
        "--cron" if !form.value("--at").is_empty() => "--at",
        name => name,
    };
    let field = form.field(name)?;
    if control == Control::When && !field.value.is_empty() && When::read(form).is_none() {
        control = Control::Text;
    }
    if control == Control::List {
        if let [only] = &field.choices[..]
            && only.value == field.value
        {
            return None;
        }
        if field.kind == Value::Text && name != "<ALIAS>" || field.error.is_some() {
            control = Control::Text;
        }
    }
    let of = if name == "--disk" {
        // The service can only grow its data disk.
        let least = field
            .default
            .as_deref()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let smaller = ask
            .of
            .partition_point(|n| n.parse::<u32>().is_ok_and(|n| n < least));
        &ask.of[smaller..]
    } else {
        &ask.of
    };
    Some(Asked { field, control, of })
}

/// If an update did not start at a schedule row, select that row before editing it.
pub fn asked(form: &Form) -> Vec<Asked<'_>> {
    let path = form.command.path.as_str();
    let Some(plan) = plans().get(path) else {
        return form.first().iter().map(question).collect();
    };
    if path == "schedule update"
        && let Some(id) = form.field("<ID>")
        && id.value.is_empty()
    {
        return vec![question(id)];
    }
    let mut show: Vec<_> = plan
        .ask
        .iter()
        .filter_map(|ask| resolve(form, ask))
        .collect();
    if path == "network create"
        && let Some(subnet) = form.field("--subnet-cidr")
        && subnet.value.is_empty()
    {
        show.push(question(subnet));
    }
    if matches!(path, "folder remove" | "folder resolve")
        && let Some(vm) = form.field("--sandbox")
        && vm.choices.len() > 1
    {
        show.push(question(vm));
    }
    show
}

/// Called after fill. A list error stays with the field, separate from a successful empty read.
pub fn none(form: &Form) -> Option<String> {
    let path = form.command.path.as_str();
    if !plans().contains_key(path) || matches!(path, "shell" | "host show") {
        return None;
    }
    let empty = |f: &Field| !f.loading && f.error.is_none() && f.choices.is_empty();
    let missing = asked(form)
        .iter()
        .any(|a| matches!(a.control, Control::Cards | Control::List) && empty(a.field))
        || form
            .field("--network")
            .is_some_and(|f| f.required && empty(f));
    missing.then(|| format!("plan.{path}.none"))
}

/// Recompute only defaults and available choices, never a field the user changed.
pub fn fill(form: &mut Form, touched: &BTreeSet<String>, known: &Around) {
    let path = form.command.path.as_str();
    let create_network = path == "network create";
    let plan = plan(path);
    known.lists(form, touched);
    let defaults = plan
        .fill
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()));
    // Older releases need both flags. Newer ones choose a subnet on the service.
    let network = [
        ("--name", "free:net"),
        ("[NAME]", "free:net"),
        ("--subnet-cidr", "subnet"),
    ];
    let network = network.into_iter().filter(|_| create_network);
    for (name, rule) in defaults.chain(network) {
        if touched.contains(name) || form.field(name).is_none() {
            continue;
        }
        let Some(value) = known.default_value(form, name, rule, touched) else {
            continue;
        };
        if name == "<POOL>" {
            // Form::set reloads and clears a single pool's leases. This list spans all pools.
            if let Some(pool) = form.command.fields.iter_mut().find(|f| f.name == name) {
                pool.value = value;
            }
        } else {
            form.set(name, value);
        }
    }
    let recurring = !form.value("--cron").is_empty();
    if let Some(zone) = form
        .command
        .fields
        .iter_mut()
        .find(|f| f.name == "--time-zone")
    {
        zone.required = recurring;
    }
    if form.command.path == "schedule create" && !touched.contains("--name") {
        form.set("--name", known.schedule_name(form));
    }
}

/// A short label when the value already carries the unit.
pub fn summary_label(field: &Field, words: Words) -> &str {
    match field.name.as_str() {
        "--ram" => words.of(label::MEMORY),
        "--disk" | "--disk-gb" => words.of(label::DISK),
        "--size" => words.t("column.volume list.SIZE_GIB"),
        _ => field.label(words),
    }
}

/// Values for the collapsed row, paired with their fields for summary_label.
pub fn summed(form: &Form) -> Vec<(&Field, String)> {
    let shown = asked(form);
    let mut values: Vec<_> = form
        .fields()
        .iter()
        .filter(|f| !f.value.is_empty() && !shown.iter().any(|a| a.field.name == f.name))
        .map(|f| {
            let name = f
                .choices
                .iter()
                .find(|choice| choice.value == f.value)
                .map_or(&f.value, |c| &c.name);
            let value = match (f.name.as_str(), f.value.parse::<u32>()) {
                ("--template", _) => Distro::of(&f.value).name,
                ("--ram", Ok(n)) => crate::words::Words::EN.memory(n),
                ("--disk-gb" | "--disk" | "--size", Ok(n)) => format!("{n} GB"),
                _ => name.clone(),
            };
            (f, value)
        })
        .collect();
    values.sort_by_key(|(f, _)| match f.name.as_str() {
        "--template" => 0,
        "--cpu" => 1,
        "--ram" => 2,
        "--disk-gb" => 3,
        "--network" => 4,
        _ => 5,
    });
    values
}

#[cfg(test)]
mod tests;
