//! A line-based shell for the sample sandboxes. All files and processes are fictional.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use firecrab_desktop::distro::Distro;
use firecrab_desktop::lang::Choice;
use firecrab_desktop::words::Words;

pub(super) fn requested() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--sample-shell" {
        return None;
    }
    let (Some(name), Some(image)) = (args.next(), args.next()) else {
        return Some(ExitCode::from(2));
    };
    let choice = match args.next() {
        Some(flag) if flag == "--lang" => {
            args.next().and_then(|s| Choice::of(&s.to_string_lossy()))
        }
        None => Some(Choice::System),
        _ => None,
    };
    let Some(choice) = choice.filter(|_| args.next().is_none()) else {
        return Some(ExitCode::from(2));
    };
    let clean = |arg: std::ffi::OsString| {
        arg.to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
    };
    let words = Words {
        lang: choice.lang(),
    };
    match session(
        io::stdin().lock(),
        io::stdout().lock(),
        &clean(name),
        &clean(image),
        words,
    ) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("{error}");
            Some(ExitCode::FAILURE)
        }
    }
}

fn session(
    input: impl BufRead,
    mut out: impl Write,
    name: &str,
    image: &str,
    w: Words,
) -> io::Result<()> {
    writeln!(out, "{}", w.t("mock.welcome"))?;
    let linux = Distro::of(image);
    let mut dir = "/home/dev";
    let mut lines = input.lines();
    loop {
        let shown = if dir == "/home/dev" { "~" } else { dir };
        write!(out, "dev@{name}:{shown}$ ")?;
        out.flush()?;
        let Some(line) = lines.next() else { break };
        let line = line?;
        let mut parts = line.split_whitespace();
        let Some(cmd) = parts.next() else { continue };
        let arg = line.trim_start()[cmd.len()..].trim();
        match cmd {
            "exit" => break,
            "help" => writeln!(
                out,
                "help  ls  pwd  cd  cat /etc/os-release  uname -a  whoami  hostname  date  free -h  df -h  ps  echo  clear  exit"
            )?,
            "ls" => writeln!(
                out,
                "{}",
                match if arg.is_empty() { dir } else { arg } {
                    "/" => "bin  etc  home  root  tmp  usr  var",
                    "/etc" => "hostname  os-release",
                    "/home/dev" | "~" => "work",
                    _ => "",
                }
            )?,
            "cd" => {
                dir = match arg.trim_end_matches('/') {
                    "" if arg.starts_with('/') => "/",
                    "" | "~" | "/home/dev" => "/home/dev",
                    "." => dir,
                    ".." if dir == "/home/dev/work" => "/home/dev",
                    ".." if dir == "/home/dev" => "/home",
                    ".." => "/",
                    "work" if dir == "/home/dev" => "/home/dev/work",
                    "~/work" | "/home/dev/work" => "/home/dev/work",
                    path => match path.trim_start_matches('/') {
                        "home/dev" => "/home/dev",
                        "bin" => "/bin",
                        "etc" => "/etc",
                        "home" => "/home",
                        "tmp" => "/tmp",
                        "usr" => "/usr",
                        "var" => "/var",
                        _ => {
                            writeln!(out, "cd: {arg}: No such file or directory")?;
                            dir
                        }
                    },
                }
            }
            "pwd" => writeln!(out, "{dir}")?,
            "hostname" => writeln!(out, "{name}")?,
            "whoami" => writeln!(out, "dev")?,
            "cat" if arg == "/etc/os-release" || dir == "/etc" && arg == "os-release" => writeln!(
                out,
                "PRETTY_NAME=\"{}\"\nID={}",
                linux.name,
                linux.logo.key()
            )?,
            "cat" if arg == "/etc/hostname" => writeln!(out, "{name}")?,
            "uname" => writeln!(
                out,
                "Linux {name} 6.12.0 #1 SMP {} GNU/Linux",
                std::env::consts::ARCH
            )?,
            "date" => writeln!(out, "Mon Jun  1 09:00:00 UTC 2026")?,
            "free" => writeln!(
                out,
                "        total   used   free\nMem:    4.0Gi  256Mi  3.7Gi"
            )?,
            "df" => writeln!(
                out,
                "Filesystem  Size  Used  Avail  Use%  Mounted on\n/dev/vda     16G  1.2G    14G    8%  /"
            )?,
            "ps" => writeln!(
                out,
                "  PID TTY      TIME CMD\n    1 ?    00:00:00 init\n   62 tty1 00:00:00 sh\n   63 tty1 00:00:00 ps"
            )?,
            "echo" => writeln!(out, "{arg}")?,
            "clear" => write!(out, "\x1b[2J\x1b[H")?,
            _ => writeln!(out, "{cmd}: command not found")?,
        }
    }
    Ok(())
}
