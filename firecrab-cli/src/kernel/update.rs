use super::{ApiClient, KernelResponse, VmResponse, numbers, release};
use crate::api_client::VM_STOP_TIMEOUT;
use crate::vm::{START_TIMEOUT, wait_until_running};
use firecrab_api_types::{
    ImageInstallStatus, KernelInstallResponse, UpdateVmKernelRequest, VmState,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Update<'a> {
    client: &'a ApiClient,
    json: bool,
    restart: bool,
    interrupt: Arc<Mutex<Interrupt>>,
}

#[derive(Default)]
struct Interrupt {
    requested: bool,
    restarting: Option<String>,
}

impl Interrupt {
    fn request(&mut self) {
        if self.requested {
            if let Some(name) = &self.restarting {
                eprintln!(
                    "Exiting now. The service will finish any start it has accepted for {name}."
                );
            }
            std::process::exit(130);
        }
        self.requested = true;
        if let Some(name) = &self.restarting {
            eprintln!(
                "Finishing the restart of {name}. Skipping the remaining sandboxes. Press Ctrl+C again to exit now."
            );
        } else {
            eprintln!(
                "Cancelling the update. Skipping the remaining sandboxes. Press Ctrl+C again to exit now."
            );
        }
    }
}

pub(super) fn run(
    client: &ApiClient,
    names: Vec<String>,
    all: bool,
    version: Option<String>,
    restart: bool,
    json: bool,
) -> Result<(), String> {
    let update = Update {
        client,
        json,
        restart,
        interrupt: Arc::default(),
    };
    // The window on Windows has no console to deliver Ctrl+C to the child.
    #[cfg(windows)]
    if json && std::env::var_os("FIRECRAB_KERNEL_CANCEL_STDIN").is_some() {
        let interrupt = update.interrupt.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_ok() && line.trim() == "cancel" {
                interrupt
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .request();
            }
        });
    }
    // A second interrupt must reach us even during a blocking HTTP request.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    std::thread::scope(|scope| {
        let (stop, mut done) = tokio::sync::oneshot::channel::<()>();
        let interrupt = &update.interrupt;
        scope.spawn(move || {
            runtime.block_on(async {
                loop {
                    tokio::select! {
                        Ok(()) = tokio::signal::ctrl_c() => {
                            interrupt.lock().unwrap_or_else(|p| p.into_inner()).request();
                        }
                        _ = &mut done => break,
                    }
                }
            })
        });
        let result = update.apply(names, all, version);
        drop(stop);
        result
    })
}

impl Update<'_> {
    fn emit(&self, event: Value, message: &str) {
        if self.json {
            println!("{event}");
        } else {
            println!("{message}");
        }
    }

    fn fail(&self, id: Option<uuid::Uuid>, name: &str, reason: &str) {
        self.emit(
            json!({"step":"failed","id":id,"sandbox":name,"reason":reason}),
            &format!("{name} failed - {reason}"),
        );
    }

    fn cancelled(&self) -> bool {
        self.interrupt
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .requested
    }

    fn select(&self, names: Vec<String>, all: bool) -> Result<(Vec<VmResponse>, bool), String> {
        let vms: Vec<VmResponse> = self.client.get("/api/vms").map_err(|e| e.to_string())?;
        if all {
            return Ok((
                vms.into_iter()
                    .filter(|vm| vm.kernel_updatable == Some(true))
                    .collect(),
                false,
            ));
        }
        let mut selected = Vec::<VmResponse>::new();
        let mut failed = false;
        for name in names {
            let mut matches = vms
                .iter()
                .filter(|vm| vm.name == name || vm.id.to_string() == name);
            let (id, label, problem) = match (matches.next(), matches.next()) {
                (None, _) => {
                    let id = name.parse::<uuid::Uuid>().ok();
                    (
                        id,
                        if id.is_some() {
                            "Sandbox"
                        } else {
                            name.as_str()
                        },
                        "Sandbox not found",
                    )
                }
                (_, Some(_)) => (
                    None,
                    name.as_str(),
                    "Several sandboxes have this name. Use the ID",
                ),
                (Some(vm), None) if vm.kernel_updatable != Some(true) => (
                    Some(vm.id),
                    vm.name.as_str(),
                    "This sandbox has a fixed kernel",
                ),
                (Some(vm), None) => {
                    if !selected.iter().any(|item| item.id == vm.id) {
                        selected.push(vm.clone());
                    }
                    continue;
                }
            };
            self.fail(id, label, problem);
            failed = true;
        }
        Ok((selected, failed))
    }

    fn apply(
        &self,
        names: Vec<String>,
        all: bool,
        requested: Option<String>,
    ) -> Result<(), String> {
        let (mut changes, mut failed) = self.select(names, all)?;
        if changes.is_empty() {
            return self.finish(false, failed);
        }
        let rows: Vec<KernelResponse> =
            self.client.get("/api/kernels").map_err(|e| e.to_string())?;
        let newest = rows
            .iter()
            .find(|row| row.newest)
            .map(|row| row.version.as_str());
        let version = release(
            requested
                .as_deref()
                .or(newest)
                .ok_or("No active kernel is available")?,
        )?;
        let installed = rows
            .iter()
            .any(|row| row.version == version && row.installed);
        changes.retain(|vm| {
            let older = numbers(&version) < vm.kernel_version.as_deref().and_then(numbers);
            if older && requested.is_none() {
                return false;
            }
            if older && !installed {
                self.fail(
                    Some(vm.id),
                    &vm.name,
                    "Install this older kernel before choosing it",
                );
                failed = true;
                return false;
            }
            if vm.kernel_next.as_ref() == Some(&version) {
                return self.restart && vm.state == VmState::Running;
            }
            vm.kernel_version.as_ref() != Some(&version) || vm.kernel_next.is_some()
        });
        if changes.is_empty() {
            return self.finish(false, failed);
        }
        if !installed && let Err(reason) = self.install(&version) {
            self.emit(
                json!({"step":"failed","kernel":version,"reason":reason}),
                &reason,
            );
            return Err("Kernel download did not complete".into());
        }
        for vm in changes {
            if self.cancelled() {
                return Err("Kernel update interrupted".into());
            }
            match self.change(&vm, &version) {
                Ok(back) => failed |= back,
                Err(error) => {
                    self.fail(Some(vm.id), &vm.name, &error);
                    failed = true;
                }
            }
        }
        self.finish(true, failed)
    }

    fn finish(&self, changed: bool, failed: bool) -> Result<(), String> {
        if failed {
            return Err("Some sandboxes could not use the selected kernel".into());
        }
        if !changed {
            self.emit(json!({"step":"done","changed":false}), "Nothing to update");
        }
        Ok(())
    }

    fn install(&self, version: &str) -> Result<(), String> {
        if self.cancelled() {
            return Err("Kernel update interrupted".into());
        }
        let path = format!("/api/kernels/{version}/install");
        let mut job: KernelInstallResponse =
            self.client.post_empty(&path).map_err(|e| e.to_string())?;
        let owned = job.started_by_request == Some(true);
        let attempt = job.started_at_ms;
        let mut progress = None;
        loop {
            let bytes = (job.downloaded_bytes, job.total_bytes);
            if progress != Some(bytes)
                && (job.downloaded_bytes.is_some() || job.status == ImageInstallStatus::Running)
            {
                let downloaded = job.downloaded_bytes.unwrap_or(0);
                let total = job
                    .total_bytes
                    .map(|n| format!(" / {n}"))
                    .unwrap_or_default();
                self.emit(json!({"step":"download","downloadedBytes":downloaded,"totalBytes":job.total_bytes}),
                    &format!("Downloading {version}  {downloaded}{total} bytes"));
                progress = Some(bytes);
            }
            match job.status {
                ImageInstallStatus::Succeeded => return Ok(()),
                ImageInstallStatus::Running => {}
                ImageInstallStatus::Cancelled => return Err("Kernel download cancelled".into()),
                _ => return Err(format!("Could not install kernel {version}")),
            }
            if self.cancelled() {
                if owned && let Some(start) = attempt {
                    self.client
                        .delete_json::<KernelInstallResponse>(&format!(
                            "{path}?startedAtMs={start}"
                        ))
                        .map_err(|e| e.to_string())?;
                }
                return Err("Kernel update interrupted".into());
            }
            std::thread::sleep(Duration::from_millis(250));
            job = self.client.get(&path).map_err(|e| e.to_string())?;
        }
    }

    fn change(&self, vm: &VmResponse, version: &str) -> Result<bool, String> {
        let name = &vm.name;
        let path = format!("/api/vms/{}", vm.id);
        let marked: VmResponse = self
            .client
            .put(
                &format!("{path}/kernel"),
                &UpdateVmKernelRequest {
                    version: Some(version.to_owned()),
                },
            )
            .map_err(|e| e.to_string())?;
        if !self.restart || marked.state != VmState::Running {
            self.emit(
                json!({"step":"done","id":vm.id,"sandbox":name,"kernel":version,"next":true}),
                &format!("{name} will use {version} at the next start"),
            );
            return Ok(false);
        }
        {
            let mut interrupt = self.interrupt.lock().unwrap_or_else(|p| p.into_inner());
            if interrupt.requested {
                return Err("Restart cancelled. The choice applies at the next start".into());
            }
            interrupt.restarting = Some(name.clone());
        }
        let result = self.restart_vm(vm, &path, version);
        self.interrupt
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .restarting = None;
        result
    }

    fn restart_vm(&self, vm: &VmResponse, path: &str, version: &str) -> Result<bool, String> {
        let name = &vm.name;
        self.emit(
            json!({"step":"restart","id":vm.id,"sandbox":name}),
            &format!("Restarting {name}"),
        );
        let stopped: VmResponse = self
            .client
            .post_empty_at_least(&format!("{path}/stop"), VM_STOP_TIMEOUT)
            .map_err(|e| e.to_string())?;
        if stopped.state != VmState::Stopped {
            return Err("The sandbox did not stop".into());
        }
        let starting = self
            .client
            .post_empty(&format!("{path}/start"))
            .map_err(|e| e.to_string())?;
        self.emit(
            json!({"step":"check","id":vm.id,"sandbox":name}),
            &format!("Checking {name}"),
        );
        let running =
            wait_until_running(self.client, starting, START_TIMEOUT).map_err(|e| e.to_string())?;
        let current = running
            .kernel_version
            .as_deref()
            .ok_or("Missing kernel version")?;
        if current == version {
            self.emit(
                json!({"step":"done","id":vm.id,"sandbox":name,"kernel":current}),
                &format!("{name} updated to {current}"),
            );
            return Ok(false);
        }
        let Some(refused) = running.kernel_refused.filter(|r| r.version == version) else {
            return Err(format!(
                "The sandbox started with {current} instead of {version}"
            ));
        };
        self.emit(json!({"step":"back","id":vm.id,"sandbox":name,"kernel":current,"refused":version,"reason":refused.reason,"atMs":refused.at_ms}),
            &format!("{name} went back to {current} ({})", refused.reason));
        Ok(true)
    }
}
