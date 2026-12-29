use std::collections::{BTreeMap, HashSet};

use super::*;
use crate::create::DOWNLOADS;
use crate::distro::{Distro, Logo};
use crate::host::{ImageRow, Vm};

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct File {
    pub id: String,
    pub bytes: u64,
}

#[derive(Deserialize)]
pub struct Pool {
    pub template: String,
    pub name: String,
}

#[derive(Default)]
pub struct Library {
    pub images: Vec<ImageRow>,
    pub pools: Vec<Pool>,
}

#[derive(Clone, Serialize)]
pub struct Row {
    pub alias: String,
    pub aliases: Vec<String>,
    pub name: String,
    pub version: String,
    pub logo: &'static str,
    pub size: String,
    pub used: String,
    pub blocked: Option<String>,
    pub tip: String,
    pub error: Option<String>,
    #[serde(skip)]
    files: Vec<File>,
}

impl Row {
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.version).trim().into()
    }
    pub fn unused(&self) -> bool {
        self.blocked.is_none()
    }
}

pub(super) fn name(alias: &str, pinned: bool) -> (String, String, &'static str) {
    let base = alias
        .rsplit_once("-kernel-")
        .filter(|(_, k)| k.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .map_or(alias, |(a, _)| a);
    let (image, digest) = base
        .rsplit_once("-sha256-")
        .map_or((base, ""), |(a, d)| (a, d.get(..8).unwrap_or(d)));
    let distro = Distro::of(image);
    let mut name = distro.name;
    let mut version = if pinned && image == "ubuntu" {
        "26.04".to_string()
    } else {
        digest.into()
    };
    if distro.logo == Logo::Linux {
        if let Some((host, rest)) = image.split_once('-')
            && (host.contains('.') || host == "localhost")
        {
            name = rest.split_once('-').map_or(rest, |(_, short)| short).into();
        }
        if let Some((prefix, tag)) = name.rsplit_once('-')
            && (tag == "latest" || tag.starts_with(|c: char| c.is_ascii_digit()))
        {
            if tag != "latest" && version.is_empty() {
                version = tag.into();
            }
            name = prefix.into();
        }
    } else if version.is_empty()
        && let Some((prefix, tag)) = name.rsplit_once(' ')
        && (tag.starts_with(|c: char| c.is_ascii_digit()) || tag == "base")
    {
        version = tag.into();
        name = prefix.into();
    }
    (name, version, distro.logo.key())
}

fn root(image: &ImageRow) -> String {
    if let Some(file) = image.files.first() {
        return file.id.clone();
    }
    if !image.rootfs_sha256.is_empty() {
        return image.rootfs_sha256.clone();
    }
    image
        .alias
        .rsplit_once("-kernel-")
        .filter(|(_, k)| k.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .map_or(image.alias.as_str(), |(a, _)| a)
        .into()
}

impl Library {
    pub(super) fn rows(&self, vms: &[Vm], w: Words) -> Vec<Row> {
        let mut groups: BTreeMap<String, Vec<&ImageRow>> = BTreeMap::new();
        for image in self.images.iter().filter(|i| i.installed) {
            groups.entry(root(image)).or_default().push(image);
        }
        let mut rows = Vec::new();
        for (id, mut images) in groups {
            images.sort_by_key(|i| (i.alias.contains("-kernel-"), &i.alias));
            let first = images[0];
            let pinned = images.iter().any(|image| {
                image.pinned_ubuntu
                    || image.alias.starts_with("ubuntu-sha256-") && image.alias.contains("-kernel-")
            });
            let (name, mut version, logo) = name(&first.alias, pinned);
            if version.is_empty()
                && let Some(digest) = first
                    .version
                    .strip_prefix("sha256:")
                    .and_then(|s| s.get(..8))
            {
                version = digest.into();
            }
            let mut aliases: Vec<_> = images.iter().map(|i| i.alias.clone()).collect();
            let users: Vec<_> = vms
                .iter()
                .filter(|vm| aliases.contains(&vm.template))
                .collect();
            let pools: Vec<_> = self
                .pools
                .iter()
                .filter(|pool| aliases.contains(&pool.template))
                .collect();
            aliases.sort_by_key(|a| {
                users.iter().any(|v| &v.template == a) || pools.iter().any(|p| &p.template == a)
            });
            let used = if !pools.is_empty() {
                w.fill("simages.pool", &[("name", &pools[0].name)])
            } else if !users.is_empty() {
                w.count("simages.count", users.len() as u64)
            } else {
                w.t("simages.unused").into()
            };
            let blocked = if !pools.is_empty() {
                Some(w.fill("simages.kept", &[("name", &pools[0].name)]))
            } else if !users.is_empty() {
                Some(w.count("simages.in_use", users.len() as u64))
            } else {
                None
            };
            let mut tip = Vec::new();
            let mut files = Vec::new();
            for image in images {
                tip.push(image.alias.clone());
                for item in [
                    &image.version,
                    &image.rootfs_sha256,
                    image.kernel_version.as_ref().unwrap_or(&image.kernel_image),
                ] {
                    if !item.is_empty() && !tip.contains(item) {
                        tip.push(item.clone());
                    }
                }
                for file in &image.files {
                    if !files.contains(file) {
                        files.push(file.clone());
                    }
                }
            }
            tip.extend(users.iter().map(|v| v.name.clone()));
            tip.extend(pools.iter().map(|p| p.name.clone()));
            if files.is_empty() {
                files.push(File {
                    id,
                    bytes: first.rootfs_size_bytes,
                });
            }
            let size = size(w, files.iter().map(|f| f.bytes).sum());
            rows.push(Row {
                alias: first.alias.clone(),
                aliases,
                name,
                version,
                logo,
                size,
                used,
                blocked,
                tip: tip.join("\n"),
                error: None,
                files,
            });
        }
        rows.sort_by_cached_key(|row| (Distro::order(&row.alias), row.alias.clone()));
        let mut titles = HashSet::new();
        for row in &mut rows {
            if !titles.insert(row.title()) {
                let image = self.images.iter().find(|i| i.alias == row.alias);
                let extra = image
                    .and_then(|i| i.rootfs_sha256.get(..8).or(i.kernel_version.as_deref()))
                    .unwrap_or(&row.alias);
                row.version = format!("{} {extra}", row.version).trim().into();
                if !titles.insert(row.title()) {
                    row.version.push_str(&format!(" {}", row.alias));
                }
            }
        }
        rows
    }
}

pub fn bytes(rows: &[Row], unused: bool) -> u64 {
    let mut seen = HashSet::new();
    if unused {
        seen.extend(
            rows.iter()
                .filter(|r| !r.unused())
                .flat_map(|r| r.files.iter().map(|f| &f.id)),
        );
    }
    rows.iter()
        .flat_map(|row| &row.files)
        .filter(|f| seen.insert(&f.id))
        .map(|f| f.bytes)
        .sum()
}

#[derive(Serialize)]
pub struct Pick {
    pub name: String,
    pub logo: &'static str,
    pub reference: &'static str,
    pub have: bool,
    pub size: String,
}

pub fn picks(rows: &[Row], w: Words) -> Vec<Pick> {
    DOWNLOADS
        .iter()
        .filter(|(_, reference, _)| *reference != "archlinux:base" || cfg!(target_arch = "x86_64"))
        .map(|&(brand, reference, _)| {
            let distro = Distro::of(reference);
            let alias = reference.replace([':', '/'], "-");
            let version = reference
                .rsplit_once(':')
                .map(|(_, v)| v)
                .unwrap_or_default();
            let found = rows.iter().find(|row| {
                row.alias == alias
                    || (row.logo == distro.logo.key()
                        && Distro::order(&row.alias).0 < 11
                        && (version == "latest" || row.version == version))
            });
            let title = if version == "latest" {
                brand.into()
            } else {
                format!("{brand} {version}")
            };
            Pick {
                name: title,
                logo: distro.logo.key(),
                reference,
                have: found.is_some(),
                size: found.map_or_else(String::new, |r| {
                    format!("{} · {}", r.size, w.t("cimages.have"))
                }),
            }
        })
        .collect()
}

pub fn reference(input: &str) -> &str {
    let value = input.trim();
    DOWNLOADS
        .iter()
        .find(|(name, reference, _)| {
            name.eq_ignore_ascii_case(value)
                || reference
                    .split(':')
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(value))
        })
        .map_or(value, |(_, reference, _)| reference)
}
