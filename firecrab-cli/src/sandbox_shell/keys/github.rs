use super::*;
use crate::micromanager::guest_ssh::quote;
use uuid::Uuid;

pub(super) const CHECK: &str = include_str!("check.sh");
const BAD: Error = Error(
    "github",
    "Could not prepare the GitHub key. Check the sandbox's SSH settings.",
);
const NO_KEY: Error = Error("no_key", "This sandbox has no Firecrab GitHub key.");
const REMOVED: &str = "Removed the key from this sandbox. Delete it from GitHub too at https://github.com/settings/keys.";

#[derive(clap::Args)]
pub(super) struct Options {
    /// Name or id of the sandbox.
    sandbox: String,
    /// Make a new key inside the sandbox.
    #[arg(long, conflicts_with_all = ["remove", "check"])]
    new: bool,
    /// Test the key with GitHub.
    #[arg(long, conflicts_with = "remove")]
    check: bool,
    /// Delete the key in the sandbox. It stays on GitHub until you delete it there.
    #[arg(long)]
    remove: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Key {
    public: String,
    result: Option<String>,
    name: Option<String>,
    checked: Option<i64>,
}

impl Key {
    pub fn status(&self) -> String {
        match self.result.as_deref() {
            Some("denied") => "GitHub does not have this key yet.".to_string(),
            Some("connected") => format!(
                "Connected to GitHub as {}.",
                self.name.as_deref().unwrap_or_default()
            ),
            Some("hostkey") => {
                "Could not verify GitHub's host key. Update Firecrab before trying again.".into()
            }
            Some("auth") => "GitHub stopped authentication after too many attempts.".into(),
            Some("network") => {
                "Could not reach GitHub. Check the sandbox's network connection.".into()
            }
            _ => "GitHub key ready.".into(),
        }
    }
}

pub(super) fn saved(files: &Files) -> Result<BTreeMap<Uuid, Key>> {
    local::read_json(&files.dir.join("github.json"))
}

fn check(key: &mut Key, result: &str) -> Result<()> {
    let (result, name) = match result {
        "denied" | "network" | "hostkey" | "auth" => (result, None),
        _ => {
            let name = result
                .strip_prefix("connected ")
                .filter(|s| {
                    s.len() <= 256
                        && !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
                })
                .ok_or(BAD)?;
            ("connected", Some(name.to_owned()))
        }
    };
    key.name = name;
    key.result = Some(result.to_owned());
    key.checked = Some(chrono::Utc::now().timestamp());
    Ok(())
}

pub(super) fn run(files: &Files, args: Options, json: bool) -> Result<()> {
    let context = proxy::context(None)?;
    let vms = proxy::list(&context)?;
    let vm = proxy::find(&vms, &args.sandbox)?;
    let _vm = files.lock_vm(vm.id)?;
    let (target, _lease) = proxy::target(&context, vm)?;
    refresh(vm.id, &vm.name).map_err(|_| Error("files", "Could not refresh the sandbox name."))?;
    let action = if args.new {
        "new"
    } else if args.remove {
        "remove"
    } else if args.check {
        "check"
    } else {
        "show"
    };
    let script = proxy::account_script(&context)
        + &format!("set -- {action} {}\n", quote(&vm.name))
        + &include_str!("github.sh")
            .replace("@hosts@", &quote(include_str!("github_hosts")))
            .replace("@check@", &quote(CHECK));
    let output = target
        .run(
            "root",
            "sh -s",
            Some(script.as_bytes()),
            context.install,
            1024,
        )
        .map_err(|_| proxy::CONNECT)?;
    match output.code {
        Some(0) => {}
        Some(32) => return Err(proxy::ACCOUNT),
        Some(33) => {
            return Err(Error(
                "package",
                "Install openssh-client in the sandbox and try again.",
            ));
        }
        Some(34) => {
            return Err(Error(
                "exists",
                "A key or SSH setting already uses this name. Existing files were kept.",
            ));
        }
        Some(35) => return Err(NO_KEY),
        Some(255) => return Err(proxy::CONNECT),
        _ => return Err(BAD),
    }
    let mut lines = std::str::from_utf8(&output.stdout)
        .map_err(|_| BAD)?
        .lines();
    let account = proxy::account_name(lines.next().ok_or(BAD)?)?;
    let line = lines.next().ok_or(BAD)?;
    if args.remove {
        if line != "removed" {
            return Err(BAD);
        }
    } else {
        let (kind, comment, _) = local::inspect(line).map_err(|_| BAD)?;
        if kind != "ED25519" || comment != format!("Firecrab {}", vm.name) {
            return Err(BAD);
        }
    }
    let _lock = files.lock()?;
    let mut state = files.state()?;
    if !state.keys.is_empty() {
        state.record(vm, account, context.account());
        files.save(&state)?;
    }
    let mut cache = saved(files)?;
    if args.remove {
        cache.remove(&vm.id);
    } else {
        let key = cache.entry(vm.id).or_default();
        if key.public.split_whitespace().nth(1) != line.split_whitespace().nth(1) {
            *key = Key::default();
        }
        key.public = line.to_owned();
        if args.check {
            check(key, lines.next().ok_or(BAD)?)?;
        }
    }
    let path = files.dir.join("github.json");
    if cache.is_empty() {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let _ = std::fs::remove_dir(&files.dir);
    } else {
        local::mkdir(&files.dir)?;
        local::save_json(&path, &cache)?;
    }
    drop(_lock);
    let key = cache.get(&vm.id);
    if json {
        println!("{}", json!({"id":vm.id,"github":key,"removed":args.remove}));
    } else if let Some(key) = key {
        if args.check {
            println!("{}", key.status())
        } else {
            println!("{}", key.public)
        }
    } else {
        println!("{REMOVED}")
    }
    Ok(())
}
