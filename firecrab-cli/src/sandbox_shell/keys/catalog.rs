//! A missing scope means all sandboxes. An empty scope never does.
use super::*;
use firecrab_api_types::ShellAccessVm;
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(super) const NAME: Error = Error(
    "name",
    "Use a single line of 1 to 60 characters for the key name.",
);
pub(super) const DUPLICATE: Error = Error(
    "duplicate",
    "Another key has this name. Choose a different name.",
);
const UNKNOWN: Error = Error(
    "unknown_key",
    "Choose a listed key by name, file, path or id.",
);
const AMBIGUOUS: Error = Error("ambiguous", "Several keys match. Use a key id.");
const EMPTY: Error = Error("scope", "Choose at least one sandbox or use --all.");

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    pub id: Uuid,
    pub file: PathBuf,
    pub identity: Option<PathBuf>,
    pub public: String,
    pub name: Option<String>,
    pub on: bool,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub sandboxes: Option<Vec<Uuid>>,
    pub hidden: bool,
}

pub(super) fn id(path: &Path) -> Uuid {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

impl Entry {
    pub fn from_file(file: PathBuf, public: String) -> Self {
        let private = file.with_extension("");
        Self {
            id: id(&file),
            identity: private.is_file().then_some(private),
            file,
            public,
            name: None,
            on: false,
            sandboxes: None,
            hidden: false,
        }
    }

    pub fn replaced(&self) -> bool {
        self.hidden && read_public(&self.file).is_ok_and(|line| line != self.public)
    }

    pub fn opens(&self, vm: Uuid) -> bool {
        self.on && !self.hidden && self.sandboxes.as_ref().is_none_or(|ids| ids.contains(&vm))
    }

    pub fn valid(&self) -> bool {
        self.on
            && !self.hidden
            && self.sandboxes.as_ref().is_none_or(|ids| !ids.is_empty())
            && read_public(&self.file).is_ok_and(|v| v == self.public)
            && local::inspect(&self.public).is_ok()
    }
}

pub(super) fn label(text: &str) -> Result<String> {
    let name = text.trim();
    if name.is_empty()
        || name.chars().count() > 60
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err(NAME);
    }
    Ok(name.into())
}

pub(super) fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect()
}

pub(super) fn file_name(label: &str) -> String {
    let mut name = label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-")
        .replace("${", "-{");
    if name.ends_with('.') {
        name.replace_range(name.trim_end_matches('.').len().., "-");
    }
    // Windows also reserves device names before an extension.
    if let Some((stem, _)) = name.split_once('.')
        && device(stem)
    {
        name.insert(0, '-');
    }
    name
}

fn device(name: &str) -> bool {
    let upper = name.trim_end().to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
}

pub(super) fn reserved(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    device(name)
        || lower.ends_with(".pub")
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
}

pub(super) enum Edit<'a> {
    On(Option<Vec<Uuid>>),
    All,
    Select(Option<Vec<Uuid>>),
    Off(Vec<Uuid>),
    Rename(&'a str),
    Remove,
}

impl Files {
    pub fn matching(&self, state: &State, key: &str) -> Result<Vec<local::Key>> {
        if key.is_empty() {
            return Ok(Vec::new());
        }
        let path = self.expand(key)?;
        let folded = key.to_lowercase();
        Ok(self
            .list(state)?
            .into_iter()
            .filter(|k| {
                k.id.to_string() == key
                    || k.name.to_lowercase() == folded
                    || k.file == key
                    || k.path.file_name().is_some_and(|p| p == key)
                    || k.path == path
                    || k.identity.as_ref() == Some(&path)
            })
            .collect())
    }

    pub fn expand(&self, key: &str) -> Result<PathBuf> {
        if let Some(tail) = key.strip_prefix("~/").or_else(|| key.strip_prefix("~\\")) {
            return Ok(self.ssh.parent().ok_or(NAME)?.join(tail));
        }
        Ok(std::path::absolute(key)?)
    }

    pub fn default_label(&self, state: &State) -> Result<String> {
        let keys = self.list(state)?;
        let mut label = "firecrab".to_owned();
        let mut n = 1;
        while keys.iter().any(|key| key.name.eq_ignore_ascii_case(&label)) {
            n += 1;
            label = format!("firecrab-{n}");
        }
        Ok(label)
    }

    pub fn unique(&self, state: &State, file: &Path, name: &str) -> Result<()> {
        let folded = name.to_lowercase();
        if self
            .list(state)?
            .iter()
            .any(|k| k.path != file && k.name.to_lowercase() == folded)
        {
            return Err(DUPLICATE);
        }
        Ok(())
    }

    pub fn change(
        &self,
        state: &mut State,
        key: &str,
        edit: Edit<'_>,
        vms: &[ShellAccessVm],
    ) -> Result<bool> {
        let mut matches = self.matching(state, key)?;
        if matches.len() > 1 {
            return Err(AMBIGUOUS);
        }
        let path = match matches.pop() {
            Some(k) => k.path,
            None if key.ends_with(".pub") && matches!(edit, Edit::On(_) | Edit::All) => {
                self.path(key)?
            }
            None => return Err(UNKNOWN),
        };
        let mut next = state.clone();
        next.keys.retain(|k| k.file != path || !k.replaced());
        let mut entry = if let Some(pos) = next.keys.iter().position(|k| k.file == path) {
            next.keys.remove(pos)
        } else {
            if matches!(edit, Edit::Off(_)) {
                return Ok(false);
            }
            let public = if matches!(edit, Edit::Remove) {
                read_public(&path).unwrap_or_default()
            } else {
                read_public(&path)?
            };
            Entry::from_file(path.clone(), public)
        };
        match edit {
            Edit::On(_) | Edit::All => {
                if entry.hidden {
                    return Err(UNKNOWN);
                }
                entry.public = read_public(&path)?;
                local::inspect(&entry.public)?;
                match edit {
                    Edit::All => entry.sandboxes = None,
                    Edit::On(Some(ids)) => entry.sandboxes = Some(ids),
                    _ => {}
                }
                if entry.sandboxes.as_ref().is_some_and(Vec::is_empty) {
                    return Err(EMPTY);
                }
                entry.on = true;
            }
            Edit::Select(ids) => {
                if ids.as_ref().is_some_and(Vec::is_empty) {
                    return Err(EMPTY);
                }
                entry.sandboxes = ids;
            }
            Edit::Off(ids) if ids.is_empty() => entry.on = false,
            Edit::Off(ids) => {
                let scope = entry
                    .sandboxes
                    .get_or_insert_with(|| vms.iter().map(|v| v.id).collect());
                scope.retain(|id| !ids.contains(id));
                if scope.is_empty() {
                    entry.on = false
                }
            }
            Edit::Rename(name) => {
                let name = label(name)?;
                self.unique(state, &path, &name)?;
                entry.name = Some(name);
            }
            Edit::Remove => {
                entry.on = false;
                entry.hidden = true;
            }
        }
        if let Some(scope) = &entry.sandboxes {
            for vm in vms.iter().filter(|vm| scope.contains(&vm.id)) {
                next.names.insert(vm.id, vm.name.clone());
            }
        }
        let local = path.parent() == Some(&self.ssh);
        let copy = self.dir.join("keys").join(format!("{}.pub", entry.id));
        let discard = entry.hidden && !local;
        let implicit = local
            && !entry.hidden
            && !entry.on
            && entry.sandboxes.is_none()
            && entry.name.is_none();
        if !discard && !implicit {
            next.keys.push(entry);
        }
        let added = self.commit(state, next)?;
        if discard && path == copy {
            local::remove(&path)?;
            let _ = std::fs::remove_dir(self.dir.join("keys"));
        }
        Ok(added)
    }
}
