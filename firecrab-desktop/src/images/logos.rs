//! Brand marks from Simple Icons (CC0), used to identify images. The marks remain
//! trademarks of their owners. Unbranded images use a drawing for their kind.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::distro::Logo;

type Mark = (&'static str, &'static str);

fn marks() -> &'static BTreeMap<&'static str, Mark> {
    static MARKS: OnceLock<BTreeMap<&str, Mark>> = OnceLock::new();
    MARKS.get_or_init(|| serde_json::from_str(include_str!("logos.json")).expect("invalid logos"))
}

pub(crate) fn logos() -> impl Iterator<Item = &'static str> {
    marks().keys().copied()
}

pub(crate) fn logo_key(key: &str) -> &str {
    match key {
        "rockylinux" => "rocky",
        "varnish" => "web",
        "memcached" | "valkey" => "database",
        "gcc" => "language",
        "busybox" | "registry" | "hello-world" | "pgadmin4" | "mailpit" => "tool",
        "mediawiki" => "app",
        other => other,
    }
}

fn mark(key: &str) -> Option<Mark> {
    match logo_key(key) {
        "ubuntu" => Some(("E95420", Logo::Ubuntu.outline())),
        "debian" => Some(("B8123E", Logo::Debian.outline())),
        "fedora" => Some(("3C6EB4", Logo::Fedora.outline())),
        "alpine" => Some(("0D597F", Logo::Alpine.outline())),
        "rocky" => Some(("0B8F64", Logo::Rocky.outline())),
        "amazonlinux" => Some(("A35D00", Logo::Amazon.outline())),
        "oraclelinux" => Some(("C74634", Logo::Oracle.outline())),
        "linux" => Some(("5A5852", Logo::Linux.outline())),
        other => marks().get(other).copied(),
    }
}

/// The `d` of an SVG path in a 24 × 24 box. Arc flags have their own spaces.
pub fn logo(key: &str) -> Option<&'static str> {
    mark(key).map(|(_, outline)| outline)
}

pub(crate) fn brand(key: &str) -> Option<u32> {
    u32::from_str_radix(mark(key)?.0, 16).ok()
}
