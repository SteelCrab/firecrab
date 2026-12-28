use std::ops::{Index, IndexMut};

use super::{ContainerKind, Preset, Reach, Rights, Rule, What};

impl Preset {
    pub fn rights(self) -> Rights {
        use Rule::{Allow, Ask, Block};
        Rights(match self {
            Self::LookOnly => [Ask, Block, Block, Block, Block, Block, Block, Block],
            Self::Ask => [Allow, Ask, Ask, Ask, Ask, Ask, Ask, Ask],
            Self::Approve => [Allow, Allow, Allow, Ask, Allow, Allow, Ask, Ask],
            Self::All => [Allow, Allow, Allow, Allow, Allow, Allow, Allow, Ask],
        })
    }
}

impl Default for Rights {
    fn default() -> Self {
        Preset::Ask.rights()
    }
}
impl Rights {
    pub fn preset(self) -> Option<Preset> {
        use Preset::*;
        [LookOnly, Ask, Approve, All]
            .into_iter()
            .find(|p| p.rights() == self)
    }
}
impl Index<Reach> for Rights {
    type Output = Rule;
    fn index(&self, r: Reach) -> &Rule {
        &self.0[r as usize]
    }
}
impl IndexMut<Reach> for Rights {
    fn index_mut(&mut self, r: Reach) -> &mut Rule {
        &mut self.0[r as usize]
    }
}

impl What {
    pub fn reach(&self) -> Reach {
        match self {
            Self::Command { line, .. } => command(line).primary(),
            Self::Files(_) | Self::Search(_) => Reach::File,
            Self::Container { .. } => Reach::Container,
            Self::Grant { folders, .. } if !folders.is_empty() => Reach::File,
            Self::Grant { internet: true, .. } => Reach::Internet,
            Self::Grant { .. } => Reach::Command,
            Self::App { .. } | Self::Setup(_) => Reach::App,
            Self::Screen(_) => Reach::Screen,
            Self::Fetch(_) => Reach::Internet,
            Self::CommandTitle { .. } | Self::Tool { .. } | Self::Question(_) | Self::Plan(_) => {
                Reach::Command
            }
        }
    }

    pub fn touched(&self) -> Self {
        if let Self::Command { line, .. } = self
            && let Some(container) = command(line).container
        {
            return container;
        }
        self.clone()
    }
}

pub(super) const PROGRAMS: &[(Reach, &[&str])] = &[
    (Reach::Container, &["podbag", "docker", "podman"]),
    (
        Reach::Port,
        &["socat", "nc", "ncat", "ssh", "iptables", "nft"],
    ),
    (
        Reach::Sandbox,
        &[
            "shutdown",
            "halt",
            "poweroff",
            "reboot",
            "init",
            "telinit",
            "systemctl",
        ],
    ),
];
pub(super) const MAX_COMMAND: usize = 1024 * 1024;

impl What {
    pub(super) fn rows(&self, extra: &[Reach]) -> Vec<Reach> {
        let mut rows = match self {
            Self::Question(_)
            | Self::CommandTitle { .. }
            | Self::Plan(_)
            | Self::Tool { .. }
            | Self::Grant { .. }
            | Self::Setup(_) => {
                return vec![];
            }
            Self::Command { line, .. } if line.len() > MAX_COMMAND => return vec![],
            Self::Command { line, .. } => command(line).reaches,
            Self::Screen(act) if act.program() => vec![Reach::Screen, Reach::Command],
            _ => vec![self.reach()],
        };
        for &r in extra {
            if !rows.contains(&r) {
                rows.push(r);
            }
        }
        rows
    }
}

impl Rights {
    pub(super) fn rule(self, rows: &[Reach]) -> Rule {
        rows.iter().map(|&r| self[r]).max().unwrap_or(Rule::Ask)
    }
}

pub fn decide(rights: Rights, what: &What, extra: &[Reach]) -> Rule {
    if let What::Tool { server, .. } = what {
        // Account connectors operate outside the sandbox, even on the most permissive preset.
        return if server == "codex_apps" || server.is_empty() {
            Rule::Ask
        } else {
            Rule::Allow
        };
    }
    if let What::Screen(act) = what {
        return match rights[Reach::Screen] {
            Rule::Block => Rule::Block,
            _ if act.reading() => Rule::Allow,
            Rule::Ask => Rule::Block,
            Rule::Allow if act.program() && rights[Reach::Command] == Rule::Block => Rule::Block,
            Rule::Allow => Rule::Allow,
        };
    }
    let rule = rights.rule(&what.rows(extra));
    if rights[Reach::Screen] != Rule::Allow
        && matches!(what,What::Command{line,..} if line.contains("fc-screen"))
    {
        return rule.max(Rule::Ask);
    }
    rule
}

#[derive(Default, Debug)]
pub struct Command {
    pub reaches: Vec<Reach>,
    pub container: Option<What>,
}

impl Command {
    pub fn primary(&self) -> Reach {
        [
            Reach::Sandbox,
            Reach::Container,
            Reach::Port,
            Reach::Internet,
        ]
        .into_iter()
        .find(|r| self.reaches.contains(r))
        .unwrap_or(Reach::Command)
    }
    fn add(&mut self, r: Reach) {
        if !self.reaches.contains(&r) {
            self.reaches.push(r);
        }
    }

    fn parse(&mut self, line: &str, depth: usize) {
        if self.scan(&mut line.chars(), None, depth).is_err() {
            self.add(Reach::Command);
            for word in line.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
                if let Some(row) = program_row(word) {
                    self.add(row);
                } else if internet(word, &[], true) {
                    self.add(Reach::Internet);
                }
            }
        }
    }

    fn scan(
        &mut self,
        input: &mut std::str::Chars<'_>,
        end: Option<char>,
        depth: usize,
    ) -> Result<(), ()> {
        if depth > 8 {
            return Err(());
        }
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quote = None;
        let mut started = false;
        let mut docs = Vec::new();
        let mut shell = false;
        let mut piped = false;
        let mut here_string = false;
        let mut redirect = false;
        while let Some(ch) = input.next() {
            if ch == '\\' && quote != Some('\'') {
                let escaped = input.next().ok_or(())?;
                if escaped != '\n' {
                    word.push(escaped);
                    started = true;
                }
            } else if quote == Some(ch) {
                quote = None;
            } else if quote.is_none()
                && (ch == '$' && input.as_str().starts_with(['\'', '"', '['])
                    || matches!(ch, '<' | '>') && input.as_str().starts_with('('))
            {
                return Err(());
            } else if quote != Some('\'')
                && (ch == '$' && input.as_str().starts_with('(') || ch == '\x60' && end != Some(ch))
            {
                let close = if ch == '$' {
                    input.next();
                    ')'
                } else {
                    ch
                };
                self.scan(input, Some(close), depth + 1)?;
                word.push('$');
                started = true;
            } else if quote.is_some() {
                word.push(ch);
            } else if matches!(ch, '\'' | '"') {
                started = true;
                quote = Some(ch);
            } else if ch == '#' && !started {
                *input = input.as_str().trim_start_matches(|c| c != '\n').chars();
            } else if matches!(ch, '<' | '>') {
                if started && !redirect && !word.bytes().all(|b| b.is_ascii_digit()) {
                    words.push(std::mem::take(&mut word));
                }
                word.clear();
                started = false;
                if ch == '<' && input.as_str().starts_with('<') {
                    input.next();
                    if input.as_str().starts_with('<') {
                        input.next();
                        here_string = true;
                        redirect = true;
                    } else {
                        docs.push(delimiter(input)?);
                    }
                } else {
                    if input.as_str().starts_with(['>', '&', '|']) {
                        input.next();
                    }
                    redirect = true;
                }
            } else if ch.is_whitespace()
                || matches!(ch, ';' | '&' | '|' | '(' | ')')
                || end == Some(ch)
            {
                if started {
                    if redirect {
                        word.clear();
                        redirect = false;
                    } else {
                        words.push(std::mem::take(&mut word));
                    }
                    started = false;
                }
                if ch.is_whitespace() && ch != '\n' {
                    continue;
                }
                if redirect {
                    return Err(());
                }
                let reads = self.program(&words, depth)?;
                if reads && (piped || here_string) {
                    return Err(());
                }
                shell |= reads;
                here_string = false;
                if ch == '|' && input.as_str().starts_with('|') {
                    input.next();
                    piped = false;
                } else if ch == '|' {
                    if input.as_str().starts_with('&') {
                        input.next();
                    }
                    piped = true;
                } else if !words.is_empty() {
                    piped = false;
                }
                words.clear();
                if end == Some(ch) {
                    return Ok(());
                }
                if ch == '(' {
                    self.scan(input, Some(')'), depth + 1)?;
                }
                if ch == '\n' {
                    for (name, tabs, quoted) in docs.drain(..) {
                        let body = input.as_str();
                        loop {
                            let line = input.as_str();
                            if line.is_empty() {
                                return Err(());
                            }
                            let (part, rest) = line.split_once('\n').unwrap_or((line, ""));
                            *input = rest.chars();
                            if (if tabs {
                                part.trim_start_matches('\t')
                            } else {
                                part
                            }) == name
                            {
                                let body = &body[..body.len() - line.len()];
                                if !quoted && (body.contains("$(") || body.contains('\x60')) {
                                    return Err(());
                                }
                                if shell {
                                    self.parse(body, depth + 1);
                                }
                                break;
                            }
                        }
                    }
                    shell = false;
                }
            } else {
                started = true;
                word.push(ch);
            }
        }
        if quote.is_some() || end.is_some() || !docs.is_empty() {
            return Err(());
        }
        if started && !redirect {
            words.push(word);
        }
        if self.program(&words, depth)? && (piped || here_string) {
            return Err(());
        }
        Ok(())
    }

    // Return whether a shell reads the following here-document.
    fn program(&mut self, mut words: &[String], depth: usize) -> Result<bool, ()> {
        while let Some((first, args)) = words.split_first() {
            let bin = first.rsplit('/').next().unwrap_or_default();
            words = args;
            match bin {
                "do" | "then" | "else" | "elif" | "if" | "while" | "until" | "!" | "{" | "}"
                | "coproc" => continue,
                "sudo" | "env" | "command" | "exec" | "doas" | "time" | "nohup" | "setsid"
                | "nice" | "ionice" | "stdbuf" | "xargs" | "watch" | "flock" | "timeout" => {
                    words = flags(bin, args);
                    if bin == "watch"
                        && let [script] = words
                    {
                        self.parse(script, depth + 1);
                        return Ok(false);
                    }
                    if bin == "env" {
                        for (i, arg) in args[..args.len() - words.len()].iter().enumerate() {
                            if matches!(arg.as_str(), "-S" | "--split-string")
                                && let Some(script) = args.get(i + 1)
                            {
                                self.parse(script, depth + 1);
                            } else if let Some(script) = arg
                                .strip_prefix("--split-string=")
                                .or_else(|| arg.strip_prefix("-S"))
                            {
                                self.parse(script, depth + 1);
                            }
                        }
                    }
                    if matches!(bin, "timeout" | "flock") {
                        words = words.get(1..).unwrap_or_default();
                        if bin == "flock"
                            && let Some(script) = shell_command(words)
                        {
                            self.parse(script, depth + 1);
                            return Ok(false);
                        }
                    }
                    continue;
                }
                _ if first.split_once('=').is_some_and(|(k, _)| {
                    !k.is_empty() && k.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
                }) =>
                {
                    continue;
                }
                _ if first.contains('$') => return Err(()),
                "eval" | "source" | "." | "trap" | "alias" | "function" | "busybox" | "toybox" => {
                    return Err(());
                }
                "python" | "python3" | "perl" | "ruby" | "node" | "php" | "lua"
                    if args.iter().any(|s| {
                        s.strip_prefix('-')
                            .is_some_and(|flag| flag.starts_with(['c', 'e', 'r']))
                    }) =>
                {
                    return Err(());
                }
                "su" | "sh" | "ash" | "bash" | "zsh" | "dash" | "ksh" | "fish" => {
                    if let Some(inner) = shell_command(args) {
                        if inner.starts_with(['-', '+']) {
                            return Err(());
                        }
                        self.parse(inner, depth + 1);
                        return Ok(false);
                    }
                    self.add(Reach::Command);
                    return Ok(true);
                }
                _ => {}
            }
            let arg = flags(bin, args).first().map_or("", String::as_str);
            match program_row(bin) {
                Some(Reach::Container) => {
                    self.add(Reach::Container);
                    self.container = Some(container(args));
                    return Ok(false);
                }
                Some(Reach::Sandbox)
                    if match bin {
                        "init" | "telinit" => matches!(arg, "0" | "6"),
                        "systemctl" => args.iter().any(|s| power(s)),
                        _ => true,
                    } =>
                {
                    self.add(Reach::Sandbox);
                    return Ok(false);
                }
                Some(Reach::Port) => self.add(Reach::Port),
                _ if internet(bin, args, false) => self.add(Reach::Internet),
                _ => {}
            }
            self.add(Reach::Command);
            break;
        }
        Ok(false)
    }
}

fn power(word: &str) -> bool {
    matches!(
        word.strip_suffix(".target").unwrap_or(word),
        "poweroff"
            | "reboot"
            | "shutdown"
            | "halt"
            | "kexec"
            | "soft-reboot"
            | "rescue"
            | "emergency"
    )
}

fn delimiter(input: &mut std::str::Chars<'_>) -> Result<(String, bool, bool), ()> {
    let tabs = input.as_str().starts_with('-');
    if tabs {
        input.next();
    }
    let mut name = String::new();
    let mut quote = None;
    let mut quoted = false;
    *input = input.as_str().trim_start_matches([' ', '\t']).chars();
    while let Some(ch) = input.clone().next() {
        if quote == Some(ch) {
            quote = None;
        } else if ch == '\\' && quote != Some('\'') {
            quoted = true;
            input.next();
            name.push(input.clone().next().ok_or(())?);
        } else if quote.is_some() {
            name.push(ch);
        } else if matches!(ch, '\'' | '"') {
            quoted = true;
            quote = Some(ch);
        } else if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>') {
            break;
        } else {
            name.push(ch);
        }
        input.next();
    }
    if name.is_empty() || quote.is_some() {
        return Err(());
    }
    Ok((name, tabs, quoted))
}

fn program_row(name: &str) -> Option<Reach> {
    PROGRAMS
        .iter()
        .find_map(|&(row, names)| names.contains(&name).then_some(row))
}

fn internet(bin: &str, args: &[String], uncertain: bool) -> bool {
    match bin {
        "curl" | "wget" => true,
        "git" => {
            uncertain
                || flags(bin, args)
                    .first()
                    .is_some_and(|s| matches!(s.as_str(), "clone" | "fetch" | "pull" | "push"))
        }
        "apt" | "apt-get" | "dnf" | "yum" | "apk" | "zypper" | "pacman" | "brew" | "npm"
        | "pip" | "pip3" | "pipx" | "cargo" | "pnpm" | "yarn" | "bun" | "uv" | "go" | "gem"
        | "snap" | "flatpak" | "composer" | "poetry" => {
            uncertain
                || args
                    .iter()
                    .any(|s| matches!(s.as_str(), "add" | "i" | "install" | "-S" | "-Syu"))
        }
        _ => false,
    }
}

fn container(args: &[String]) -> What {
    let mut args = flags("docker", args);
    let kind = match args.first().map(String::as_str) {
        Some("volume") => ContainerKind::Volume,
        Some("image" | "images" | "pull" | "push" | "rmi" | "tag") => ContainerKind::Image,
        Some("network") => ContainerKind::Network,
        _ => ContainerKind::Container,
    };
    if matches!(
        args.first().map(String::as_str),
        Some("container" | "volume" | "image" | "compose" | "network")
    ) {
        args = flags("docker", &args[1..]);
    }
    let act = args.first().cloned().unwrap_or_default();
    let rest = args.get(1..).unwrap_or_default();
    let name = if kind == ContainerKind::Container && matches!(act.as_str(), "run" | "create") {
        rest.iter().enumerate().find_map(|(i, arg)| {
            if arg == "--name" {
                rest.get(i + 1).map(String::as_str)
            } else {
                arg.strip_prefix("--name=")
            }
        })
    } else {
        let mut names = rest.iter().map(String::as_str);
        let mut options = true;
        let mut one = None;
        while let Some(arg) = names.next() {
            if options && arg == "--" {
                options = false;
                continue;
            }
            if options && arg.starts_with('-') {
                let value = match act.as_str() {
                    "exec" => matches!(
                        arg,
                        "-u" | "-w" | "-e" | "--user" | "--workdir" | "--env" | "--env-file"
                    ),
                    "rm" | "remove" | "stop" | "start" | "restart" | "kill" | "pause" => {
                        matches!(arg, "-t" | "--time" | "-s" | "--signal")
                    }
                    _ => false,
                };
                if value {
                    names.next();
                }
                continue;
            }
            if one.is_some() {
                one = None;
                break;
            }
            one = Some(arg);
            if act == "exec" {
                break;
            }
        }
        one
    };
    What::Container {
        kind,
        name: name
            .filter(|name| !name.starts_with('-'))
            .unwrap_or_default()
            .into(),
        act,
    }
}

fn shell_command(args: &[String]) -> Option<&str> {
    let mut args = args.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        if matches!(
            flag,
            "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file" | "--shell"
        ) {
            args.next();
        } else if flag == "--command"
            || flag.starts_with('-') && !flag.starts_with("--") && flag.contains('c')
        {
            return args.next();
        } else if let Some(script) = flag.strip_prefix("--command=") {
            return Some(script);
        }
    }
    None
}

fn flags<'a>(bin: &str, mut args: &'a [String]) -> &'a [String] {
    while let Some((flag, rest)) = args.split_first() {
        if !flag.starts_with('-') {
            break;
        }
        args = rest;
        if flag == "--" {
            break;
        }
        let takes = match bin {
            "sudo" => (
                "aCcDghpRrTtuU",
                &[
                    "--auth-type",
                    "--close-from",
                    "--chdir",
                    "--group",
                    "--host",
                    "--prompt",
                    "--chroot",
                    "--role",
                    "--command-timeout",
                    "--type",
                    "--user",
                    "--other-user",
                ][..],
            ),
            "doas" => ("Cu", &[][..]),
            "env" => ("CuS", &["--unset", "--chdir", "--split-string"][..]),
            "timeout" => ("ks", &["--kill-after", "--signal"][..]),
            "nice" => ("n", &["--adjustment"][..]),
            "ionice" => (
                "cnpPu",
                &["--class", "--classdata", "--pid", "--pgid", "--uid"][..],
            ),
            "stdbuf" => ("ioe", &["--input", "--output", "--error"][..]),
            "watch" => ("n", &["--interval"][..]),
            "flock" => ("wE", &["--wait", "--conflict-exit-code"][..]),
            "xargs" => (
                "adILnPs",
                &[
                    "--arg-file",
                    "--delimiter",
                    "--replace",
                    "--max-lines",
                    "--max-args",
                    "--max-procs",
                    "--max-chars",
                ][..],
            ),
            "exec" => ("a", &[][..]),
            "time" => ("fo", &["--format", "--output"][..]),
            "git" => ("Cc", &["--git-dir", "--work-tree"][..]),
            "docker" | "podbag" | "podman" => (
                "ugCcHtf",
                &[
                    "--user",
                    "--group",
                    "--context",
                    "--host",
                    "--time",
                    "--tail",
                ][..],
            ),
            _ => ("", &[][..]),
        };
        let value = if flag.starts_with("--") {
            takes.1.contains(&flag.as_str())
        } else {
            flag[1..]
                .char_indices()
                .find(|(_, c)| takes.0.contains(*c))
                .is_some_and(|(i, _)| i + 2 == flag.len())
        };
        if value && !args.is_empty() {
            args = &args[1..];
        }
    }
    args
}

pub fn command(line: &str) -> Command {
    let mut result = Command::default();
    if line.len() <= MAX_COMMAND {
        result.parse(line, 0);
    }
    if result.reaches.is_empty() {
        result.add(Reach::Command);
    }
    result
}
