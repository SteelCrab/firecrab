//! Pass one request to the window for this user and session.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as local;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as local;

use firecrab_desktop::guest::apps::valid_id;
use firecrab_desktop::session::{MenuChoice, Msg};

#[derive(Debug, Eq, PartialEq)]
pub enum Request {
    Show,
    OpenApp(String, String),
}

impl Request {
    pub fn message(self) -> Msg {
        match self {
            Self::Show => Msg::Menu(MenuChoice::Open),
            Self::OpenApp(vm, id) => Msg::OpenApp { vm, id },
        }
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Show => vec![1],
            Self::OpenApp(vm, id) => format!("\x02{vm} {id}\n").into_bytes(),
        }
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes == [1] {
            return Some(Self::Show);
        }
        let text = std::str::from_utf8(bytes)
            .ok()?
            .strip_prefix('\x02')?
            .strip_suffix('\n')?;
        let (vm, id) = text.split_once(' ')?;
        (valid_id(vm) && valid_id(id)).then(|| Self::OpenApp(vm.into(), id.into()))
    }
}

/// If we cannot reach the other window, start normally.
pub fn forwarded(
    sample: bool,
    words: firecrab_desktop::words::Words,
    request: &Request,
    send: impl Fn(Request) + Send + 'static,
) -> bool {
    let name = if sample { "mock" } else { "app" };
    match local::open(name, request) {
        Ok(None) => {
            if *request == Request::Show {
                eprintln!("{}", words.t("window.already_open"));
            }
            true
        }
        Ok(Some(listener)) => {
            let _ = std::thread::Builder::new().spawn(move || local::listen(listener, send));
            false
        }
        Err(_) => false,
    }
}

#[test]
fn an_incomplete_or_extra_launcher_command_is_never_forwarded() {
    let launch = Request::OpenApp("dev".into(), "org.gnome.TextEditor".into());
    assert_eq!(Request::read(&launch.bytes()), Some(launch));
    for bad in [
        "",
        "\x02dev gimp",
        "\x02dev ../app\n",
        "\x02dev gimp\ncmd\n",
        "\x02dev \n",
    ] {
        assert!(Request::read(bad.as_bytes()).is_none());
    }
}
