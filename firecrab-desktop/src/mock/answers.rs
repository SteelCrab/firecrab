use serde_json::{Value, json};

use super::{Mock, vm};
use crate::commands::{Line, Table};
use crate::host::{Host, VmState};

const DIGEST: &str = "sha256:6b1c1e0f3a3f0a5f8a7a4f0f0d9d6f3e2b1a09182736455463728190a0b0d20f";

pub(super) fn pretty(value: Value) -> String {
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

fn cells(values: &[String]) -> String {
    values
        .iter()
        .map(|s| if s.is_empty() { "-" } else { s.as_str() })
        .collect::<Vec<_>>()
        .join("\t")
}

fn list(path: &str, table: &Table, json: bool) -> String {
    if json {
        return pretty(super::commands::document(path, table));
    }
    if path == "host list" && table.items.is_empty() {
        return "no saved hosts (run `firecrab host add`)".into();
    }
    let mut text = table
        .columns
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join("\t");
    for row in &table.items {
        text.push('\n');
        text.push_str(&cells(&row.cells));
    }
    text
}

pub(super) fn option<'a>(line: &'a Line, name: &str) -> &'a str {
    for pair in line.args.windows(2) {
        if pair[0] == name {
            return &pair[1];
        }
    }
    line.args
        .iter()
        .find_map(|s| s.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_default()
}

impl Mock {
    pub(super) fn next_id(&self, prefix: &str) -> String {
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{prefix}{n}")
    }

    pub(super) fn answer(&self, line: &Line, json: bool) -> Result<String, String> {
        let path = line.path.as_str();
        let arg = line.args.last().map_or("", String::as_str);
        if path == "folder list" && json {
            return Ok(self.folders()?.to_string());
        }
        if path.ends_with(" list") || path == "pool leases" {
            return Ok(list(path, &self.sample_table(path)?, json));
        }
        if path == "image inspect" {
            let (name, version) = arg.rsplit_once(':').unwrap_or((arg, "latest"));
            let alias = format!("{name}-{version}");
            return Ok(if json {
                pretty(
                    json!({"alias":alias,"registry":"docker.io","repository":format!("library/{name}"),
                    "version":version,"digest":DIGEST,"architecture":"arm64","immutable":false,"singlePlatform":false}),
                )
            } else {
                format!(
                    "OCI IMAGE {alias}\n  registry:        docker.io\n  repository:      library/{name}\n  version:         {version}\n  digest:          {DIGEST}\n  architecture:    arm64\n  immutable:       no\n  single platform: no\n"
                )
            });
        }
        if path.starts_with("vm ") {
            return self.vm_answer(line, json);
        }
        if path.starts_with("folder ") {
            return self.folder_answer(line, arg);
        }
        let mut tables = self.tables.lock().unwrap_or_else(|e| e.into_inner());
        let (root, action) = path.split_once(' ').unwrap_or((path, ""));
        let list = format!("{root} list");
        let name = option(line, "--name");
        if action == "delete" {
            if let Some(table) = tables.get_mut(&list) {
                table.items.retain(|item| item.choice.value != arg);
            }
            return Ok(if json || root == "schedule" {
                pretty(json!({"deleted":arg}))
            } else if root == "pool" {
                format!("deleting pool {arg}; its members are being removed")
            } else {
                format!("deleted {root} {arg}")
            });
        }
        let Some(table) = tables.get_mut(&list) else {
            return Ok(super::service::answer(line, json));
        };
        match root {
            "volume" => return self.volume(table, line, action, arg, json),
            "pool" if !matches!(action, "acquire" | "release") => {
                return self.pool(table, line, arg, json);
            }
            "schedule" => return self.schedule(table, line, arg),
            "host" => return hosts(table, line, arg, json),
            _ => {}
        }
        if root == "pool" {
            let state = if action == "acquire" {
                "active"
            } else {
                "released"
            };
            if let Some(leases) = tables.get_mut("pool leases")
                && let Some(row) = leases.items.first_mut()
            {
                row.cells[1] = state.into();
            }
            return Ok(if json {
                pretty(json!({"id":"l1","state":state,"vmId":"worker-1"}))
            } else {
                format!(
                    "lease l1\n  state:   {state}\n  vm:      worker-1\n  ipv4:    172.31.240.12\n  expires: 1798416000000 (unix ms)"
                )
            });
        }
        if path == "network create" {
            let id = self.next_id("n");
            let name = if name.is_empty() { arg } else { name };
            let subnet = match option(line, "--subnet") {
                "" => option(line, "--subnet-cidr"),
                s => s,
            };
            let gateway = subnet
                .rsplit_once('.')
                .map(|(s, _)| format!("{s}.1"))
                .unwrap_or_default();
            table.push(
                &list,
                vec![
                    id.clone(),
                    name.into(),
                    subnet.into(),
                    gateway.clone(),
                    "yes".into(),
                    "auto".into(),
                ],
            );
            return Ok(if json {
                pretty(json!({"id":id,"name":name,"subnetCidr":subnet,"gateway":gateway}))
            } else {
                format!("created network {id} ({name}, {subnet}, gateway {gateway})")
            });
        }
        import(table, path, arg, json)
    }

    fn volume(
        &self,
        table: &mut Table,
        line: &Line,
        action: &str,
        arg: &str,
        json: bool,
    ) -> Result<String, String> {
        if action == "create" {
            table.push(
                "volume list",
                vec![
                    self.next_id("v"),
                    arg.into(),
                    option(line, "--size").into(),
                    "available".into(),
                    String::new(),
                    String::new(),
                ],
            );
        }
        let row = table
            .items
            .iter_mut()
            .find(|i| i.choice.value == arg || i.choice.name == arg)
            .ok_or_else(|| format!("unknown volume {arg}"))?;
        if matches!(action, "attach" | "detach") {
            let target = if action == "attach" {
                option(line, "--vm")
            } else {
                &row.cells[4]
            };
            if self.snapshot().is_ok_and(|s| {
                s.vms
                    .iter()
                    .any(|vm| vm.id == target && !vm.state.can_start())
            }) {
                return Err(format!(
                    "error: the VM must be stopped before a volume can be {action}ed"
                ));
            }
            row.cells[3] = if action == "attach" {
                "attached"
            } else {
                "available"
            }
            .into();
            row.cells[4] = option(line, "--vm").into();
            row.cells[5] = option(line, "--mount-path").into();
        }
        Ok(if json {
            pretty(
                json!({"id":row.choice.value,"name":row.choice.name,"sizeGib":row.cells[2].parse::<u32>().ok(),"state":row.cells[3],"attachedVmId":row.cells[4],"mountPath":row.cells[5]}),
            )
        } else {
            cells(&row.cells)
        })
    }

    fn vm_answer(&self, line: &Line, json: bool) -> Result<String, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = state.as_mut().map_err(|e| format!("{e:?}"))?;
        let path = line.path.as_str();
        let mut id = line.args.last().cloned().unwrap_or_default();
        if matches!(path, "vm create" | "vm run") {
            id = self.next_id("vm-");
            snapshot.vms.push(vm(
                &id,
                option(line, "--name"),
                option(line, "--template"),
                if path == "vm run" {
                    VmState::Running
                } else {
                    VmState::Created
                },
            ));
        }
        if path == "vm delete" {
            snapshot.vms.retain(|vm| vm.id != id);
            return Ok(if json {
                pretty(json!({"deleted":id}))
            } else {
                format!("deleted VM {id}")
            });
        }
        let vm = snapshot
            .vms
            .iter_mut()
            .find(|vm| vm.id == id)
            .ok_or_else(|| format!("unknown VM {id}"))?;
        match path {
            "vm start" | "vm resume" => vm.state = VmState::Running,
            "vm stop" => vm.state = VmState::Stopped,
            "vm pause" => vm.state = VmState::Paused,
            "vm logs" => {
                return Ok(if json {
                    pretty(json!({"consoleLog":"login:","truncated":false}))
                } else {
                    "login:".into()
                });
            }
            _ => {}
        }
        let state = format!("{:?}", vm.state).to_ascii_lowercase();
        if json {
            return Ok(pretty(
                json!({"id":id,"name":vm.name,"state":state,"template":vm.template,"cpu":vm.cpu,"ram":vm.ram,"diskGb":vm.disk_gb}),
            ));
        }
        Ok(format!(
            "VM {id}\n  name:      {}\n  state:     {state}\n  template:  {}\n  resources: {} vCPU, {} MiB RAM, {} GiB disk\n  network:   n1\n  ipv4:      {}\n  egress:    internet\n  storage:   default",
            vm.name,
            vm.template,
            vm.cpu,
            vm.ram,
            vm.disk_gb,
            vm.ipv4.as_deref().unwrap_or("-")
        ))
    }
}

fn hosts(table: &mut Table, line: &Line, arg: &str, json: bool) -> Result<String, String> {
    let add = line.path == "host add";
    let name = if add {
        &line.args[line.args.len() - 2]
    } else {
        arg
    };
    let current = line.path == "host use" || (add && line.args.iter().any(|s| s == "--use"));
    if add {
        table.push("host list", vec![name.into(), arg.into(), String::new()]);
    }
    if current {
        for item in &mut table.items {
            item.cells[2] = if item.choice.name == name { "*" } else { "" }.into();
        }
    }
    Ok(match line.path.as_str() {
        "host add" => format!(
            "added {name} -> {arg}{}",
            if current { " (current)" } else { "" }
        ),
        "host use" => format!("current host is now {name}"),
        "host remove" => {
            table.items.retain(|item| item.choice.name != name);
            format!("removed {name}")
        }
        _ => {
            let selected = table.items.iter().find(|i| {
                i.choice.name == name || (matches!(name, "show" | "--json") && i.cells[2] == "*")
            });
            let (name, url) = selected.map_or(("local", "http://127.0.0.1:5523"), |i| {
                (i.choice.name.as_str(), i.choice.detail.as_str())
            });
            if json {
                pretty(json!({"name":name,"url":url,"reachable":true}))
            } else {
                format!(
                    "{name}\t{url}\treachable\tload 0.22\tmemory 1024/4096 MiB available\tuptime 120s"
                )
            }
        }
    })
}

fn import(table: &mut Table, path: &str, arg: &str, json: bool) -> Result<String, String> {
    let alias = arg.replace(':', "-");
    if path == "image import" {
        if let Some(item) = table.items.iter_mut().find(|i| i.choice.value == alias) {
            item.cells[2] = "yes".into();
        } else {
            let version = arg.split(':').next_back().unwrap_or_default();
            table.push(
                "image list",
                vec![
                    alias.clone(),
                    version.into(),
                    "yes".into(),
                    "2".into(),
                    "staged".into(),
                ],
            );
        }
    }
    Ok(if json {
        pretty(json!({"alias":alias,"status":"succeeded","log":"Installed"}))
    } else {
        format!(
            "OCI import {alias}: succeeded\n  log:\n    Pulling {alias}\n    Unpacking layers\n    Installed\n"
        )
    })
}
