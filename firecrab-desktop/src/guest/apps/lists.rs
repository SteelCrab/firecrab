use std::time::Instant;

use super::{Apps, Family, Job, Problem, valid_id};

impl Family {
    pub(super) fn cache(self) -> (u64, &'static str) {
        match self {
            Self::Apt => (21600, "/var/lib/apt/lists/*_Packages*"),
            Self::Dnf4 => (21600, "/var/cache/dnf/*/repodata/repomd.xml"),
            Self::Dnf5 => (21600, "/var/cache/libdnf5/*/repodata/repomd.xml"),
            Self::Apk2 | Self::Apk3 => (
                14400,
                "/var/cache/apk/APKINDEX* /var/cache/apk/*.adb /etc/apk/cache/APKINDEX* /etc/apk/cache/*.adb",
            ),
            Self::Zypper => (
                600,
                "/var/cache/zypp/solv/*/solv /var/cache/zypp/raw/*/repodata/repomd.xml",
            ),
            Self::Pacman => (21600, "/var/lib/firecrab/pacman/preview/sync/*.db"),
        }
    }

    pub(super) fn refresh(self) -> &'static str {
        match self {
            Self::Apt => "apt-get -o DPkg::Lock::Timeout=120 -o APT::Update::Error-Mode=any update",
            Self::Dnf4 => "dnf --setopt=exit_on_lock=True --refresh makecache",
            Self::Dnf5 => "dnf5 --refresh makecache",
            Self::Apk2 | Self::Apk3 => "apk update",
            Self::Zypper => "zypper -n refresh",
            Self::Pacman => {
                r#"db=/var/lib/firecrab/pacman/preview
mkdir -p "$db" || exit 1
[ -L "$db/local" ] || ln -s /var/lib/pacman/local "$db/local" || exit 1
pacman -Sy --dbpath "$db" >/dev/null"#
            }
        }
    }
}

impl Apps<'_> {
    pub(super) fn ready(&self, start: Instant, lists: bool, force: bool) -> Result<(), Problem> {
        let (age, files) = self.family.cache();
        let check = format!(
            r#"{}
if working; then exit 0; fi
if [ "{}" = no ]; then exit 0; fi
if [ "{}" = no ]; then
    for file in {files}; do
        [ -s "$file" ] || continue
        if [ -f "$root/lists" ]; then read -r stamp < "$root/lists"
        else stamp=$(stat -c %Y "$file" 2>/dev/null); fi
        case "$stamp" in ''|*[!0-9]*) continue;; esac
        age=$(( $(date +%s) - stamp ))
        if [ "$age" -ge 0 ] && [ "$age" -lt {age} ]; then exit 0; fi
        break
    done
fi
echo missing"#,
            include_str!("life.sh"),
            if lists { "yes" } else { "no" },
            if force { "yes" } else { "no" }
        );
        let reply = self.ask_until(&[("ready", &check)], &[], start)?;
        match reply.get("ready")?.trim() {
            "" => Ok(()),
            "missing" => Err(Problem::Loading(self.load_lists(start)?)),
            state => Err(activity(state)),
        }
    }
}

pub(super) fn activity(state: &str) -> Problem {
    match state.split_once(' ') {
        Some(("working", id)) if valid_id(id) => Problem::Working(Job(id.into())),
        Some(("loading", id)) if valid_id(id) => Problem::Loading(Job(id.into())),
        _ => Problem::Busy,
    }
}
