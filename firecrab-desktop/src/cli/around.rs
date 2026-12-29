use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::{Cli, READ_LIMIT, run};
use crate::commands::At;
use crate::plans::{Around, Import};

// Let serde skip unrelated fields, including the VM environment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attached {
    #[serde(alias = "microNetworkId")]
    network_id: Option<String>,
    network: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    #[serde(flatten)]
    import: Import,
    #[serde(default, alias = "startedAtMs")]
    updated_at_ms: Option<u64>,
}

impl Cli {
    fn query<T: DeserializeOwned>(
        &self,
        path: &str,
        at: &At,
        item: Option<&str>,
        limit: Duration,
    ) -> Option<T> {
        let mut args: Vec<_> = path.split_whitespace().map(String::from).collect();
        args.push("--json".into());
        at.append(&mut args);
        if let Some(item) = item {
            if item.starts_with('-') {
                args.push("--".into());
            }
            args.push(item.into());
        }
        let result = run(self.words(), &self.path().ok()?, &args, Some(limit)).ok()?;
        if !result.ok {
            return None;
        }
        serde_json::from_str(&result.out).ok()
    }

    fn imports(&self, at: &At) -> Vec<Import> {
        if let Some(rows) = self.query::<Vec<Import>>("image import --list", at, None, READ_LIMIT)
            && !rows.is_empty()
        {
            return rows;
        }
        let deadline = Instant::now() + READ_LIMIT;
        let Ok(table) = self.list("image list", at) else {
            return vec![];
        };
        let aliases = table.items.iter().map(|row| row.choice.value.as_str());
        import_status(aliases, deadline, |item, left| {
            self.query("image import-status", at, Some(item), left)
        })
    }

    pub(super) fn inputs(&self, path: &str, at: &At) -> Around {
        let mut inputs = Around::default();
        match path {
            "image import-status" => inputs.imports = self.imports(at),
            "service resorce" | "service resource" => {
                inputs.service = Some(
                    self.query::<serde_json::Value>(path, at, None, READ_LIMIT)
                        .as_ref()
                        .and_then(crate::service::Allocation::read)
                        .ok_or(()),
                );
            }
            "network delete" => {
                if let Some(vms) = self.query::<Vec<Attached>>("vm list", at, None, READ_LIMIT) {
                    inputs.used_networks = used(vms);
                }
            }
            path if path.starts_with("schedule ") => {
                if matches!(path, "schedule create" | "schedule update") {
                    inputs.time_zone = zone().unwrap_or_default();
                }
                if path != "schedule create" {
                    inputs.schedules = self
                        .query("schedule list", at, None, READ_LIMIT)
                        .unwrap_or_default();
                }
            }
            _ => {}
        }
        inputs
    }
}

fn used(vms: Vec<Attached>) -> BTreeSet<String> {
    vms.into_iter()
        .filter_map(|vm| vm.network_id.or(vm.network))
        .filter(|id| !id.is_empty())
        .collect()
}

fn import_status<'a>(
    aliases: impl IntoIterator<Item = &'a str>,
    deadline: Instant,
    mut query: impl FnMut(&str, Duration) -> Option<Progress>,
) -> Vec<Import> {
    let mut rows = Vec::new();
    for alias in aliases {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Some(progress) = query(alias, left) else {
            continue;
        };
        if progress.import.status.eq_ignore_ascii_case("running") {
            return vec![progress.import];
        }
        if !progress.import.status.eq_ignore_ascii_case("idle") {
            rows.push(progress);
        }
    }
    rows.sort_by_key(|p| std::cmp::Reverse(p.updated_at_ms));
    rows.into_iter().map(|p| p.import).collect()
}

fn zone() -> Option<String> {
    zone_from(std::env::var("TZ").ok().as_deref(), || {
        let path = std::fs::read_link("/etc/localtime").ok()?;
        Some(path.to_str()?.split_once("zoneinfo/")?.1.to_owned())
    })
}

fn zone_from(tz: Option<&str>, local: impl FnOnce() -> Option<String>) -> Option<String> {
    let valid = |zone: &str| {
        zone == "UTC"
            || (zone.contains('/')
                && zone.split('/').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-+".contains(&b))
                }))
    };
    tz.filter(|zone| valid(zone))
        .map(str::to_owned)
        .or_else(|| local().filter(|zone| valid(zone)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_network_ids_are_kept_from_the_vm_document() {
        let vms=serde_json::from_str(r#"[{"id":"vm-1","name":"dev","state":"running","microNetworkId":"a"},{"id":"vm-2","name":"build","microNetworkId":"b"},{"id":"vm-3","name":"test","microNetworkId":"a"},{"id":"vm-4","name":"lab","microNetworkId":null}]"#).unwrap();
        assert_eq!(used(vms), BTreeSet::from(["a".into(), "b".into()]));
    }

    #[test]
    fn import_status_stops_at_the_first_active_alias_or_the_shared_deadline() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let aliases = ["done", "active", "other"];
        let mut asked = Vec::new();
        let rows = import_status(aliases, now + Duration::from_secs(20), |item, left| {
            assert!(left <= Duration::from_secs(20));
            asked.push(item.to_string());
            let status = if item == "active" {
                "RUNNING"
            } else {
                "succeeded"
            };
            Some(Progress {
                import: Import {
                    alias: item.into(),
                    status: status.into(),
                },
                updated_at_ms: None,
            })
        });
        assert_eq!(asked, ["done", "active"]);
        assert!(rows.iter().any(|row| row.alias == "active"));
        assert!(import_status(aliases, now, |_, _| panic!()).is_empty());
    }

    #[test]
    fn invalid_environment_zones_fall_back_to_the_system_link() {
        for zone in [
            "",
            "KST-9",
            "GMT+2",
            "/tmp/z",
            ":/usr/share/zoneinfo/UTC",
            "../city",
            "Asia/",
        ] {
            assert_eq!(
                zone_from(Some(zone), || Some("Asia/Seoul".into())).as_deref(),
                Some("Asia/Seoul")
            );
        }
        for zone in ["UTC", "Asia/Seoul", "Etc/GMT+1"] {
            assert_eq!(zone_from(Some(zone), || panic!()).as_deref(), Some(zone));
        }
    }
}
