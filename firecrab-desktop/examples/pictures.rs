//! Pictures of the window with sample data, drawn without a screen:
//! `cargo run --example pictures -- FOLDER`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use firecrab_desktop::app::{Desktop, Jobs, Msg, SIZE};
use firecrab_desktop::host::{Host, Network, Snapshot, Trouble, VmState};
use firecrab_desktop::icons;
use firecrab_desktop::mock::{Mock, vm};
use firecrab_desktop::settings::{Settings, Store};
use firecrab_desktop::words::Words;
use podbag_ui::testing::Harness;
use podbag_ui::ui::UiView;
use podbag_ui::{Id, KeyPress, ModifiersState, NamedKey, Point, Rect, WindowFrame, load_fonts};

const SMALL: (f32, f32) = (680., 460.);

type Window = Harness<UiView<Desktop>>;

fn folder(path: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(path)
}

fn no_sandboxes() -> Mock {
    let mock = Mock::sample();
    if let Ok(snapshot) = &mut *mock.state.lock().unwrap() {
        snapshot.vms.clear();
        snapshot.folders.clear();
    }
    mock
}

/// More sandboxes than fit in the title bar, in every state.
fn many() -> Mock {
    let mock = Mock::sample();
    if let Ok(Snapshot { vms, folders, .. }) = &mut *mock.state.lock().unwrap() {
        for (i, (name, image, state)) in [
            ("api", "alpine-3.24.1", VmState::Running),
            ("build-server", "rocky-9.8", VmState::Running),
            ("worker", "worker-image", VmState::Starting),
            ("broken", "ubuntu-26.04", VmState::Error),
            ("a-sandbox-with-a-long-name", "debian-13", VmState::Running),
            ("docs", "ubuntu-26.04", VmState::Stopped),
        ]
        .into_iter()
        .enumerate()
        {
            vms.push(vm(&format!("more-{i}"), name, image, state));
        }
        folders[0].state = "failed".into();
        folders[0].text =
            "The folder is not on this Mac any more. Put it back, or disconnect it.".into();
    }
    mock
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("the folder for the pictures");
    std::fs::create_dir_all(&out).expect("make the folder");
    icons::install();

    let stage = std::env::args().nth(2).unwrap_or_else(|| "all".into());
    if matches!(
        stage.as_str(),
        "chats" | "preview" | "look" | "accounts" | "screen"
    ) {
        chats(Path::new(&out), &stage);
        return;
    }
    #[cfg(unix)]
    if stage == "terminal" {
        terminals(Path::new(&out));
        return;
    }
    if stage != "legacy" {
        design(Path::new(&out), &stage);
        return;
    }

    let draw =
        |name: &str, mock: Mock, (w, h), korean: bool, settings, act: &dyn Fn(&mut Window)| {
            let app = Desktop::with_store(
                Arc::new(mock),
                Jobs::Inline,
                if korean { Words::KO } else { Words::EN },
                Store::memory(settings),
                true,
            );
            let mut window = Harness::with_fonts(UiView::new(app), w, h, load_fonts());
            // As on macOS, which draws its window buttons at the left itself.
            window.set_window_frame(WindowFrame::Overlay(Rect::new(65., 19., 14., 14.)));
            window.set_dark(name.starts_with("dark"));
            act(&mut window);
            save(&mut window, Path::new(&out), name);
        };
    let picture = |name: &str, mock: Mock, size, korean, act: &dyn Fn(&mut Window)| {
        let settings = Settings {
            guided: true,
            tips: false,
            ..Settings::default()
        };
        draw(name, mock, size, korean, settings, act);
    };
    let tab = |vm: &str| Id::of(("vm", vm));
    let nothing = |_: &mut Window| {};

    picture("main", Mock::sample(), SIZE, true, &nothing);
    picture("dark", Mock::sample(), SIZE, true, &nothing);
    picture("english", Mock::sample(), SIZE, false, &nothing);
    picture("dark-small", Mock::sample(), SMALL, false, &nothing);
    picture("off", Mock::sample(), SIZE, true, &|w| {
        w.click_id(tab("2"));
        w.click_id(Id::of("more"));
    });
    picture("dark-off", Mock::sample(), SIZE, true, &|w| {
        w.click_id(tab("2"));
    });
    picture("menu", Mock::sample(), SIZE, true, &|w| {
        let id = Id::of(("folder-menu", folder("work/shop-api")));
        w.click_id(id);
    });
    picture("many", many(), SMALL, true, &|w| w.click_id(tab("1")));
    picture("many-end", many(), SIZE, false, &|w| {
        for _ in 0..6 {
            w.press_key(KeyPress::named(NamedKey::Tab).with_mods(ModifiersState::CONTROL));
        }
    });
    picture("client-frame", many(), SIZE, true, &|w| {
        w.set_window_frame(WindowFrame::Client { maximized: false });
        w.input(podbag_ui::Synthetic::Move(Point::new(SIZE.0 - 20., 10.)));
    });
    picture("wide", Mock::sample(), (1500., 800.), true, &|_| {});
    picture("new", Mock::sample(), SIZE, true, &|w| {
        w.click_id(Id::of("new"));
    });
    picture("dark-new-image", Mock::basic(), SIZE, true, &|w| {
        w.click_id(Id::of("new"));
    });
    picture("connect", Mock::sample(), SIZE, true, &|w| {
        w.click_id(Id::of("connect"));
    });
    picture("conflict", Mock::sample(), SIZE, true, &|w| {
        w.click_id(Id::of(("resolve", folder("work/shop-api"))));
    });
    picture("delete", Mock::sample(), SIZE, true, &|w| {
        w.click_id(tab("2"));
        w.click_id(Id::of("more"));
        w.click_id(Id::of("delete"));
    });
    picture("first", no_sandboxes(), SIZE, true, &nothing);
    let off = Mock::new(Err(Trouble::ServiceOff));
    picture("dark-service-off", off, SIZE, true, &nothing);
    picture("basic", Mock::basic(), SIZE, true, &|w| {
        w.click_id(tab("3"));
    });
    // Between a click and the answer of the command.
    picture("moving", Mock::sample(), SIZE, true, &|w| {
        let mut snapshot = Mock::sample().snapshot().unwrap();
        snapshot.vms[1].state = VmState::Starting;
        w.message(Msg::Snapshot(Ok(snapshot)));
        w.click_id(tab("2"));
    });

    for (name, page, size, korean) in [
        ("guide-1", 1, SIZE, true),
        ("guide-2", 2, SIZE, true),
        ("guide-3", 3, SIZE, true),
        ("guide-4", 4, SIZE, true),
        ("dark-guide-2", 2, SIZE, true),
        ("english-small-guide-1", 1, SMALL, false),
        ("english-small-guide-2", 2, SMALL, false),
        ("english-small-guide-3", 3, SMALL, false),
        ("english-small-guide-4", 4, SMALL, false),
    ] {
        draw(
            name,
            no_sandboxes(),
            size,
            korean,
            Settings::default(),
            &|w| {
                for _ in 1..page {
                    w.press_key(KeyPress::named(NamedKey::Enter));
                }
            },
        );
    }
    let tips = |next_tip| Settings {
        guided: true,
        tips: true,
        next_tip,
        ..Settings::default()
    };
    draw("app-menu", Mock::sample(), SIZE, true, tips(1), &|w| {
        w.click_id(Id::of("menu"));
    });
    draw(
        "english-app-menu",
        Mock::sample(),
        SMALL,
        false,
        tips(1),
        &|w| {
            w.click_id(Id::of("menu"));
        },
    );
    draw("tip", Mock::sample(), SIZE, true, tips(1), &nothing);
    draw("dark-tip", Mock::sample(), SIZE, true, tips(1), &nothing);
    draw(
        "english-small-tip",
        Mock::sample(),
        SMALL,
        false,
        tips(5),
        &nothing,
    );
    draw("first-tip", no_sandboxes(), SIZE, true, tips(0), &nothing);

    for (lang, korean) in [("ko", true), ("en", false)] {
        for theme in ["light", "dark"] {
            let dir = Path::new(&out).join(format!("commands-{lang}-{theme}"));
            std::fs::create_dir_all(&dir).expect("make the folder");
            commands(&dir, korean, theme == "dark");
            let dir = Path::new(&out).join(format!("sandboxes-{lang}-{theme}"));
            std::fs::create_dir_all(&dir).expect("make the folder");
            sandboxes(&dir, korean, theme == "dark");
        }
    }
}

/// The terminal page, with programs on this computer in place of the sandbox's.
#[cfg(unix)]
fn terminals(out: &Path) {
    use firecrab_desktop::ai::Provider;
    use firecrab_desktop::guest::shell::Lack;
    use firecrab_desktop::nav::Section;

    const PROMPT: &str = r"printf '\033[01;32mroot@dev\033[00m:\033[01;34m~\033[00m# '";
    let ls = format!(
        r"{PROMPT}; printf 'ls --color\r\n'; printf '\033[01;34mbin\033[0m  \033[01;34mprojects\033[0m  \033[01;32mbuild.sh\033[0m  notes.txt  \033[01;36mlatest\033[0m  \033[01;31marchive.tar.gz\033[0m  \033[01;35mlogo.png\033[0m\r\n'; {PROMPT}; printf 'echo $TERM $COLORTERM\r\nxterm-256color truecolor\r\n'; {PROMPT}; exec cat"
    );
    let korean = format!(
        r"{PROMPT}; printf 'cat 안내.txt\r\n안녕하세요. 이 터미널은 샌드박스 안에서 열립니다.\r\n글자 폭: 가나다|abc|漢字|é\r\n\r\n┌──────┬──────┐\r\n│ 이름 │ 상태 │\r\n├──────┼──────┤\r\n│ 웹   │ 켜짐 │\r\n│ 디비 │ 꺼짐 │\r\n└──────┴──────┘\r\n'; {PROMPT}; exec cat"
    );
    let lines = format!(
        r"{PROMPT}; printf 'cat frames.txt\r\n╭─────────────╮  ┏━━━━━━━━━━━━━┓  ╔═════════════╗  ┌┄┄┄┄┄┄┄┄┄┄┄┄┄┐\r\n│ light frame │  ┃ heavy frame ┃  ║ double      ║  ┆ dashes      ┆\r\n├──────┬──────┤  ┣━━━━━━┳━━━━━━┫  ╠══════╦══════╣  ├╌╌╌╌╌╌┼╌╌╌╌╌╌┤\r\n│ a    │ b    │  ┃ a    ┃ b    ┃  ║ a    ║ b    ║  ╎ a    ╎ b    ╎\r\n╰──────┴──────╯  ┗━━━━━━┻━━━━━━┛  ╚══════╩══════╝  └┈┈┈┈┈┈┴┈┈┈┈┈┈┘\r\n\r\n╒════╤════╕ ╓────╥────╖ ┍━━━━┯━━━━┑ ┎────┰────┒\r\n│ ab │ cd │ ║ ab ║ cd ║ │ ab │ cd │ ┃ ab ┃ cd ┃\r\n╞════╪════╡ ╟────╫────╢ ┝━━━━┿━━━━┥ ┠────╂────┨\r\n╘════╧════╛ ╙────╨────╜ ┕━━━━┷━━━━┙ ┖────┸────┚\r\n\r\n▁▂▃▄▅▆▇█ ▏▎▍▌▋▊▉█ ░▒▓█ ▖▗▘▙▚▛▜▝▞▟ ▀▄▐▌\r\n'; printf '\033[1mbold\033[0m \033[2mdim\033[0m \033[3mitalic\033[0m \033[4munderline\033[0m \033[7minverse\033[0m \033[9mstrike\033[0m \033[38;5;208m256 colors\033[0m \033[38;2;120;200;255mtrue color\033[0m \033[41;37m red ground \033[0m\r\n'; for i in 0 1 2 3 4 5 6 7; do printf '\033[4%sm  \033[0m' $i; done; printf ' '; for i in 0 1 2 3 4 5 6 7; do printf '\033[10%sm  \033[0m' $i; done; printf '\r\n'; {PROMPT}; exec cat"
    );
    let top = r"printf '\033[?1049h\033[?25l\033[H\033[2J'; printf '    \033[36m0\033[0m[\033[32m||||||||||||\033[31m|||\033[0m                    41.2%%]   \033[36mTasks:\033[0m \033[1m31\033[0m, 2 running\r\n    \033[36m1\033[0m[\033[32m||||||\033[0m                             12.0%%]   \033[36mLoad average:\033[0m 0.42 0.31 0.20\r\n  \033[36mMem\033[0m[\033[32m||||||||||\033[34m||||\033[33m||\033[0m              612M/3.84G]   \033[36mUptime:\033[0m 02:14:09\r\n\r\n\033[30;42m    PID USER       PRI  NI  VIRT   RES   SHR S CPU%% MEM%%   TIME+  Command\033[K\033[0m\r\n\033[30;46m   1412 root        20   0  812M   92M   31M R 38.0  2.4  1:02.11 node server.js\033[K\033[0m\r\n    988 root        20   0  210M   41M   12M S  4.1  1.0  0:12.40 postgres: writer\r\n    977 root        20   0  208M   38M   11M S  1.3  1.0  0:03.02 postgres\r\n      1 root        20   0  164M   12M  8.2M S  0.0  0.3  0:01.90 /sbin/init\r\n    402 root        20   0   18M  6.1M  5.2M S  0.0  0.2  0:00.12 sshd: /usr/sbin/sshd -D\r\n   1530 root        20   0  9.8M  4.4M  3.6M R  0.7  0.1  0:00.04 htop\r\n'; printf '\033[999;1H\033[0mF1\033[30;46mHelp  \033[0mF2\033[30;46mSetup \033[0mF3\033[30;46mSearch\033[0mF4\033[30;46mFilter\033[0mF5\033[30;46mTree  \033[0mF6\033[30;46mSortBy\033[0mF9\033[30;46mKill  \033[0mF10\033[30;46mQuit  \033[K\033[0m'; exec cat";
    let ended = r"printf 'Building the site\r\nerror: package.json was not found\r\n'; exit 1";
    let sign_in = r"printf 'Opening the browser to sign in...\r\nIf it does not open, visit:\r\nhttps://claude.ai/oauth/authorize?code=true&client_id=sample&state=sample\r\n\r\nPaste code here if prompted > '; exec cat";

    let titled = format!(r"printf '\033]2;root@dev: ~/projects/site\007'; {PROMPT}; exec cat");

    let dir = out.join("term");
    std::fs::create_dir_all(&dir).expect("make the folder");
    let wide = (1280., 800.);
    let here = firecrab_desktop::mock::terminals;
    let draw = |name: &str,
                terminals: firecrab_desktop::terminals::Terminals,
                (w, h): (f32, f32),
                dark: bool,
                act: &dyn Fn(&mut Window)| {
        let settings = Settings {
            guided: true,
            tips: false,
            ..Settings::default()
        };
        let mut desktop = Desktop::with_store(
            Arc::new(Mock::sample()),
            Jobs::Inline,
            Words::KO,
            Store::memory(settings),
            true,
        );
        desktop.set_terminals(terminals);
        let mut window = Harness::with_fonts(UiView::new(desktop), w, h, load_fonts());
        window.set_window_frame(WindowFrame::Overlay(Rect::new(60., 16., 12., 12.)));
        window.set_dark(dark);
        act(&mut window);
        // The program answers on its own thread.
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            window.repaint();
        }
        window.input(podbag_ui::Synthetic::Move(Point::new(2., 20.)));
        save(&mut window, &dir, name);
    };
    let tab = |w: &mut Window| w.click_id(Id::of(("section", Section::Terminal)));
    let two = |w: &mut Window| {
        tab(w);
        w.click_id(Id::of(("terminal-new", "1")));
        w.click_id(Id::of(("terminals", "1")).with(1_u64));
    };
    draw("light", here(&ls), wide, false, &two);
    draw("dark", here(&ls), wide, true, &two);
    draw("korean", here(&korean), wide, false, &tab);
    draw("lines", here(&lines), wide, true, &tab);
    draw("top", here(top), wide, true, &tab);
    draw("ended", here(ended), wide, false, &tab);
    draw("off", here("exec cat"), wide, false, &|w| {
        w.click_id(Id::of(("vm", "2")));
        tab(w);
    });
    draw("sign-in", here(sign_in), wide, false, &|w| {
        w.click_id(Id::of(("ai", "ai.accounts")));
        w.view_mut().app.sign_in("1", Provider::Claude);
    });
    draw("narrow", here(&korean), SMALL, true, &|w| {
        tab(w);
        w.repaint();
        w.input(podbag_ui::Synthetic::Ime(
            podbag_ui::winit::event::Ime::Preedit("한".into(), None),
        ));
    });
    draw("eight", here(&titled), wide, false, &|w| {
        tab(w);
        for _ in 1..8 {
            w.click_id(Id::of(("terminal-new", "1")));
        }
    });
    let starting = || firecrab_desktop::mock::terminals_lacking(Lack::Starting);
    draw("waiting", starting(), wide, true, &tab);
    draw("turning", here("exec cat"), wide, false, &|w| {
        w.click_id(Id::of(("vm", "2")));
        tab(w);
        let mut snapshot = Mock::sample().snapshot().unwrap();
        snapshot.vms[1].state = VmState::Starting;
        w.message(Msg::Snapshot(Ok(snapshot)));
    });
    draw("leave", here(&ls), wide, false, &|w| {
        two(w);
        w.repaint();
        let leave = if cfg!(target_os = "macos") {
            KeyPress::named(NamedKey::Escape)
                .with_mods(ModifiersState::CONTROL | ModifiersState::SHIFT)
        } else {
            KeyPress::named(NamedKey::F6).with_mods(ModifiersState::SHIFT)
        };
        w.press_key(leave);
    });
}

fn save(window: &mut Window, out: &Path, name: &str) {
    window.repaint();
    let (w, h, rgba) = window.capture(2.).expect("a GPU");
    let file = std::fs::File::create(out.join(format!("{name}.png")));
    let mut encoder = png::Encoder::new(file.expect("write"), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&rgba))
        .expect("write");
}

fn input(w: &mut Window, name: &str, text: &str) {
    w.click_id(Id::of(("field", name)));
    w.press_key(KeyPress::shortcut('a'));
    w.press_key(KeyPress::char(text));
}

fn choose(w: &mut Window, name: &str, index: usize) {
    let field = Id::of(("field", name));
    w.click_id(field);
    w.click_id(field.with(index));
}

fn run(w: &mut Window) {
    w.press_key(KeyPress::named(NamedKey::Enter).with_mods(KeyPress::shortcut('k').mods));
}

fn background() -> (Jobs, impl Fn(&mut Window)) {
    let (send, read) = std::sync::mpsc::channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |msg| {
            let _ = send.send(msg);
        }),
        refresh: std::sync::mpsc::channel().0,
    };
    let next = move |w: &mut Window| {
        w.message(
            read.recv_timeout(std::time::Duration::from_secs(10))
                .expect("reply"),
        )
    };
    (jobs, next)
}

fn sandboxes(out: &Path, korean: bool, dark: bool) {
    let make = |mock: Arc<Mock>, jobs| {
        let store = Store::memory(Settings {
            guided: true,
            tips: false,
            ..Settings::default()
        });
        let app = Desktop::with_store(
            mock,
            jobs,
            if korean { Words::KO } else { Words::EN },
            store,
            true,
        );
        let mut w = Harness::with_fonts(UiView::new(app), SIZE.0, SIZE.1, load_fonts());
        w.set_window_frame(WindowFrame::Overlay(Rect::new(65., 19., 14., 14.)));
        w.set_dark(dark);
        w
    };
    let picture = |w: &mut Window, name: &str| {
        w.input(podbag_ui::Synthetic::Move(Point::new(2., 20.)));
        save(w, out, name);
    };
    for first in [true, false] {
        let mock = Arc::new(if first {
            Mock::without_images()
        } else {
            Mock::basic()
        });
        if !first {
            let mut choices = mock.choices.lock().expect("choices");
            choices.images.clear();
            choices.networks.push(Network {
                id: "n2".into(),
                name: "lab".into(),
            });
        }
        let (jobs, next) = background();
        let mut w = make(mock.clone(), jobs);
        w.message(Msg::Snapshot(mock.snapshot()));
        w.click_id(Id::of(if first { "first" } else { "new" }));
        next(&mut w);
        picture(&mut w, if first { "new-download" } else { "new-network" });
        if !first {
            w.click_id(Id::of("new-name"));
            w.press_key(KeyPress::shortcut('a'));
            w.press_key(KeyPress::char("workshop"));
        }
        w.press_key(KeyPress::named(NamedKey::Enter));
        picture(
            &mut w,
            if first {
                "first-download"
            } else {
                "tab-download"
            },
        );
        if !first {
            w.resize(500., 460.);
            w.set_window_frame(WindowFrame::Client { maximized: false });
            picture(&mut w, "narrow-download");
            w.resize(SIZE.0, SIZE.1);
            w.set_window_frame(WindowFrame::Overlay(Rect::new(65., 19., 14., 14.)));
        }
        next(&mut w);
        picture(
            &mut w,
            if first {
                "first-creating"
            } else {
                "tab-creating"
            },
        );
        next(&mut w);
    }

    let mut w = make(Arc::new(Mock::basic()), Jobs::Inline);
    w.click_id(Id::of("new"));
    w.click_id(Id::of("image"));
    picture(&mut w, "linux-choices");

    let mock = Arc::new(Mock::with_notice());
    let mut snapshot = mock.snapshot().expect("snapshot");
    snapshot.abilities.orderly_stop = false;
    let vm = &mut snapshot.vms[1];
    vm.state = VmState::Error;
    vm.startup_error = Some("the VM shim exited before it accepted a connection".into());
    vm.previous_shutdown = Some("unclean".into());
    let mut w = make(mock, Jobs::Inline);
    w.message(Msg::Snapshot(Ok(snapshot.clone())));
    w.click_id(Id::of("stop"));
    picture(&mut w, "stop");
    w.press_key(KeyPress::named(NamedKey::Escape));
    w.click_id(Id::of(("vm", "2")));
    picture(&mut w, "notice");
    snapshot.vms[1].startup_error = Some(format!("disk <{}> unavailable", "0123456789".repeat(24)));
    w.message(Msg::Snapshot(Ok(snapshot)));
    w.resize(500., 460.);
    picture(&mut w, "long-reason");
}

fn commands(out: &Path, korean: bool, dark: bool) {
    let picture = |w: &mut Window, name: &str| {
        w.input(podbag_ui::Synthetic::Move(Point::new(2., 20.)));
        save(w, out, name);
    };
    let make = |mock: Arc<Mock>, jobs| {
        let app = Desktop::new(mock, jobs, if korean { Words::KO } else { Words::EN });
        let mut w = Harness::with_fonts(UiView::new(app), SIZE.0, SIZE.1, load_fonts());
        w.set_window_frame(WindowFrame::Overlay(Rect::new(65., 19., 14., 14.)));
        w.set_dark(dark);
        w
    };
    let mock = Arc::new(Mock::sample());
    let mut w = make(mock.clone(), Jobs::Inline);
    let group = |name: &str| Id::of(("group", name));
    let command = |name: &str| Id::of(("command", name));
    let back = KeyPress::named(NamedKey::Escape);
    let open = KeyPress::shortcut('k');
    w.resize(500., 460.);
    picture(&mut w, "narrow-sandbox");
    w.click_id(Id::of("new"));
    picture(&mut w, "narrow-new");
    w.press_key(back.clone());
    w.resize(SIZE.0, SIZE.1);
    w.click_id(Id::of("menu"));
    picture(&mut w, "menu");
    w.click_id(Id::of("all-commands"));
    picture(&mut w, "sandboxes");
    w.click_id(group("network"));
    picture(&mut w, "group");
    w.click_id(group("volume"));
    let menu = Id::of(("item", "volume", "v2")).with("more");
    w.click_id(menu);
    picture(&mut w, "items");
    w.click_id(menu.with("volume delete"));
    run(&mut w);
    picture(&mut w, "confirm");
    w.resize(500., 460.);
    picture(&mut w, "narrow-confirm");
    w.resize(SIZE.0, SIZE.1);
    w.press_key(back.clone());
    w.press_key(back.clone());
    w.click_id(menu);
    w.click_id(menu.with("volume attach"));
    choose(&mut w, "--vm", 1);
    input(&mut w, "--mount-path", "/data");
    w.click_id(Id::of("command-options"));
    w.resize(800., 840.);
    run(&mut w);
    picture(&mut w, "failed");
    w.press_key(back.clone());
    w.resize(SIZE.0, SIZE.1);
    w.click_id(menu);
    w.click_id(menu.with("volume inspect"));
    picture(&mut w, "read");
    w.click_id(group("pool"));
    w.click_id(Id::of("primary-command"));
    input(&mut w, "--name", "workers");
    choose(&mut w, "--template", 1);
    choose(&mut w, "--network", 1);
    input(&mut w, "--min-ready", "2");
    picture(&mut w, "form");
    w.resize(800., 720.);
    picture(&mut w, "full-form");
    run(&mut w);
    picture(&mut w, "problem");
    w.resize(500., 460.);
    picture(&mut w, "narrow-form");
    w.resize(SIZE.0, SIZE.1);
    w.click_id(group("image"));
    w.click_id(command("image inspect"));
    input(&mut w, "<REFERENCE>", "debian:13");
    run(&mut w);
    picture(&mut w, "output");
    w.resize(800., 660.);
    picture(&mut w, "full-output");
    w.click_id(Id::of("command-output"));
    w.press_key(KeyPress::shortcut('a'));
    picture(&mut w, "selected");
    input(&mut w, "<REFERENCE>", "debian:12");
    picture(&mut w, "changed");
    w.resize(SIZE.0, SIZE.1);
    w.click_id(group("service"));
    picture(&mut w, "service");
    w.press_key(open.clone());
    w.press_key(KeyPress::char(if korean { "삭제" } else { "delete" }));
    w.press_key(KeyPress::named(NamedKey::ArrowDown));
    picture(&mut w, "find");
    w.press_key(KeyPress::char("xyz"));
    picture(&mut w, "not-found");
    w.press_key(back.clone());
    w.click_id(group("folder"));
    w.click_id(Id::of("primary-command"));
    w.click_id(Id::of(("field", "[PATH]")).with("choose"));
    picture(&mut w, "folder");
    w.click_id(group("terminal"));
    w.click_id(command("shell"));
    input(&mut w, "[NAME]", "dev");
    input(&mut w, "[COMMAND]", "printf");
    w.press_key(KeyPress::named(NamedKey::Enter));
    w.press_key(KeyPress::char("'hello world'"));
    picture(&mut w, "terminal");
    run(&mut w);
    picture(&mut w, "opened");

    let mut w = make(Arc::new(no_sandboxes()), Jobs::Inline);
    w.press_key(open.clone());
    picture(&mut w, "empty");
    let mut w = make(Arc::new(Mock::new(Err(Trouble::ServiceOff))), Jobs::Inline);
    w.press_key(open.clone());
    picture(&mut w, "list-error");
    w.click_id(group("service"));
    picture(&mut w, "service-off");

    let unavailable = Mock::sample();
    unavailable
        .tables
        .lock()
        .expect("tables")
        .remove("host list");
    let mut w = make(Arc::new(unavailable), Jobs::Inline);
    w.press_key(open.clone());
    picture(&mut w, "catalog-error");

    let many = Mock::sample();
    if let Ok(snapshot) = &mut *many.state.lock().expect("snapshot") {
        for i in 4..=200 {
            snapshot.vms.push(vm(
                &i.to_string(),
                &format!("long-sandbox-name-{i}"),
                "ubuntu-26.04",
                VmState::Running,
            ));
        }
    }
    let many = Arc::new(many);
    let mut w = make(many.clone(), Jobs::Inline);
    w.press_key(open.clone());
    w.resize(500., 460.);
    picture(&mut w, "many");
    w.resize(SIZE.0, SIZE.1);
    w.click_id(group("volume"));
    w.click_id(menu);
    w.click_id(menu.with("volume attach"));
    w.click_id(Id::of(("field", "--vm")));
    picture(&mut w, "choices");
    w.press_key(back.clone());
    w.click_id(group("network"));
    w.resize(500., 460.);
    picture(&mut w, "narrow");
    w.resize(SIZE.0, SIZE.1);
    w.click_id(group("volume"));
    w.click_id(command("volume list"));
    w.click_id(Id::of("command-options"));
    w.resize(800., 780.);
    choose(&mut w, "--host", 1);
    picture(&mut w, "elsewhere");
    *many.failure.lock().expect("output") = Some(
        (1..=5000)
            .map(|i| format!("{i:04}   {}\n", "sample ".repeat(12)))
            .collect(),
    );
    run(&mut w);
    picture(&mut w, "long-output");
    *many.failure.lock().expect("output") = Some("abc0123456789".repeat(5000));
    run(&mut w);
    picture(&mut w, "long-line");

    let (jobs, next) = background();
    let mut w = make(mock.clone(), jobs);
    w.message(Msg::Snapshot(mock.snapshot()));
    w.press_key(open);
    picture(&mut w, "opening");
    next(&mut w);
    picture(&mut w, "loading");
    next(&mut w);
    w.click_id(group("volume"));
    next(&mut w);
    w.click_id(menu);
    w.click_id(menu.with("volume attach"));
    picture(&mut w, "loading-choices");
    for _ in 0..3 {
        next(&mut w);
    }
    w.click_id(group("service"));
    w.click_id(command("service start"));
    mock.hold.store(true, std::sync::atomic::Ordering::Release);
    run(&mut w);
    w.click_id(Id::of("confirm"));
    picture(&mut w, "running");
    w.close_window();
    picture(&mut w, "quit");
    w.press_key(back);
    w.click_id(Id::of("run"));
    next(&mut w);
    picture(&mut w, "stopped");
    mock.hold.store(false, std::sync::atomic::Ordering::Release);
    run(&mut w);
    w.click_id(Id::of("confirm"));
    w.click_id(Id::of(("vm", "1")));
    next(&mut w);
    next(&mut w);
    picture(&mut w, "background");
}

fn last_step(w: &mut Window, key: &'static str) {
    use firecrab_desktop::scene::{Accounts, Scene};
    if let Some(scene) =
        Scene::ready(key).or_else(|| Scene::with_accounts(key, Accounts::One, false))
    {
        let id = Id::of(("film-step", key, scene.steps.len() - 1));
        if w.hitbox(id).is_some() {
            w.click_id(id);
        }
    }
}

fn prepared() -> Mock {
    use firecrab_desktop::guest::{
        Place,
        podbag::{Act, Podbag},
        shell::Stop,
    };
    let mock = Mock::interactive();
    let place = Place::from(&mock.snapshot().expect("sample").vms[2]);
    let pod = mock.guests.sample_podbag().expect("sample guest");
    let plan = pod.plan(&place, &Act::Prepare).expect("prepare");
    pod.apply(&place, &Act::Prepare, &plan, &Stop::default(), &mut |_| {})
        .expect("sample engine");
    mock
}

fn design(out: &Path, stage: &str) {
    for (tag, words) in [("ko", Words::KO), ("en", Words::EN)] {
        for dark in [false, true] {
            let dir = out.join(format!("{tag}-{}", if dark { "dark" } else { "light" }));
            std::fs::create_dir_all(&dir).expect("make the folder");
            let make = |mock: Mock, narrow: bool| {
                let mut settings = Settings {
                    guided: true,
                    tips: false,
                    ..Settings::default()
                };
                settings.sidebar.narrow = narrow;
                settings
                    .seen_films
                    .extend(["pool create".to_owned(), "image import".to_owned()]);
                let desktop = Desktop::with_store(
                    Arc::new(mock),
                    Jobs::Inline,
                    words,
                    Store::memory(settings),
                    true,
                );
                let mut w = Harness::with_fonts(UiView::new(desktop), SIZE.0, SIZE.1, load_fonts());
                w.set_window_frame(WindowFrame::Overlay(Rect::new(60., 16., 12., 12.)));
                w.set_dark(dark);
                w
            };
            let mut w = make(Mock::interactive(), false);
            let shot = |w: &mut Window, name: &str| {
                w.input(podbag_ui::Synthetic::Move(Point::new(2., 20.)));
                save(w, &dir, name);
            };
            if stage == "states" || stage == "all" {
                use firecrab_desktop::guest::{Place, podbag::Switch};
                use firecrab_desktop::nav::{Section, Tab};
                use firecrab_desktop::session::inside::What;

                let starting = Mock::interactive();
                if let Ok(s) = starting.state.lock().expect("sample").as_mut() {
                    s.vms[0].state = VmState::Starting;
                }
                let mut window = make(starting, false);
                window.click_id(Id::of(("section", Section::Containers)));
                shot(&mut window, "starting-containers");

                for switch in [Switch::Never, Switch::Kernel] {
                    let sample = Mock::interactive();
                    let place = Place::from(&sample.snapshot().expect("sample").vms[0]);
                    sample
                        .guests
                        .sample_podbag()
                        .expect("sample engine")
                        .set(&place, switch);
                    let mut window = make(sample, false);
                    if switch == Switch::Never {
                        window.click_id(Id::of(("section", Section::Containers)));
                        shot(&mut window, "timeout-containers");
                    } else {
                        window.resize(1000., 1100.);
                        window.click_id(Id::of(("manage", "container")));
                        window.click_id(Id::of(("guest-tab", What::Podbag(Tab::Engine))));
                        window.click_id(Id::of(("engine", "1")).with("check"));
                        shot(&mut window, "kernel");
                    }
                }
            }
            if stage == "commands" || stage == "all" {
                let mut w = make(Mock::interactive(), false);
                w.click_id(Id::of("new"));
                shot(&mut w, "new");
                w.click_id(Id::of(("manage", "container")));
                let fold = Id::of(("film-control", words.t("scene.card.fold")));
                if w.hitbox(fold).is_some() {
                    w.click_id(fold);
                }
                shot(&mut w, "off-closed");
                w.click_id(Id::of("manage-off"));
                shot(&mut w, "off-open");
                w.resize(500., 460.);
                shot(&mut w, "new-small");
                w.resize(SIZE.0, SIZE.1);
                w.click_id(Id::of("linux-more"));
                w.click_id(Id::of("linux-search"));
                w.press_key(KeyPress::char("debi"));
                shot(&mut w, "new-search");
                for (path, name) in [
                    ("volume attach", "command"),
                    ("pool create", "pool"),
                    ("image import", "search"),
                    ("schedule create", "when"),
                ] {
                    let mut w = make(Mock::interactive(), false);
                    w.press_key(KeyPress::shortcut('k'));
                    w.press_key(KeyPress::char(path));
                    w.press_key(KeyPress::named(NamedKey::Enter));
                    if name == "pool" {
                        w.click_id(Id::of(("plan", "--template", "ubuntu-26.04")));
                    }
                    if name == "search" {
                        w.click_id(Id::of(("field", "<REFERENCE>")));
                        w.press_key(KeyPress::char(if tag == "ko" { "리눅" } else { "linux" }));
                    }
                    if name == "command"
                        && let Some(at) = w.hitbox(Id::of("film-seek"))
                    {
                        for (index, p) in [0.08, 0.35, 0.70, 0.999].into_iter().enumerate() {
                            w.click(Point::new(at.x + at.w * p, at.y + 8.));
                            shot(&mut w, &format!("film-{index}"));
                        }
                        let target = Id::of(("field", "<TARGET>"));
                        if w.hitbox(target).is_some() {
                            w.click_id(target);
                            if w.hitbox(target.with(1usize)).is_some() {
                                w.click_id(target.with(1usize));
                            }
                        }
                    }
                    shot(&mut w, name);
                }
            }
            if stage == "guests" || stage == "all" {
                use firecrab_desktop::nav::{Section, Shelf, Tab};
                use firecrab_desktop::session::inside::What;
                let mut w = make(Mock::interactive(), false);
                for (section, name) in [
                    (Section::Containers, "containers"),
                    (Section::Images, "images"),
                    (Section::Apps, "apps"),
                ] {
                    w.click_id(Id::of(("section", section)));
                    shot(&mut w, name);
                    if section == Section::Containers {
                        let db = Id::of(("container", "1", "mock-db", "db"));
                        w.click_id(db.with("more"));
                        w.click_id(db.with("remove"));
                        shot(&mut w, "remove");
                        w.press_key(KeyPress::named(NamedKey::Escape));
                        w.click_id(Id::of("add-container"));
                        w.click_id(Id::of("container-image"));
                        w.press_key(KeyPress::char(if tag == "ko" {
                            "데이터"
                        } else {
                            "database"
                        }));
                        shot(&mut w, "container-add");
                        w.press_key(KeyPress::named(NamedKey::Enter));
                        shot(&mut w, "recipe");
                        w.press_key(KeyPress::named(NamedKey::Escape));
                        if w.hitbox(Id::of("container-image")).is_some() {
                            w.press_key(KeyPress::named(NamedKey::Escape));
                        }
                    }
                }
                w.click_id(Id::of(("vm", "2")));
                w.click_id(Id::of(("section", Section::Containers)));
                shot(&mut w, "off-containers");
                w.click_id(Id::of(("vm", "3")));
                w.click_id(Id::of(("section", Section::Containers)));
                shot(&mut w, "missing-containers");
                let mut ready = make(prepared(), false);
                ready.click_id(Id::of(("vm", "3")));
                ready.click_id(Id::of(("section", Section::Containers)));
                shot(&mut ready, "empty-containers");
                let mut small = make(Mock::interactive(), true);
                small.resize(500., 460.);
                for (section, name) in [
                    (Section::Containers, "containers"),
                    (Section::Images, "images"),
                    (Section::Apps, "apps"),
                ] {
                    small.click_id(Id::of(("section", section)));
                    shot(&mut small, &format!("{name}-small"));
                }
                w.resize(1000., 1100.);
                for (name, what) in [
                    (
                        "container",
                        vec![
                            Tab::Containers,
                            Tab::Images,
                            Tab::Volumes,
                            Tab::Networks,
                            Tab::Projects,
                            Tab::Engine,
                        ]
                        .into_iter()
                        .map(What::Podbag)
                        .collect::<Vec<_>>(),
                    ),
                    (
                        "app",
                        vec![Shelf::Installed, Shelf::Running, Shelf::Updates, Shelf::Add]
                            .into_iter()
                            .map(What::Apps)
                            .collect(),
                    ),
                ] {
                    w.click_id(Id::of(("manage", name)));
                    last_step(&mut w, name);
                    for (i, target) in what.into_iter().enumerate() {
                        w.click_id(Id::of(("guest-tab", target)));
                        shot(&mut w, &format!("{name}-{i}"));
                    }
                }
            }
            if stage == "overview" || stage == "all" {
                shot(&mut w, "a-overview");
                shot(&mut make(Mock::interactive(), true), "b-overview");
                w.click_id(Id::of(("vm", "2")));
                shot(&mut w, "off");
                shot(&mut make(no_sandboxes(), false), "empty");
                let mock = Mock::interactive();
                if let Ok(s) = mock.state.lock().expect("sample").as_mut() {
                    for i in 4..=20 {
                        let name = match i {
                            4 => "a".repeat(60),
                            5 => "مشروع-تجريبي".to_string(),
                            _ => format!("sandbox-{i}"),
                        };
                        s.vms.push(vm(
                            &i.to_string(),
                            &name,
                            "ubuntu",
                            if i % 8 == 0 {
                                VmState::Stopped
                            } else {
                                VmState::Running
                            },
                        ));
                    }
                }
                let mut long = make(mock, false);
                long.click_id(Id::of(("vm", "4")));
                shot(&mut long, "twenty");
                long.resize(500., 460.);
                shot(&mut long, "small");
                w.click_id(Id::of(("manage", "network")));
                last_step(&mut w, "network");
                shot(&mut w, "network");
                for group in [
                    "image", "volume", "pool", "schedule", "host", "service", "update",
                ] {
                    let id = Id::of(("manage", group));
                    if w.hitbox(id).is_none() {
                        continue;
                    }
                    w.click_id(id);
                    last_step(&mut w, group);
                    shot(&mut w, &format!("manage-{group}"));
                }
            }
        }
    }
}

fn chats(out: &Path, stage: &str) {
    let preview = stage == "preview";
    use firecrab_desktop::ai::{
        self, ChatId, Event, Head, History, Index, Item, NewChat, Provider, Said, Shown, Step, What,
    };
    use firecrab_desktop::nav::Section;
    let id = ChatId::try_from("SampleChatWindow".to_owned()).expect("sample");
    for (tag, words) in [("ko", Words::KO), ("en", Words::EN)] {
        for dark in [false, true] {
            for width in [1000, 735] {
                if preview && (tag, dark, width) != ("ko", false, 1000) {
                    continue;
                }
                let dir = out.join(format!(
                    "{tag}-{}-{width}",
                    if dark { "dark" } else { "light" }
                ));
                std::fs::create_dir_all(&dir).expect("picture folder");
                let settings = Settings {
                    guided: true,
                    tips: false,
                    ..Settings::default()
                };
                let desktop = Desktop::with_store(
                    Arc::new(Mock::sample()),
                    Jobs::Inline,
                    words,
                    Store::memory(settings),
                    true,
                );
                let mut w =
                    Harness::with_fonts(UiView::new(desktop), width as f32, 760., load_fonts());
                w.set_window_frame(WindowFrame::Overlay(Rect::new(60., 16., 12., 12.)));
                w.set_dark(dark);
                if stage == "accounts" {
                    accounts(&mut w, &dir, words, width == 735);
                    continue;
                }
                let title = words.t("ai.sample.page_prompt");
                let new = NewChat::new(Provider::Claude, title);
                let mut head = Head::new("1", id.clone(), &new, std::time::UNIX_EPOCH);
                head.phase = ai::Phase::Working;
                head.model = Some("opus".into());
                head.effort = Some("xhigh".into());
                let said = |text: &str| Said {
                    text: text.into(),
                    ..Said::default()
                };
                let history = || History {
                    head: head.clone(),
                    shown: Shown {
                        phase: ai::Phase::Working,
                        holder: ai::Holder::Agent,
                        model: head.model.clone(),
                        effort: head.effort.clone(),
                        usage: Some(ai::Usage {
                            limits: vec![ai::Limit {
                                id: words.t("ai.gauge.limit").into(),
                                used: Some(81.),
                                resets: std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .ok()
                                    .map(|v| v.as_secs() + 3600),
                                ..ai::Limit::default()
                            }],
                            ..ai::Usage::default()
                        }),
                        items: vec![
                            Item::Person(said(title)),
                            Item::Agent(said(words.t("ai.sample.start"))),
                        ],
                        ..Shown::default()
                    },
                };
                let mut index = Index::default();
                index.add(history());
                w.message(Msg::Ai(ai::Msg::Catalog(index)));
                w.message(Msg::Ai(ai::Msg::Loaded(Box::new(history()))));
                let shot = |w: &mut Window, name: &str| {
                    if stage == "look"
                        && !matches!(
                            name,
                            "file"
                                | "box"
                                | "model"
                                | "perm"
                                | "ctl"
                                | "ctl-table"
                                | "acct"
                                | "acct-detail"
                                | "all"
                                | "gate"
                                | "twelve"
                                | "model-list"
                        )
                    {
                        return;
                    }
                    w.input(podbag_ui::Synthetic::Move(Point::new(2., 20.)));
                    save(w, &dir, name);
                };
                let events = |w: &mut Window, events: Vec<Event>| {
                    w.message(Msg::Ai(ai::Msg::Events {
                        chat: id.clone(),
                        events,
                    }))
                };
                let finish = |key: &str| Event::StepEnd {
                    id: key.into(),
                    state: ai::StepState::Done,
                    code: Some(0),
                    took: Some(std::time::Duration::from_secs(2)),
                };
                w.press_key(KeyPress::shortcut('j'));
                if stage == "screen" {
                    let log = Step::new("view", What::Screen(ai::ScreenAct::See));
                    let click = Step::new("click", What::Screen(ai::ScreenAct::Click));
                    events(
                        &mut w,
                        vec![Event::Step(log), finish("view"), Event::Step(click)],
                    );
                    if width == 735 {
                        w.click_id(Id::of("chat-close"));
                    }
                    let frame = Id::of(("screen", "1"));
                    let now = std::time::Instant::now();
                    for i in 0..7 {
                        w.view_mut()
                            .app
                            .advance_chats(now + std::time::Duration::from_millis(190 * i));
                        w.repaint();
                    }
                    shot(&mut w, "click");
                    w.click_id(frame.with("take"));
                    shot(&mut w, "mine");
                    let picture = w.hitbox(frame).expect("sample screen");
                    w.input(podbag_ui::Synthetic::Move(Point::new(
                        picture.x + picture.w * 0.35,
                        picture.y + picture.h * 0.45,
                    )));
                    w.input(podbag_ui::Synthetic::Ime(
                        podbag_ui::winit::event::Ime::Preedit("안녕".into(), Some((6, 6))),
                    ));
                    save(&mut w, &dir, "compose");
                    w.input(podbag_ui::Synthetic::Text("안녕".into()));
                    w.click_id(frame.with("size"));
                    shot(&mut w, "size");
                    w.press_key(KeyPress::named(NamedKey::Escape));
                    w.click_id(frame.with("address"));
                    shot(&mut w, "address");
                    w.press_key(KeyPress::named(NamedKey::Escape));
                    w.click_id(frame.with("give"));
                    w.click_id(Id::of(("ai", "ai.scope")));
                    w.click_id(Id::of(("film-control", words.t("scene.card.fold"))));
                    shot(&mut w, "permissions");
                    continue;
                }
                let mut log = Step::new(
                    "log",
                    What::Command {
                        line: "podbag logs web --tail 4".into(),
                        folder: "/root".into(),
                    },
                );
                log.output =
                    ai::Tail::from("GET /cart 200\nGET /checkout 200\nGET /cart/cart.css 200");
                events(&mut w, vec![Event::Step(log)]);
                shot(&mut w, "log");
                let sample = Desktop::with_store(
                    Arc::new(Mock::interactive()),
                    Jobs::Inline,
                    words,
                    Store::memory(Settings {
                        guided: true,
                        tips: false,
                        ..Settings::default()
                    }),
                    true,
                );
                let mut side =
                    Harness::with_fonts(UiView::new(sample), width as f32, 760., load_fonts());
                side.set_window_frame(WindowFrame::Overlay(Rect::new(60., 16., 12., 12.)));
                side.set_dark(dark);
                side.press_key(KeyPress::shortcut('j'));
                shot(&mut side, "side");
                let file = Step::new(
                    "file",
                    What::Files(vec![ai::Change {
                        path: "src/cart/cart.css".into(),
                        kind: ai::Kind::Changed,
                        plus: 1,
                        minus: 1,
                        diff: ai::Tail::from(
                            "@@ -39,4 +39,4 @@\n .checkout {\n   position: sticky;\n-  bottom: 0;\n+  bottom: var(--footer);\n }",
                        ),
                    }]),
                );
                events(
                    &mut w,
                    vec![
                        finish("log"),
                        Event::Text {
                            id: "text".into(),
                            add: words.t("ai.sample.file").into(),
                        },
                        Event::Step(file),
                    ],
                );
                shot(&mut w, "file");
                let container = What::Container {
                    kind: ai::ContainerKind::Container,
                    name: "web".into(),
                    act: "restart".into(),
                };
                events(
                    &mut w,
                    vec![
                        finish("file"),
                        Event::Step(Step::new("web", container.clone())),
                    ],
                );
                shot(&mut w, "box");
                w.click_id(Id::of("chat-close"));
                shot(&mut w, "nochat");
                w.click_id(Id::of(("section", Section::Containers)));
                if width == 1000 {
                    w.press_key(KeyPress::shortcut('j'));
                    w.click_id(Id::of(("section", Section::Containers)));
                }
                shot(&mut w, "cont");
                w.click_id(Id::of("work"));
                w.click_id(Id::of(("work-step", &id, "file")));
                shot(&mut w, "past");
                w.click_id(Id::of("work-live"));
                w.click_id(Id::of(("hold", &id, ai::Holder::Agent as u8)));
                shot(&mut w, "mine");
                w.click_id(Id::of(("hold", &id, ai::Holder::Person as u8)));
                if width != 1000 {
                    w.press_key(KeyPress::shortcut('j'));
                }
                w.click_id(Id::of("chat-model"));
                shot(&mut w, "model");
                w.press_key(KeyPress::named(podbag_ui::NamedKey::Escape));
                w.click_id(Id::of(("chat-scope", "1")));
                shot(&mut w, "perm");
                w.press_key(KeyPress::named(podbag_ui::NamedKey::Escape));
                w.click_id(Id::of("chat-title"));
                shot(&mut w, "add");
                w.click_id(Id::of("chat-title"));
                events(
                    &mut w,
                    vec![Event::Interaction {
                        id: "restart".into(),
                        what: container,
                        reach: ai::Reach::Container,
                    }],
                );
                shot(&mut w, "gate");
                w.click_id(Id::of(("chat-input", "1", Some(&id))));
                w.press_key(KeyPress::char(words.t("ai.suggest.disk")));
                w.press_key(KeyPress::named(NamedKey::Enter));
                shot(&mut w, "wait");
                w.click_id(
                    Id::of(("history", &id))
                        .with((0usize, words.t("ai.suggest.disk")))
                        .with("remove"),
                );
                w.click_id(Id::of("chat-close"));
                for (key, name) in [
                    ("ai.all", "all"),
                    ("ai.scope", "ctl"),
                    ("ai.accounts", "acct"),
                ] {
                    w.click_id(Id::of(("ai", key)));
                    last_step(
                        &mut w,
                        match key {
                            "ai.scope" => "ai/ctl",
                            "ai.accounts" => "ai/acct",
                            _ => "ai/all",
                        },
                    );
                    shot(&mut w, name);
                    if key == "ai.scope" {
                        w.click_id(Id::of(("film-control", words.t("scene.card.usage"))));
                        last_step(&mut w, "use/ctl");
                        shot(&mut w, "howto");
                        w.click_id(Id::of(("film-control", words.t("scene.card.fold"))));
                        shot(&mut w, "ctl-table");
                    } else if key == "ai.accounts" {
                        w.click_id(Id::of(("film-control", words.t("scene.card.fold"))));
                        w.click_id(Id::of(("account", "1", Provider::Codex)));
                        shot(&mut w, "acct-detail");
                        w.press_key(KeyPress::named(podbag_ui::NamedKey::Escape));
                    }
                }
                if width == 735 {
                    let mock = Mock::sample();
                    if let Ok(snapshot) = &mut *mock.state.lock().expect("sample") {
                        for i in 4..=12 {
                            snapshot.vms.push(vm(
                                &format!("{i}"),
                                &format!("sandbox-{i}"),
                                "ubuntu",
                                VmState::Running,
                            ));
                        }
                    }
                    let desktop = Desktop::with_store(
                        Arc::new(mock),
                        Jobs::Inline,
                        words,
                        Store::memory(Settings {
                            guided: true,
                            tips: false,
                            ..Settings::default()
                        }),
                        true,
                    );
                    let mut tabs =
                        Harness::with_fonts(UiView::new(desktop), width as f32, 760., load_fonts());
                    tabs.set_window_frame(WindowFrame::Overlay(Rect::new(60., 16., 12., 12.)));
                    tabs.set_dark(dark);
                    let mut index = Index::default();
                    index.add(history());
                    tabs.message(Msg::Ai(ai::Msg::Catalog(index)));
                    tabs.message(Msg::Ai(ai::Msg::Loaded(Box::new(history()))));
                    events(
                        &mut tabs,
                        vec![Event::Interaction {
                            id: "restart".into(),
                            what: What::Container {
                                kind: ai::ContainerKind::Container,
                                name: "web".into(),
                                act: "restart".into(),
                            },
                            reach: ai::Reach::Container,
                        }],
                    );
                    shot(&mut tabs, "twelve");
                }
                w.press_key(KeyPress::shortcut('k'));
                w.press_key(KeyPress::char(if words == Words::KO {
                    "결제"
                } else {
                    "checkout"
                }));
                shot(&mut w, "find");
                w.click_id(Id::of(("vm", "1")));
                w.press_key(KeyPress::shortcut('j'));
                events(
                    &mut w,
                    vec![
                        Event::Withdrawn {
                            id: "restart".into(),
                        },
                        finish("web"),
                        Event::Text {
                            id: "done".into(),
                            add: words.t("ai.sample.done").into(),
                        },
                        Event::End(ai::EndOf::Done),
                    ],
                );
                shot(&mut w, "done");
                w.click_id(Id::of("chat-new"));
                shot(&mut w, "new");
                w.click_id(Id::of("chat-model"));
                w.click_id(Id::of("chat-model").with("models"));
                shot(&mut w, "model-list");
                w.press_key(KeyPress::named(podbag_ui::NamedKey::Escape));
                w.click_id(Id::of(("manage", "container")));
                let fold = Id::of(("film-control", words.t("scene.card.fold")));
                if w.hitbox(fold).is_some() {
                    w.click_id(fold);
                }
                shot(&mut w, "off-closed");
                w.click_id(Id::of("manage-off"));
                shot(&mut w, "off-open");
            }
        }
    }
}

fn accounts(w: &mut Window, dir: &Path, words: Words, narrow: bool) {
    use firecrab_desktop::ai::{self, Provider, SetupPhase, Step, StepState, What};

    let mut snapshot = Mock::sample().snapshot().expect("sample");
    let mut mixed = snapshot.clone();
    mixed.vms[2].state = VmState::Stopped;
    mixed.vms.swap(0, 1);
    for (i, name) in ["docs", "build", "staging", "api", "backup"]
        .iter()
        .enumerate()
    {
        mixed.vms.push(vm(
            &(i + 4).to_string(),
            name,
            "ubuntu-26.04",
            VmState::Stopped,
        ));
    }
    w.message(Msg::Snapshot(Ok(mixed)));
    w.click_id(Id::of(("ai", "ai.accounts")));
    let fold = Id::of(("film-control", words.t("scene.card.fold")));
    if w.hitbox(fold).is_some() {
        w.click_id(fold);
    }
    save(w, dir, "closed");
    if narrow {
        for vm in &mut snapshot.vms {
            vm.state = VmState::Stopped;
        }
        w.message(Msg::Snapshot(Ok(snapshot)));
        save(w, dir, "all-off");
        return;
    }
    let off = Id::of(("accounts-off", Provider::Codex));
    w.click_id(off);
    save(w, dir, "open");
    w.click_id(off);
    w.message(Msg::Snapshot(Ok(snapshot)));
    w.click_id(Id::of(("ai", "ai.scope")));
    w.click_id(fold);
    w.click_id(Id::of("scope-sandbox"));
    save(w, dir, "scope");
    w.press_key(KeyPress::named(NamedKey::Escape));
    w.click_id(Id::of(("ai", "ai.accounts")));
    let provider = Provider::Claude;
    w.click_id(Id::of(("setup", "3", provider)).with("ai.install"));
    save(w, dir, "install");
    w.click_id(Id::of("agent-source"));
    save(w, dir, "details");
    w.click_id(Id::of("cancel"));
    for (id, phase, seconds) in [
        ("check", SetupPhase::Check, 1),
        ("download", SetupPhase::Download, 12),
    ] {
        let mut step = Step::new(id, What::Setup(phase));
        step.took = Some(std::time::Duration::from_secs(seconds));
        step.state = StepState::Done;
        w.message(Msg::Ai(ai::Msg::Notice(Box::new(ai::News::Prepared {
            vm: "3".into(),
            provider,
            step,
        }))));
    }
    save(w, dir, "progress");
}
