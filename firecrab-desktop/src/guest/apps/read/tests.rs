use super::*;

fn data(source: &str) -> Vec<&str> {
    source
        .split_once('\n')
        .unwrap()
        .1
        .trim_end()
        .split("\n---\n")
        .collect()
}

macro_rules! sample {
    ($name:literal) => {
        data(include_str!(concat!(
            "../../../../tests/data/",
            $name,
            ".txt"
        )))
    };
}

fn samples() -> [(Family, Vec<&'static str>); 7] {
    use Family::*;
    [
        (Apt, sample!("apt")),
        (Dnf4, sample!("dnf4")),
        (Dnf5, sample!("dnf5")),
        (Apk2, sample!("apk2")),
        (Apk3, sample!("apk3")),
        (Zypper, sample!("zypper")),
        (Pacman, sample!("pacman")),
    ]
}

#[test]
fn each_manager_identifies_the_owner_and_shows_additions_removals_and_updates() {
    for (f, d) in samples() {
        let db = f.installed(d[0], d[1]);
        assert_eq!(db.owners["/usr/share/applications/draw.desktop"], "draw");
        assert_eq!(db.packages["draw"].bytes, Some(20480));
        let hits = f.find(d[2]);
        assert_eq!(hits[0].package.name, "draw");
        assert_eq!(
            hits[0].has_window,
            matches!(f, Family::Dnf4 | Family::Dnf5 | Family::Zypper)
        );
        let remove = f.plan_remove(d[3], d[4]).unwrap();
        assert_eq!(
            remove
                .goes
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["draw", "libdraw"]
        );
        assert_eq!(f.updates(d[5])[0].name, "draw");
        assert_eq!(f.plan_install(d[6], d[2]).unwrap().packages[0].name, "draw");
    }
}

#[test]
fn a_dependency_of_firecrab_or_an_unrecognized_list_blocks_removal() {
    for (f, d) in samples() {
        for needed in [
            "dbus",
            "podbag",
            "openssh-server",
            "init",
            "sh",
            super::super::prepare(f).split_whitespace().last().unwrap(),
        ] {
            assert_eq!(
                f.plan_remove(&d[3].replace("libdraw", needed), d[4]),
                Err(Problem::Protected(needed.into())),
                "{f:?}"
            );
        }
        for bad in ["", "error", "Removing: draw", "Operation aborted."] {
            assert!(f.plan_remove(bad, d[4]).is_err());
        }
    }
}

#[test]
fn an_apt_simulation_cannot_hide_a_purge_or_an_essential_package() {
    let d = sample!("apt");
    for bad in [
        d[3].replace("Remv draw", "Purg draw"),
        d[3].replace("3 to remove", "4 to remove"),
        format!(
            "WARNING: The following essential packages will be removed.\n{}",
            d[3]
        ),
    ] {
        assert!(Family::Apt.plan_remove(&bad, d[4]).is_err());
    }
}

#[test]
fn all_three_snap_redirects_are_declined_before_installation() {
    let d = sample!("apt");
    for hit in [
        d[2].replace("Version: 2", "Version: 2snap1"),
        d[2].replace("Paint", "Transitional package to snap"),
        format!("{}\nDepends: libc6, snapd (>= 2)", d[2]),
    ] {
        assert!(Family::Apt.find(&hit)[0].snap);
        assert_eq!(
            Family::Apt.plan_install(d[6], &hit),
            Err(Problem::Snap("draw".into()))
        );
    }
}

#[test]
fn the_fedora_download_is_the_remaining_size_not_the_installed_size() {
    let table = sample!("dnf5")[6].replace(
        "Total download size: 3 KiB",
        "Total size of inbound packages is 9 KiB. Need to download 3 KiB.",
    );
    assert_eq!(
        Family::Dnf5.plan_install(&table, "").unwrap().download,
        Some(3072)
    );
}

#[test]
fn fedora_upgrades_count_the_new_version_once_and_name_unrelated_replacements() {
    let samples = sample!("dnf5-upgrade");
    for (text, count) in [(&samples[0], 1), (&samples[1], 2)] {
        let plan = Family::Dnf5.plan_install(text, "").unwrap();
        assert_eq!(plan.packages.len(), count);
        assert_eq!(plan.packages[0].version, "0:2-1");
        assert!(plan.goes.is_empty());
        assert!(
            Family::Dnf5
                .plan_install(&text.replace("Replacing: 1", "Replacing: 2"), "")
                .is_err()
        );
    }
    assert_eq!(
        Family::Dnf5.plan_install(samples[2], ""),
        Err(Problem::Protected("paint".into()))
    );
}

#[test]
fn arch_names_installed_packages_that_may_be_removed_before_any_upgrade() {
    for fields in ["paint<2 foo\t", "\tfoo paint>=2"] {
        let rows = format!("draw\t2-1\t3000\t{fields}\n");
        assert_eq!(
            Family::Pacman.plan_install(&rows, "paint\n"),
            Err(Problem::Protected("paint".into()))
        );
        assert!(Family::Pacman.plan_install(&rows, "other\n").is_ok());
    }
}

#[test]
fn apk_preview_of_foot_before_any_archives_have_been_downloaded() {
    let output = include_str!("../../../../tests/data/apk3-foot.txt");
    let plan = Family::Apk3.plan_install(output, "").unwrap();
    assert_eq!(plan.packages.len(), 24);
    assert!(plan.goes.is_empty());
    assert_eq!(plan.download, Some(6649 * 1024));
    let foot = plan.packages.iter().find(|p| p.name == "foot").unwrap();
    assert_eq!(foot.version, "1.28.0-r0");
}
