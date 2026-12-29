//! Keep the terminal attached so the command can wait for SSH and ask questions.

use std::process::{Command, ExitCode};

use firecrab_desktop::lang::Lang;
use firecrab_desktop::words::Words;

pub(super) fn requested() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--wait-shell" {
        return None;
    }
    let lang = args.next().and_then(|s| Lang::of(&s.to_string_lossy()));
    let (Some(lang), Some(program), Some(vm)) = (lang, args.next(), args.next()) else {
        return Some(ExitCode::from(2));
    };
    let option = args.next();
    if option.as_ref().is_some_and(|s| s != "--no-folder") || args.next().is_some() {
        return Some(ExitCode::from(2));
    }
    eprintln!("{}", Words { lang }.t("terminal.wait_ssh"));
    let mut shell = Command::new(program);
    shell
        .env("FIRECRAB_SHELL_HINT", Words { lang }.t("account.earlier"))
        .arg("shell")
        .arg(vm)
        .args(option);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        eprintln!("{}", shell.exec());
    }
    #[cfg(windows)]
    match shell.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => eprintln!("{error}"),
    }
    Some(ExitCode::from(125))
}
