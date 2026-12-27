use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use super::Mock;
use crate::commands::{End, Exit, Line, Output, Stop, Table};
use crate::host::Host;
use serde_json::json;

pub(super) fn tables() -> HashMap<String, Table> {
    [
        ("network list", "ID\tNAME\tSUBNET\tGATEWAY\tINTERNET\tUPLINK\nn1\tsandbox\t172.31.240.0/24\t172.31.240.1\tyes\tauto\nn2\tlab\t172.31.0.0/24\t172.31.0.1\tno\tauto"),
        ("image list", "ALIAS\tVERSION\tINSTALLED\tMIN_DISK_GIB\tPACKAGE\nubuntu-26.04\t26.04\tyes\t2\tstaged\ndebian-13\t13\tyes\t2\tstaged\nfedora-42\t42\tyes\t2\tstaged\nalpine-3.24.1\t3.24.1\tno\t1\tavailable\nrocky-9.8\t9.8\tno\t2\tavailable"),
        ("volume list", "ID\tNAME\tSIZE_GIB\tSTATE\tVM\tMOUNT\nv1\tdata\t20\tattached\t1\t/data\nv2\tcache\t8\tavailable\t-\t-\nv3\tbackup\t100\tavailable\t-\t-"),
        ("pool list", "ID\tNAME\tIMAGE\tREADY/MIN\tLEASED\tMEMBERS/MAX\tLEASE_TTL_S\np1\tworkers\tubuntu-26.04\t2/2\t1\t3/5\t600"),
        ("pool leases", "ID\tSTATE\tVM\tIPV4\tEXPIRES_AT_MS\nl1\tactive\tworker-1\t172.31.240.12\t1798416000000"),
        ("schedule list", "ID\tNAME\tVM\tACTION\tENABLED\tNEXT_RUN_UTC\tLAST_STATUS\ns1\tmorning\t1\tStart\ttrue\t2026-12-28T00:00:00+00:00\tSucceeded"),
        ("host list", "NAME\tURL\tCURRENT\noffice\thttps://office.example.com:5523\t"),
    ].into_iter().filter_map(|(name, text)| {
        Table::read(name,text,"").ok().map(|table| (name.into(),table))
    }).collect()
}

impl Mock {
    pub fn lines(&self) -> Vec<Line> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn folders(&self) -> Result<serde_json::Value, String> {
        let snapshot = self.snapshot().map_err(|e| format!("{e:?}"))?;
        let folders: Vec<_> = snapshot.folders.iter().map(|f| {
            let name = snapshot.vms.iter().find(|vm| vm.id == f.vm_id).map_or("",|vm| &vm.name);
            json!({"folder":f.folder, "sandbox":name,"vmId":f.vm_id,"state":f.state,"text":f.text})
        }).collect();
        Ok(json!({"folders":folders}))
    }

    pub(super) fn sample_table(&self, path: &str) -> Result<Table, String> {
        if path == "folder list" {
            return Table::read(path, &self.folders()?.to_string(), "");
        }
        if path == "vm list" {
            let mut text = "ID\tNAME\tSTATE\tTEMPLATE\tVCPU\tRAM_MIB\tDISK_GIB\tIPV4\n".to_owned();
            for vm in self.snapshot().map_err(|e| format!("{e:?}"))?.vms {
                let state = format!("{:?}", vm.state).to_ascii_lowercase();
                let ip = if vm.state.can_start() {
                    "-"
                } else {
                    vm.ipv4.as_deref().unwrap_or("-")
                };
                text.push_str(&format!(
                    "{}\t{}\t{state}\t{}\t{}\t{}\t{}\t{ip}\n",
                    vm.id, vm.name, vm.template, vm.cpu, vm.ram, vm.disk_gb
                ));
            }
            return Table::read(path, &text, "");
        }
        self.tables
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .cloned()
            .ok_or_else(|| path.into())
    }

    pub(super) fn sample_run(&self, line: &Line, stop: &Stop, send: &mut dyn FnMut(Output)) -> End {
        let start = Instant::now();
        let end = |exit| End {
            exit,
            elapsed: start.elapsed(),
        };
        let asked = self.open_command(line);
        while self.hold.load(Ordering::Acquire) && !stop.asked() {
            thread::sleep(Duration::from_millis(10));
        }
        let code = *self.exit_code.lock().unwrap_or_else(|e| e.into_inner());
        let json = line.args.iter().any(|s| s == "--json");
        let mut say = |text: String| {
            send(Output {
                text,
                removed: false,
            })
        };
        if asked.is_ok() && line.path == "image import" {
            let alias = line
                .args
                .last()
                .map(|s| s.replace(':', "-"))
                .unwrap_or_default();
            for i in 0..40 {
                if stop.asked() {
                    return end(Exit::Stopped);
                }
                if !json && (i == 0 || i == 20) {
                    let log = if i == 0 { "" } else { "    Unpacking layers\n" };
                    say(format!(
                        "OCI import {alias}: running\n  log:\n    Pulling {alias}\n{log}"
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        if stop.asked() {
            return end(Exit::Stopped);
        }
        let answer = asked.and_then(|()| {
            if code.is_some_and(|n| n != 0) {
                return Ok(String::new());
            }
            self.answer(line, json)
        });
        let (text, default) = match answer {
            Ok(text) => (text, 0),
            Err(error) => (error, 1),
        };
        say(text);
        end(Exit::Code(code.unwrap_or(default)))
    }
}

pub(super) fn document(path: &str, table: &Table) -> serde_json::Value {
    if path == "host list" {
        let mut hosts = json!({});
        let mut current = None;
        for row in &table.items {
            hosts[&row.choice.name] = json!({"url":row.choice.detail});
            if table.get(row, "CURRENT") == "*" {
                current = Some(&row.choice.name);
            }
        }
        return json!({"current_host":current,"hosts":hosts});
    }
    let mut rows = Vec::new();
    for row in &table.items {
        let get = |key| table.get(row, key);
        let number = |key| get(key).parse::<u64>().ok();
        let optional = |key| (!get(key).is_empty()).then(|| get(key));
        let id = get("ID");
        let name = get("NAME");
        let state = get("STATE");
        let value = match path {
            "vm list" => {
                json!({"id":id,"name":name,"state":state,"template":get("TEMPLATE"),"cpu":number("VCPU"),"ram":number("RAM_MIB"),"diskGb":number("DISK_GIB"),"ipv4":optional("IPV4")})
            }
            "volume list" => {
                json!({"id":id,"name":name,"state":state,"sizeGib":number("SIZE_GIB"),"storageRoot":"default","attachedVmId":optional("VM"),"mountPath":optional("MOUNT")})
            }
            "network list" => {
                json!({"id":id,"name":name,"subnetCidr":get("SUBNET"),"gateway":get("GATEWAY"),"internetEnabled":get("INTERNET")=="yes","uplink":optional("UPLINK")})
            }
            "schedule list" => {
                json!({"id":id,"name":name,"vmId":get("VM"),"action":get("ACTION").to_lowercase(),"enabled":get("ENABLED")=="true"})
            }
            "image list" => {
                json!({"alias":get("ALIAS"),"version":get("VERSION"),"installed":get("INSTALLED")=="yes","packageStaged":get("PACKAGE")=="staged","minDiskGb":number("MIN_DISK_GIB")})
            }
            "pool list" => {
                json!({"id":id,"name":name,"template":get("IMAGE"),"leaseTtlSeconds":number("LEASE_TTL_S")})
            }
            "pool leases" => {
                json!({"id":id,"state":state,"vmId":get("VM"),"expiresAtMs":number("EXPIRES_AT_MS")})
            }
            _ => continue,
        };
        rows.push(value);
    }
    serde_json::Value::Array(rows)
}
