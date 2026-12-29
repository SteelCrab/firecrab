//! SSH access with the person's own keys.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

mod catalog;
mod github;
mod import;
mod local;
pub(crate) mod proxy;
pub(crate) mod secret;
#[cfg(test)]
use local::include;
use local::{Files, State, read_public};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Error(&'static str, &'static str);
type Result<T> = std::result::Result<T, Error>;

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Print the result as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Show this computer's public keys and the sandboxes' GitHub keys.
    List,
    /// Show, create, import, rename, check or remove a GitHub key.
    Github(github::Options),
    /// Enable a key for its saved sandboxes, all sandboxes or the ones you name.
    On {
        /// Key name, file name, path or id.
        key: String,
        /// Include all current and future sandboxes.
        #[arg(long, conflicts_with = "sandbox")]
        all: bool,
        /// Select a sandbox by name or id. Repeat to select more.
        #[arg(long, value_name = "NAME")]
        sandbox: Vec<String>,
        /// Save the selection without changing the switch.
        #[arg(long, hide = true)]
        select: bool,
    },
    /// Turn off a key everywhere or in the named sandboxes. Open connections stay open.
    Off {
        /// Key name, file name, path or id.
        key: String,
        /// Select a sandbox by name or id. Repeat to select more.
        #[arg(long, value_name = "NAME")]
        sandbox: Vec<String>,
    },
    /// Give a key a display name without moving its files.
    Rename {
        /// Key name, file name, path or id.
        key: String,
        /// New display name.
        name: String,
    },
    /// Disable and remove a key from the list. Your files stay in place.
    Remove {
        /// Key name, file name, path or id.
        key: String,
    },
    /// Import a private or public key. Use - to read a public key from stdin.
    Add {
        /// Private key, .pub file or - for standard input.
        file: String,
        /// Display name. Defaults to the key comment or file name.
        #[arg(long)]
        name: Option<String>,
        /// Preview the proposed name without importing.
        #[arg(long, hide = true)]
        suggest: bool,
    },
    /// Create a key in ~/.ssh. It stays off until you enable it.
    New {
        /// Display name and comment for the new key.
        name: Option<String>,
        #[command(flatten)]
        options: secret::Generation,
    },
}

fn wanted() -> String {
    #[cfg(target_os = "macos")]
    let user = crate::micromanager::local::user_name();
    #[cfg(not(target_os = "macos"))]
    let user = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).ok();
    super::choose::wanted_account(user.as_deref()).to_owned()
}

fn files() -> Result<Files> {
    std::env::home_dir()
        .filter(|p| p.is_absolute())
        .map(Files::new)
        .ok_or(Error("files", "Could not find your home folder."))
}

/// Keep the name-based OpenSSH block current after a successful sandbox rename.
pub(crate) fn refresh(id: uuid::Uuid, new_name: &str) -> std::result::Result<(), String> {
    files()
        .and_then(|files| files.refresh(id, new_name))
        .map_err(|e| e.1.to_owned())
}

impl Action {
    fn key(&self) -> Option<&str> {
        match self {
            Self::On { key, .. }
            | Self::Off { key, .. }
            | Self::Rename { key, .. }
            | Self::Remove { key } => Some(key),
            _ => None,
        }
    }
}

struct View {
    id: Option<uuid::Uuid>,
    already_listed: bool,
    keys: Vec<local::Key>,
    added: bool,
    pending: Vec<String>,
    sandboxes: Vec<firecrab_api_types::ShellAccessVm>,
    cache: BTreeMap<uuid::Uuid, github::Key>,
}

fn apply(
    files: &Files,
    action: Action,
    service: impl FnOnce(std::time::Instant) -> Result<super::Context>,
) -> Result<View> {
    use std::time::{Duration, Instant};
    let mut service = Some(|| {
        service(Instant::now() + Duration::from_millis(760)).and_then(|context| {
            let vms = proxy::list(&context)?;
            Ok((context, vms))
        })
    });
    let mut inventory = None;
    let mut ids = vec![];
    if let Action::On { sandbox, .. } | Action::Off { sandbox, .. } = &action
        && !sandbox.is_empty()
    {
        let (context, vms) = service.take().ok_or(proxy::SERVICE)?()?;
        for name in sandbox {
            let id = proxy::find(&vms, name)?.id;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        inventory = Some((context, vms));
    }
    let mut added = false;
    let mut already_listed = false;
    let mut id = None;
    let pasted = if matches!(&action,Action::Add{file,..} if file=="-") {
        Some(import::pasted()?)
    } else {
        None
    };
    let answers = if let Action::New { options, .. } = &action {
        options.answers()?
    } else {
        secret::Secret::default()
    };
    let mut lost = Vec::new();
    if !matches!(action, Action::List) {
        use catalog::Edit;
        let _lock = files.lock()?;
        let mut state = files.state()?;
        let before = state.clone();
        let vms = inventory.as_ref().map_or(&[][..], |(_, v)| v.as_slice());
        let key = action.key().unwrap_or_default();
        match &action {
            Action::Add { file, name, .. } => {
                let (key, existing) =
                    files.import(&mut state, file, name.as_deref(), pasted.as_deref())?;
                id = Some(key);
                already_listed = existing;
            }
            Action::New { name, options } => {
                let label = match name {
                    Some(name) => {
                        let label = catalog::label(name)?;
                        files.unique(&state, Path::new(""), &label)?;
                        label
                    }
                    None => files.default_label(&state)?,
                };
                let path = files.create(&state, &label, options.kind, &answers)?;
                let mut next = state.clone();
                let mut entry = catalog::Entry::from_file(path.clone(), read_public(&path)?);
                id = Some(entry.id);
                entry.name = Some(label);
                next.keys.push(entry);
                files.commit(&mut state, next)?;
            }
            _ => {
                let edit = match &action {
                    Action::On {
                        select: true, all, ..
                    } => Edit::Select((!*all).then_some(ids)),
                    Action::On { all: true, .. } => Edit::All,
                    Action::On { .. } => Edit::On((!ids.is_empty()).then_some(ids)),
                    Action::Off { .. } => Edit::Off(ids),
                    Action::Remove { .. } => Edit::Remove,
                    Action::Rename { name, .. } => Edit::Rename(name),
                    _ => return Err(proxy::SERVICE),
                };
                added = files.change(&mut state, key, edit, vms)?;
            }
        }
        drop(answers);
        for id in &before.granted {
            if before.keys.iter().any(|k| {
                k.opens(*id)
                    && !state
                        .keys
                        .iter()
                        .any(|n| n.opens(*id) && n.public == k.public)
            }) {
                lost.push(*id);
            }
        }
    }

    // A slow service cannot veto a change to our own files.
    let mut inventory = inventory.or_else(|| service.and_then(|call| call().ok()));
    let mut state = {
        let _lock = files.lock()?;
        let mut state = files.state()?;
        if let Some((_, vms)) = &inventory {
            files.inventory(&mut state, vms)?;
        } else {
            files.repair(&state)?;
        }
        state
    };
    state.granted.retain(|id| lost.contains(id));
    // A scoped edit looks up the VM before checking the files. That earlier
    // inventory deadline can expire while OpenSSH validates a long key list.
    let until = Instant::now() + Duration::from_secs(5);
    if let Some((context, _)) = &mut inventory {
        context.api.client.limit_reads(until);
    }
    let pending = proxy::revoke(files, &state, inventory.as_ref(), until);
    let (state, cache) = {
        let _lock = files.lock()?;
        (files.state()?, github::saved(files)?)
    };
    Ok(View {
        id,
        already_listed,
        added,
        pending,
        keys: files.list(&state)?,
        cache,
        sandboxes: inventory.map(|(_, vms)| vms).unwrap_or_default(),
    })
}

fn run_action(args: Args, api: Option<&str>, host: Option<&str>) -> Result<()> {
    if api.is_some() || host.is_some() {
        super::check_api(api, None, host, &proxy::base()?)
            .map_err(|_| Error("remote", "SSH keys work only with this computer's service."))?;
    }
    let files = files()?;
    if let Action::Add {
        file,
        suggest: true,
        ..
    } = &args.action
    {
        let name = files.suggest(file)?;
        if args.json {
            println!("{}", json!({"suggested":name}));
        } else {
            println!("{name}");
        }
        return Ok(());
    }
    if let Action::Github(options) = args.action {
        return github::run(&files, options, args.json);
    }
    let off = matches!(args.action, Action::Off { .. } | Action::Remove { .. });
    let removed = matches!(args.action, Action::Remove { .. });
    let View {
        id,
        already_listed,
        added,
        pending,
        keys,
        sandboxes,
        cache,
    } = apply(&files, args.action, |until| proxy::context(Some(until)))?;
    let enable = id
        .filter(|_| !already_listed)
        .map(|id| format!("firecrab ssh-key on {id}"));
    if args.json {
        let sandboxes = sandboxes.iter().map(|vm| {
            json!({"id":vm.id, "name":vm.name, "state":crate::vm::state_name(vm.state), "github":cache.get(&vm.id)})
        }).collect::<Vec<_>>();
        println!(
            "{}",
            json!({"version":2,"id":id,"already_listed":already_listed,"enable":enable,"keys":keys,"added":added,"sandboxes":sandboxes,"pending":pending})
        );
    } else {
        if keys.is_empty() {
            println!("There are no SSH keys on this computer.")
        }
        for key in keys {
            let status = match key.problem {
                Some("changed") => "off (file changed or missing)",
                Some(_) => "This file is not a public key.",
                None if key.on => "on",
                None => "off",
            };
            let scope = key
                .sandboxes
                .as_ref()
                .map(|ids| {
                    ids.iter()
                        .map(|id| {
                            sandboxes
                                .iter()
                                .find(|v| v.id == *id)
                                .map_or_else(|| id.to_string(), |v| v.name.clone())
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "all".into());
            println!(
                "{}\t{status}\t{scope}\t{} {}",
                key.name,
                key.kind,
                catalog::clean(&key.comment)
            );
        }
        for vm in sandboxes {
            let status = cache
                .get(&vm.id)
                .map(|k| {
                    format!(
                        "{} · {}",
                        k.label.as_deref().unwrap_or("GitHub key"),
                        k.status()
                    )
                })
                .unwrap_or_else(|| "No GitHub key.".into());
            println!("{}\t{}\t{status}", vm.name, crate::vm::state_name(vm.state));
        }
        if already_listed {
            println!("This key is already in the list.")
        }
        if let Some(enable) = enable {
            println!("Turn it on with {enable}")
        }
        if removed {
            println!("Removed the key from the list. Your files are unchanged.")
        }
        if added {
            println!("Added an Include line to ~/.ssh/config.")
        }
        if !pending.is_empty() {
            println!(
                "The key is off on this computer. These sandboxes will drop it at their next start: {}.",
                pending.join(", ")
            );
        }
        if off {
            println!("Open connections stay open.")
        }
    }
    Ok(())
}

pub(crate) fn run(args: Args, api: Option<&str>, host: Option<&str>) -> i32 {
    if args.json {
        crate::micromanager::report_to_stderr();
    }
    let json = args.json;
    let choice = args.action.key().map(str::to_owned);
    let input = match &args.action {
        Action::Add { file, .. } => Some(file.strip_suffix(".pub").unwrap_or(file).to_owned()),
        Action::Github(options) => options.import.clone(),
        _ => None,
    };
    match run_action(args, api, host) {
        Ok(()) => 0,
        Err(Error(code, message)) => {
            let mut message = message.to_string();
            if code == "permissions"
                && let Some(file) = input
            {
                message.push_str(&format!(" {}", catalog::clean(&file)));
            }
            if code == "ambiguous"
                && let Some(key) = choice
                && let Ok(files) = files()
                && let Ok(list) = files.state().and_then(|s| files.matching(&s, &key))
                && list.len() > 1
            {
                for k in list {
                    message.push_str(&format!(" {} ({})", k.name, k.id));
                }
            }
            if json {
                println!("{}", json!({"error":code,"message":message}));
            } else {
                eprintln!("{message}");
            }
            1
        }
    }
}
