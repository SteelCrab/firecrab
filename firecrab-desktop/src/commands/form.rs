use super::{Choice, Command, Field, Item, Kind, Value};
use crate::words::{Text, Words, label};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct At {
    pub host: String,
    pub api: String,
}

impl At {
    pub(crate) fn append(&self, args: &mut Vec<String>) {
        for (name, value) in [("--host", &self.host), ("--api", &self.api)] {
            if !value.is_empty() {
                option(args, name, value);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Form {
    pub command: Command,
}

impl Form {
    pub fn new(command: &Command) -> Self {
        Self {
            command: command.clone(),
        }
    }

    pub fn with(command: &Command, item: &Item) -> Self {
        let mut form = Self::new(command);
        if let Some(field) = form.command.fields.iter_mut().find(|f| f.takes(item.kind)) {
            field.value = item.choice.value.clone();
            field.choices.push(item.choice.clone());
        }
        form
    }

    pub(crate) fn hide_json(&mut self) {
        if let Some(i) = self
            .fields()
            .iter()
            .position(|f| f.name == "--json" && f.value.is_empty())
        {
            self.command.fields.remove(i);
            if i < self.command.first {
                self.command.first -= 1;
            }
        }
    }

    pub fn fields(&self) -> &[Field] {
        &self.command.fields
    }

    pub fn first(&self) -> &[Field] {
        &self.fields()[..self.command.first]
    }

    pub fn more(&self) -> &[Field] {
        &self.fields()[self.command.first..]
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields().iter().find(|f| f.name == name)
    }

    pub fn value(&self, name: &str) -> &str {
        self.field(name).map_or("", |f| &f.value)
    }

    /// The value of a choice is its id. An empty string turns a flag off.
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if self.value(name) == value {
            return;
        }
        for field in &mut self.command.fields {
            if field.name == name {
                field.value = value.clone();
            } else if matches!(name, "--host" | "--api")
                && field.kind.list().is_some()
                && field.kind != Value::Host
            {
                field.value.clear();
                field.choices.clear();
                field.error = None;
                field.loading = false;
            }
            field.problem = None;
        }
    }

    pub fn flag(&mut self, name: &str, on: bool) {
        self.set(name, if on { "true" } else { "" });
    }

    pub fn at(&self) -> At {
        At {
            host: self.value("--host").into(),
            api: self.value("--api").into(),
        }
    }

    pub fn set_choices(&mut self, kind: Value, choices: Result<Vec<Choice>, String>) {
        for field in self.command.fields.iter_mut().filter(|f| f.kind == kind) {
            field.loading = false;
            field.error = choices.as_ref().err().cloned();
            field.choices = choices.clone().unwrap_or_default();
        }
    }

    pub fn check(&mut self) -> bool {
        for field in &mut self.command.fields {
            field.problem = field.check(&self.command.path);
        }
        if self.command.path.starts_with("ssh-key ") {
            for (flag, option) in [
                ("--passphrase", "--passphrase-stdin"),
                ("--all", "--sandbox"),
            ] {
                if !self.value(flag).is_empty()
                    && !self.value(option).is_empty()
                    && let Some(field) = self.command.fields.iter_mut().find(|f| f.name == flag)
                {
                    field.problem = Some(label::ONE_OF);
                }
            }
        }
        if self.command.path == "ssh-key github"
            && ["--check", "--new", "--remove", "--rename", "--import"]
                .iter()
                .filter(|name| !self.value(name).is_empty())
                .count()
                > 1
            && let Some(first) = self.command.fields.iter_mut().find(|f| f.name == "--new")
        {
            first.problem = Some("ssh.github_help");
        }
        for group in &self.command.one_of {
            let selected = group
                .iter()
                .filter(|name| !self.value(name).is_empty())
                .count();
            if (selected == 0 || selected > 1 && self.command.path != "vm update")
                && let Some(field) = self
                    .command
                    .fields
                    .iter_mut()
                    .find(|f| group.contains(&f.name))
            {
                field.problem = Some(label::ONE_OF);
            }
        }
        self.command.error.is_none()
            && self
                .fields()
                .iter()
                .all(|f| f.problem.is_none() && !f.loading)
    }

    fn may_stop(&self) -> bool {
        match self.command.path.as_str() {
            "vm update" => !self.value("--restart").is_empty(),
            "service resorce" | "service resource" => !self.value("--apply").is_empty(),
            _ => true,
        }
    }

    fn save_files(&self) -> bool {
        self.command.save_files
            && self.may_stop()
            && self.at() == At::default()
            && (!self.command.path.starts_with("vm ")
                || self
                    .fields()
                    .iter()
                    .any(|field| field.takes(Value::Vm) && !field.value.is_empty()))
    }

    pub fn question(&self, words: Words) -> String {
        let key = match self.command.path.as_str() {
            "vm delete" => "sandbox.delete_title",
            "volume delete" => "guest.delete_volume",
            "image delete" => "guest.delete_image",
            "network delete" => "guest.delete_network",
            "schedule delete" => "command.delete_schedule",
            _ => return words.of(label::RUN_QUESTION).into(),
        };
        let Some(choice) = self
            .fields()
            .iter()
            .filter(|field| !field.name.starts_with('-') && !field.value.is_empty())
            .find_map(|field| {
                field
                    .choices
                    .iter()
                    .find(|c| c.value == field.value && !c.name.is_empty())
            })
        else {
            return self.command.name(words).into();
        };
        words.fill(key, &[("name", &choice.name)])
    }

    pub fn run_label(&self, words: Words, again: bool) -> &str {
        if again && self.command.kind == Kind::Read {
            words.of(label::RUN_AGAIN)
        } else if self.needs_terminal() {
            words.of(label::RUN_IN_TERMINAL)
        } else {
            self.command.name(words)
        }
    }

    pub fn warning(&self, words: Words) -> Option<String> {
        // The stop check combines the affected sandboxes and any active writers in one prompt.
        if crate::service::is_resource(&self.command.path) {
            return None;
        }
        if self.command.path == "ssh-key github" && !self.value("--import").is_empty() {
            return Some(format!(
                "{}\n{}",
                words.fill("ssh.copy_title", &[("name", self.value("<SANDBOX>"))]),
                words.t("ssh.copy_warning")
            ));
        }
        if self.command.path == "ssh-key github" && !self.value("--remove").is_empty() {
            return Some(words.fill("ssh.confirm", &[("name", self.value("<SANDBOX>"))]));
        }
        let mut warnings = Vec::new();
        if let Some(text) = self.command.warning {
            warnings.push(words.of(text));
        } else if self.command.kind == Kind::Danger {
            warnings.push(self.command.about(words));
        }
        if let Some(text) = self.command.extra_warning
            && self.may_stop()
            && !self.save_files()
        {
            warnings.push(words.of(text));
        }
        for field in self.fields() {
            if field.kind == Value::DangerFlag && !field.value.is_empty() {
                let help = field.help(words);
                warnings.push(if help.is_empty() {
                    field.label(words)
                } else {
                    help
                });
            }
        }
        (!warnings.is_empty()).then(|| warnings.join("\n"))
    }

    pub fn needs_terminal(&self) -> bool {
        self.line().needs_terminal()
    }

    /// Also the preview while there are still empty fields.
    pub fn line(&self) -> Line {
        let mut args: Vec<_> = self
            .command
            .path
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut positional = Vec::new();
        let mut words = Vec::new();
        for field in self.fields().iter().filter(|f| !f.value.is_empty()) {
            if field.kind.flag() {
                args.push(field.name.clone());
            } else if field.kind == Value::Words {
                words = split(&field.value).unwrap_or_default();
            } else {
                let mut send = |value: &str| {
                    if field.argument() {
                        positional.push(value.to_owned());
                    } else {
                        option(&mut args, &field.name, value);
                    }
                };
                if field.kind == Value::List {
                    for line in field.value.lines().filter(|line| !line.is_empty()) {
                        send(line);
                    }
                } else {
                    send(&field.value);
                }
            }
        }
        if self.command.yes {
            args.push("--yes".into());
        }
        let terminal = match self.command.path.as_str() {
            // These JSON responses carry the sandbox's environment, including secrets.
            "vm list" | "vm show" | "vm update" | "vm create" | "vm run" | "vm start"
            | "vm stop" | "vm pause" | "vm resume" => args.iter().any(|a| a == "--json"),
            "ssh-key new" | "ssh-key github" => {
                args.iter()
                    .any(|a| matches!(a.as_str(), "--passphrase" | "--passphrase-stdin"))
                    || (self.value("--yes").is_empty()
                        && (!self.value("--import").is_empty() || !self.value("--new").is_empty()))
            }
            "ssh-key add" => self.value("<FILE>") == "-",
            "service settings" => !args
                .iter()
                .any(|a| a == "--json" || a == "--set" || a.starts_with("--set=")),
            "update" if self.command.linux => args.iter().any(|a| a == "--apply"),
            _ => self.command.kind == Kind::Terminal,
        };
        let dash = positional.iter().any(|arg| arg.starts_with('-'));
        if dash {
            args.push("--".into());
        }
        args.extend(positional);
        if !dash && !words.is_empty() {
            args.push("--".into());
        }
        args.extend(words);
        let mut targets = self
            .fields()
            .iter()
            .filter(|f| f.takes(Value::Vm) && !f.value.is_empty());
        let vm = targets
            .next()
            .filter(|_| targets.next().is_none())
            .map(|f| f.value.clone());
        Line {
            vm,
            path: self.command.path.clone(),
            kind: self.command.kind,
            args,
            at: self.at(),
            save_files: self.save_files(),
            terminal,
            sudo: self.command.path == "update" && terminal,
        }
    }
}

impl Field {
    pub(crate) fn size_rule(&self, path: &str) -> Option<crate::sizes::Rule> {
        let mut rule = crate::sizes::command(path, &self.name)?;
        rule.optional = !self.required;
        Some(rule)
    }

    pub fn shown(&self) -> String {
        self.choices
            .iter()
            .find(|c| c.value == self.value)
            .map_or_else(|| self.value.clone(), Choice::shown)
    }

    fn check(&self, path: &str) -> Option<Text> {
        let value = &self.value;
        if value.contains('\0') {
            return Some(label::NO_NUL);
        }
        if value.is_empty() || (self.kind == Value::List && value.lines().all(str::is_empty)) {
            return self.required.then_some(label::ENTER_VALUE);
        }
        if self.kind != Value::List && value.contains(['\n', '\r']) {
            return Some(label::ONE_LINE);
        }
        let new_vm = matches!(path, "vm create" | "vm run" | "vm update") && self.name == "--name";
        if value.starts_with('-') && (new_vm || self.takes(Value::Vm) || self.local_vm.is_some()) {
            return Some(label::VM_DASH);
        }
        if let Some(rule) = self.size_rule(path)
            && !value.parse::<u32>().is_ok_and(|n| rule.accepts(n))
        {
            return Some(label::ENTER_NUMBER);
        }
        if self.kind == Value::Number && !value.parse::<f64>().is_ok_and(f64::is_finite) {
            return Some(label::ENTER_NUMBER);
        }
        if self.kind == Value::Words && split(value).is_none() {
            return Some(label::CLOSE_QUOTE);
        }
        if self.kind != Value::VmOrText
            && self.error.is_none()
            && (!self.choices.is_empty() || self.kind.list().is_some())
            && !self.choices.iter().any(|c| c.value == *value)
        {
            return Some(label::FROM_LIST);
        }
        None
    }
}

fn option(args: &mut Vec<String>, name: &str, value: &str) {
    if value.starts_with('-') {
        args.push(format!("{name}={value}"));
    } else {
        args.extend([name.to_owned(), value.to_owned()]);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub(crate) vm: Option<String>,
    pub(crate) save_files: bool,
    pub path: String,
    pub kind: Kind,
    pub args: Vec<String>,
    pub at: At,
    pub(crate) terminal: bool,
    pub(crate) sudo: bool,
}

impl Line {
    pub(crate) fn restarts_vm(&self) -> bool {
        self.path == "vm restart"
            || self.path == "vm update" && self.args.iter().any(|a| a == "--restart")
    }

    pub(crate) fn stops_here(&self) -> bool {
        self.at == At::default()
            && (self.restarts_vm()
                || matches!(
                    self.path.as_str(),
                    "vm stop"
                        | "service stop"
                        | "service restart"
                        | "service repair"
                        | "service reinstall"
                        | "service uninstall"
                )
                || matches!(self.path.as_str(), "service resorce" | "service resource")
                    && self.args.iter().any(|a| a == "--apply"))
    }

    pub(crate) fn applies_update(&self) -> bool {
        self.path == "update"
            && self.args.iter().any(|a| a == "--apply")
            && (cfg!(target_os = "linux")
                || !self
                    .args
                    .iter()
                    .any(|a| matches!(a.as_str(), "--dry-run" | "--check")))
    }

    pub(crate) fn app_update(&self) -> bool {
        cfg!(any(target_os = "macos", windows))
            && self.applies_update()
            && self.args.iter().any(|a| a == "--app")
    }

    pub fn needs_terminal(&self) -> bool {
        self.terminal
    }

    pub(crate) fn outside_update(&self) -> bool {
        cfg!(target_os = "linux") && self.needs_terminal() && self.applies_update()
    }

    pub fn shown(&self) -> String {
        self.shown_for(cfg!(windows))
    }

    pub fn shown_for(&self, powershell: bool) -> String {
        let mut text = if self.sudo {
            "sudo firecrab"
        } else {
            "firecrab"
        }
        .to_owned();
        // Windows PowerShell drops empty arguments and consumes embedded double quotes.
        let literal = powershell && self.args.iter().any(|a| a.is_empty() || a.contains('"'));
        if literal {
            text.push_str(" --%");
        }
        for arg in &self.args {
            text.push(' ');
            if literal {
                windows_argument(&mut text, arg);
            } else if !arg.is_empty()
                && (powershell || !arg.starts_with('='))
                && arg.chars().all(|c| {
                    c.is_alphanumeric()
                        || "-_./:+=".contains(c)
                        || (!powershell && "@%,".contains(c))
                })
            {
                text.push_str(arg);
            } else {
                text.push('\'');
                if powershell {
                    for c in arg.chars() {
                        if "'‘’‚‛".contains(c) {
                            text.push(c);
                        }
                        text.push(c);
                    }
                } else {
                    text.push_str(&arg.replace('\'', "'\\''"));
                }
                text.push('\'');
            }
        }
        text
    }
}

pub(crate) fn windows_argument(text: &mut String, arg: &str) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        text.push_str(arg);
        return;
    }
    text.push('"');
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '"' {
            text.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        text.push(c);
        slashes = if c == '\\' { slashes + 1 } else { 0 };
    }
    text.extend(std::iter::repeat_n('\\', slashes));
    text.push('"');
}

/// Only quoting and escaping. The result goes straight to the command.
fn split(text: &str) -> Option<Vec<String>> {
    let mut chars = text.chars();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    while let Some(c) = chars.next() {
        if quote.is_none() && c.is_whitespace() {
            if started {
                words.push(std::mem::take(&mut word));
            }
            started = false;
            continue;
        }
        started = true;
        match c {
            _ if Some(c) == quote => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(c),
            '\\' if quote != Some('\'') => {
                let next = chars.next()?;
                if quote == Some('"') && !matches!(next, '$' | '"' | '\\' | '\x60') {
                    word.push('\\');
                }
                word.push(next);
            }
            _ => word.push(c),
        }
    }
    if started {
        words.push(word);
    }
    quote.is_none().then_some(words)
}
