//! Which sandbox `firecrab shell` opens. No network and no terminal.

use std::collections::BTreeSet;

use clap::ValueEnum;
pub(super) use firecrab_api_types::valid_vm_name;
use firecrab_api_types::{ShellAccessVm, VmOwner};
use uuid::Uuid;

use super::{Distro, Failure};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Open(ShellAccessVm),
    Create {
        name: String,
    },
    /// Several sandboxes have the wanted name.
    Pick(Vec<ShellAccessVm>),
}

const DEFAULT: &str = "shell-default";

pub(super) fn remembered(home: &std::path::Path) -> Option<Uuid> {
    let text = std::fs::read_to_string(home.join(DEFAULT)).ok()?;
    Uuid::parse_str(text.trim()).ok()
}

pub(super) fn remember(home: &std::path::Path, id: Uuid) -> std::io::Result<()> {
    use std::io::Write;
    if remembered(home) == Some(id) {
        return Ok(());
    }
    let mut file = tempfile::NamedTempFile::new_in(home)?;
    writeln!(file, "{id}")?;
    file.as_file().sync_all()?;
    file.persist(home.join(DEFAULT))?;
    Ok(())
}

pub(super) fn for_home(
    home: &std::path::Path,
    vms: &[ShellAccessVm],
    name: Option<&str>,
    distro: Option<Distro>,
) -> Result<Choice, Failure> {
    if name.is_none()
        && distro.is_none()
        && let Some(id) = remembered(home)
        && vms.iter().any(|vm| vm.id == id)
    {
        return choose(vms, Some(&id.to_string()), None);
    }
    choose(vms, name, distro)
}

/// `name` is a sandbox name or id. A new sandbox is created only for a name
/// that is a distribution, or when `--distro` says what to put in it.
pub(super) fn choose(
    vms: &[ShellAccessVm],
    name: Option<&str>,
    distro: Option<Distro>,
) -> Result<Choice, Failure> {
    let wanted = name.unwrap_or_else(|| distro.unwrap_or(Distro::Ubuntu).name());
    let id = Uuid::parse_str(wanted).ok();
    if let Some(vm) = vms.iter().find(|vm| Some(vm.id) == id) {
        return match vm.owner {
            Some(owner) => Err(managed(&vm.name, owner)),
            None => Ok(Choice::Open(vm.clone())),
        };
    }

    let named = || vms.iter().filter(|vm| vm.name == wanted);
    let mut own: Vec<_> = named().filter(|vm| vm.owner.is_none()).cloned().collect();
    if own.len() > 1 {
        return Ok(Choice::Pick(own));
    }
    if let Some(vm) = own.pop() {
        return Ok(Choice::Open(vm));
    }
    if let Some(owner) = named().find_map(|vm| vm.owner) {
        return Err(managed(wanted, owner));
    }

    if id.is_some() {
        return Err(Failure(format!(
            "No sandbox has the id `{wanted}`. Run `firecrab vm list` to see the ids."
        )));
    }
    if !valid_vm_name(wanted) {
        return Err(Failure(format!(
            "`{wanted}` cannot be a sandbox name. Use up to 64 ASCII letters, numbers, '.', '_' or '-', starting with a letter or number."
        )));
    }
    if distro.is_none() && Distro::from_str(wanted, false).is_err() {
        return Err(unknown(vms, wanted));
    }
    Ok(Choice::Create {
        name: wanted.to_owned(),
    })
}

fn managed(name: &str, owner: VmOwner) -> Failure {
    let feature = match owner {
        VmOwner::Builder => "the image builder",
        VmOwner::Pool => "a pool",
        VmOwner::Queue => "a queue",
        VmOwner::Cluster => "a cluster",
        VmOwner::AiEnvironment => "an AI environment",
        VmOwner::MicroService => "a MicroService",
        VmOwner::MessageBroker => "the message broker",
        VmOwner::Unknown => "another Firecrab feature",
    };
    Failure(format!(
        "`{name}` belongs to {feature}, so `firecrab shell` does not open it. Run `firecrab shell NAME --distro ubuntu` to create your own."
    ))
}

fn unknown(vms: &[ShellAccessVm], wanted: &str) -> Failure {
    let own: BTreeSet<&str> = vms
        .iter()
        .filter(|vm| vm.owner.is_none())
        .map(|vm| vm.name.as_str())
        .collect();
    let mut sandboxes = own.into_iter().collect::<Vec<_>>().join(", ");
    if sandboxes.is_empty() {
        sandboxes = "none".to_owned();
    }
    let distros: Vec<_> = Distro::value_variants()
        .iter()
        .map(|distro| distro.name())
        .collect();
    Failure(format!(
        "No sandbox is named `{wanted}` (sandboxes: {sandboxes}; distributions: {}). To create it, run `firecrab shell {wanted} --distro ubuntu`.",
        distros.join(", ")
    ))
}

/// `^[a-z_][a-z0-9_-]{0,30}$`. The guest's answer becomes an `ssh` argument,
/// so it must pass this first.
pub(super) fn valid_account(name: &str) -> bool {
    name.len() <= 31
        && name.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// The account to ask for in the sandbox.
pub(super) fn wanted_account(mac_user: Option<&str>) -> &str {
    mac_user.filter(|name| valid_account(name)).unwrap_or("dev")
}

/// Memory of a new sandbox: 4096 MiB, or the largest power of two within half
/// of the management VM when that is less, and at least 1024 MiB.
pub(super) fn memory_mib(allocated: Option<u32>) -> u32 {
    const LEAST: u32 = 1024;
    const MOST: u32 = 4096;
    let half = allocated.map_or(MOST, |allocated| allocated / 2);
    1 << half.clamp(LEAST, MOST).ilog2()
}

#[cfg(test)]
mod tests {
    use firecrab_api_types::VmState;

    use super::*;

    fn vm(name: &str, owner: Option<VmOwner>) -> ShellAccessVm {
        ShellAccessVm {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            state: VmState::Running,
            owner,
        }
    }

    fn open(vms: &[ShellAccessVm], name: Option<&str>) -> ShellAccessVm {
        match choose(vms, name, None).unwrap() {
            Choice::Open(vm) => vm,
            choice => panic!("expected to open a sandbox, got {choice:?}"),
        }
    }

    fn create(name: &str) -> Choice {
        Choice::Create {
            name: name.to_owned(),
        }
    }

    fn refusal(vms: &[ShellAccessVm], name: Option<&str>, distro: Option<Distro>) -> String {
        choose(vms, name, distro).unwrap_err().0
    }

    #[test]
    fn without_a_name_the_ubuntu_sandbox_opens_or_is_created() {
        let ubuntu = vm("ubuntu", None);
        let vms = [vm("dev", None), ubuntu.clone()];
        assert_eq!(open(&vms, None), ubuntu);
        assert_eq!(choose(&[], None, None).unwrap(), create("ubuntu"));
        assert_eq!(
            choose(&[], None, Some(Distro::Ubuntu)).unwrap(),
            create("ubuntu")
        );
        assert_eq!(choose(&[], Some("ubuntu"), None).unwrap(), create("ubuntu"));
    }

    #[test]
    fn a_distro_name_creates_and_any_other_unknown_name_fails_with_what_exists() {
        let vms = [
            vm("web", None),
            vm("dev", None),
            vm("web", None),
            vm("runner", Some(VmOwner::Pool)),
        ];
        let message = refusal(&vms, Some("nope"), None);
        assert!(message.contains("sandboxes: dev, web;"), "{message}");
        assert!(message.contains("distributions: ubuntu"), "{message}");
        assert!(
            message.contains("`firecrab shell nope --distro ubuntu`"),
            "{message}"
        );
        assert!(!message.contains("runner"), "{message}");
        assert!(refusal(&[], Some("nope"), None).contains("sandboxes: none;"));
        assert_eq!(
            choose(&vms, Some("new"), Some(Distro::Ubuntu)).unwrap(),
            create("new")
        );
    }

    #[test]
    fn an_existing_sandbox_opens_whatever_the_distro_says() {
        let dev = vm("dev", None);
        let vms = [dev.clone()];
        assert_eq!(
            choose(&vms, Some("dev"), Some(Distro::Ubuntu)).unwrap(),
            Choice::Open(dev)
        );
    }

    #[test]
    fn a_vm_another_feature_owns_is_refused_with_the_reason() {
        for (owner, reason) in [
            (VmOwner::Builder, "the image builder"),
            (VmOwner::Pool, "a pool"),
            (VmOwner::Queue, "a queue"),
            (VmOwner::Cluster, "a cluster"),
            (VmOwner::AiEnvironment, "an AI environment"),
            (VmOwner::MicroService, "a MicroService"),
            (VmOwner::MessageBroker, "the message broker"),
            (VmOwner::Unknown, "another Firecrab feature"),
        ] {
            let managed = vm("ubuntu", Some(owner));
            let id = managed.id.to_string();
            let vms = [managed];
            for name in [None, Some("ubuntu"), Some(id.as_str())] {
                for distro in [None, Some(Distro::Ubuntu)] {
                    let message = refusal(&vms, name, distro);
                    assert!(message.contains(reason), "{message}");
                    assert!(message.contains("`ubuntu`"), "{message}");
                    assert!(
                        message.contains("Run `firecrab shell NAME --distro ubuntu`"),
                        "{message}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_user_vm_wins_over_a_managed_vm_with_the_same_name() {
        let own = vm("dev", None);
        let vms = [vm("dev", Some(VmOwner::Pool)), own.clone()];
        assert_eq!(open(&vms, Some("dev")), own);
    }

    #[test]
    fn several_sandboxes_with_one_name_are_offered() {
        let vms = [
            vm("dev", None),
            vm("dev", Some(VmOwner::Queue)),
            vm("dev", None),
        ];
        let choice = choose(&vms, Some("dev"), None).unwrap();
        assert_eq!(choice, Choice::Pick(vec![vms[0].clone(), vms[2].clone()]));
    }

    #[test]
    fn an_id_opens_that_sandbox_and_never_creates_one() {
        let vms = [vm("dev", None), vm("dev", None)];
        assert_eq!(open(&vms, Some(&vms[1].id.to_string())), vms[1]);
        let unknown = Uuid::new_v4().to_string();
        for distro in [None, Some(Distro::Ubuntu)] {
            let message = refusal(&vms, Some(&unknown), distro);
            assert!(message.contains(&unknown), "{message}");
            assert!(message.contains("`firecrab vm list`"), "{message}");
        }
    }

    #[test]
    fn a_name_the_api_refuses_is_not_sent() {
        let long = "a".repeat(65);
        for name in ["my box", ".dev", "_dev", "개발", "a/b", "", &long] {
            let message = refusal(&[], Some(name), Some(Distro::Ubuntu));
            assert!(message.contains("cannot be a sandbox name"), "{message}");
        }
        let longest = "a".repeat(64);
        for name in ["1st", "A.b_c-d", &longest] {
            let choice = choose(&[], Some(name), Some(Distro::Ubuntu)).unwrap();
            assert_eq!(choice, create(name));
        }
    }

    #[test]
    fn mac_names_linux_cannot_use_become_dev() {
        for name in [
            "hong.gildong",
            "Admin",
            "1st",
            "-oProxyCommand=x",
            "",
            &"a".repeat(32),
        ] {
            assert_eq!(wanted_account(Some(name)), "dev");
        }
        assert_eq!(wanted_account(Some("pista")), "pista");
        assert_eq!(wanted_account(None), "dev");
    }

    #[test]
    fn an_account_name_follows_the_linux_rule() {
        let longest = "a".repeat(31);
        for name in ["_svc", "a-b_2", &longest] {
            assert!(valid_account(name), "{name}");
        }
        for name in ["a b", "a;b", "a\n", "pistá", "$(id)"] {
            assert!(!valid_account(name), "{name}");
        }
    }

    #[test]
    fn memory_is_a_power_of_two_within_half_of_the_management_vm() {
        for (allocated, want) in [
            (Some(8192), 4096),
            (Some(8000), 2048),
            (Some(16384), 4096),
            (Some(4096), 2048),
            (Some(1024), 1024),
            (None, 4096),
        ] {
            assert_eq!(memory_mib(allocated), want, "{allocated:?}");
        }
    }
}

#[test]
fn the_default_follows_the_sandbox_id_but_explicit_names_still_work() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let old = ShellAccessVm {
        id: Uuid::new_v4(),
        name: "ubuntu".into(),
        state: firecrab_api_types::VmState::Running,
        owner: None,
    };
    let next = ShellAccessVm {
        id: Uuid::new_v4(),
        ..old.clone()
    };
    let renamed = ShellAccessVm {
        name: "work".into(),
        ..old.clone()
    };
    remember(home, old.id).unwrap();
    let vms = [next.clone(), renamed.clone()];
    assert_eq!(
        for_home(home, &vms, None, None).unwrap(),
        Choice::Open(renamed)
    );
    assert_eq!(
        for_home(home, &vms, Some("ubuntu"), None).unwrap(),
        Choice::Open(next.clone())
    );
    assert_eq!(
        for_home(home, &vms, None, Some(Distro::Ubuntu)).unwrap(),
        Choice::Open(next.clone())
    );
    assert_eq!(
        for_home(home, &vms[..1], None, None).unwrap(),
        Choice::Open(next)
    );
}
