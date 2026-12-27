//! Brand marks from Simple Icons (CC0), used to identify images. The marks remain
//! trademarks of their owners. Unbranded images use a drawing for their kind.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::distro::Logo;

type Mark = (&'static str, &'static str);

fn mark(key: &str) -> Option<Mark> {
    static MARKS: OnceLock<BTreeMap<&str, Mark>> = OnceLock::new();

    let key = match key {
        "ubuntu" => return Some(("E95420", Logo::Ubuntu.outline())),
        "debian" => return Some(("B8123E", Logo::Debian.outline())),
        "fedora" => return Some(("3C6EB4", Logo::Fedora.outline())),
        "alpine" => return Some(("0D597F", Logo::Alpine.outline())),
        "rocky" | "rockylinux" => return Some(("0B8F64", Logo::Rocky.outline())),
        "amazonlinux" => return Some(("A35D00", Logo::Amazon.outline())),
        "oraclelinux" => return Some(("C74634", Logo::Oracle.outline())),
        "linux" => return Some(("5A5852", Logo::Linux.outline())),
        "varnish" => "web",
        "memcached" | "valkey" => "database",
        "gcc" => "language",
        "busybox" | "registry" | "hello-world" | "pgadmin4" | "mailpit" => "tool",
        "mediawiki" => "app",
        other => other,
    };
    MARKS
        .get_or_init(|| serde_json::from_str(include_str!("logos.json")).expect("invalid logos"))
        .get(key)
        .copied()
}

/// The `d` of an SVG path in a 24 × 24 box. Arc flags have their own spaces.
pub fn logo(key: &str) -> Option<&'static str> {
    mark(key).map(|(_, outline)| outline)
}

pub(super) fn brand(key: &str) -> Option<u32> {
    u32::from_str_radix(mark(key)?.0, 16).ok()
}
