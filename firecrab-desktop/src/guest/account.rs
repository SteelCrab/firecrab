//! The account that `firecrab shell` logs in to, for apps and terminals of the app.

use std::time::Duration;

use super::shell::{Lack, Limit, Place, Shell};

/// As long as `firecrab shell` may take to prepare its account.
pub(crate) const CREATE_ACCOUNT: Duration = Duration::from_secs(900);

const SCRIPT: &str = include!("../../../firecrab-cli/src/sandbox_shell/guest/script.rs");

pub(crate) enum Account {
    User(String),
    Root(Root),
}

pub(crate) struct Root {
    pub reason: crate::words::Text,
    pub detail: String,
}

fn answer(text: &str, stderr: &[u8]) -> Result<Account, Lack> {
    if let Some(user) = text.strip_prefix("ready ")
        && valid_account(user)
        && user != "root"
    {
        return Ok(Account::User(user.into()));
    }
    let error = String::from_utf8_lossy(stderr);
    let reason = match text {
        "stopping" => return Err(Lack::Stopping),
        "no-packages" if error.lines().next() == Some("offline") => "account.reason.offline",
        "no-packages" => "account.reason.packages",
        "no-name" => "account.reason.name",
        "outdated" => "account.reason.restart",
        "unsupported" | "no-setpriv" => "account.reason.unsupported",
        _ => "account.reason.failed",
    };
    let detail = if text == "no-packages" {
        error
            .lines()
            .rev()
            .map(str::trim)
            .find(|s| !s.is_empty() && *s != "offline")
            .map(super::shell::clean)
            .unwrap_or_default()
    } else {
        String::new()
    };
    Ok(Account::Root(Root { reason, detail }))
}

/// A transport error is never a reason to open a different account.
pub(crate) fn account(
    shell: &dyn Shell,
    vm: &Place,
    making: &mut dyn FnMut(),
) -> Result<Account, Lack> {
    let wanted = wanted_account();
    let check = Limit {
        bytes: 4096,
        ..Limit::READ
    };
    let mut out = shell.run(vm, SCRIPT, &["check", &wanted], check)?;
    if out.code == 0 && matches!(out.out.as_slice(), b"missing" | b"missing\n") {
        making();
        out = shell.run(
            vm,
            SCRIPT,
            &["create", &wanted],
            Limit::write(CREATE_ACCOUNT, 4096),
        )?;
    }
    if out.code != 0 {
        return answer("", &[]);
    }
    let text = String::from_utf8_lossy(&out.out);
    answer(text.strip_suffix('\n').unwrap_or(&text), &out.err)
}

#[test]
fn a_package_failure_keeps_the_last_line_and_distinguishes_an_offline_guest() {
    for (stderr, reason) in [
        ("offline\nfirst\ndns failed\n", "account.reason.offline"),
        ("first\ndns failed\n", "account.reason.packages"),
    ] {
        let Account::Root(root) = answer("no-packages", stderr.as_bytes()).unwrap() else {
            panic!()
        };
        assert_eq!(root.reason, reason);
        assert_eq!(root.detail, "dns failed");
    }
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
