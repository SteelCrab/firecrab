use super::Error;
use crate::guest::shell::{Lack, Part};

impl Lack {
    pub fn kernel_parts(&self) -> Option<String> {
        let Lack::Kernel(parts) = self else {
            return None;
        };
        let names = parts
            .iter()
            .map(|p| match p {
                Part::Overlay => "overlay",
                Part::Bridge => "bridge",
                Part::Veth => "veth",
                Part::Nftables => "nftables",
            })
            .collect::<Vec<_>>();
        Some(names.join(", "))
    }
}

impl Error {
    /// Pass |key, values| words.fill(key, values) from any view.
    pub fn message(&self, fill: impl FnOnce(&'static str, &[(&str, &str)]) -> String) -> String {
        let key = match self {
            Error::Program(lines) if !lines.is_empty() => return lines.join("\n"),
            Error::Program(_) => "guest.failed",
            Error::Changed(_) => "guest.podbag_changed",
            Error::UsedBy(names) => {
                return fill("guest.podbag_used", &[("names", &names.join(", "))]);
            }
            Error::Protected => "guest.podbag_protected",
            Error::NotFound => "guest.unknown",
            Error::Environment(key) => return fill("guest.podbag_environment", &[("name", key)]),
            Error::Invalid => "guest.invalid",
            Error::Incomplete => "guest.podbag_incomplete",
            Error::Checksum => "guest.checksum",
            Error::Download(url) => return fill("guest.podbag_download", &[("url", url)]),
            Error::MissingCurl(url) => return fill("guest.curl", &[("url", url)]),
            Error::Architecture => "guest.arch",
            Error::NoPort => "guest.port",
            Error::Lack(lack) => match lack {
                Lack::Off => "guest.off",
                Lack::Starting => "guest.starting",
                Lack::Elsewhere => "guest.elsewhere",
                Lack::NoAnswer(s) if !s.is_empty() => return s.clone(),
                Lack::NoAnswer(_) => "guest.failed",
                Lack::Timeout => "guest.ssh_timeout",
                Lack::TooLarge => "guest.ssh_limit",
                Lack::Busy => "command.busy",
                Lack::Invalid => "guest.invalid",
                Lack::Asleep => "guest.podbag_asleep",
                Lack::Stopped => "command.stopped",
                Lack::Podbag { found: Some(found) } => {
                    return fill("guest.engine_old", &[("found", found)]);
                }
                Lack::Podbag { found: None } => "guest.podbag",
                Lack::Cgroup => "guest.podbag_cgroup",
                Lack::Newer(version) => return fill("guest.podbag_newer", &[("version", version)]),
                Lack::Kernel(_) => "guest.kernel",
                Lack::Computer(_) => "guest.computer",
                Lack::Windows => "guest.windows",
                Lack::NoScreen(_) => "guest.no_screen",
            },
        };
        fill(key, &[])
    }
}

#[test]
fn an_old_engine_reports_its_version_and_waiting_uses_no_protocol_name() {
    let words = crate::words::Words::EN;
    let message = |lack| Error::Lack(lack).message(|key, values| words.fill(key, values));
    assert!(
        message(Lack::Podbag {
            found: Some("0.5.2".into())
        })
        .contains("0.5.2")
    );
    assert!(!message(Lack::Starting).contains("SSH"));
    assert!(!message(Lack::Timeout).contains("SSH"));
}
