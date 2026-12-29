use super::*;
use zeroize::Zeroize;

// Preview the first candidate. Only the command can check for occupied paths.
pub fn new_key_file(label: &str) -> String {
    let mut name = label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-")
        .replace("${", "-{");
    if name.ends_with('.') {
        name.replace_range(name.trim_end_matches('.').len().., "-");
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    if matches!(stem, "con" | "prn" | "aux" | "nul")
        || matches!(
            stem.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
    {
        if name.contains('.') {
            name.insert(0, '-');
        } else {
            name.push_str("-2");
        }
    }
    if lower.ends_with(".pub")
        || matches!(
            lower.as_str(),
            "config"
                | "config.d"
                | "known_hosts"
                | "known_hosts2"
                | "known_hosts.old"
                | "authorized_keys"
                | "authorized_keys2"
                | "authorized_principals"
                | "environment"
                | "rc"
        )
    {
        name.push_str("-2");
    }
    name
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Import,
    Suggest,
    Paste,
    Create,
    Rename,
    Forget,
    Scope,
    Inspect,
    Connect,
    Generate,
    Label,
}

impl Op {
    pub fn title(self) -> Text {
        match self {
            Self::Suggest | Self::Import | Self::Inspect | Self::Connect => "ssh.import",
            Self::Paste => "ssh.paste_key",
            Self::Create | Self::Generate => "ssh.new",
            Self::Rename | Self::Label => "ssh.rename",
            Self::Forget => "ssh.forget",
            Self::Scope => "ssh.scope",
        }
    }

    pub fn creates(self) -> bool {
        matches!(self, Self::Create | Self::Generate)
    }
    pub fn file(self) -> bool {
        matches!(
            self,
            Self::Suggest | Self::Import | Self::Connect | Self::Inspect
        )
    }
    pub fn remote(self) -> bool {
        matches!(
            self,
            Self::Generate | Self::Connect | Self::Inspect | Self::Label
        )
    }
    pub fn save(self) -> Text {
        match self {
            Self::Create | Self::Generate => "sandbox.create",
            Self::Rename | Self::Label | Self::Scope => "edit.save",
            Self::Connect | Self::Inspect => "guide.next",
            _ => "ai.add",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub mode: Op,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub public: String,
    #[serde(default)]
    pub rsa: bool,
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub sandboxes: Vec<String>,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub replace: bool,
    #[serde(default, skip_serializing)]
    pub passphrase: String,
}

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Change").field(&self.mode).finish()
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        self.passphrase.zeroize();
    }
}

impl Change {
    pub fn new(mode: Op, target: &str) -> Self {
        Self {
            mode,
            target: target.into(),
            name: String::new(),
            file: String::new(),
            public: String::new(),
            rsa: false,
            all: true,
            sandboxes: vec![],
            confirmed: false,
            replace: false,
            passphrase: String::new(),
        }
    }

    pub fn action(self) -> Act {
        Act::Edit(Box::new(self))
    }
    pub fn id(&self) -> &str {
        if self.target.is_empty() {
            "new"
        } else {
            &self.target
        }
    }

    pub(super) fn validate(&self, data: &Data) -> Result<(), Text> {
        if data.version < 2 {
            return Err("web.changed");
        }
        if self.name.chars().any(char::is_control)
            || self.name.trim().chars().count() > 60
            || !matches!(
                self.mode,
                Op::Suggest | Op::Import | Op::Forget | Op::Scope | Op::Inspect
            ) && self.name.trim().is_empty()
        {
            return Err("ssh.name_error");
        }
        if self.passphrase.contains(['\r', '\n', '\0']) || self.passphrase.len() > 1023 {
            return Err("ssh.pass_limit");
        }
        if !self.mode.creates() && !self.passphrase.is_empty() {
            return Err("web.changed");
        }
        if self.file.chars().any(char::is_control)
            || self.mode.file() && (self.file.is_empty() || self.file == "-")
        {
            return Err(if self.mode.remote() {
                "ssh.invalid_private"
            } else {
                "ssh.invalid"
            });
        }
        if self.mode == Op::Paste
            && (self.public.is_empty()
                || self.public.len() > 16_384
                || self.public.contains(['\n', '\r'])
                || self.public.contains("PRIVATE KEY"))
        {
            return Err("ssh.invalid");
        }
        if self.mode == Op::Scope && !self.all && self.sandboxes.is_empty() {
            return Err("ssh.scope_error");
        }
        let key = data.keys.iter().any(|k| k.path == self.target);
        let allowed = match self.mode {
            Op::Rename | Op::Forget => key,
            Op::Scope => {
                key && (self.all
                    || self
                        .sandboxes
                        .iter()
                        .all(|id| data.sandboxes.iter().any(|vm| vm.id == *id)))
            }
            Op::Suggest | Op::Import | Op::Create | Op::Paste => self.target.is_empty(),
            mode => data.sandboxes.iter().any(|vm| {
                vm.id == self.target
                    && vm.running()
                    && match mode {
                        Op::Label => vm.github.is_some(),
                        Op::Inspect => true,
                        Op::Connect | Op::Generate => {
                            self.replace == vm.github.is_some()
                                && (mode != Op::Connect || self.confirmed)
                        }
                        _ => false,
                    }
            }),
        };
        allowed.then_some(()).ok_or("web.changed")
    }

    pub(super) fn args(&self) -> Vec<String> {
        let mut args = vec!["ssh-key".into(), "--json".into()];
        let name = self.name.trim();
        let target = self.target.clone();
        if self.mode.remote() {
            args.extend(["github".into(), target.clone()]);
        }
        match self.mode {
            Op::Suggest => args.extend([
                "add".into(),
                "--suggest".into(),
                "--".into(),
                self.file.clone(),
            ]),
            Op::Import | Op::Paste => {
                args.push("add".into());
                if !name.is_empty() {
                    args.push(format!("--name={name}"));
                }
                args.extend([
                    "--".into(),
                    if self.mode == Op::Paste {
                        "-".into()
                    } else {
                        self.file.clone()
                    },
                ]);
            }
            Op::Create => args.push("new".into()),
            Op::Rename => args.extend(["rename".into(), "--".into(), target, name.into()]),
            Op::Forget => args.extend(["remove".into(), "--".into(), target]),
            Op::Scope => {
                args.extend(["on".into(), "--select".into()]);
                if self.all {
                    args.push("--all".into())
                } else {
                    for id in &self.sandboxes {
                        args.push(format!("--sandbox={id}"))
                    }
                }
                args.extend(["--".into(), target]);
            }
            Op::Inspect | Op::Connect => {
                args.push(format!("--import={}", self.file));
                if self.mode == Op::Inspect {
                    args.push("--inspect".into())
                } else {
                    args.push(format!("--name={name}"))
                }
            }
            Op::Generate => args.extend(["--new".into(), format!("--name={name}")]),
            Op::Label => args.push(format!("--rename={name}")),
        }
        if matches!(self.mode, Op::Connect | Op::Generate) {
            if self.confirmed || self.replace {
                args.push("--yes".into());
            }
            if !self.replace {
                args.push("--keep-existing".into());
            }
        }
        if self.mode.creates() {
            if self.rsa {
                args.push("--type=rsa".into());
            }
            if !self.passphrase.is_empty() {
                args.push("--passphrase-stdin".into());
            }
            if self.mode == Op::Create {
                args.extend(["--".into(), name.into()]);
            }
        }
        args
    }

    pub(super) fn example(&self, data: &mut Data) {
        match self.mode {
            Op::Suggest => {
                data.suggested = self
                    .file
                    .rsplit(['/', '\\'])
                    .next()
                    .map(|name| name.trim_end_matches(".pub").into())
            }
            Op::Import | Op::Paste | Op::Create => {
                let file = if self.mode == Op::Paste {
                    String::new()
                } else if self.mode == Op::Import {
                    self.file
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .trim_end_matches(".pub")
                        .to_string()
                } else {
                    new_key_file(&self.name)
                };
                if self.mode == Op::Import
                    && let Some(existing) = data.keys.iter().find(|k| k.file == file)
                {
                    data.id = Some(existing.id.clone());
                    data.already_listed = true;
                    return;
                }
                let name = if self.name.is_empty() {
                    file.clone()
                } else {
                    self.name.clone()
                };
                let mut number = data.keys.len();
                let mut path = format!("key-{number}");
                while data.keys.iter().any(|key| key.id == path) {
                    number += 1;
                    path = format!("key-{number}");
                }
                data.id = Some(path.clone());
                data.keys.push(Key {
                    id: path.clone(),
                    name,
                    file,
                    path,
                    public: Some(if self.mode == Op::Paste {
                        self.public.clone()
                    } else {
                        "ssh-ed25519 AAAA…".into()
                    }),
                    kind: if self.rsa { "RSA 4096" } else { "ED25519" }.into(),
                    ..Key::default()
                });
            }
            Op::Forget => data.keys.retain(|k| k.path != self.target),
            Op::Rename | Op::Scope => {
                if let Some(key) = data.keys.iter_mut().find(|k| k.path == self.target) {
                    if self.mode == Op::Rename {
                        key.name = self.name.clone()
                    } else {
                        key.sandboxes = (!self.all).then(|| self.sandboxes.clone())
                    }
                }
            }
            Op::Inspect => data.inspected = Some(false),
            _ => {
                if let Some(vm) = data.sandboxes.iter_mut().find(|v| v.id == self.target) {
                    if self.mode != Op::Label {
                        vm.github = Some(Github {
                            public: format!("ssh-ed25519 AAAA… {}", self.name),
                            encrypted: !self.passphrase.is_empty(),
                            imported: self.mode == Op::Connect,
                            ..Github::default()
                        });
                    }
                    if let Some(key) = &mut vm.github {
                        key.label = Some(self.name.clone());
                    }
                }
            }
        }
    }
}
