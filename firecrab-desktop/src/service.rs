//! The resource command reports the saved allocation and the running one separately.
use crate::commands::{Form, Line};
use crate::plans::Resources;
use crate::sizes::{self, Rules};
use crate::words::Words;
use serde::Serialize;
use serde_json::Value;

pub fn is_resource(path: &str) -> bool {
    matches!(path, "service resorce" | "service resource")
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Network {
    pub mode: String,
    pub device: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Allocation {
    pub rules: Rules,
    pub values: [u32; 3],
    pub network: Network,
    pub modes: Vec<String>,
    pub devices: Vec<String>,
    pub shared: bool,
    pub pending: bool,
    pub applying: bool,
    pub error: Option<String>,
}

impl Allocation {
    pub fn read(data: &Value) -> Option<Self> {
        let settings = if data["settings"].is_object() {
            &data["settings"]
        } else {
            &data["current"]
        };
        let saved: Resources = serde_json::from_value(settings.clone()).ok()?;
        let values = [saved.cpu, saved.memory_mib, saved.disk_gib];
        if values.contains(&0) {
            return None;
        }
        let host = &data["host"];
        let number = |key: &str| u32::try_from(host[key].as_u64()?).ok();
        let capacity = Resources {
            cpu: number("cpu").unwrap_or(saved.cpu),
            memory_mib: number("memoryMib").unwrap_or(saved.memory_mib),
            disk_gib: 65536,
        };
        // Saved growth can be undone until the running disk actually grows.
        let minimum = data["current"]["diskGib"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(saved.disk_gib);
        let mut rules = sizes::service(&capacity, minimum, number("diskAvailableGib"));
        for (rule, n) in rules.iter_mut().zip(values) {
            *rule = rule.with_original(n);
        }
        let strings = |key: &str| {
            host[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut modes = strings("networkModes");
        modes.retain(|mode| matches!(mode.as_str(), "nat" | "bridged" | "mirrored"));
        if modes.len() < 2 {
            modes.clear();
        }
        let op = &data["operation"];
        Some(Self {
            rules,
            values,
            modes,
            devices: strings("networkInterfaces"),
            network: Network {
                mode: settings["networkMode"].as_str().unwrap_or("nat").into(),
                device: settings["networkInterface"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
            },
            shared: data["sharedWsl"] == true,
            pending: data["pending"] == true || data["pendingRestart"] == true,
            applying: op["state"] == "applying",
            error: op["error"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        })
    }

    pub fn line(
        &self,
        base: &Form,
        values: [Option<u32>; 3],
        network: &Network,
        apply: bool,
    ) -> Option<Line> {
        if self.applying || !is_resource(&base.command.path) {
            return None;
        }
        let mut form = Form::new(&base.command);
        for f in &mut form.command.fields {
            f.value.clear();
        }
        let mut changed = false;
        for (i, flag) in ["--cpu", "--ram", "--disk"].into_iter().enumerate() {
            let n = values[i]?;
            if !self.rules[i].accepts(n) {
                return None;
            }
            if n != self.values[i] {
                form.field(flag)?;
                form.set(flag, n.to_string());
                changed = true;
            }
        }
        if network.mode != self.network.mode {
            if !self.modes.contains(&network.mode) {
                return None;
            }
            form.field("--network")?;
            form.set("--network", &network.mode);
            changed = true;
        }
        if network.mode == "bridged"
            && (network.device != self.network.device || self.network.mode != "bridged")
        {
            if !self.devices.contains(&network.device) {
                return None;
            }
            form.field("--interface")?;
            form.set("--interface", &network.device);
            changed = true;
        }
        if !changed && !(apply && self.pending) {
            return None;
        }
        if apply {
            form.field("--apply")?;
            form.flag("--apply", true);
        }
        Some(form.line())
    }

    pub fn note(&self, w: Words, dirty: bool, count: u64) -> String {
        if dirty && count > 0 {
            w.count("sizes.stops", count)
        } else if self.pending {
            w.t("sizes.pending").into()
        } else if dirty {
            w.t("edit.pending").into()
        } else {
            String::new()
        }
    }
}

pub fn mode(key: &str, w: Words) -> &'static str {
    w.t(match key {
        "bridged" => "sizes.bridged",
        "mirrored" => "sizes.mirrored",
        _ => "sizes.nat",
    })
}

impl crate::session::Session {
    pub(crate) fn running_count(&self) -> u64 {
        use crate::host::VmState;
        self.snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|v| matches!(v.state, VmState::Running | VmState::Paused))
            .count() as u64
    }

    pub(crate) fn resource_failure(&self, path: &str) -> Option<String> {
        let run = self.commands.run(path)?;
        let end = run.end.as_ref()?;
        if end.exit.success() {
            return None;
        }
        Some(
            self.command_issue(run)
                .map(|issue| issue.text)
                .unwrap_or_else(|| self.words.ended(end)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use crate::mock::Mock;
    use serde_json::json;

    fn form() -> Form {
        Form::new(
            Mock::sample()
                .catalog()
                .unwrap()
                .command("service resorce")
                .unwrap(),
        )
    }

    fn sample() -> Value {
        json!({"settings":{"cpu":2,"memoryMib":8000,"diskGib":64,"networkMode":"nat"},
            "host":{"cpu":4,"memoryMib":16000,"diskAvailableGib":33,"networkModes":["nat"]}})
    }

    #[test]
    fn with_no_current_allocation_the_saved_size_appears_and_only_changed_fields_are_sent() {
        let a = Allocation::read(&sample()).unwrap();
        assert_eq!(a.values, [2, 8000, 64]);
        assert_eq!(a.rules[2].min, 64);
        assert!(a.modes.is_empty());
        let values = [Some(3), Some(8000), Some(64)];
        let save = a.line(&form(), values, &a.network, false).unwrap();
        assert_eq!(&save.args[2..], ["--cpu", "3"]);
        assert!(!save.stops_here());
        let apply = a.line(&form(), values, &a.network, true).unwrap();
        assert_eq!(&apply.args[2..], ["--cpu", "3", "--apply"]);
        assert!(apply.stops_here());
    }

    #[test]
    fn a_saved_disk_increase_can_be_undone_until_the_disk_grows() {
        let mut data = sample();
        data["current"] = data["settings"].clone();
        data["settings"]["diskGib"] = json!(640);
        data["pending"] = json!(true);
        let a = Allocation::read(&data).unwrap();
        assert_eq!(a.values[2], 640);
        let disk = a.rules[2];
        assert!(!disk.accepts(63));
        assert!(disk.accepts(64));
        assert!(!disk.warning(97));
        assert!(disk.warning(98));
        let mut values = a.values.map(Some);
        values[2] = Some(64);
        let save = a.line(&form(), values, &a.network, false).unwrap();
        assert_eq!(&save.args[2..], ["--disk", "64"]);
    }

    #[test]
    fn pending_changes_can_restart_without_resending_values_and_a_failed_apply_exposes_its_error() {
        let mut json = sample();
        json["pending"] = json!(true);
        json["operation"] = json!({"state":"failed","error":"disk busy"});
        let a = Allocation::read(&json).unwrap();
        assert_eq!(a.error.as_deref(), Some("disk busy"));
        let values = a.values.map(Some);
        assert!(a.line(&form(), values, &a.network, false).is_none());
        assert_eq!(
            &a.line(&form(), values, &a.network, true).unwrap().args[2..],
            ["--apply"]
        );
    }

    #[test]
    fn only_bridged_networking_sends_a_device_listed_by_the_host() {
        let mut json = sample();
        json["host"]["networkModes"] = json!(["nat", "bridged"]);
        json["host"]["networkInterfaces"] = json!(["en0", "en1"]);
        let a = Allocation::read(&json).unwrap();
        let mut network = a.network.clone();
        network.mode = "bridged".into();
        network.device = "en1".into();
        let values = a.values.map(Some);
        assert_eq!(
            &a.line(&form(), values, &network, false).unwrap().args[2..],
            ["--network", "bridged", "--interface", "en1"]
        );
        network.device = "unknown".into();
        assert!(a.line(&form(), values, &network, false).is_none());
        network.mode = "mirrored".into();
        assert!(a.line(&form(), values, &network, true).is_none());
    }
}
