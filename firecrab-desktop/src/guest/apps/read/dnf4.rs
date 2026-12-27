use super::*;

pub(super) fn installed(owners: &str, details: &str) -> Installed {
    rpm(owners, details)
}

pub(super) fn find(text: &str) -> Vec<Found> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.splitn(4, '\t');
            let p = package(f.next()?, f.next()?, f.next()?.parse().ok()).ok()?;
            Some(found(p, f.next()?, true))
        })
        .collect()
}

pub(super) fn updates(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (name, arch) = f.next()?.rsplit_once('.')?;
            if !matches!(
                arch,
                "aarch64" | "x86_64" | "noarch" | "i686" | "armv7hl" | "ppc64le" | "s390x"
            ) {
                return None;
            }
            package(name, f.next()?, None).ok()
        })
        .collect()
}

fn transaction(text: &str, remove: bool) -> Result<Changes, Problem> {
    let (table, summary) = text
        .split_once("Transaction Summary")
        .ok_or(Problem::Invalid)?;
    let mut active = false;
    let mut rows = vec![];
    for l in table.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('=') || l.starts_with('-') {
            continue;
        }
        match l {
            "Removing:" | "Removing dependent packages:" | "Removing unused dependencies:"
                if remove =>
            {
                active = true;
                continue;
            }
            "Installing:"
            | "Installing dependencies:"
            | "Installing weak dependencies:"
            | "Upgrading:"
            | "Installing group/module packages:"
                if !remove =>
            {
                active = true;
                continue;
            }
            _ if l.ends_with(':')
                && (active
                    || l.starts_with("Removing")
                    || l.starts_with("Installing")
                    || l.starts_with("Upgrading")) =>
            {
                return Err(Problem::Invalid);
            }
            _ if !active => continue,
            _ => {}
        }
        let f: Vec<_> = l.split_whitespace().collect();
        if f.len() < 5 || f[0] == "replacing" || f[0].contains('…') {
            return Err(Problem::Invalid);
        }
        rows.push(package(f[0], f[2], size(&f[4..].join(" ")))?);
    }
    let mut count = 0usize;
    let mut plan = Changes::default();
    for line in summary.lines().map(str::trim) {
        let mut parts = line.split_whitespace();
        match parts.next().unwrap_or_default().trim_end_matches(':') {
            "Remove" | "Removing" if remove => {}
            "Install" | "Installing" | "Upgrade" | "Upgrading" if !remove => {}
            _ if line.ends_with(" package")
                || line.ends_with(" packages")
                || line.ends_with(" Package")
                || line.ends_with(" Packages") =>
            {
                return Err(Problem::Invalid);
            }
            _ => {
                if let Some(amount) = line.strip_prefix("Total download size:") {
                    plan.download = size(amount);
                }
                if let Some(amount) = line.strip_prefix("Installed size:") {
                    plan.disk = size(amount).map(|n| n as i64);
                }
                if let Some(amount) = line.strip_prefix("Freed space:") {
                    plan.disk = size(amount).map(|n| -(n as i64));
                }
                if let Some((_, amount)) = line.split_once("Need to download ") {
                    plan.download = size(amount.trim_end_matches('.'));
                }
                if let Some(amount) = line.split_once(" to download is ") {
                    plan.download = size(amount.1);
                }
                if let Some(amount) = line.split_once("additional ")
                    && let Some(n) = size(amount.1)
                {
                    plan.disk = Some(n as i64);
                }
                continue;
            }
        }
        count = count
            .checked_add(
                parts
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or(Problem::Invalid)?,
            )
            .ok_or(Problem::Invalid)?;
    }
    if rows.is_empty() || count != rows.len() {
        return Err(Problem::Invalid);
    }
    if remove {
        plan.goes = rows;
    } else {
        plan.packages = rows;
    }
    Ok(plan)
}

pub(super) fn plan_remove(text: &str, _: &str) -> Result<Changes, Problem> {
    transaction(text, true)
}
pub(super) fn plan_install(text: &str, _: &str) -> Result<Changes, Problem> {
    transaction(text, false)
}
