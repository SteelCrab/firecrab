use super::*;
use crate::host::CONTAINER_KERNEL;
use crate::words::Words;

#[derive(Serialize)]
pub struct Card {
    pub version: String,
    pub update: Option<String>,
    pub containers: bool,
    #[serde(rename = "containerPending")]
    pub container_pending: Option<String>,
    pub pending: Option<String>,
    pub updated: bool,
    pub foot: Option<Foot>,
}

#[derive(Default, Serialize)]
pub struct Foot {
    pub token: u64,
    pub title: String,
    pub detail: String,
    pub accept: Option<&'static str>,
    pub later: bool,
    pub deleting: bool,
    pub meter: Option<imports::Meter>,
    pub cancel: bool,
    pub log: Option<String>,
    pub error: bool,
}

impl Foot {
    pub(crate) fn blocking(&self) -> bool {
        self.accept.is_some() || self.meter.is_some()
    }
}

#[derive(Serialize)]
pub struct Row {
    pub version: String,
    pub newest: bool,
    pub users: Vec<User>,
    pub size: String,
    pub status: &'static str,
    pub remove: bool,
    pub update: bool,
    pub distribution: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub rows: Vec<Row>,
    pub auto: Option<bool>,
    pub editable: bool,
    pub notice: Option<&'static str>,
    pub foot: Option<Foot>,
    pub can_update: bool,
    pub current: bool,
    pub used: String,
    pub clean: Option<String>,
}

impl Job {
    fn meter(&self, w: Words) -> imports::Meter {
        let mut fraction = Some(1.);
        let mut percent = String::new();
        let text = match &self.event {
            Some(Event::Download {
                downloaded_bytes,
                total_bytes,
            }) => {
                let done = *downloaded_bytes;
                let amount = imports::transfer(w, done, *total_bytes, self.reading);
                fraction = total_bytes
                    .filter(|n| *n > 0)
                    .map(|n| done.min(n) as f32 / n as f32);
                if let Some(f) = fraction {
                    percent = format!("{:.0}%", 100. * f);
                }
                format!("{} · {amount}", w.t("simages.kernel"))
            }
            Some(Event::Restart { id, sandbox }) | Some(Event::Check { id, sandbox }) => {
                let text = w.t(if matches!(self.event, Some(Event::Restart { .. })) {
                    "scene.update.restart"
                } else {
                    "kernels.check"
                });
                if self.plan.targets.len() > 1
                    && let Some(t) = self.plan.target(id.as_deref(), sandbox)
                {
                    format!("{} · {text}", t.name)
                } else {
                    text.into()
                }
            }
            _ => w
                .t(match self.plan.scope {
                    Scope::Remove(_) => "state.deleting",
                    Scope::Auto(_) => "word.loading",
                    _ => "simages.finishing",
                })
                .into(),
        };
        imports::Meter {
            text,
            fraction,
            percent,
            working: !matches!(self.event, Some(Event::Download { .. })),
        }
    }
}

impl Session {
    pub(crate) fn container_update(&self, id: &str) -> bool {
        self.vm(id)
            .and_then(|v| self.kernel_card(v))
            .is_some_and(|c| c.containers)
    }

    pub(crate) fn container_pending(&self, id: &str) -> Option<String> {
        self.vm(id)
            .and_then(|vm| self.kernel_card(vm))?
            .container_pending
    }

    pub fn kernel_card(&self, vm: &Vm) -> Option<Card> {
        let k = &self.kernels;
        if vm.kernel_updatable != Some(true) || vm.stack_managed() {
            return None;
        }
        let version = vm.kernel_version.clone()?;
        let foot = self.kernel_foot(Some(vm));
        let target = self
            .update_for(vm)
            .filter(|_| k.question.is_none() && !k.working());
        let w = self.words;
        let pending = vm
            .kernel_next
            .as_deref()
            .map(|v| w.fill("kernels.next", &[("version", v)]));
        let container_pending = pending.clone().filter(|_| {
            vm.kernel_next
                .as_deref()
                .and_then(kernel_numbers)
                .is_some_and(|v| v >= CONTAINER_KERNEL)
        });
        Some(Card {
            update: target.map(|v| w.fill("kernels.to", &[("version", v)])),
            containers: container_pending.is_none()
                && target
                    .and_then(kernel_numbers)
                    .is_some_and(|v| v >= CONTAINER_KERNEL),
            container_pending,
            pending,
            updated: k.updated.get(&vm.id) == Some(&version),
            version,
            foot,
        })
    }

    fn kernel_foot(&self, vm: Option<&Vm>) -> Option<Foot> {
        let k = &self.kernels;
        let w = self.words;
        let mut foot = Foot {
            token: k.token,
            ..Foot::default()
        };
        if let Some(job) = &k.job
            && vm.is_none_or(|v| k.busy(&v.id))
        {
            foot.meter = Some(job.meter(w));
            foot.cancel = job.cancellable();
            return Some(foot);
        }
        if let Some(plan) = &k.question {
            match (&plan.scope, vm) {
                (Scope::One(id) | Scope::Repair(id), Some(v)) if v.id == *id => {
                    foot.title = w.t("kernels.ask").into();
                    foot.later = true;
                }
                (Scope::Group(_), None) => {
                    let names = plan
                        .targets
                        .iter()
                        .filter(|t| t.running)
                        .map(|t| t.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    foot.title = w.fill("kernels.restart", &[("names", &names)]);
                }
                (Scope::Remove(_), None) => {
                    foot.title = w.fill("kernels.delete", &[("versions", &plan.files.join(", "))]);
                    foot.deleting = true;
                }
                _ => return None,
            }
            if !foot.deleting {
                foot.detail = w.t("kernels.ends").into();
                if plan
                    .targets
                    .iter()
                    .any(|t| t.running && self.writing_packages(&t.id))
                {
                    foot.detail.push(' ');
                    foot.detail.push_str(w.t("sandbox.breakage"));
                }
            }
            foot.accept = Some(w.t(if foot.later {
                "kernels.now"
            } else if foot.deleting {
                "word.delete"
            } else {
                "ai.update"
            }));
            foot.cancel = true;
            return Some(foot);
        }
        if let Some(back) = k.back.iter().find(|back| {
            !back.closed
                && vm.is_none_or(|v| v.id == back.id)
                && self.vm(&back.id).is_some_and(|row| {
                    row.kernel_version.as_ref() == Some(&back.to) && row.kernel_next.is_none()
                })
        }) {
            let row = self.vm(&back.id)?;
            foot.log = Some(back.id.clone());
            foot.title = w.fill("kernels.back", &[("from", &back.from), ("to", &back.to)]);
            if row.state == VmState::Running {
                foot.detail = w.t("kernels.running").into();
            }
            if vm.is_none() {
                foot.title = format!("{} · {}", row.name, foot.title);
            }
            return Some(foot);
        }
        if let Some(vm) = vm
            && let Some(refused) = &vm.kernel_refused
            && !k.back.iter().any(|back| back.closed && back.id == vm.id)
            && k.dismissed.get(&vm.id) != Some(&refused.at_ms)
            && vm.kernel_next.is_none()
        {
            foot.log = Some(vm.id.clone());
            foot.title = w.fill(
                "kernels.back",
                &[
                    ("from", &refused.version),
                    ("to", vm.kernel_version.as_deref()?),
                ],
            );
            return Some(foot);
        }
        let (ids, names) = k.failure.as_ref()?;
        if vm.is_some_and(|row| !ids.contains(&row.id)) {
            return None;
        }
        foot.title = w.t("kernels.failed").into();
        foot.detail.clone_from(names);
        foot.error = true;
        Some(foot)
    }

    pub fn kernel_page(&self) -> Page {
        let k = &self.kernels;
        let w = self.words;
        let online = k.list.catalog_online() == Some(true);
        let auto = k.list.auto_update;
        let editable = auto.is_some() && !k.unavailable && !k.working() && k.question.is_none();
        let mut used = 0;
        let mut unused = 0;
        let mut rows = vec![];
        for r in &k.list.kernels {
            let size = r.size_bytes.filter(|_| r.installed);
            used += size.unwrap_or(0);
            if r.removable() {
                unused += size.unwrap_or(0);
            }
            let status = if !r.sandboxes.is_empty() {
                ""
            } else if r.in_use {
                w.t("kernels.pinned")
            } else if r.installed {
                w.t("simages.unused")
            } else {
                w.t("kernels.available")
            };
            let update = editable
                && self.snapshot().is_some_and(|s| {
                    s.vms.iter().any(|v| {
                        v.kernel_version.as_ref() == Some(&r.version)
                            && self.update_for(v).is_some()
                    })
                });
            rows.push(Row {
                version: r.version.clone(),
                newest: online && r.newest && auto.is_some(),
                size: size.map(|n| imports::size(w, n)).unwrap_or_default(),
                users: r.sandboxes.clone(),
                remove: editable && r.removable(),
                update,
                status,
                distribution: false,
            });
        }
        if !k.list.distribution.is_empty() {
            rows.push(Row {
                version: w.t("kernels.distribution").into(),
                users: k.list.distribution.clone(),
                newest: false,
                size: String::new(),
                status: "",
                remove: false,
                update: false,
                distribution: true,
            });
        }
        let notice = if k.unavailable {
            Some("kernels.failed")
        } else if k.read_at.is_none() {
            Some("word.loading")
        } else if k.list.old_command {
            Some("update.hand")
        } else if auto.is_none() {
            Some("kernels.old")
        } else if rows.is_empty() {
            Some("kernels.empty")
        } else if k.list.catalog_online() == Some(false) {
            Some("kernels.offline")
        } else {
            None
        };
        let can_update = editable && self.kernel_plan(Scope::Group(None)).is_some();
        let current = online
            && editable
            && !can_update
            && k.list.target().is_some()
            && self.snapshot().is_some_and(|s| {
                s.vms
                    .iter()
                    .filter(|v| v.kernel_updatable == Some(true))
                    .all(|v| v.kernel_version.as_ref() == k.list.target().map(|r| &r.version))
            });
        Page {
            rows,
            auto,
            editable,
            notice: notice.map(|key| w.t(key)),
            foot: self.kernel_foot(None),
            can_update,
            current,
            used: w.fill("simages.used", &[("size", &imports::size(w, used))]),
            clean: k
                .list
                .kernels
                .iter()
                .any(Release::removable)
                .then(|| w.fill("kernels.clean", &[("size", &imports::size(w, unused))])),
        }
    }
}
