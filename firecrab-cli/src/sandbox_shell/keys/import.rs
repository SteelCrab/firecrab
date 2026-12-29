use super::*;
use catalog::{Entry, label};
use std::fs;
use std::io::{Read, Write};
use std::process::Stdio;
use uuid::Uuid;

pub(super) const INVALID: Error = Error("private", "Choose a private SSH key file up to 64 KiB.");
const MISSING: Error = Error(
    "no_public",
    "This key has no .pub file. Choose its .pub file.",
);
const OPEN: Error = Error(
    "permissions",
    "The private key file can be read by others. Restrict it to your account.",
);
const PUTTY: Error = Error("putty", "Convert the PuTTY key to OpenSSH format first.");

pub(super) fn check_private(file: &Path) -> Result<()> {
    if file
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("ppk"))
    {
        return Err(PUTTY);
    }
    let meta = fs::metadata(file).map_err(|_| INVALID)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 65536 {
        return Err(INVALID);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(OPEN);
        }
    }
    // A sidecar or encrypted file can bypass public key derivation. Ask
    // Windows OpenSSH to apply its own ACL rules even in those cases.
    #[cfg(windows)]
    match derive(file) {
        Err(OPEN) => return Err(OPEN),
        Err(local::TOOL) => return Err(local::TOOL),
        _ => {}
    }
    Ok(())
}

pub(super) fn derive(file: &Path) -> Result<String> {
    let out = local::keygen()
        .args(["-y", "-P", "", "-f"])
        .arg(file)
        .stdin(Stdio::null())
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| local::TOOL)?;
    if !out.status.success() {
        let reason = String::from_utf8_lossy(&out.stderr);
        if reason.lines().any(|line| {
            line.ends_with(": bad permissions")
                || line.starts_with('@') && line.contains("UNPROTECTED PRIVATE KEY FILE")
        }) {
            return Err(OPEN);
        }
        return Err(MISSING);
    }
    String::from_utf8(out.stdout)
        .map(|s| s.trim_end().into())
        .map_err(|_| INVALID)
}

fn source(files: &Files, file: &str) -> Result<(Option<PathBuf>, Option<PathBuf>, String)> {
    let path = files.expand(file)?;
    let (private, public) = if file.ends_with(".pub") {
        (path.with_extension(""), path)
    } else {
        check_private(&path)?;
        let mut public = path.as_os_str().to_owned();
        public.push(".pub");
        (path, PathBuf::from(public))
    };
    if public.try_exists()? {
        let line = read_public(&public)?;
        let identity = if private.try_exists()? {
            check_private(&private)?;
            Some(private)
        } else {
            None
        };
        Ok((Some(public), identity, line))
    } else if !file.ends_with(".pub") {
        let line = derive(&private)?;
        Ok((None, Some(private), line))
    } else {
        Err(local::INVALID)
    }
}

pub(super) fn pasted() -> Result<String> {
    let mut s = String::new();
    std::io::stdin()
        .take(16385)
        .read_to_string(&mut s)
        .map_err(|_| local::INVALID)?;
    if s.len() > 16384 {
        return Err(local::INVALID);
    }
    if s.ends_with('\n') {
        s.pop();
        if s.ends_with('\r') {
            s.pop();
        }
    }
    Ok(s)
}

fn proposed(comment: &str, file: &str) -> Result<String> {
    if !comment.contains('@')
        && let Ok(name) = label(comment)
    {
        return Ok(name);
    }
    if file == "-" {
        return Ok("SSH".into());
    }
    let fallback = Path::new(file)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(catalog::NAME)?;
    label(fallback.strip_suffix(".pub").unwrap_or(fallback))
}

impl Files {
    pub fn suggest(&self, file: &str) -> Result<String> {
        let (_, _, line) = source(self, file)?;
        let (_, comment, _) = local::inspect(&line)?;
        proposed(&comment, file)
    }

    pub fn import(
        &self,
        state: &mut State,
        file: &str,
        name: Option<&str>,
        paste: Option<&str>,
    ) -> Result<(Uuid, bool)> {
        let (path, identity, line) = match paste {
            Some(line) => (None, None, line.to_owned()),
            None => source(self, file)?,
        };
        if line.contains("PRIVATE KEY") || line.contains(['\r', '\n']) {
            return Err(local::INVALID);
        }
        let (_, comment, _) = local::inspect(&line)?;
        if let Some(key) = self.list(state)?.into_iter().find(|key| {
            path.as_ref() == Some(&key.path)
                || identity.is_some() && key.identity == identity
                || paste.is_some() && key.file.is_empty() && key.public.as_ref() == Some(&line)
        }) {
            return Ok((key.id, true));
        }
        let copy = path.is_none();
        let mut next = state.clone();
        let mut entry = if let Some(path) = path {
            match next.keys.iter().position(|k| k.file == path) {
                Some(pos) => {
                    let mut entry = next.keys.remove(pos);
                    entry.public = line;
                    entry
                }
                None => Entry::from_file(path, line),
            }
        } else {
            let id = Uuid::new_v4();
            let mut entry = Entry::from_file(self.dir.join("keys").join(format!("{id}.pub")), line);
            entry.id = id;
            entry
        };
        let name = match name {
            Some(name) => label(name)?,
            None => proposed(&comment, file)?,
        };
        self.unique(state, &entry.file, &name)?;
        entry.identity = identity;
        entry.name = Some(name);
        entry.hidden = false;
        entry.on = false;
        let id = entry.id;
        let path = entry.file.clone();
        if copy {
            let dir = self.dir.join("keys");
            local::mkdir(&dir)?;
            let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
            writeln!(tmp, "{}", entry.public)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        next.keys.push(entry);
        if let Err(e) = self.commit(state, next) {
            if copy {
                local::remove(&path)?
            }
            return Err(e);
        }
        Ok((id, false))
    }
}
