use super::*;
use crate::session::kernels::{Change, Event, List, Release, User};

impl Mock {
    pub fn with_kernels(self) -> Self {
        if let Ok(snapshot) = &mut *self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            for (i, vm) in snapshot.vms.iter_mut().enumerate() {
                vm.kernel_updatable = Some(i < 2);
                vm.kernel_version = ["7.3.7", "7.3.1"].get(i).map(|s| s.to_string());
            }
        }
        let kernels = [("7.3.11", 54), ("7.3.7", 53), ("7.3.4", 52), ("7.3.1", 52)]
            .into_iter()
            .map(|(version, mb)| Release {
                version: version.into(),
                catalog_online: Some(true),
                newest: version == "7.3.11",
                in_use: version == "7.3.7",
                installed: true,
                size_bytes: Some(mb * 1_000_000),
                ..Default::default()
            })
            .collect();
        *self.kernel_list.lock().unwrap_or_else(|e| e.into_inner()) = List {
            kernels,
            auto_update: Some(true),
            distribution: vec![],
            old_command: false,
        };
        self
    }

    pub(super) fn sample_kernels(&self) -> Result<List, String> {
        let mut list = self
            .kernel_list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for vm in self.snapshot().map_err(|_| String::new())?.vms {
            let user = |next| User {
                id: vm.id.clone(),
                name: vm.name.clone(),
                next,
            };
            if vm.kernel_version.is_none() && vm.kernel_updatable.is_some() {
                list.distribution.push(user(false));
            }
            for r in &mut list.kernels {
                let next = vm.kernel_next.as_ref() == Some(&r.version);
                if next || vm.kernel_version.as_ref() == Some(&r.version) {
                    r.sandboxes.push(user(next));
                    r.in_use = true;
                }
            }
        }
        Ok(list)
    }

    pub(super) fn run_kernel(
        &self,
        change: &Change,
        stop: &Stop,
        send: &mut dyn FnMut(Event),
    ) -> Result<(), String> {
        match change {
            Change::Auto(on) => {
                self.kernel_list
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .auto_update = Some(*on)
            }
            Change::Remove(versions) => {
                self.kernel_list
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .kernels
                    .retain(|r| r.in_use || !versions.contains(&r.version));
            }
            Change::Update {
                ids,
                version,
                restart,
            } => {
                if self.interactive {
                    for i in 0..=13 {
                        if stop.asked() {
                            return Err(String::new());
                        }
                        send(Event::Download {
                            downloaded_bytes: i * 1_000_000,
                            total_bytes: Some(13_000_000),
                        });
                        std::thread::sleep(Duration::from_millis(150));
                    }
                }
                for vm in self.snapshot().map_err(|_| String::new())?.vms {
                    if !ids.contains(&vm.id) || stop.asked() {
                        continue;
                    }
                    let next = !restart || vm.state != VmState::Running;
                    if !next {
                        for event in [
                            Event::Restart {
                                id: Some(vm.id.clone()),
                                sandbox: vm.name.clone(),
                            },
                            Event::Check {
                                id: Some(vm.id.clone()),
                                sandbox: vm.name.clone(),
                            },
                        ] {
                            send(event);
                            if self.interactive {
                                std::thread::sleep(Duration::from_millis(800));
                            }
                        }
                    }
                    if let Ok(s) = &mut *self.state.lock().unwrap_or_else(|e| e.into_inner())
                        && let Some(row) = s.vms.iter_mut().find(|v| v.id == vm.id)
                    {
                        if next {
                            row.kernel_next = Some(version.clone());
                        } else {
                            row.kernel_version = Some(version.clone());
                            row.kernel_next = None;
                            row.kernel_refused = None;
                        }
                    }
                    send(Event::Done {
                        id: Some(vm.id),
                        sandbox: Some(vm.name),
                        kernel: Some(version.clone()),
                        next,
                        changed: None,
                    });
                }
            }
        }
        Ok(())
    }
}
