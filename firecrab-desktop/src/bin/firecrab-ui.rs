//! Firecrab in a terminal, and with `--web` in a browser.

use std::process::{Command, ExitCode};
use std::sync::Arc;

use firecrab_desktop::args::{self, Way};
use firecrab_desktop::cli::Cli;
use firecrab_desktop::host::Host;
use firecrab_desktop::mock::Mock;
use firecrab_desktop::settings::Store;
use firecrab_desktop::words::Words;
use firecrab_desktop::{tui, web};

#[path = "firecrab-ui/sample.rs"]
mod sample;
#[path = "firecrab-ui/wait.rs"]
mod wait;

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if let Some(exit) = firecrab_desktop::first::in_terminal() {
        return exit;
    }

    if let Some(exit) = sample::requested().or_else(wait::requested) {
        return exit;
    }
    #[cfg(windows)]
    if let Some(exit) = firecrab_desktop::terminal::in_terminal() {
        return exit;
    }
    let mut store = if std::env::args_os().skip(1).any(|arg| arg == "--mock") {
        Store::sample()
    } else {
        Store::open()
    };
    let args = match args::read(std::env::args_os().skip(1), false, store.words()) {
        Ok(args) => args,
        Err(error) => {
            eprintln!(
                "firecrab-ui: {error}\n{}",
                store
                    .words()
                    .fill("args.see_help", &[("command", "firecrab-ui")])
            );
            return ExitCode::from(2);
        }
    };
    store.use_language(args.language);
    let words = store.words();
    let host = |words| -> Arc<dyn Host> {
        if args.mock {
            Arc::new(Mock::interactive())
        } else {
            Arc::new(Cli::new(words))
        }
    };
    let ended = match args.way {
        Way::Help => {
            print!("{}", args::help(words, false));
            Ok(())
        }
        Way::Version => {
            println!("firecrab-ui {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Way::Terminal => {
            tui::run_with_pictures(host(store.terminal_words().0), store, words, args.pictures)
        }
        Way::Browser { port, open } => web::run(host(words), store, words, port, open),
        Way::Window => window(args.mock, words),
    };
    firecrab_desktop::guest::apps::end_all();
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("firecrab-ui: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Starts Firecrab Desktop, which the packages put next to this command.
fn window(mock: bool, words: Words) -> Result<(), String> {
    let here = std::env::current_exe().map_err(|error| error.to_string())?;
    let app = here.with_file_name(format!("firecrab-desktop{}", std::env::consts::EXE_SUFFIX));
    Command::new(&app)
        .args(["--lang", words.lang.tag()])
        .args(mock.then_some("--mock"))
        .spawn()
        .map(drop)
        .map_err(|error| format!("{}: {error}", app.display()))
}
