//! What a new sandbox can be.

use crate::host::{CONTAINER_KERNEL, ImageRow, SandboxImage};
use crate::words::{Words, label};

/// The choices for a new sandbox: CPUs, memory in GB, disk in GB.
pub const CPUS: [u32; 4] = [1, 2, 4, 8];
pub const MEMORY: [u32; 5] = [1, 2, 4, 8, 16];
pub const DISKS: [u32; 5] = [8, 16, 32, 64, 128];
pub(crate) const UBUNTU: &str = "Ubuntu";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tried {
    Works,
    NeedsUpdate,
    Unknown,
}

use Tried::{NeedsUpdate, Unknown, Works};

pub(crate) const DOWNLOADS: [(&str, &str, Tried); 11] = [
    (UBUNTU, "ubuntu:latest", Works),
    ("Debian", "debian:latest", Works),
    ("Fedora", "fedora:latest", NeedsUpdate),
    ("Alpine", "alpine:latest", Works),
    ("Rocky Linux", "rockylinux/rockylinux:9", NeedsUpdate),
    ("AlmaLinux", "almalinux:9", Unknown),
    ("openSUSE Leap", "opensuse/leap:16.0", NeedsUpdate),
    ("Arch Linux", "archlinux:base", Unknown),
    ("Amazon Linux", "amazonlinux:2023", Unknown),
    ("Oracle Linux", "oraclelinux:9", Unknown),
    ("Kali Linux", "kalilinux/kali-rolling:latest", Unknown),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Linux<'a> {
    pub name: &'a str,
    pub logo: &'static str,
    pub reference: &'a str,
    pub size: Option<u64>,
    pub tried: Tried,
    pub needs_update: bool,
    pub installed: bool,
    pub more: bool,
    pub source: Source<'a>,
}

impl Linux<'_> {
    pub fn hint(&self, words: Words) -> Option<&'static str> {
        if self.tried == Unknown {
            Some(words.t("sandbox.untested_help"))
        } else {
            self.source.hint(words)
        }
    }

    pub fn title(&self) -> String {
        if !self.installed {
            return self.name.to_owned();
        }
        let (rank, version) = crate::distro::Distro::order(self.reference);
        if version.0.is_empty()
            && let Some((name, _, _)) = DOWNLOADS.get(rank as usize)
        {
            return (*name).into();
        }
        crate::distro::Distro::of(self.reference).name
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source<'a> {
    Installed(&'a ImageRow),
    Download(&'static str, &'static str),
}

/// Installed images first. A workload like node-22-alpine does not replace Alpine.
pub fn linuxes(images: &[ImageRow]) -> Vec<Linux<'_>> {
    use crate::distro::Distro;
    let mut rows = Vec::new();
    let mut more = Vec::new();
    let mut here = [false; DOWNLOADS.len()];
    let mut installed: Vec<_> = images.iter().filter(|image| image.installed).collect();
    installed.sort_by_cached_key(|image| {
        let (rank, release) = Distro::order(&image.alias);
        let kernel = image.kernel().filter(|_| (rank as usize) < DOWNLOADS.len());
        let old = kernel.is_some_and(|v| v < CONTAINER_KERNEL);
        (rank, old, release, std::cmp::Reverse(kernel))
    });
    for image in installed {
        let name = image.alias.as_str();
        let distro = Distro::of(name);
        let (rank, _) = Distro::order(name);
        let rank = rank as usize;
        let first = here
            .get_mut(rank)
            .is_some_and(|seen| !std::mem::replace(seen, true));
        let old = first && image.kernel().is_some_and(|v| v < CONTAINER_KERNEL);
        if old {
            add_download(&mut rows, rank);
        }
        let row = Linux {
            name,
            reference: name,
            logo: distro.logo.key(),
            size: None,
            tried: DOWNLOADS.get(rank).map_or(Unknown, |d| d.2),
            needs_update: false,
            installed: true,
            more: !first || old || rows.len() >= 7,
            source: Source::Installed(image),
        };
        if first && !old {
            rows.push(row);
        } else {
            more.push(row);
        }
    }
    for (rank, installed) in here.into_iter().enumerate() {
        if !installed {
            add_download(&mut rows, rank);
        }
    }
    rows.extend(more);
    rows
}

fn add_download(rows: &mut Vec<Linux<'_>>, rank: usize) {
    let (name, reference, tried) = DOWNLOADS[rank];
    if reference == "archlinux:base" && !cfg!(target_arch = "x86_64") {
        return;
    }
    rows.push(Linux {
        name,
        reference,
        logo: crate::distro::Distro::of(reference).logo.key(),
        size: None,
        tried,
        needs_update: false,
        installed: false,
        more: rows.len() >= 7,
        source: Source::Download(name, reference),
    });
}

impl crate::host::Choices {
    pub fn linuxes(&self) -> Vec<Linux<'_>> {
        self.for_arm64(cfg!(target_arch = "aarch64"))
    }

    fn for_arm64(&self, arm64: bool) -> Vec<Linux<'_>> {
        let mut rows = linuxes(&self.images);
        if arm64 && self.old_service {
            for row in &mut rows {
                row.needs_update = row.tried == NeedsUpdate;
            }
            rows.sort_by_key(|row| row.needs_update);
            for (i, row) in rows.iter_mut().enumerate() {
                row.more = i >= 7 || row.needs_update;
            }
        }
        rows
    }
}

pub fn sources(images: &[ImageRow]) -> Vec<Source<'_>> {
    linuxes(images)
        .into_iter()
        .filter(|row| !row.more)
        .map(|row| row.source)
        .collect()
}

impl<'a> Source<'a> {
    pub fn label(self, words: Words) -> String {
        match self {
            Self::Installed(image) => image.alias.clone(),
            Self::Download(name, _) => words.fill("sandbox.choice_download", &[("distro", name)]),
        }
    }

    pub fn hint(self, words: Words) -> Option<&'static str> {
        match self {
            Self::Installed(_) => None,
            Self::Download(..) => Some(words.of(label::DOWNLOAD_HINT)),
        }
    }

    pub fn key(self) -> String {
        match self {
            Self::Installed(image) => format!("image:{}", image.alias),
            Self::Download(_, reference) => format!("download:{reference}"),
        }
    }

    pub fn find(images: &'a [ImageRow], key: &str) -> Option<Self> {
        linuxes(images)
            .into_iter()
            .map(|row| row.source)
            .find(|source| source.key() == key)
    }

    pub fn min_disk_gb(self) -> u32 {
        match self {
            Self::Installed(image) => image.min_disk_gb,
            Self::Download(..) => 0,
        }
    }

    pub fn image(self) -> SandboxImage {
        match self {
            Self::Installed(image) => SandboxImage::Installed(image.alias.clone()),
            Self::Download(name, reference) => SandboxImage::Download(name, reference),
        }
    }
}

/// A size, as places in `CPUS`, `MEMORY` and `DISKS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cpu: usize,
    pub memory: usize,
    pub disk: usize,
}

impl Size {
    /// Small, medium and large, for a choice without numbers.
    pub const ALL: [Self; 3] = [
        Self::of(1, 1, 0),
        // What a new sandbox starts with.
        Self::of(1, 2, 1),
        Self::of(2, 3, 2),
    ];
    pub const MEDIUM: usize = 1;

    const fn of(cpu: usize, memory: usize, disk: usize) -> Self {
        Self { cpu, memory, disk }
    }

    pub fn cpus(self) -> u32 {
        CPUS[self.cpu]
    }

    pub fn memory_gb(self) -> u32 {
        MEMORY[self.memory]
    }

    pub fn disk_gb(self) -> u32 {
        DISKS[self.disk]
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::ALL[Self::MEDIUM]
    }
}

/// "dev", or the first of "dev-2", "dev-3"… that is not `taken`.
pub fn free_name(taken: impl Fn(&str) -> bool) -> String {
    let named = |n: u32| match n {
        1 => "dev".to_owned(),
        n => format!("dev-{n}"),
    };
    (1..)
        .map(named)
        .find(|name| !taken(name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_seven_cards_keep_the_newest_distribution_and_leave_workloads_in_search() {
        let images = [
            "ubuntu-sha256-86eb1bc10597",
            "ubuntu-26.04",
            "ghcr.io-steelcrab-firecrab-demo-api-sha256-41496c33df82",
            "ghcr.io-steelcrab-firecrab-demo-db-2.0.0",
            "rocky-9.8",
            "ubuntu-9.10",
        ]
        .map(|alias| ImageRow {
            alias: alias.into(),
            installed: true,
            min_disk_gb: 8,
            kernel_version: None,
        });
        let rows = linuxes(&images);
        assert_eq!(
            rows.iter()
                .filter(|r| !r.more)
                .map(|r| r.reference)
                .collect::<Vec<_>>(),
            [
                "ubuntu-26.04",
                "rocky-9.8",
                "debian:latest",
                "fedora:latest",
                "alpine:latest",
                "almalinux:9",
                "opensuse/leap:16.0"
            ]
        );
        assert_eq!(rows[0].title(), "Ubuntu 26.04");
        assert!(rows[7..].iter().all(|r| r.more));
        assert_eq!(
            rows.iter()
                .find(|r| r.reference == images[0].alias)
                .unwrap()
                .title(),
            "Ubuntu"
        );
        for image in &images {
            assert_eq!(
                Source::find(&images, &format!("image:{}", image.alias)),
                Some(Source::Installed(image))
            );
        }
    }

    #[test]
    fn an_old_kernel_offers_a_download_in_place_and_keeps_the_installed_alias_in_more() {
        for (kernel, download) in [
            (Some("7.3.9"), true),
            (Some("7.2.100"), true),
            (Some("7.3.11"), false),
            (Some("7.3.12"), false),
            (Some("7.10.1"), false),
            (Some("unknown"), false),
            (None, false),
        ] {
            let images: Vec<ImageRow> = serde_json::from_value(serde_json::json!([
                {"alias":"ubuntu-26.04", "installed":true, "kernelVersion":kernel},
                {"alias":"debian-13", "installed":true},
                {"alias":"node-22-alpine", "installed":true, "kernelVersion":"7.3.1"},
                {"alias":"my-linux", "installed":true, "kernelVersion":"7.2.1"}
            ]))
            .unwrap();
            let rows = linuxes(&images);
            assert_eq!(rows[0].installed, !download, "{kernel:?}");
            assert_eq!(
                rows[0].reference,
                if download {
                    "ubuntu:latest"
                } else {
                    "ubuntu-26.04"
                }
            );
            assert_eq!(rows[1].reference, "debian-13");
            assert_eq!(
                rows.iter()
                    .find(|r| r.reference == "ubuntu-26.04")
                    .unwrap()
                    .more,
                download
            );
            for image in &images[2..] {
                assert!(
                    rows.iter()
                        .any(|r| r.more && r.source == Source::Installed(image))
                );
            }
            assert!(rows.iter().any(|r| r.reference == "alpine:latest"));
        }
    }

    #[test]
    fn the_newest_compatible_release_wins_even_when_an_older_release_has_a_newer_kernel() {
        let images: Vec<ImageRow> = serde_json::from_str(
            r#"[
            {"alias":"ubuntu-27.04","installed":true,"kernelVersion":"4.4.0"},
            {"alias":"ubuntu-26.04","installed":true,"kernelVersion":"7.3.11"},
            {"alias":"ubuntu-24.04","installed":true,"kernelVersion":"7.3.100"},
            {"alias":"ubuntu-25.10","installed":true,"kernelVersion":"7.3.9"}
        ]"#,
        )
        .unwrap();
        let rows = linuxes(&images);
        assert_eq!(rows[0].reference, "ubuntu-26.04");
        assert!(!rows.iter().any(|r| r.reference == "ubuntu:latest"));
        assert!(rows.iter().skip(1).filter(|r| r.installed).all(|r| r.more));
    }

    #[test]
    fn only_plain_distributions_take_the_place_of_downloads() {
        let images = ["ubuntu-26.04", "fedora-latest", "node-22-alpine"].map(|alias| ImageRow {
            alias: alias.into(),
            installed: true,
            min_disk_gb: 8,
            kernel_version: None,
        });
        let choices = sources(&images);
        assert_eq!(
            choices
                .iter()
                .map(|source| source.key())
                .collect::<Vec<_>>(),
            [
                "image:ubuntu-26.04",
                "image:fedora-latest",
                "download:debian:latest",
                "download:alpine:latest",
                "download:rockylinux/rockylinux:9",
                "download:almalinux:9",
                "download:opensuse/leap:16.0",
            ]
        );
        for source in choices {
            assert_eq!(Source::find(&images, &source.key()), Some(source));
        }
        assert_eq!(
            Source::find(&images, "image:node-22-alpine"),
            Some(Source::Installed(&images[2]))
        );
        for key in ["download:ubuntu:latest", "download:other", "image:missing"] {
            assert_eq!(Source::find(&images, key), None);
        }
    }

    #[test]
    fn the_first_linux_explains_the_download_until_it_is_installed() {
        let first = sources(&[])[0];
        let image = ImageRow {
            alias: "ubuntu-latest".into(),
            installed: true,
            min_disk_gb: 24,
            kernel_version: None,
        };
        let installed = Source::Installed(&image);
        for words in [Words::KO, Words::EN] {
            assert_eq!(
                first.label(words),
                if words == Words::KO {
                    "Ubuntu (내려받기)"
                } else {
                    "Ubuntu (download)"
                }
            );
            assert_eq!(
                first.hint(words),
                Some(if words == Words::KO {
                    "처음 한 번 내려받습니다. 몇 분 걸릴 수 있습니다."
                } else {
                    "This is downloaded once first. It can take a few minutes."
                })
            );
            assert_eq!(installed.label(words), image.alias);
            assert_eq!(installed.hint(words), None);
        }
        assert_eq!(installed.min_disk_gb(), 24);
        assert_eq!(first.min_disk_gb(), 0);
    }

    #[test]
    fn seven_choices_are_shown_first_and_more_depend_on_the_machine() {
        let all = linuxes(&[]);
        assert_eq!(
            all.len(),
            if cfg!(target_arch = "x86_64") { 11 } else { 10 }
        );
        assert_eq!(all.iter().filter(|l| !l.more).count(), 7);
        assert_eq!(all[0].tried, Works);
        assert_eq!(all[4].tried, NeedsUpdate);
        assert!(all[7..].iter().all(|l| l.more && l.tried == Unknown));
        for row in all {
            assert_ne!(row.logo, "linux");
            assert_eq!(Source::find(&[], &row.source.key()), Some(row.source));
        }
    }

    #[test]
    fn a_new_name_is_free() {
        assert_eq!(free_name(|_| false), "dev");
        assert_eq!(free_name(|name| matches!(name, "dev" | "dev-2")), "dev-3");
    }

    #[test]
    fn sizes_grow() {
        let sizes = Size::ALL.map(|size| (size.cpus(), size.memory_gb(), size.disk_gb()));
        assert_eq!(sizes, [(2, 2, 8), (2, 4, 16), (4, 8, 32)]);
    }
}

#[test]
fn arm64_startup_trials_distinguish_proven_and_untested_distributions() {
    let tested = |state| {
        linuxes(&[])
            .into_iter()
            .filter(|row| row.tried == state)
            .map(|row| row.name.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(tested(Works), ["Ubuntu", "Debian", "Alpine"]);
    assert!(tested(Unknown).contains(&"AlmaLinux".to_owned()));
}

#[test]
fn on_older_arm64_services_the_three_incompatible_images_stay_searchable() {
    for (old_service, arm64) in [(true, true), (true, false), (false, true)] {
        let choices = crate::host::Choices {
            old_service,
            ..Default::default()
        };
        let rows = choices.for_arm64(arm64);
        let affected = rows
            .iter()
            .filter(|row| row.needs_update)
            .collect::<Vec<_>>();
        if old_service && arm64 {
            assert_eq!(
                affected.iter().map(|row| row.name).collect::<Vec<_>>(),
                ["Fedora", "Rocky Linux", "openSUSE Leap"]
            );
            assert!(affected.iter().all(|row| row.more));
            assert!(rows.iter().take(7).all(|row| !row.needs_update));
        } else {
            assert!(affected.is_empty());
        }
    }
}
