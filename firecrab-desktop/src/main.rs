//! Firecrab Desktop. `--mock` shows sample data and changes nothing.

// Release builds on Windows open no console window next to the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod instance;

use std::sync::Arc;
use std::sync::mpsc::channel;

use firecrab_desktop::app::{Desktop, Jobs, LEAST, Msg, SIZE, TITLEBAR};
use firecrab_desktop::args::{self, Way};
use firecrab_desktop::host::Host;
use firecrab_desktop::settings::Store;
use firecrab_desktop::{cli, icons, mock, session};
use podbag_ui::ui::UiView;
use podbag_ui::{App, ImageData, WindowOptions};

pub(crate) fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--app-window")
    {
        return firecrab_desktop::appwin::run();
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--news")
    {
        println!("{}", firecrab_desktop::news::export());
        return;
    }
    let sample = std::env::args_os().skip(1).any(|arg| arg == "--mock");
    let mut store = if sample {
        Store::sample()
    } else {
        Store::open()
    };
    let parsed = match args::read(std::env::args_os().skip(1), true, store.words()) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!(
                "firecrab-desktop: {error}\n{}",
                store
                    .words()
                    .fill("args.see_help", &[("command", "firecrab-desktop")])
            );
            std::process::exit(2);
        }
    };
    store.use_language(parsed.language);
    let words = store.words();
    match parsed.way {
        Way::Help => {
            print!("{}", args::help(words, true));
            return;
        }
        Way::Version => {
            println!("firecrab-desktop {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    let host: Arc<dyn Host> = if sample {
        Arc::new(mock::Mock::interactive())
    } else {
        Arc::new(cli::Cli::new(words))
    };
    // winit checks these in order and may consume WAYLAND_SOCKET at startup.
    let wayland = cfg!(target_os = "linux")
        && ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|key| std::env::var(key).is_ok_and(|s| !s.is_empty()));
    let app = App::<Msg>::new();
    let proxy = app.proxy();
    let request = match parsed.open_app {
        Some((vm, id)) => instance::Request::OpenApp(vm, id),
        None => instance::Request::Show,
    };
    if instance::forwarded(sample, words, &request, move |request| {
        proxy.send(request.message());
    }) {
        return;
    }
    icons::install();

    let proxy = app.proxy();
    let send: Arc<dyn Fn(Msg) + Send + Sync> = Arc::new(move |message| {
        proxy.send(message);
    });
    let (refresh, asked) = channel::<()>();
    {
        let (host, proxy) = (host.clone(), app.proxy());
        std::thread::spawn(move || {
            session::watch(&*host, &asked, |message| proxy.send(message));
        });
    }
    #[cfg(any(
        target_os = "macos",
        windows,
        all(target_os = "linux", feature = "linux-tray")
    ))]
    {
        let send = send.clone();
        firecrab_desktop::tray::forward(move |choice| send(Msg::Menu(choice)));
    }

    let options = WindowOptions {
        title: "Firecrab".into(),
        width: SIZE.0.into(),
        height: SIZE.1.into(),
        min_size: Some((LEAST.0.into(), LEAST.1.into())),
        titlebar_drag: Some(TITLEBAR),
        icon: ImageData::from_png(include_bytes!("../assets/icon.png")).ok(),
        // packaging/firecrab-desktop.desktop
        app_id: Some("firecrab-desktop".into()),
        ..WindowOptions::default()
    };
    app.run(options, move || {
        #[cfg(target_os = "macos")]
        {
            let quit = send.clone();
            firecrab_desktop::macos::on_quit(move || {
                quit(Msg::Menu(firecrab_desktop::app::MenuChoice::Quit))
            });
            firecrab_desktop::macos::lower_window_buttons();
            firecrab_desktop::macos::language(words);
        }
        #[cfg(all(target_os = "linux", feature = "linux-tray"))]
        let tray_send = send.clone();
        let remap = wayland.then(|| send.clone());
        let mut desktop =
            Desktop::with_store(host, Jobs::Threads { send, refresh }, words, store, sample);
        desktop.update_launch();
        if request != instance::Request::Show {
            desktop.apply(request.message());
        }
        if let Some(send) = remap {
            desktop.remap_on_open(send);
        }
        #[cfg(unix)]
        if let Err(error) = desktop.listen_for_exit() {
            eprintln!("firecrab-desktop: {error}");
        }
        #[cfg(any(target_os = "macos", windows))]
        let tray = firecrab_desktop::tray::Tray::start();
        #[cfg(all(target_os = "linux", feature = "linux-tray"))]
        let tray = firecrab_desktop::tray::Tray::start(tray_send);
        #[cfg(any(
            target_os = "macos",
            windows,
            all(target_os = "linux", feature = "linux-tray")
        ))]
        match tray {
            Ok(tray) => desktop.set_tray(Box::new(tray)),
            // The window has everything the tray has.
            Err(error) => eprintln!("firecrab-desktop: no tray item: {error}"),
        }
        UiView::new(desktop)
    });
}
