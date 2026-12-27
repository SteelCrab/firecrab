//! The app menu. One thread keeps the browser server and opens the other views.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};

use podbag_ui::ui::Ui;
use podbag_ui::{Id, Rect};

use super::{Desktop, Dialog, Jobs, Msg, WindowEvent};
use crate::host::Host;
use crate::icons::Icon;
use crate::look::{self, Entry};
use crate::session::Shutdown;
use crate::settings::{Settings, Store};
use crate::web::Server;
use crate::words::{Words, label};

pub(super) enum Opener {
    Background(Sender<Open>),
    Inline(Arc<dyn Host>),
}

pub(super) enum Preference {
    Sidebar(crate::nav::Sidebar),
    Films(bool),
    Watched(String),
    Fold(String, bool),
}

impl Preference {
    fn apply(&self, s: &mut Settings) {
        match self {
            Self::Sidebar(side) => s.sidebar = *side,
            Self::Films(on) => s.films = *on,
            Self::Fold(key, folded) => s.fold(key.clone(), *folded),
            Self::Watched(path) => {
                s.seen_films.insert(path.clone());
            }
        }
    }
}

pub(super) enum Open {
    Folder(usize, String, Words),
    Terminal(Words),
    Login(crate::guest::Place, String, Words),
    Notice(String, bool),
    Browser(Store, Words),
    Page(String, Words),
    Icon(Arc<crate::guest::apps::Icon>),
    Shell(std::process::Command, String, Words),
}

pub(super) fn start(
    jobs: &Jobs,
    host: Arc<dyn Host>,
    sample: bool,
    runs: Arc<OnceLock<Shutdown>>,
) -> Opener {
    let Jobs::Threads { send, .. } = jobs else {
        return Opener::Inline(host);
    };
    let send = send.clone();
    let (open, requests) = channel();
    std::thread::spawn(move || {
        let mut server = None;
        for request in requests {
            let result = match request {
                Open::Folder(id, name, words) => {
                    let folder = host.pick_folder(words.of(label::CHOOSE_FOLDER));
                    send(Msg::Window(WindowEvent::Folder(id, name, folder)));
                    continue;
                }
                Open::Notice(text, hidden) => {
                    super::notices::show(&text, hidden);
                    continue;
                }
                Open::Login(vm, line, w) => {
                    use crate::guest::shell::Shell;
                    host.guests()
                        .access()
                        .ok_or(crate::guest::Lack::Elsewhere)
                        .and_then(|access| access.command(&vm, &["sh", "-lc", &line], true))
                        .map_err(|lack| lack.message(w))
                        .and_then(|command| {
                            let args = command
                                .get_args()
                                .map(|v| v.to_os_string())
                                .collect::<Vec<_>>();
                            crate::terminal::open(
                                Path::new(command.get_program()),
                                &args,
                                command.get_current_dir(),
                                &vm.name,
                                false,
                                w,
                            )
                        })
                }
                Open::Terminal(words) => std::env::current_exe()
                    .map_err(|error| error.to_string())
                    .and_then(|app| terminal(&app, sample, words)),
                Open::Icon(icon) => {
                    send(Msg::Window(WindowEvent::ProgramIcon(
                        icon.hash.clone(),
                        super::apps::decode(&icon),
                    )));
                    continue;
                }
                Open::Page(address, w) => page(&address, w),
                Open::Shell(command, name, words) => {
                    let args = command
                        .get_args()
                        .map(|v| v.to_os_string())
                        .collect::<Vec<_>>();
                    crate::terminal::open(
                        Path::new(command.get_program()),
                        &args,
                        command.get_current_dir(),
                        &name,
                        false,
                        words,
                    )
                }
                Open::Browser(store, words) => {
                    browser(&mut server, host.clone(), store, words, &runs)
                }
            };
            if let Err(error) = result {
                send(Msg::Window(WindowEvent::Failed(error)));
            }
        }
    });
    Opener::Background(open)
}

fn page(address: &str, w: Words) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let opened = objc2::rc::autoreleasepool(|_| {
        use objc2_foundation::{NSString, NSURL};
        NSURL::URLWithString(&NSString::from_str(address))
            .is_some_and(|url| objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url))
    });
    #[cfg(not(target_os = "macos"))]
    let opened = open::that_detached(address).is_ok();
    if opened {
        Ok(())
    } else {
        Err(w.t("web.open_failed").into())
    }
}

fn terminal(app: &Path, sample: bool, words: Words) -> Result<(), String> {
    let program = app.with_file_name(format!("firecrab-ui{}", std::env::consts::EXE_SUFFIX));
    if !program.is_file() {
        return Err(words.fill(
            "window.file_missing",
            &[("path", &program.display().to_string())],
        ));
    }
    let mut args = vec!["--lang".into(), words.lang.tag().into()];
    if sample {
        args.push("--mock".into());
    }
    crate::terminal::open(&program, &args, None, "Firecrab", false, words)
}

fn browser(
    server: &mut Option<Server>,
    host: Arc<dyn Host>,
    store: Store,
    words: Words,
    runs: &OnceLock<Shutdown>,
) -> Result<(), String> {
    if let Some(server) = server {
        return server.open();
    }
    let server = server.insert(Server::start(host.for_browser(words), store, words, 0)?);
    let _ = runs.set(server.shutdown_handle());
    server.open()
}

impl Desktop {
    pub(super) fn save(&mut self, preference: Preference) {
        preference.apply(&mut self.preferences);
        self.hints.store_mut().change(|s| preference.apply(s));
    }

    pub(super) fn paint_menu(&mut self, ui: &mut Ui, at: Rect) {
        let words = self.words;
        let entry = |key: &str, text| Entry::new(Id::of(key), words.of(text), true);
        let tips = self.hints.tips_at_start();
        let language = words.language_title();
        let entries = [
            entry("all-commands", label::ALL_COMMANDS),
            Entry {
                line_above: true,
                ..entry("show-guide", label::SHOW_GUIDE)
            },
            entry("show-tip", label::SHOW_TIP),
            Entry {
                checked: Some(tips),
                ..entry("toggle-tips", label::TIPS_AT_START)
            },
            Entry {
                checked: Some(self.preferences.films),
                ..entry("toggle-films", "film.auto")
            },
            Entry {
                line_above: true,
                ..entry("in-terminal", label::IN_TERMINAL)
            },
            entry("in-browser", label::IN_BROWSER),
            Entry::new(Id::of("language"), &language, true),
        ];
        let entries = if self.session.snapshot().is_some() {
            &entries[..]
        } else {
            &[entries[0], entries[4], entries[7]]
        };
        let button = (Icon::Menu, words.of(label::MENU));
        let Some(choice) = look::menu(
            ui,
            Id::of("menu"),
            at,
            button,
            entries,
            self.appearance,
            &mut self.menu,
        ) else {
            return;
        };
        if choice == Id::of("all-commands") {
            self.open_commands(ui);
        } else if choice == Id::of("language") {
            self.dialog = Some(Dialog::Language);
        } else if choice == Id::of("show-guide") {
            if let Some(snapshot) = self.session.snapshot() {
                ui.focus(None);
                self.nav.back();
                self.hints.open_guide(snapshot);
            }
        } else if choice == Id::of("show-tip") {
            self.nav.back();
            self.hints.show_tips(true);
        } else if choice == Id::of("toggle-films") {
            self.save(Preference::Films(!self.preferences.films));
        } else if choice == Id::of("toggle-tips") {
            self.hints.set_tips_at_start(!tips);
        } else if let Opener::Background(open) = &self.open {
            let request = if choice == Id::of("in-terminal") {
                ui.focus(None);
                Open::Terminal(words)
            } else {
                Open::Browser(self.hints.store(), words)
            };
            let _ = open.send(request);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_terminal_program_names_its_expected_location() {
        let app = std::env::current_exe().unwrap().join("missing").join("app");
        for korean in [false, true] {
            let error =
                terminal(&app, true, if korean { Words::KO } else { Words::EN }).unwrap_err();
            assert!(error.contains(&app.with_file_name("firecrab-ui").display().to_string()));
        }
    }
}
