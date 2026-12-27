use serde_json::json;

use super::Mock;
use super::answers::{option, pretty};
use crate::commands::{Line, Table};
use crate::host::Folder;

impl Mock {
    pub(super) fn folder_answer(&self, line: &Line, folder: &str) -> Result<String, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = state.as_mut().map_err(|e| format!("{e:?}"))?;
        let id = option(line, "--sandbox");
        let vm = snapshot
            .vms
            .iter()
            .find(|vm| id.is_empty() || vm.id == id)
            .ok_or_else(|| format!("unknown VM {id}"))?;
        Ok(match line.path.as_str() {
            "folder add" => {
                snapshot.folders.push(Folder {
                    folder: folder.into(),
                    vm_id: vm.id.clone(),
                    state: "upToDate".into(),
                    text: "up to date".into(),
                    conflicts: Vec::new(),
                    more_conflicts: 0,
                });
                "up to date".into()
            }
            "folder remove" => {
                snapshot
                    .folders
                    .retain(|f| f.folder != std::path::Path::new(folder) || f.vm_id != vm.id);
                format!(
                    "Disconnected {folder} from {}. The files stay on both sides.",
                    vm.name
                )
            }
            _ => {
                let mut files = Vec::new();
                for row in &mut snapshot.folders {
                    if row.vm_id != vm.id {
                        continue;
                    }
                    row.conflicts.retain(|conflict| {
                        if row.folder == std::path::Path::new(folder)
                            || row.folder.join(&conflict.path) == std::path::Path::new(folder)
                        {
                            files.push(conflict.path.clone());
                            return option(line, "--keep").is_empty();
                        }
                        true
                    });
                }
                files.join("\n")
            }
        })
    }

    pub(super) fn schedule(
        &self,
        table: &mut Table,
        line: &Line,
        id: &str,
    ) -> Result<String, String> {
        let path = line.path.as_str();
        if path == "schedule runs" {
            return Ok("[]".into());
        }
        let id = match path {
            "schedule create" => self.next_id("s"),
            "schedule update" => {
                table.items.retain(|item| item.choice.value != id);
                id.to_owned()
            }
            _ => id.to_owned(),
        };
        if matches!(path, "schedule create" | "schedule update") {
            let enabled = !line.args.iter().any(|a| a == "--disabled");
            table.push(
                "schedule list",
                vec![
                    id.clone(),
                    option(line, "--name").into(),
                    option(line, "--vm").into(),
                    option(line, "--action").into(),
                    enabled.to_string(),
                    option(line, "--at").into(),
                    String::new(),
                ],
            );
        }
        let row = table
            .items
            .iter_mut()
            .find(|item| item.choice.value == id)
            .ok_or_else(|| format!("unknown schedule {id}"))?;
        if matches!(path, "schedule enable" | "schedule disable") {
            row.cells[4] = (path == "schedule enable").to_string();
        }
        Ok(pretty(
            json!({"id":id,"name":row.choice.name,"vmId":row.cells[2],"action":row.cells[3].to_lowercase(),"enabled":row.cells[4]=="true"}),
        ))
    }

    pub(super) fn pool(
        &self,
        table: &mut Table,
        line: &Line,
        id: &str,
        json: bool,
    ) -> Result<String, String> {
        let id = if line.path == "pool create" {
            let id = self.next_id("p");
            let min = option(line, "--min-ready");
            let max = option(line, "--max-size");
            let ttl = option(line, "--lease-ttl");
            table.push(
                "pool list",
                vec![
                    id.clone(),
                    option(line, "--name").into(),
                    option(line, "--template").into(),
                    format!("0/{min}"),
                    "0".into(),
                    format!("0/{max}"),
                    if ttl.is_empty() { "600" } else { ttl }.into(),
                ],
            );
            id
        } else {
            id.into()
        };
        let row = table
            .items
            .iter_mut()
            .find(|item| item.choice.value == id)
            .ok_or_else(|| format!("unknown pool {id}"))?;
        if line.path == "pool update" {
            for (index, key) in [(3, "--min-ready"), (5, "--max-size")] {
                let size = option(line, key);
                if !size.is_empty()
                    && let Some((current, _)) = row.cells[index].split_once('/')
                {
                    row.cells[index] = format!("{current}/{size}");
                }
            }
            let ttl = option(line, "--lease-ttl");
            if !ttl.is_empty() {
                row.cells[6] = ttl.into();
            }
        }
        let minimum = row.cells[3].split('/').next_back().unwrap_or_default();
        let maximum = row.cells[5].split('/').next_back().unwrap_or_default();
        let name = &row.choice.name;
        let image = &row.cells[2];
        let ttl = &row.cells[6];
        Ok(if json {
            pretty(
                json!({"id":id,"name":name,"template":image,"minReady":minimum.parse::<u32>().ok(),"maxSize":maximum.parse::<u32>().ok(),"leaseTtlSeconds":ttl.parse::<u32>().ok()}),
            )
        } else {
            format!(
                "pool {id}\n  name:      {name}\n  image:     {image}\n  resources: 1 vCPU, 512 MiB RAM, 2 GiB disk\n  network:   n1\n  sizing:    {minimum} ready minimum, {maximum} members maximum\n  lease ttl: {ttl}s\n  members:"
            )
        })
    }
}
