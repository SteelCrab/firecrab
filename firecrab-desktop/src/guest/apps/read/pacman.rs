use super::*;

pub(super) fn installed(owners: &str, details: &str) -> Installed {
    let mut db = Installed::default();
    for (path, fields) in owners.lines().filter_map(|l| l.split_once(" is owned by ")) {
        if let Some(name) = fields.split_whitespace().next() {
            db.owner(path, name);
        }
    }
    for p in details.lines().filter_map(|l| row(l).ok()) {
        db.add(&p.name, &p.version, p.bytes);
    }
    db
}

pub(super) fn find(text: &str) -> Vec<Found> {
    let mut rows = vec![];
    let mut lines = text.lines();
    while let Some(header) = lines.next() {
        let Some((_, pkg)) = header.split_once('/') else {
            continue;
        };
        let mut f = pkg.split_whitespace();
        if let (Some(name), Some(v), Some(about)) = (f.next(), f.next(), lines.next())
            && let Ok(p) = package(name, v, None)
        {
            rows.push(found(p, about.trim(), false));
        }
    }
    rows
}

pub(super) fn updates(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|l| {
            let (old, new) = l.split_once(" -> ")?;
            package(
                old.split_whitespace().next()?,
                new.split_whitespace().next()?,
                None,
            )
            .ok()
        })
        .collect()
}

fn row(l: &str) -> Result<Package, Problem> {
    let mut f = l.split('\t');
    let name = f.next().ok_or(Problem::Invalid)?;
    let version = f.next().ok_or(Problem::Invalid)?;
    let bytes = f
        .next()
        .and_then(|n| n.parse().ok())
        .ok_or(Problem::Invalid)?;
    package(name, version, Some(bytes))
}

pub(super) fn plan_remove(text: &str, _: &str) -> Result<Changes, Problem> {
    let goes = text.lines().map(row).collect::<Result<Vec<_>, _>>()?;
    Ok(Changes {
        goes,
        ..Changes::default()
    })
}

pub(super) fn plan_install(text: &str, installed: &str) -> Result<Changes, Problem> {
    let installed: std::collections::BTreeSet<_> = installed.lines().collect();
    let valid = installed.iter().all(|p| valid_package(p));
    let mut packages = vec![];
    for line in text.lines() {
        let p = row(line)?;
        let fields: Vec<_> = line.split('\t').collect();
        match fields.as_slice() {
            [_, _, _, replaces, conflicts] => {
                if !valid {
                    return Err(Problem::Invalid);
                }
                // Print mode omits conflict checks. Do not approve a possible replacement.
                for spec in replaces
                    .split_whitespace()
                    .chain(conflicts.split_whitespace())
                {
                    let name = spec.split(['<', '>', '=']).next().ok_or(Problem::Invalid)?;
                    if !valid_package(name) {
                        return Err(Problem::Invalid);
                    }
                    if name != p.name && installed.contains(name) {
                        return Err(Problem::Protected(name.into()));
                    }
                }
            }
            [_, _, _] => {}
            _ => return Err(Problem::Invalid),
        }
        packages.push(p);
    }
    let download = packages
        .iter()
        .try_fold(0u64, |n, p| n.checked_add(p.bytes?));
    Ok(Changes {
        packages,
        download,
        ..Changes::default()
    })
}
