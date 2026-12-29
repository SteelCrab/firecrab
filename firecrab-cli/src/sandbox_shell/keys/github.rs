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
    /// Create a key inside the sandbox.
    #[arg(long, group = "operation")]
    new: bool,
    /// Copy a private key into this sandbox.
    #[arg(long, group = "operation", value_name = "FILE")]
    pub import: Option<String>,
    /// Change the display name of the GitHub key.
    #[arg(long, group = "operation", value_name = "NAME")]
    rename: Option<String>,
    /// Test the key with GitHub.
    #[arg(long, group = "operation")]
    check: bool,
    /// Delete the sandbox key. It stays on GitHub.
    #[arg(long, group = "operation")]
    remove: bool,
    /// Display name for a new or imported key.
    #[arg(long)]
    name: Option<String>,
    #[command(flatten)]
    options: secret::Generation,
    /// Confirm copying or replacing the key without a prompt.
    #[arg(long)]
    yes: bool,
    #[arg(long, hide = true, requires = "import")]
    inspect: bool,
    #[arg(long, hide = true)]
    keep_existing: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Key {
    public: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    imported: bool,
    result: Option<String>,
    name: Option<String>,
    checked: Option<i64>,
}

impl Key {
    pub fn status(&self) -> String {
        if self.encrypted {
            return "Cannot check a key with a passphrase.".into();
        }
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

pub(super) struct Private {
    bytes: secret::Secret,
    public: String,
    pub encrypted: bool,
}

// OpenSSH keeps one public key in the header of an encrypted private file.
// Read it from that same file, never from an unrelated .pub beside it.
fn encrypted_public(bytes: &[u8]) -> Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use zeroize::Zeroizing;
    let bad = import::INVALID;
    let text = std::str::from_utf8(bytes)
        .map_err(|_| bad)?
        .trim()
        .strip_prefix("-----BEGIN OPENSSH PRIVATE KEY-----")
        .and_then(|s| s.strip_suffix("-----END OPENSSH PRIVATE KEY-----"))
        .ok_or(bad)?;
    let body = Zeroizing::new(text.split_whitespace().collect::<String>());
    let data = Zeroizing::new(STANDARD.decode(body.as_bytes()).map_err(|_| bad)?);
    let mut rest = data.strip_prefix(b"openssh-key-v1\0").ok_or(bad)?;
    fn field<'a>(buf: &mut &'a [u8]) -> Option<&'a [u8]> {
        let len = u32::from_be_bytes(buf.split_off(..4)?.try_into().ok()?) as usize;
        buf.split_off(..len)
    }
    if field(&mut rest).ok_or(bad)? == b"none" || field(&mut rest) != Some(b"bcrypt") {
        return Err(bad);
    }
    field(&mut rest).ok_or(bad)?;
    if rest.split_off(..4) != Some(&[0, 0, 0, 1]) {
        return Err(bad);
    }
    let key = field(&mut rest).ok_or(bad)?;
    if field(&mut rest).is_none_or(|v| v.is_empty()) {
        return Err(bad);
    }
    let mut head = key;
    let alg = std::str::from_utf8(field(&mut head).ok_or(bad)?).map_err(|_| bad)?;
    Ok(format!("{alg} {}", STANDARD.encode(key)))
}

pub(super) fn private(path: &Path) -> Result<Private> {
    use std::io::Read;
    import::check_private(path)?;
    if path.is_symlink() {
        return Err(import::INVALID);
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(65537));
    std::fs::File::open(path)?
        .take(65537)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 65536 || !bytes.starts_with(b"-----BEGIN ") {
        return Err(import::INVALID);
    }
    let (public, encrypted) = match import::derive(path) {
        Ok(line) => (line, false),
        Err(local::TOOL) => return Err(local::TOOL),
        Err(_) => (encrypted_public(&bytes)?, true),
    };
    let (kind, _, _) = local::inspect(&public).map_err(|_| import::INVALID)?;
    if kind.ends_with("-SK") {
        return Err(Error(
            "hardware",
            "A hardware key needs its physical token and cannot be copied into a sandbox.",
        ));
    }
    let public = public
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Private {
        bytes,
        public,
        encrypted,
    })
}

fn confirm(message: &str, yes: bool) -> Result<()> {
    use std::io::{self, IsTerminal};
    if yes {
        return Ok(());
    }
    if io::stdin().is_terminal() {
        eprint!("{message} [y/N] ");
        let mut reply = String::new();
        io::stdin().read_line(&mut reply)?;
        if matches!(reply.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            return Ok(());
        }
    }
    Err(Error(
        "confirm",
        "Confirmation required. Use --yes to confirm this action.",
    ))
}

fn save_cache(files: &Files, cache: &BTreeMap<Uuid, Key>) -> Result<()> {
    let path = files.dir.join("github.json");
    if cache.is_empty() {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let _ = std::fs::remove_dir(&files.dir);
    } else {
        local::mkdir(&files.dir)?;
        local::save_json(&path, cache)?;
    }
    Ok(())
}

fn check_status(files: &Files, id: Uuid, code: Option<i32>) -> Result<()> {
    match code {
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
        Some(35) => {
            let _lock = files.lock()?;
            let mut cache = saved(files)?;
            if cache.remove(&id).is_some() {
                save_cache(files, &cache)?;
            }
            return Err(NO_KEY);
        }
        Some(37) => return Err(Error("encrypted", "Cannot check a key with a passphrase.")),
        Some(38) => return Err(import::INVALID),
        Some(255) => return Err(proxy::CONNECT),
        _ => return Err(BAD),
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn a_missing_guest_record_clears_only_that_sandbox_in_the_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let files = Files::new(tmp.path().into());
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    local::mkdir(&files.dir).unwrap();
    let path = files.dir.join("github.json");
    local::save_json(
        &path,
        &BTreeMap::from([(first, Key::default()), (second, Key::default())]),
    )
    .unwrap();
    assert_eq!(check_status(&files, first, Some(35)), Err(NO_KEY));
    assert_eq!(
        saved(&files).unwrap().keys().copied().collect::<Vec<_>>(),
        [second]
    );
    assert_eq!(check_status(&files, second, Some(35)), Err(NO_KEY));
    assert!(!path.exists());
}

pub(super) fn run(files: &Files, args: Options, json: bool) -> Result<()> {
    let importing = args.import.is_some();
    let writing = args.new || importing;
    if (!writing && args.name.is_some())
        || (!args.new
            && (args.options.passphrase
                || args.options.passphrase_stdin
                || args.options.kind != secret::Kind::Ed25519))
    {
        return Err(Error(
            "name",
            "Use --name with --new or --import, and key options only with --new.",
        ));
    }
    let label = args
        .rename
        .or(args.name)
        .as_deref()
        .map(catalog::label)
        .transpose()?;
    let private = args
        .import
        .as_deref()
        .map(|path| private(&files.expand(path)?))
        .transpose()?;
    if args.inspect {
        println!(
            "{}",
            json!({"encrypted":private.as_ref().is_some_and(|k|k.encrypted)})
        );
        return Ok(());
    }
    let context = proxy::context(None)?;
    let vms = proxy::list(&context)?;
    let vm = proxy::find(&vms, &args.sandbox)?;
    let _vm = files.lock_vm(vm.id)?;
    let old = {
        let _lock = files.lock()?;
        saved(files)?.remove(&vm.id)
    };
    if args.check && old.as_ref().is_some_and(|k| k.encrypted) {
        return Err(Error("encrypted", "Cannot check a key with a passphrase."));
    }
    if let Some(key) = &private {
        let extra = if key.encrypted {
            " You will be asked for its passphrase each time you use it."
        } else {
            ""
        };
        confirm(
            &format!(
                "Copy the private key to {}? Programs and agents in this sandbox can use it.{extra}",
                vm.name
            ),
            args.yes,
        )?;
    }
    let replace = writing && old.is_some();
    if replace {
        if args.keep_existing {
            return Err(Error("exists", "A key already exists."));
        }
        confirm(
            &format!("Replace the existing GitHub key in {}?", vm.name),
            args.yes,
        )?;
    }
    let answers = args.options.answers()?;
    let encrypted = private
        .as_ref()
        .map_or(!answers.is_empty(), |k| k.encrypted);
    let (target, _lease) = proxy::target(&context, vm)?;
    refresh(vm.id, &vm.name).map_err(|_| Error("files", "Could not refresh the sandbox name."))?;
    let action = if importing {
        "import"
    } else if args.new {
        "new"
    } else if args.remove {
        "remove"
    } else if args.check {
        "check"
    } else {
        "show"
    };
    let kind = if args.options.kind == secret::Kind::Rsa {
        "rsa"
    } else {
        "ed25519"
    };
    let comment = label
        .clone()
        .unwrap_or_else(|| format!("Firecrab {}", vm.name));
    let expected = old
        .as_ref()
        .and_then(|k| k.public.split_whitespace().nth(1))
        .unwrap_or_default();
    let public = private.as_ref().map_or("", |k| k.public.as_str());
    let script = proxy::account_script(&context)
        + &format!(
            "set -- {action} {} {kind} {} {encrypted} {replace} {} {}\n",
            quote(&vm.name),
            quote(&comment),
            quote(public),
            quote(expected)
        )
        + &include_str!("github.sh")
            .replace("@hosts@", &quote(include_str!("github_hosts")))
            .replace("@check@", &quote(CHECK));
    // Only the fixed script and public metadata are arguments. The private
    // material goes through the operator connection's stdin, without a tty.
    let input = private
        .as_ref()
        .map_or(answers.as_slice(), |k| k.bytes.as_slice());
    let output = target
        .run(
            "root",
            &format!("sh -c {}", quote(&script)),
            Some(input),
            context.install,
            16384,
        )
        .map_err(|_| proxy::CONNECT)?;
    drop(answers);
    drop(private);
    check_status(files, vm.id, output.code)?;
    let mut lines = std::str::from_utf8(&output.stdout)
        .map_err(|_| BAD)?
        .lines()
        .peekable();
    let account = proxy::account_name(lines.next().ok_or(BAD)?)?;
    let line = lines.next().ok_or(BAD)?;
    if args.remove {
        if line != "removed" {
            return Err(BAD);
        }
    } else {
        let (kind, _, _) = local::inspect(line).map_err(|_| BAD)?;
        if kind.ends_with("-SK") {
            return Err(BAD);
        }
    }
    let locked = if args.remove {
        false
    } else {
        match lines.next() {
            Some("locked") => true,
            Some("plain") => false,
            _ => return Err(BAD),
        }
    };
    let imported = lines.next_if_eq(&"imported").is_some();
    let existing = lines.next_if_eq(&"existing").is_some();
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
        key.encrypted = locked;
        key.imported = imported;
        if !existing && (label.is_some() || writing) {
            key.label = label;
        }
        if args.check {
            check(key, lines.next().ok_or(BAD)?)?;
        }
    }
    save_cache(files, &cache)?;
    drop(_lock);
    let key = cache.get(&vm.id);
    if json {
        println!(
            "{}",
            json!({"id":vm.id,"github":key,"removed":args.remove,"already_listed":existing})
        );
    } else if let Some(key) = key {
        if existing {
            eprintln!("This sandbox already has a GitHub key. It was kept.");
        }
        if args.check {
            println!("{}", key.status())
        } else {
            println!("{}", key.public)
        }
    } else if imported {
        println!("Removed the key from this sandbox only.")
    } else {
        println!("{REMOVED}")
    }
    Ok(())
}
