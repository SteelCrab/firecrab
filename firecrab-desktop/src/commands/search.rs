use super::Catalog;
use crate::host::Vm;
use crate::words::Words;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Target {
    Page(&'static str),
    Sandbox(String),
    Command(String),
}

pub struct Hit {
    pub target: Target,
    pub name: String,
    pub kind: String,
    pub about: String,
}

pub(crate) fn starts_group(hits: &[Hit], i: usize) -> bool {
    i == 0 || std::mem::discriminant(&hits[i - 1].target) != std::mem::discriminant(&hits[i].target)
}

const PAGES: &[(&str, &str, &[&str])] = &[
    (
        "ai.all",
        "ai.all",
        &["대화", "채팅", "chat", "agent", "에이전트"],
    ),
    ("ai.scope", "ai.scope", &["권한", "허용", "permission"]),
    (
        "ai.accounts",
        "ai.accounts",
        &["codex", "claude", "로그인", "login", "account"],
    ),
    (
        "containers",
        "sidebar.containers",
        &["podbag", "docker", "도커", "container"],
    ),
    ("apps", "sidebar.apps", &["gui", "앱", "프로그램", "app"]),
    ("kernel", "kernels.title", &["kernel", "커널"]),
    ("ssh", "ssh.title", &["ssh", "key", "키", "github", "git"]),
    (
        "image",
        "sidebar.linux_images",
        &["image", "이미지", "리눅스", "linux"],
    ),
    ("network", "group.network.name", &["network"]),
    ("volume", "group.volume.name", &["volume"]),
    ("schedule", "group.schedule.name", &["schedule"]),
    ("host", "group.host.name", &["host"]),
    ("service", "group.service.name", &["service"]),
    ("check", "group.check.name", &["check"]),
    (
        "update",
        "group.update.name",
        &["version", "버전", "update"],
    ),
    ("ai.new_chat", "ai.new_chat", &[]),
    (
        "sandbox.new",
        "sandbox.new",
        &["만들기", "ubuntu", "vm", "가상 머신"],
    ),
];

pub(crate) fn hit_time(hit: &crate::ai::Hit, now: std::time::SystemTime, w: Words) -> String {
    if hit.when <= std::time::SystemTime::UNIX_EPOCH {
        return String::new();
    }
    crate::ai::view::hit_time(hit, now, w)
}

fn score(query: &str, text: &str) -> Option<u8> {
    let name = text.to_lowercase();
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if query.split_whitespace().all(|part| name.contains(part)) {
        Some(2)
    } else {
        None
    }
}

impl Catalog {
    fn command_hit(w: Words, command: &super::Command, recent: bool) -> Hit {
        Hit {
            target: Target::Command(command.path.clone()),
            name: command.name(w).into(),
            kind: w
                .t(if recent {
                    "search.recent"
                } else {
                    "command.title"
                })
                .into(),
            about: command.about(w).into(),
        }
    }

    pub(crate) fn search(&self, w: Words, text: &str, vms: &[Vm], recent: &[String]) -> Vec<Hit> {
        let mut hits = self.results(w, text, vms);
        if text.trim().is_empty() {
            hits.splice(
                ..0,
                recent
                    .iter()
                    .filter_map(|path| self.command(path))
                    .map(|cmd| Self::command_hit(w, cmd, true)),
            );
        }
        // The best match keeps Enter. Its section comes first, with the
        // search rank preserved inside each section.
        let mut groups = Vec::new();
        for hit in &hits {
            let group = std::mem::discriminant(&hit.target);
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        hits.sort_by_key(|hit| {
            groups
                .iter()
                .position(|g| *g == std::mem::discriminant(&hit.target))
        });
        hits
    }

    pub fn results(&self, w: Words, text: &str, vms: &[Vm]) -> Vec<Hit> {
        let query = text.trim().to_lowercase();

        let mut rows = Vec::new();
        for &(page, key, aliases) in PAGES {
            if !page.starts_with("ai.")
                && !matches!(
                    page,
                    "containers" | "apps" | "ssh" | "image" | "kernel" | "sandbox.new"
                )
                && self.group(page).is_none()
            {
                continue;
            }
            let names = [w.t(key), Words::EN.t(key), Words::KO.t(key)];
            let rank = names
                .into_iter()
                .chain(aliases.iter().copied())
                .filter_map(|s| score(&query, s))
                .min();
            if let Some(rank) = rank {
                rows.push((
                    rank,
                    Hit {
                        target: Target::Page(page),
                        name: w.t(key).into(),
                        kind: w.t("search.page").into(),
                        about: String::new(),
                    },
                ));
            }
        }
        for vm in vms {
            if let Some(rank) = if query.is_empty() {
                Some(0)
            } else {
                score(&query, &vm.name)
            } {
                rows.push((
                    rank,
                    Hit {
                        target: Target::Sandbox(vm.id.clone()),
                        name: vm.name.clone(),
                        kind: w.t("group.sandbox.name").into(),
                        about: String::new(),
                    },
                ));
            }
        }
        if query.is_empty() {
            rows.push((
                2,
                Hit {
                    target: Target::Page("commands"),
                    name: w.of(crate::words::label::ALL_COMMANDS).into(),
                    kind: w.t("search.page").into(),
                    about: String::new(),
                },
            ));
            rows.sort_by_key(|r| r.0);
            return rows.into_iter().map(|(_, hit)| hit).collect();
        }
        for command in self.find(w, &query) {
            let rank = [
                command.name(w),
                command.name(Words::EN),
                command.name(Words::KO),
                &command.path,
            ]
            .into_iter()
            .filter_map(|s| score(&query, s))
            .min()
            .unwrap_or(3);
            rows.push((rank, Self::command_hit(w, command, false)));
        }
        rows.sort_by_key(|(rank, _)| *rank);
        rows.into_iter().map(|(_, hit)| hit).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_missing_command_group_never_appears_as_a_search_destination() {
        let catalog = Catalog::default();
        for key in [
            "network", "volume", "schedule", "host", "service", "check", "update",
        ] {
            let (_, name, _) = PAGES.iter().find(|p| p.0 == key).unwrap();
            let hits = catalog.results(Words::EN, Words::EN.t(name), &[]);
            assert!(hits.iter().all(|h| h.target != Target::Page(key)), "{key}");
        }
        assert!(
            catalog
                .results(Words::EN, "image", &[])
                .iter()
                .any(|h| h.target == Target::Page("image"))
        );
        assert!(
            catalog
                .results(Words::EN, "docker", &[])
                .iter()
                .any(|h| h.target == Target::Page("containers"))
        );
    }
}
