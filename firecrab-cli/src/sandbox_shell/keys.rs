//! SSH access with the person's own keys.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

mod github;
mod local;
pub(crate) mod proxy;
use local::Files;
#[cfg(test)]
use local::{State, include, read_public};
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
    /// Show the public key for GitHub, or make, check or remove it.
    Github(github::Options),
    /// Allow a key to open every sandbox. Give its name or a path ending in .pub.
    On { key: String },
    /// Turn off a key. Open connections stay open.
    Off { key: String },
    /// Make and enable a new Ed25519 key without a passphrase.
    New {
        #[arg(default_value = "firecrab")]
        name: String,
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

struct View {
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
    let until = Instant::now() + Duration::from_millis(760);
    let off = matches!(action, Action::Off { .. });
    let path = match action {
        Action::List => None,
        Action::On { key } | Action::Off { key } => Some(files.path(&key)?),
        Action::New { name } => Some(files.generate(&name)?),
        Action::Github(_) => return Err(proxy::SERVICE),
    };
    let added = if let Some(path) = path {
        let _lock = files.lock()?;
        let mut state = files.state()?;
        files.switch(&mut state, &path, !off)?
    } else {
        false
    };

    // A slow or unavailable local service cannot veto a change to our own files.
    let inventory = service(until).and_then(|context| {
        let vms = proxy::list(&context)?;
        Ok((context, vms))
    });
    let state = {
        let _lock = files.lock()?;
        let mut state = files.state()?;
        if let Ok((_, vms)) = &inventory {
            files.inventory(&mut state, vms)?;
        } else {
            files.repair(&state)?;
        }
        state
    };
    let pending = if off {
        proxy::revoke(files, &state, inventory.as_ref().ok(), until)
    } else {
        Vec::new()
    };
    let (state, cache) = {
        let _lock = files.lock()?;
        (files.state()?, github::saved(files)?)
    };
    Ok(View {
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
    if let Action::Github(options) = args.action {
        return github::run(&files, options, args.json);
    }
    let off = matches!(args.action, Action::Off { .. });
    let View {
        added,
        pending,
        keys,
        sandboxes,
        cache,
    } = apply(&files, args.action, |until| proxy::context(Some(until)))?;
    if args.json {
        let sandboxes = sandboxes.iter().map(|vm| {
            json!({"id":vm.id, "name":vm.name, "state":crate::vm::state_name(vm.state), "github":cache.get(&vm.id)})
        }).collect::<Vec<_>>();
        println!(
            "{}",
            json!({"keys":keys,"added":added,"sandboxes":sandboxes,"pending":pending})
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
            println!("{}\t{status}\t{} {}", key.name, key.kind, key.comment);
        }
        for vm in sandboxes {
            let status = cache
                .get(&vm.id)
                .map(|k| k.status())
                .unwrap_or_else(|| "No GitHub key.".into());
            println!("{}\t{}\t{status}", vm.name, crate::vm::state_name(vm.state));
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
    match run_action(args, api, host) {
        Ok(()) => 0,
        Err(Error(code, message)) => {
            if json {
                println!("{}", json!({"error":code,"message":message}));
            } else {
                eprintln!("{message}");
            }
            1
        }
    }
}
