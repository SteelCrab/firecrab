use std::collections::BTreeMap;

use quick_xml::{Reader, events::Event};

use super::*;

pub(super) fn installed(owners: &str, details: &str) -> Installed {
    rpm(owners, details)
}

fn parse(text: &str, kind: &str) -> Result<Changes, Problem> {
    let mut reader = Reader::from_str(text);
    let mut stack = Vec::new();
    let mut plan = Changes::default();
    let mut completed = false;
    let mut expected = None;
    loop {
        match reader.read_event().map_err(|_| Problem::Invalid)? {
            ref event @ (Event::Start(ref tag) | Event::Empty(ref tag)) => {
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                let mut attrs = BTreeMap::new();
                for attr in tag.attributes() {
                    let attr = attr.map_err(|_| Problem::Invalid)?;
                    attrs.insert(
                        String::from_utf8_lossy(attr.key.as_ref()).into_owned(),
                        attr.unescape_value()
                            .map_err(|_| Problem::Invalid)?
                            .into_owned(),
                    );
                }
                let attr = |key: &str| attrs.get(key).map_or("", String::as_str);
                if name == "install-summary" {
                    if completed {
                        return Err(Problem::Invalid);
                    }
                    plan.disk = attr("space-usage-diff").parse().ok();
                    plan.download = attr("download-size").parse().ok();
                    expected = attr("packages-to-change").parse::<usize>().ok();
                }
                if (name == kind || (kind == "hit" && name == "solvable"))
                    && (attr("type").is_empty() || attr("type") == "package")
                {
                    let p = package(attr("name"), attr("edition"), None)?;
                    if kind == "solvable" {
                        match stack.last().map(String::as_str) {
                            Some("to-remove") => plan.goes.push(p),
                            Some("to-install" | "to-upgrade" | "to-reinstall") => {
                                plan.packages.push(p)
                            }
                            Some(x) if x.starts_with("to-") => return Err(Problem::Invalid),
                            _ => {}
                        }
                    } else {
                        plan.packages.push(p);
                    }
                }
                if matches!(event, Event::Start(_)) {
                    if stack.len() > 64 {
                        return Err(Problem::Invalid);
                    }
                    stack.push(name);
                }
            }
            Event::End(_) => {
                if stack.pop().as_deref() == Some("install-summary") {
                    completed = true;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty()
        || kind == "solvable"
            && (!completed || expected.is_some_and(|n| n != plan.goes.len() + plan.packages.len()))
    {
        return Err(Problem::Invalid);
    }
    Ok(plan)
}

pub(super) fn find(text: &str) -> Vec<Found> {
    parse(text, "hit")
        .unwrap_or_default()
        .packages
        .into_iter()
        .map(|p| found(p, "", true))
        .collect()
}
pub(super) fn updates(text: &str) -> Vec<Package> {
    parse(text, "update").unwrap_or_default().packages
}
pub(super) fn plan_remove(text: &str, _: &str) -> Result<Changes, Problem> {
    parse(text, "solvable")
}
pub(super) fn plan_install(text: &str, _: &str) -> Result<Changes, Problem> {
    parse(text, "solvable")
}
