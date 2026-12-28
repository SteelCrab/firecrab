//! The account that `firecrab shell` logs in to, for apps and terminals of the app.

use std::time::Duration;

use super::shell::{Lack, Limit, Place, Shell};

/// As long as `firecrab shell` may take to prepare its account.
pub(crate) const CREATE_ACCOUNT: Duration = Duration::from_secs(900);

/// Only `ready <name>` is an account; any other answer of the sandbox is none. Making it can
/// install packages for minutes: `making` hears when that begins.
pub(crate) fn account(
    shell: &dyn Shell,
    vm: &Place,
    making: &mut dyn FnMut(),
) -> Result<Option<String>, Lack> {
    let script = format!(
        "command -v setpriv >/dev/null || {{ echo no-setpriv; exit 0; }}\n{}",
        include_str!("../../../firecrab-cli/src/sandbox_shell/guest/account.sh")
    );
    let wanted = wanted_account();
    for (action, limit) in [
        (
            "check",
            Limit {
                bytes: 4096,
                ..Limit::READ
            },
        ),
        ("create", Limit::write(CREATE_ACCOUNT, 4096)),
    ] {
        if action == "create" {
            making();
        }
        let out = shell.run(vm, &script, &[action, &wanted], limit)?;
        let text = String::from_utf8_lossy(&out.out);
        match text.strip_suffix('\n').unwrap_or(&text) {
            "missing" if out.code == 0 => continue,
            answer => {
                return Ok(answer
                    .strip_prefix("ready ")
                    .filter(|name| out.code == 0 && valid_account(name) && *name != "root")
                    .map(str::to_owned));
            }
        }
    }
    Ok(None)
}

/// The rule of `firecrab shell`: the login name on this computer, or `dev`.
fn wanted_account() -> String {
    #[cfg(unix)]
    let name = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    #[cfg(windows)]
    let name = std::env::var("USERNAME").unwrap_or_default();
    let name = name.trim();
    if valid_account(name) { name } else { "dev" }.into()
}

pub(crate) fn valid_account(name: &str) -> bool {
    name.len() <= 31
        && name.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}
