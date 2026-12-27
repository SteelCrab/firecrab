//! What `firecrab-ui` was asked to do.

use std::ffi::OsString;

use crate::settings::Pictures;
use crate::words::Words;

use crate::lang::Choice;

pub fn help(words: Words, window: bool) -> String {
    let (about, name) = if window {
        ("args.about_window", "firecrab-desktop")
    } else {
        ("args.about", "firecrab-ui")
    };
    let usage = words.fill("args.usage", &[("command", name)]);
    let mut text = format!("{}\n\n{usage}\n\n", words.t(about));
    for (flag, key) in [
        ("    --text", "args.text"),
        ("    --graphics", "args.graphics"),
        ("    --web", "args.web"),
        ("    --port PORT", "args.port"),
        ("    --no-open", "args.no_open"),
        ("    --window", "args.window"),
        ("    --lang TAG", "args.lang"),
        ("    --mock", "args.mock"),
        ("-h, --help", "args.help"),
        ("-V, --version", "args.version"),
    ] {
        if !window
            || matches!(
                key,
                "args.lang" | "args.mock" | "args.help" | "args.version"
            )
        {
            text.push_str(&format!("  {flag:<17}{}\n", words.t(key)));
        }
    }
    text
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Terminal,
    /// `port` 0: a free one.
    Browser {
        port: u16,
        open: bool,
    },
    Window,
    Help,
    Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub way: Way,
    pub mock: bool,
    pub pictures: Option<Pictures>,
    pub language: Option<Choice>,
    pub open_app: Option<(String, String)>,
}

/// Reads the words after the name of the command. The error says which one is wrong.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    read(args, false, Words::of_system())
}

pub fn read(
    args: impl IntoIterator<Item = OsString>,
    window: bool,
    mut words: Words,
) -> Result<Args, String> {
    let mut args = args.into_iter().peekable();
    let mut result = Args {
        way: if window { Way::Window } else { Way::Terminal },
        mock: false,
        pictures: None,
        language: None,
        open_app: None,
    };
    let (mut web, mut open, mut port) = (false, true, None);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_ref(), None), |(a, b)| (a, Some(b)));
        let mut value = || {
            inline
                .map(str::to_owned)
                .or_else(|| args.next().map(|s| s.to_string_lossy().into_owned()))
                .ok_or_else(|| words.fill("args.needs_value", &[("option", flag)]))
        };
        if flag == "--lang" {
            let tag = value()?;
            let choice = Choice::of(&tag)
                .ok_or_else(|| words.fill("args.not_a_language", &[("text", &tag)]))?;
            words.lang = choice.lang();
            result.language = Some(choice);
        } else if window && arg == "--open-app" && result.open_app.is_none() {
            let vm = value()?;
            let id = value()?;
            if !crate::guest::apps::valid_id(&vm) || !crate::guest::apps::valid_id(&id) {
                return Err(words.t("apps_invalid").into());
            }
            result.open_app = Some((vm, id));
        } else if flag == "--port" && !window {
            let text = value()?;
            port = Some(
                text.parse()
                    .map_err(|_| words.fill("args.not_a_port", &[("text", &text)]))?,
            );
        } else {
            match arg.as_ref() {
                "-h" | "--help" => result.way = Way::Help,
                "-V" | "--version" => result.way = Way::Version,
                "--mock" => result.mock = true,
                "--text" if !window => result.pictures = Some(Pictures::Text),
                "--graphics" if !window => result.pictures = Some(Pictures::Graphics),
                "--web" if !window => web = true,
                "--window" if !window => result.way = Way::Window,
                "--no-open" if !window => open = false,
                _ => return Err(words.fill("args.unknown", &[("text", &arg)])),
            }
        }
    }
    if matches!(result.way, Way::Help | Way::Version) {
        return Ok(result);
    }
    if web && result.way == Way::Window {
        return Err(words.fill(
            "args.not_together",
            &[("first", "--web"), ("second", "--window")],
        ));
    }
    if !web && (port.is_some() || !open) {
        return Err(words.t("args.need_web").into());
    }
    if web {
        result.way = Way::Browser {
            port: port.unwrap_or(0),
            open,
        };
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Args, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn the_terminal_is_first_and_the_others_have_a_word() {
        let way = |line| read(line).unwrap().way;
        assert_eq!(way(""), Way::Terminal);
        assert_eq!(way("--window"), Way::Window);
        assert_eq!(
            way("--web"),
            Way::Browser {
                port: 0,
                open: true
            }
        );
        let other = Way::Browser {
            port: 7070,
            open: false,
        };
        assert_eq!(way("--web --port 7070 --no-open"), other);
        assert_eq!(way("--no-open --port=7070 --web"), other);
        assert_eq!(way("--web -h"), Way::Help);
        assert_eq!(way("-V"), Way::Version);
        assert!(read("--mock").unwrap().mock);
        assert!(!read("").unwrap().mock);
    }

    #[test]
    fn the_terminal_can_choose_pictures_for_one_start() {
        assert_eq!(read("").unwrap().pictures, None);
        assert_eq!(read("--text").unwrap().pictures, Some(Pictures::Text));
        assert_eq!(
            read("--mock --graphics").unwrap().pictures,
            Some(Pictures::Graphics)
        );
        for korean in [false, true] {
            let text = help(if korean { Words::KO } else { Words::EN }, false);
            assert!(text.contains("--text") && text.contains("--graphics"));
        }
    }

    #[test]
    fn choosing_a_language_is_allowed_for_one_start() {
        assert!(read("--lang ko").is_ok());
        assert!(read("--lang=system --web").is_ok());
        assert!(read("--lang invalid").is_err());
    }

    #[test]
    fn only_the_window_accepts_a_launcher_with_two_valid_identifiers() {
        let window =
            |line: &str| super::read(line.split_whitespace().map(OsString::from), true, Words::EN);
        let start = "--mock --open-app dev org.gnome.TextEditor";
        assert!(window(start).is_ok());
        assert!(read(start).is_err());
        for bad in [
            "--open-app dev",
            "--open-app ../dev gimp",
            "--open-app dev --mock",
            "--open-app dev gimp more",
            "--open-app dev gimp --open-app dev gimp",
        ] {
            assert!(window(bad).is_err());
        }
    }

    #[test]
    fn a_wrong_word_is_said() {
        for (line, word) in [
            ("--color", "--color"),
            ("--web --port", "--port"),
            ("--web --port x", "x"),
            ("--web --port=70000", "70000"),
            ("--port 80", "--web"),
            ("--no-open", "--web"),
            ("--web --window", "--window"),
        ] {
            let error = read(line).unwrap_err();
            assert!(error.contains(word), "{line}: {error}");
        }
    }
}
