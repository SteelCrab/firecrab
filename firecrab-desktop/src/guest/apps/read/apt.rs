use super::*;

pub(super) fn installed(owners: &str, details: &str) -> Installed {
    let mut db = Installed::default();
    for (names, path) in owners.lines().filter_map(|l| l.split_once(": ")) {
        if let Some(name) = names.split(", ").next() {
            db.owner(path, name);
        }
    }
    let arch = details.lines().next().filter(|s| !s.contains('\t'));
    for line in details.lines() {
        let fields: Vec<_> = line.splitn(5, '\t').collect();
        if let [n, v, b, status, ..] = fields.as_slice()
            && status.as_bytes().get(1) == Some(&b'i')
        {
            let bytes = b.parse::<u64>().ok().and_then(|b| b.checked_mul(1024));
            db.add(n, v, bytes);
            // apt omits the native suffix even when dpkg includes it for Multi-Arch: same.
            if let Some((name, suffix)) = n.rsplit_once(':')
                && Some(suffix) == arch
            {
                db.add(name, v, bytes);
            }
        }
    }
    db
}

fn field<'a>(block: &'a str, key: &str) -> &'a str {
    block
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .unwrap_or_default()
        .trim()
}

fn candidates(text: &str) -> impl Iterator<Item = (Found, Option<u64>)> + '_ {
    text.split("\n\n").filter_map(|block| {
        let name = field(block, "Package:");
        let version = field(block, "Version:");
        let bytes = field(block, "Installed-Size:")
            .parse::<u64>()
            .ok()
            .and_then(|k| k.checked_mul(1024));
        let description = block
            .lines()
            .find(|l| l.starts_with("Description:") || l.starts_with("Description-"))
            .and_then(|l| l.split_once(':'))
            .map_or("", |(_, s)| s.trim());
        let mut hit = found(package(name, version, bytes).ok()?, description, false);
        hit.snap = version.to_ascii_lowercase().contains("snap")
            || ["Depends:", "Pre-Depends:"].iter().any(|k| {
                field(block, k)
                    .split([' ', ',', '|', ':'])
                    .any(|p| p == "snapd")
            })
            || description
                .to_ascii_lowercase()
                .starts_with("transitional package");
        Some((hit, field(block, "Size:").parse().ok()))
    })
}

pub(super) fn find(text: &str) -> Vec<Found> {
    candidates(text).map(|(hit, _)| hit).collect()
}

fn install(line: &str) -> Option<Package> {
    let rest = line.strip_prefix("Inst ")?;
    let name = rest.split_whitespace().next()?;
    let version = rest.split_once('(')?.1.split([' ', ')']).next()?;
    package(name, version, None).ok()
}

pub(super) fn updates(output: &str) -> Vec<Package> {
    output
        .lines()
        .filter(|l| l.split_once('(').is_some_and(|(s, _)| s.contains(" [")))
        .filter_map(install)
        .collect()
}

fn counts(text: &str) -> Result<(usize, usize), Problem> {
    for l in text.lines() {
        if let Some((up, rest)) = l.split_once(" upgraded, ")
            && let Some((added, rest)) = rest.split_once(" newly installed, ")
            && let Some((removed, _)) = rest.split_once(" to remove")
        {
            let count = |v: &str| v.parse::<usize>().map_err(|_| Problem::Invalid);
            return Ok((
                count(up)?
                    .checked_add(count(added)?)
                    .ok_or(Problem::Invalid)?,
                count(removed)?,
            ));
        }
    }
    Err(Problem::Invalid)
}

fn removals(output: &str) -> Result<Vec<Package>, Problem> {
    let mut goes = Vec::new();
    for l in output.lines() {
        if l.to_ascii_lowercase().contains("essential packages")
            || l.starts_with("Purg ")
            || l.starts_with("Inst ")
            || l.starts_with("E:")
        {
            return Err(Problem::Invalid);
        }
        if let Some(rem) = l.strip_prefix("Remv ") {
            let (name, rest) = rem.split_once(" [").ok_or(Problem::Invalid)?;
            let (version, _) = rest.split_once(']').ok_or(Problem::Invalid)?;
            goes.push(package(name, version, None)?);
        }
    }
    if counts(output)? != (0, goes.len()) {
        return Err(Problem::Invalid);
    }
    Ok(goes)
}

pub(super) fn plan_remove(output: &str, baseline: &str) -> Result<Changes, Problem> {
    remove_with_required(output, baseline, None)
}

pub(super) fn remove_with_required(
    output: &str,
    baseline: &str,
    required: Option<&str>,
) -> Result<Changes, Problem> {
    let before = removals(baseline)?;
    let mut goes = removals(output)?;
    // Only an existing orphan needs disambiguation. Removing the target alone
    // may otherwise propose a replacement desktop that the real plan never installs.
    if !before.is_empty() {
        let required = required.map(removals).transpose()?.unwrap_or_default();
        if required.iter().any(|p| !goes.contains(p)) {
            return Err(Problem::Invalid);
        }
        goes.retain(|p| required.contains(p) || !before.contains(p));
    }
    Ok(Changes {
        goes,
        ..Changes::default()
    })
}

pub(super) fn plan_install(output: &str, details: &str) -> Result<Changes, Problem> {
    let mut plan = Changes::default();
    let info: Vec<_> = candidates(details).collect();
    if let Some((p, _)) = info.iter().find(|(p, _)| p.snap) {
        return Err(Problem::Snap(p.package.name.clone()));
    }
    let mut load = Some(0u64);
    for line in output.lines() {
        if line.starts_with("Remv ") || line.starts_with("Purg ") || line.starts_with("E:") {
            return Err(Problem::Invalid);
        }
        if !line.starts_with("Inst ") {
            continue;
        }
        let mut p = install(line).ok_or(Problem::Invalid)?;
        let name = p.name.split(':').next().ok_or(Problem::Invalid)?;
        if p.version.to_ascii_lowercase().contains("snap") {
            return Err(Problem::Snap(name.into()));
        }
        let (candidate, size) = info
            .iter()
            .find(|(h, _)| h.package.name == name && h.package.version == p.version)
            .ok_or(Problem::Invalid)?;
        p.bytes = candidate.package.bytes;
        load = load.and_then(|n| n.checked_add((*size)?));
        plan.packages.push(p);
    }
    if counts(output)? != (plan.packages.len(), 0) {
        return Err(Problem::Invalid);
    }
    plan.download = load;
    plan.disk = plan
        .packages
        .iter()
        .try_fold(0i64, |n, p| n.checked_add(i64::try_from(p.bytes?).ok()?));
    Ok(plan)
}
