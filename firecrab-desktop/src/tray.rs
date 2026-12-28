//! The tray (menu bar) item: the sandboxes, and a terminal in each of them.
//!
//! macOS and Windows: the item lives on the main thread, whose event loop runs it.
//! Linux (feature `linux-tray`): GTK runs it on its own thread.

#[cfg(target_os = "linux")]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::app::TrayView;
use crate::host::{Snapshot, VmState};
use crate::session::MenuChoice;
use crate::words::{Words, label};

/// A sandbox in the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    name: String,
    terminal: bool,
    start: bool,
    stop: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Model {
    entries: Vec<Entry>,
    update: Option<String>,
    questions: Vec<String>,
    words: Words,
}

impl Model {
    fn of(snapshot: Option<&Snapshot>, words: Words) -> Self {
        let entries = snapshot.map_or_else(Vec::new, |snapshot| {
            snapshot
                .vms
                .iter()
                .map(|vm| Entry {
                    id: vm.id.clone(),
                    name: vm.name.clone(),
                    terminal: vm.state == VmState::Running || vm.state.can_start(),
                    start: vm.state.can_start(),
                    stop: vm.state == VmState::Running,
                })
                .collect()
        });
        Self {
            update: None,
            entries,
            words,
            questions: Vec::new(),
        }
    }
}

/// The choice behind a menu item id.
fn choice(id: &str) -> Option<MenuChoice> {
    match id {
        "update" => return Some(MenuChoice::Update),
        "open" => return Some(MenuChoice::Open),
        "quit" => return Some(MenuChoice::Quit),
        _ => {}
    }
    let (what, vm) = id.split_once(' ')?;
    let vm = vm.to_owned();
    match what {
        "ask" => Some(MenuChoice::Open),
        "terminal" => Some(MenuChoice::Terminal(vm)),
        "start" => Some(MenuChoice::Start(vm)),
        "stop" => Some(MenuChoice::Stop(vm)),
        _ => None,
    }
}

/// Sends menu choices to `to`, from any thread.
pub fn forward(to: impl Fn(MenuChoice) + Send + Sync + 'static) {
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some(choice) = choice(event.id.as_ref()) {
            to(choice);
        }
    }));
}

fn menu(model: &Model) -> Result<Menu, tray_icon::menu::Error> {
    let words = model.words;
    let menu = Menu::new();
    for (index, label) in model.questions.iter().enumerate() {
        menu.append(&MenuItem::with_id(
            format!("ask {index}"),
            label.replace('&', "&&"),
            true,
            None,
        ))?;
    }
    if !model.questions.is_empty() {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    for entry in &model.entries {
        let item = |what: &str, text: &str, enabled| {
            MenuItem::with_id(format!("{what} {}", entry.id), text, enabled, None)
        };
        // `&` marks a shortcut letter in menu texts.
        menu.append(&Submenu::with_items(
            entry.name.replace('&', "&&"),
            true,
            &[
                &item(
                    "terminal",
                    words.of(if entry.start {
                        label::ON_AND_TERMINAL
                    } else {
                        label::TERMINAL
                    }),
                    entry.terminal,
                ),
                &item("start", words.of(label::TURN_ON), entry.start),
                &item("stop", words.of(label::TURN_OFF), entry.stop),
            ],
        )?)?;
    }
    if !model.entries.is_empty() {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    if let Some(version) = &model.update {
        menu.append(&MenuItem::with_id(
            "update",
            words.fill("update.tray", &[("version", version)]),
            true,
            None,
        ))?;
    }
    menu.append(&MenuItem::with_id("open", words.t("tray.open"), true, None))?;
    menu.append(&MenuItem::with_id("quit", words.t("word.quit"), true, None))?;
    Ok(menu)
}

#[cfg(target_os = "macos")]
const TRAY_PNG: &[u8] = include_bytes!("../assets/tray-mac.png");
#[cfg(not(target_os = "macos"))]
const TRAY_PNG: &[u8] = include_bytes!("../assets/tray.png");

struct Item {
    icon: TrayIcon,
    shown: Model,
}

impl Item {
    fn new() -> Result<Self, String> {
        let image = podbag_ui::ImageData::from_png(TRAY_PNG)?;
        let icon = Icon::from_rgba(image.rgba, image.width, image.height)
            .map_err(|error| error.to_string())?;
        let shown = Model::of(None, Words::EN);
        let first = menu(&shown).map_err(|error| error.to_string())?;
        let builder = TrayIconBuilder::new().with_id("firecrab").with_icon(icon);
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_as_template(true);
        let icon = builder
            .with_tooltip("Firecrab")
            .with_menu(Box::new(first))
            .with_menu_on_left_click(true)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { icon, shown })
    }

    /// A new menu only when something changed: replacing it closes an open one.
    fn update(&mut self, model: Model) {
        if self.shown == model {
            return;
        }
        if let Ok(menu) = menu(&model) {
            self.icon.set_menu(Some(Box::new(menu)));
            self.shown = model;
        }
    }
}

pub struct Tray {
    update: Option<String>,
    #[cfg(not(target_os = "linux"))]
    item: Item,
    #[cfg(target_os = "linux")]
    to_item: std::sync::mpsc::Sender<Model>,
    #[cfg(target_os = "linux")]
    visible: Arc<AtomicBool>,
}

impl Tray {
    /// On the main thread, once the event loop runs.
    #[cfg(not(target_os = "linux"))]
    pub fn start() -> Result<Self, String> {
        Ok(Self {
            update: None,
            item: Item::new()?,
        })
    }

    #[cfg(target_os = "linux")]
    pub fn start(send: Arc<dyn Fn(crate::app::Msg) + Send + Sync>) -> Result<Self, String> {
        use std::sync::mpsc::{TryRecvError, channel};
        let visible = Arc::new(AtomicBool::new(false));
        let shown = visible.clone();
        let (to_item, models) = channel::<Model>();
        let (tell, ready) = channel();
        std::thread::spawn(move || {
            let made = gtk::init()
                .map_err(|error| error.to_string())
                .and_then(|()| Item::new());
            let mut item = match made {
                Ok(item) => item,
                Err(error) => {
                    let _ = tell.send(Err(error));
                    // The portal can still change the theme without a tray.
                    crate::app::linux::watch(send, None);
                    gtk::glib::MainLoop::new(None, false).run();
                    return;
                }
            };
            let _ = tell.send(Ok(()));
            crate::app::linux::watch(send, Some(shown));
            gtk::glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
                loop {
                    match models.try_recv() {
                        Ok(model) => item.update(model),
                        Err(TryRecvError::Empty) => return gtk::glib::ControlFlow::Continue,
                        Err(TryRecvError::Disconnected) => {
                            gtk::main_quit();
                            return gtk::glib::ControlFlow::Break;
                        }
                    }
                }
            });
            gtk::main();
        });
        ready
            .recv()
            .map_err(|_| "the tray thread ended".to_owned())??;
        Ok(Self {
            update: None,
            to_item,
            visible,
        })
    }
}

impl TrayView for Tray {
    fn update_version(&mut self, version: Option<String>) {
        self.update = version
    }
    #[cfg(target_os = "linux")]
    fn visible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }

    fn show(&mut self, snapshot: Option<&Snapshot>, words: Words) {
        self.show_with_questions(snapshot, words, Vec::new());
    }

    fn show_with_questions(
        &mut self,
        snapshot: Option<&Snapshot>,
        words: Words,
        questions: Vec<String>,
    ) {
        let mut model = Model::of(snapshot, words);
        model.update = self.update.clone();
        model.questions = questions;
        #[cfg(not(target_os = "linux"))]
        self.item.update(model);
        #[cfg(target_os = "linux")]
        let _ = self.to_item.send(model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_menu_bar_icon_is_a_template() {
        let image = podbag_ui::ImageData::from_png(TRAY_PNG).unwrap();
        let (pixels, _) = image.rgba.as_chunks::<4>();
        for &[r, g, b, _] in pixels {
            assert_eq!([r, g, b], [0, 0, 0]);
        }
        assert!(pixels.iter().any(|pixel| pixel[3] == 0));
        assert!(pixels.iter().any(|pixel| (1..255).contains(&pixel[3])));
        assert!(pixels.iter().any(|pixel| pixel[3] == 255));
        assert_eq!(image.height, 36); // 18 points at twice the resolution.
    }

    #[test]
    fn menu_ids_name_the_choice_and_the_sandbox() {
        assert_eq!(choice("open"), Some(MenuChoice::Open));
        assert_eq!(choice("quit"), Some(MenuChoice::Quit));
        assert_eq!(
            choice("terminal 1-2"),
            Some(MenuChoice::Terminal("1-2".into()))
        );
        assert_eq!(choice("stop 7"), Some(MenuChoice::Stop("7".into())));
        assert_eq!(choice("format 7"), None);
        assert_eq!(choice(""), None);
    }

    #[test]
    fn a_stopped_sandbox_offers_a_terminal_even_without_the_shell_command() {
        use crate::host::Host;
        let full = crate::mock::Mock::sample().snapshot().unwrap();
        let basic = crate::mock::Mock::basic().snapshot().unwrap();
        // `legacy` is off.
        assert!(Model::of(Some(&full), Words::KO).entries[1].terminal);
        assert!(Model::of(Some(&basic), Words::KO).entries[1].terminal);
    }
}
