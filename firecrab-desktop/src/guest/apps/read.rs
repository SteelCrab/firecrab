use super::super::shell::clean;
use super::desktop::Installed;
use super::{Changes, Family, Found, Package, Problem, valid_package};

mod apk2;
mod apk3;
mod apt;
mod dnf4;
mod dnf5;
mod pacman;
mod zypper;

macro_rules! read {
    ($family:expr, $call:ident, $($arg:expr),+) => {
        match $family {
            Family::Apt => apt::$call($($arg),+),
            Family::Dnf4 => dnf4::$call($($arg),+),
            Family::Dnf5 => dnf5::$call($($arg),+),
            Family::Apk2 => apk2::$call($($arg),+),
            Family::Apk3 => apk3::$call($($arg),+),
            Family::Zypper => zypper::$call($($arg),+),
            Family::Pacman => pacman::$call($($arg),+),
        }
    };
}

impl Family {
    pub(super) fn installed(self, owners: &str, details: &str) -> Installed {
        read!(self, installed, owners, details)
    }

    pub fn find(self, output: &str) -> Vec<Found> {
        read!(self, find, output)
    }

    pub fn updates(self, output: &str) -> Vec<Package> {
        read!(self, updates, output)
    }

    pub fn plan_remove(self, output: &str, baseline: &str) -> Result<Changes, Problem> {
        self.removals(output, baseline, None)
    }

    pub(super) fn removals(
        self,
        output: &str,
        baseline: &str,
        required: Option<&str>,
    ) -> Result<Changes, Problem> {
        let mut changes = if self == Self::Apt && required.is_some() {
            apt::remove_with_required(output, baseline, required)?
        } else {
            read!(self, plan_remove, output, baseline)?
        };
        if changes.goes.is_empty() || !changes.packages.is_empty() {
            return Err(Problem::Invalid);
        }
        for p in &changes.goes {
            if super::protected(self, &p.name) {
                return Err(Problem::Protected(p.name.clone()));
            }
        }
        changes.goes.sort();
        Ok(changes)
    }

    pub fn plan_install(self, output: &str, details: &str) -> Result<Changes, Problem> {
        let mut changes = read!(self, plan_install, output, details)?;
        if changes.packages.is_empty() || !changes.goes.is_empty() {
            return Err(Problem::Invalid);
        }
        changes.packages.sort();
        Ok(changes)
    }
}

fn package(name: &str, version: &str, bytes: Option<u64>) -> Result<Package, Problem> {
    if !valid_package(name)
        || version.is_empty()
        || version.len() > 200
        || version.chars().any(char::is_whitespace)
        || clean(version) != version
    {
        return Err(Problem::Invalid);
    }
    Ok(Package {
        name: name.to_owned(),
        version: version.to_owned(),
        bytes,
    })
}

fn found(package: Package, about: &str, has_window: bool) -> Found {
    Found {
        shelf: None,
        package,
        about: clean(about),
        has_window,
        snap: false,
    }
}

fn size(text: &str) -> Option<u64> {
    let text = text.trim();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (value, unit) = text.split_at(end);
    let n = value.parse::<f64>().ok()?;
    let mult: u64 = match unit.split_whitespace().next().unwrap_or_default() {
        "" | "B" | "bytes" => 1,
        "k" | "K" | "KiB" => 1024,
        "M" | "MiB" => 1024 * 1024,
        "G" | "GiB" => 1024 * 1024 * 1024,
        "kB" => 1_000,
        "MB" => 1_000_000,
        "GB" => 1_000_000_000,
        _ => return None,
    };
    let bytes = n * mult as f64;
    (bytes < i64::MAX as f64).then(|| bytes.ceil() as u64)
}

fn rpm(owners: &str, details: &str) -> Installed {
    let mut db = Installed::default();
    for (path, name) in owners.lines().filter_map(|l| l.split_once('\t')) {
        db.owner(path, name);
    }
    for line in details.lines() {
        let mut fields = line.split('\t');
        if let (Some(n), Some(v), Some(b)) = (fields.next(), fields.next(), fields.next()) {
            db.add(n, v, b.parse().ok());
        }
    }
    db
}

#[cfg(test)]
mod tests;
