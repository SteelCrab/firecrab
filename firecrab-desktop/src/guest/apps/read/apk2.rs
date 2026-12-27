use super::*;

fn parts(s: &str) -> Option<(&str, &str)> {
    let pos = s
        .as_bytes()
        .windows(2)
        .rposition(|pair| pair[0] == b'-' && pair[1].is_ascii_digit())?;
    Some((&s[..pos], &s[pos + 1..]))
}

pub(super) fn installed(owners: &str, details: &str) -> Installed {
    let mut db = Installed::default();
    for (path, pkg) in owners.lines().filter_map(|l| l.split_once(" is owned by ")) {
        if let Some((name, _)) = parts(pkg) {
            db.owner(path, name);
        }
    }
    for block in details.split("\n\n") {
        let field = |prefix: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(prefix))
                .unwrap_or_default()
        };
        db.add(field("P:"), field("V:"), field("I:").parse().ok());
    }
    db
}

pub(super) fn find(text: &str) -> Vec<Found> {
    text.lines()
        .filter_map(|l| {
            let (pkg, about) = l.split_once(" - ")?;
            let (name, v) = parts(pkg)?;
            Some(found(package(name, v, None).ok()?, about, false))
        })
        .collect()
}

pub(super) fn updates(text: &str) -> Vec<Package> {
    text.lines()
        .filter_map(|l| {
            let (old, new) = l.split_once('<')?;
            let (name, _) = parts(old.trim())?;
            package(name, new.split_whitespace().next()?, None).ok()
        })
        .collect()
}

fn transaction(text: &str) -> Result<Changes, Problem> {
    let mut plan = Changes::default();
    let mut total = None;
    for line in text.lines() {
        if let Some(load) = line.strip_prefix("Need to download ") {
            plan.download = size(load);
        }
        if let Some(disk) = line.strip_prefix("After this operation, ") {
            plan.disk = size(disk).map(|n| {
                if disk.contains("freed") {
                    -(n as i64)
                } else {
                    n as i64
                }
            });
        }
        if line.starts_with("ERROR:") {
            return Err(Problem::Invalid);
        }
        let Some(line) = line.strip_prefix('(') else {
            continue;
        };
        let (status, rest) = line.split_once(") ").ok_or(Problem::Invalid)?;
        let (i, n) = status.split_once('/').ok_or(Problem::Invalid)?;
        let n = n.parse::<usize>().map_err(|_| Problem::Invalid)?;
        if total.is_some_and(|t| t != n)
            || i.trim().parse::<usize>().ok() != Some(plan.packages.len() + plan.goes.len() + 1)
        {
            return Err(Problem::Invalid);
        }
        total = Some(n);
        let (action, row) = rest.split_once(' ').ok_or(Problem::Invalid)?;
        let (name, versions) = row.split_once(" (").ok_or(Problem::Invalid)?;
        let version = versions
            .strip_suffix(')')
            .and_then(|s| s.rsplit(" -> ").next())
            .ok_or(Problem::Invalid)?;
        let p = package(name, version, None)?;
        match action {
            "Purging" => plan.goes.push(p),
            "Installing" | "Upgrading" | "Reinstalling" => plan.packages.push(p),
            _ => return Err(Problem::Invalid),
        }
    }
    if total != Some(plan.packages.len() + plan.goes.len()) {
        return Err(Problem::Invalid);
    }
    Ok(plan)
}

pub(super) fn plan_remove(text: &str, _: &str) -> Result<Changes, Problem> {
    transaction(text)
}
pub(super) fn plan_install(text: &str, _: &str) -> Result<Changes, Problem> {
    let Some((first, rest)) = text.split_once("\n---\n") else {
        return transaction(text);
    };
    let stage = |s: &str| {
        if s.lines()
            .any(|line| line.starts_with('(') || line.starts_with("ERROR:"))
        {
            transaction(s)
        } else if s.trim().is_empty() || s.lines().any(|line| line.starts_with("OK:")) {
            Ok(Changes::default())
        } else {
            Err(Problem::Invalid)
        }
    };
    let mut plan = stage(rest)?;
    let early = stage(first)?;
    if !early.goes.is_empty() {
        return Err(Problem::Invalid);
    }
    if plan.packages.is_empty() && plan.goes.is_empty() {
        return Ok(early);
    }
    let mut extra = false;
    for p in early.packages {
        if let Some(other) = plan.packages.iter().find(|old| old.name == p.name) {
            if other != &p {
                return Err(Problem::Invalid);
            }
        } else {
            plan.packages.push(p);
            extra = true;
        }
    }
    if extra {
        plan.download = plan
            .download
            .zip(early.download)
            .and_then(|(a, b)| a.checked_add(b));
        plan.disk = plan
            .disk
            .zip(early.disk)
            .and_then(|(a, b)| a.checked_add(b));
    }
    Ok(plan)
}
