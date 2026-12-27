pub(super) use super::dnf4::{find, installed, updates};
use super::*;

fn transaction(text: &str, remove: bool) -> Result<Changes, Problem> {
    let (table, summary) = text
        .split_once("Transaction Summary")
        .ok_or(Problem::Invalid)?;
    let mut active = false;
    let mut previous = None;
    let mut replaced = 0usize;
    let mut rows = vec![];
    for line in table.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['=', '-']) {
            continue;
        }
        if line.ends_with(':') {
            previous = None;
            match line {
                "Removing:" | "Removing dependent packages:" | "Removing unused dependencies:"
                    if remove =>
                {
                    active = true
                }
                "Installing:"
                | "Installing dependencies:"
                | "Installing weak dependencies:"
                | "Upgrading:"
                    if !remove =>
                {
                    active = true
                }
                _ if active
                    || line.starts_with("Removing")
                    || line.starts_with("Installing")
                    || line.starts_with("Upgrading") =>
                {
                    return Err(Problem::Invalid);
                }
                _ => {}
            }
            continue;
        }
        if !active {
            continue;
        }
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["replacing", name, _, _, _, _, ..] if !remove => {
                let parent = previous.take().ok_or(Problem::Invalid)?;
                if !valid_package(name) {
                    return Err(Problem::Invalid);
                }
                if *name != parent {
                    return Err(Problem::Protected((*name).into()));
                }
                replaced += 1;
            }
            ["replacing", ..] => return Err(Problem::Invalid),
            [name, _, version, _, amount @ ..] if !amount.is_empty() => {
                rows.push(package(name, version, size(&amount.join(" ")))?);
                previous = Some(*name);
            }
            _ => return Err(Problem::Invalid),
        }
    }
    let mut plan = Changes::default();
    let mut count = 0usize;
    let mut replacements = 0usize;
    for line in summary.lines().map(str::trim) {
        let mut parts = line.split_whitespace();
        let label = parts.next().unwrap_or_default();
        let mut number = || {
            parts
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .ok_or(Problem::Invalid)
        };
        match label {
            "Replacing:" if !remove => {
                replacements = replacements
                    .checked_add(number()?)
                    .ok_or(Problem::Invalid)?
            }
            "Removing:" if remove => {
                count = count.checked_add(number()?).ok_or(Problem::Invalid)?
            }
            "Upgrading:" | "Installing:" if !remove => {
                count = count.checked_add(number()?).ok_or(Problem::Invalid)?
            }
            _ if line.ends_with(" package") || line.ends_with(" packages") => {
                return Err(Problem::Invalid);
            }
            _ => {
                if let Some((_, amount)) = line
                    .split_once("Need to download ")
                    .or_else(|| line.split_once("Total download size:"))
                {
                    plan.download = size(amount.trim_end_matches('.'));
                }
                if let Some(amount) = line
                    .strip_prefix("Installed size:")
                    .or_else(|| line.strip_prefix("After this operation, "))
                {
                    plan.disk = size(amount).map(|n| {
                        if amount.contains("freed") {
                            -(n as i64)
                        } else {
                            n as i64
                        }
                    });
                }
                if let Some(amount) = line.strip_prefix("Freed space:") {
                    plan.disk = size(amount).map(|n| -(n as i64));
                }
            }
        }
    }
    if rows.is_empty() || rows.len() != count || replacements != replaced {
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
