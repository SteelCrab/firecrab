use std::path::Path;

use super::{Cli, READ_LIMIT, run};
use crate::commands::{At, Catalog, Table};

impl Cli {
    pub(super) fn pages(&self, path: &Path) -> Result<Catalog, String> {
        let identity = (
            path.to_owned(),
            path.metadata().and_then(|data| data.modified()).ok(),
        );
        let mut cache = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((known, catalog)) = &*cache
            && known == &identity
        {
            return Ok(catalog.clone());
        }
        let catalog = Catalog::read(std::env::consts::OS, |name| {
            if name == "shell" {
                return self.help(path).shell.clone();
            }
            let mut args: Vec<_> = name.split_whitespace().collect();
            args.push("--help");
            let output = run(self.words(), path, &args, Some(READ_LIMIT))?;
            if output.ok {
                Ok(output.out)
            } else {
                Err(output.failure(self.words()))
            }
        })?;
        *cache = Some((identity, catalog.clone()));
        Ok(catalog)
    }

    pub(super) fn list(&self, path: &str, at: &At, pool: Option<&str>) -> Result<Table, String> {
        if !Table::known(path) {
            return Err(path.into());
        }
        let mut args: Vec<_> = path.split_whitespace().map(String::from).collect();
        if path == "folder list" {
            args.push("--json".into());
        } else if path != "host list" {
            at.append(&mut args);
        }
        if let Some(pool) = pool {
            if pool.starts_with('-') {
                args.push("--".into());
            }
            args.push(pool.into());
        }
        let output = run(self.words(), &self.path()?, &args, Some(READ_LIMIT))?;
        if !output.ok {
            return Err(output.failure(self.words()));
        }
        Table::read(path, &output.out, &output.err)
    }
}
