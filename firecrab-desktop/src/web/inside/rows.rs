use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use crate::guest::{Lack, apps, podbag};
use crate::identity::container_logo as logo;
use crate::nav::{Shelf, Tab};
use crate::session::inside::{Pages, Programs, View};
use crate::words::Words;

use super::Inside;

struct Icon {
    path: String,
    image: Arc<apps::Icon>,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Icons(HashMap<String, Icon>);

impl Icons {
    fn path(&mut self, icon: &Arc<apps::Icon>) -> Option<&str> {
        let icon = match self.0.entry(icon.hash.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let mut bytes = [0; 16];
                getrandom::fill(&mut bytes).ok()?;
                entry.insert(Icon {
                    path: format!("/icon/{}", URL_SAFE_NO_PAD.encode(bytes)),
                    image: icon.clone(),
                    visible: true,
                })
            }
        };
        icon.visible = true;
        Some(&icon.path)
    }

    pub(super) fn prune(&mut self) {
        self.0.retain(|_, icon| std::mem::take(&mut icon.visible));
    }
}

impl Inside {
    pub(in crate::web) fn icon(&self, path: &str) -> Option<(&'static str, &[u8])> {
        let icon = &self.icons.0.values().find(|icon| icon.path == path)?.image;
        Some(("image/png", &icon.bytes))
    }

    pub(super) fn sandbox(&mut self, pages: &Pages, vm: &str, words: Words) -> Value {
        let mut shelf = Vec::new();
        let apps = view(pages.programs(vm, Shelf::Installed), words, |programs| {
            shelf = choices(programs, words);
            Value::Array(
                programs
                    .rows
                    .iter()
                    .map(|row| {
                        let image = row.icon.as_ref().and_then(|hash| programs.icons.get(hash));
                        app(row, image.and_then(|icon| self.icons.path(icon)), words)
                    })
                    .collect(),
            )
        });
        let pending = pages
            .pending(vm)
            .map(|row| {
                let name = &row.key.name;
                let text = progress(pages, vm, name, words);
                let id = self.events.iter().find(|e| e.key == row.key).map(|e| e.id);
                json!({"name":name,"image":row.image,"logo":logo(&row.image),
                "defaultIcon":crate::identity::Target::container(vm,name,&row.image).default.value(),
                "text":text,"install":pages.installing(vm,Some(name)),"id":id,"error":row.error})
            })
            .collect::<Vec<_>>();
        let snapshot = [
            Tab::Containers,
            Tab::Images,
            Tab::Volumes,
            Tab::Networks,
            Tab::Projects,
            Tab::Engine,
        ]
        .into_iter()
        .find_map(|tab| pages.snapshot(vm, tab).known());
        json!({
            "skipped":snapshot.map_or(0, |s|s.skipped),
            "added":pages.added(vm),"installing":pages.installing(vm,None),
            "activity":pages.activity(vm).map(|key| words.t(key)),
            "needsUpdate": pages.needs_update(vm),
            "containers": rows(pages.containers(vm), words, |row| container(row, words)),
            "images": rows(pages.images(vm), words, |i| json!({
                "name":i.name,"logo":logo(&i.name),"id":i.id,
                "bytes":i.bytes,"created":i.created,"usedBy":i.used_by,
            })),
            "volumes": rows(pages.volumes(vm), words, |v| json!({
                "name":v.name,"created":v.created,"bytes":v.bytes,"usedBy":v.used_by,
                "project":v.project,
            })),
            "networks": rows(pages.networks(vm), words, |n| json!({
                "name":n.name,"id":n.id,"subnet":n.subnet,"members":n.members,"project":n.project,
            })),
            "projects": rows(pages.projects(vm), words, |p|project(p,pages.containers(vm).known().unwrap_or_default())),
            "engine": view(pages.engine(vm), words, |e| json!({
                "version":e.version,"diskUsed":e.disk_used,"diskFree":e.disk_free,
                "limit":e.limit,"startsWithSandbox":e.starts_with_sandbox,
            })),
            "pending":pending, "apps":apps, "shelf":shelf,
            "updates":rows(pages.updates(vm), words, |update|{
                let (title,versions)=update.update_label(pages.apps(vm).known().unwrap_or_default());
                let mut row=package(update);
                row["title"]=json!(title);
                row["versions"]=json!(versions);
                row
            })
        })
    }
}

pub(super) fn lack(lack: &Lack, words: Words) -> Value {
    let action = match lack {
        Lack::Off => Some("start"),
        Lack::Starting => None,
        Lack::Podbag { .. } => Some("prepare"),
        Lack::Windows => Some("prepareWindows"),
        Lack::Kernel(_) => Some("new"),
        _ => Some("retry"),
    };
    let mut value = json!({"state":"lack","action":action,"text":lack.message(words)});
    if matches!(lack, Lack::Podbag { .. } | Lack::Windows) {
        value["button"] = json!(words.t(lack.prepare_label()));
    }
    if let Lack::Podbag { found } = lack {
        value["version"] = json!(found);
    }
    if let Some(detail) = lack.kernel_parts() {
        value["detail"] = json!(detail);
    }
    value
}

fn view<T: ?Sized>(state: View<'_, T>, words: Words, content: impl FnOnce(&T) -> Value) -> Value {
    match state {
        View::Known { what, .. } => json!({"state":"known","rows":content(what)}),
        View::Reading => json!({"state":"reading"}),
        View::Lack(reason) => lack(reason, words),
        View::Failed(text, details) => {
            json!({"state":"failed","action":"retry","text":text,"details":details})
        }
    }
}

fn rows<T>(state: View<'_, [T]>, words: Words, row: impl Fn(&T) -> Value) -> Value {
    view(state, words, |items| {
        Value::Array(items.iter().map(row).collect())
    })
}

fn ports(items: Option<&[podbag::Port]>) -> Vec<Value> {
    items
        .unwrap_or_default()
        .iter()
        .map(|port| {
            let browser = port.protocol == "tcp"
                && matches!(
                    port.inside,
                    80 | 2368 | 3000 | 5678 | 8025 | 8080 | 9001 | 9090 | 15672
                );
            json!({"outside":port.outside,"inside":port.inside,"protocol":port.protocol,
            "browser":browser})
        })
        .collect()
}

fn container(c: &podbag::Container, words: Words) -> Value {
    use podbag::State::*;
    let (state, label) = match c.state {
        Running => ("running", "state.running"),
        Starting => ("starting", "state.starting"),
        Stopped { .. } => ("stopped", "state.off"),
        Paused => ("paused", "state.paused"),
        Unknown => ("unknown", "state.unknown"),
    };
    let volumes = c
        .volumes
        .iter()
        .map(|v| json!({"name":v.name,"path":v.path}))
        .collect::<Vec<_>>();
    json!({
        "id":c.id,"name":c.name,"image":c.image,"imageId":c.image_id,"logo":logo(&c.image),
        "defaultIcon":crate::identity::Target::container("", "", &c.image).default.value(),
        "state":state,"label":words.t(label),"health":c.health,"since":words.container_time(&c.since),
        "created":c.created,"ports":ports(c.ports.as_deref()),"project":c.project,"service":c.service,
        "volumes":volumes,"networks":c.networks,"ours":c.ours,
        "cpu":c.r#use.as_ref().map(|u|u.cpu),"memory":c.r#use.as_ref().map(|u|u.memory),
    })
}

fn project(project: &podbag::Project, containers: &[podbag::Container]) -> Value {
    let members = project
        .members
        .iter()
        .map(|m| {
            let image = containers
                .iter()
                .find(|c| c.name == m.name)
                .map_or("", |c| c.image.as_str());
            json!({
                "defaultIcon":crate::identity::Target::container("",&m.name,image).default.value(),
                "name":m.name,"service":m.service,"running":m.running,
                "ports":ports(m.ports.as_deref()),"health":m.health,
            })
        })
        .collect::<Vec<_>>();
    json!({"name":project.name,"file":project.file,"members":members})
}

fn choices(programs: &Programs, words: Words) -> Vec<Value> {
    programs
        .shelf
        .iter()
        .flatten()
        .filter_map(|choice| {
            let package = choice.packages.get(&programs.family)?;
            Some(
                json!({"key":choice.key,"name":choice.title(words),"package":package,
            "about":words.t(choice.kind),"logo":choice.logo}),
            )
        })
        .collect()
}

fn app(row: &apps::App, icon: Option<&str>, words: Words) -> Value {
    let runs = row.runs.as_ref().map(|r| {
        json!({
            "since":r.since,"memory":r.memory,"windows":r.windows
        })
    });
    json!({
        "id":row.id,"name":row.name,"about":row.about,"icon":icon,
        "logo":crate::identity::program::fallback(row),
        "categories":row.categories,"terminal":row.is_terminal(),"package":row.package,"version":row.version,
        "bytes":row.bytes,"since":row.since,"ours":row.ours,
        "inLauncher":row.in_launcher,"launcherNote":row.in_launcher.then(||words.t("apps.in_launcher")),"runs":runs,"update":row.update
    })
}

pub(super) fn package(package: &apps::Package) -> Value {
    json!({"name":package.name,"version":package.version,"bytes":package.bytes})
}

pub(super) fn progress(pages: &Pages, vm: &str, name: &str, words: Words) -> String {
    let Some((key, step)) = pages.busy(vm, name) else {
        return words.t("state.starting").into();
    };
    if pages.waiting(key) {
        return words.t("scene.all.waiting").into();
    }
    crate::session::inside::progress(words, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_addresses_are_random_for_each_server_and_live_only_as_long_as_the_icon() {
        let image = Arc::new(apps::Icon::read(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2"/></svg>"#.to_vec()
        ).unwrap());
        let mut inside = Inside::default();
        let path = inside.icons.path(&image).unwrap().to_owned();
        assert!(inside.icons.path(&image).is_some_and(|p| p == path));
        assert!(Inside::default().icons.path(&image).unwrap() != path);
        assert_eq!(
            URL_SAFE_NO_PAD
                .decode(path.strip_prefix("/icon/").unwrap())
                .unwrap()
                .len(),
            16
        );
        assert_eq!(inside.icon(&path).unwrap().0, "image/png");
        inside.icons.prune();
        let refreshed = Arc::new(apps::Icon::read(image.bytes.clone()).unwrap());
        drop(image);
        assert!(inside.icons.path(&refreshed).is_some_and(|p| p == path));
        inside.icons.prune();
        assert!(inside.icon(&path).is_some());
        drop(refreshed);
        inside.icons.prune();
        assert!(inside.icon(&path).is_none());
    }
}
