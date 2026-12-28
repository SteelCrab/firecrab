use super::{Instant, Mutex, State, Value, json, lock};
use serde::Deserialize;

use crate::ai::screen::Screens;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Pressed {
    keys: HashSet<u32>,
    buttons: HashSet<String>,
}

impl super::Channel {
    fn key(&mut self, screens: &mut Screens, vm: &str, tab: &str, key: u32, down: bool) {
        let keys = &mut self.pressed.entry(tab.into()).or_default().keys;
        let changed = if down {
            keys.insert(key)
        } else {
            keys.remove(&key)
        };
        if changed
            && !self
                .pressed
                .iter()
                .any(|(id, p)| id != tab && p.keys.contains(&key))
        {
            screens.key(vm, key, down);
        }
    }

    fn button(&mut self, screens: &mut Screens, vm: &str, tab: &str, button: String, down: bool) {
        let buttons = &mut self.pressed.entry(tab.into()).or_default().buttons;
        let changed = if down {
            buttons.insert(button.clone())
        } else {
            buttons.remove(&button)
        };
        if changed
            && !self
                .pressed
                .iter()
                .any(|(id, p)| id != tab && p.buttons.contains(&button))
        {
            screens.button(vm, &button, down);
        }
    }

    pub(super) fn release(&mut self, screens: &mut Screens, vm: &str, tab: &str) {
        let Some(pressed) = self.pressed.remove(tab) else {
            return;
        };
        for key in pressed.keys {
            if !self.pressed.values().any(|p| p.keys.contains(&key)) {
                screens.key(vm, key, false);
            }
        }
        for button in pressed.buttons {
            if !self.pressed.values().any(|p| p.buttons.contains(&button)) {
                screens.button(vm, &button, false);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    vm: String,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Event {
    Release,
    Preview,
    Prepare,
    Check,
    Cancel,
    Retry,
    Remove,
    Move { x: u16, y: u16 },
    Button { button: String, down: bool },
    Scroll { dx: i32, dy: i32 },
    Key { key: u32, down: bool },
    Text { text: String },
    Size { w: u16, h: u16 },
    Find { text: String },
    Open { address: String },
    Window { id: u64, close: bool },
    App { id: String },
}

impl Event {
    fn valid(&self) -> bool {
        match self {
            Self::Button { button, .. } => matches!(button.as_str(), "left" | "right" | "middle"),
            Self::Key { key, .. } => *key > 0 && *key <= 0x11ffffff,
            Self::Size { w, h } => matches!((*w, *h), (1280, 800) | (1920, 1200) | (390, 844)),
            Self::Text { text } => text.chars().count() <= 2000 && !text.contains('\0'),
            Self::Find { text } => text.len() <= 4096,
            Self::Open { address } => crate::ai::screen::address(address).is_some(),
            Self::Window { id, .. } => *id > 0,
            Self::App { id } => crate::guest::apps::valid_id(id),
            _ => true,
        }
    }
}

pub(in crate::web) fn request(
    state: &Mutex<State>,
    tab: &str,
    body: &[u8],
    until: Instant,
) -> Result<Value, u16> {
    let Input { vm, events } = serde_json::from_slice(body).map_err(|_| 400_u16)?;
    if tab.is_empty() || events.is_empty() || events.len() > 64 || !events.iter().all(Event::valid)
    {
        return Err(400);
    }
    let mut locked = lock(state);
    let state = &mut *locked;
    if Instant::now() >= until {
        return Err(503);
    }
    if state
        .session
        .vm(&vm)
        .is_none_or(|v| v.state != super::VmState::Running)
    {
        return Err(409);
    }
    let desk = state.session.ai.as_mut().ok_or(409_u16)?;
    let words = state.session.words;
    if matches!(events.as_slice(), [Event::Remove]) {
        if !desk.screens.installed(&vm) {
            return Ok(json!({"problem":words.t("screen.busy")}));
        }
        if !desk.screens.remove(&vm) {
            let key = desk.screens.problem(&vm).unwrap_or("screen.check_busy");
            return Ok(json!({"problem":words.t(key)}));
        }
        if let Some(c) = state.screen.channels.get_mut(&vm) {
            c.pressed.clear();
        }
        return Ok(json!({}));
    }
    let screens = &mut desk.screens;
    let c = state.screen.channels.get_mut(&vm).ok_or(409_u16)?;
    if !c
        .viewers
        .iter()
        .any(|v| v.tab == tab && v.changes.strong_count() > 0)
    {
        return Err(409);
    }
    if let [Event::Find { text }] = events.as_slice() {
        if !c.live {
            return Err(409);
        }
        let page = state.session.inside.apps(&vm);
        let apps = if screens.windows(&vm).list.is_some() {
            page.known().unwrap_or_default()
        } else {
            &[]
        };
        let matches =
            crate::ai::screen::choices(text, apps.iter().map(|a| (a.id.as_str(), a.name.as_str())));
        let ids: Vec<_> = matches.apps.iter().map(|&i| &apps[i].id).collect();
        return Ok(
            json!({"apps":ids,"address":matches.address.as_ref().map(|a|a.as_str()),"first":matches.first()}),
        );
    }
    if events.iter().any(|e| matches!(e, Event::Find { .. })) {
        return Err(400);
    }
    c.problem = None;
    for e in events {
        match e {
            Event::Preview => {
                screens.preview(&vm);
            }
            Event::Prepare => {
                screens.prepare(&vm);
            }
            Event::Check if !c.live => {
                screens.check(&vm);
            }
            Event::Cancel => screens.stop_setup(&vm),
            Event::Retry if c.failed => {
                screens.check(&vm);
            }
            Event::Retry if !c.live => screens.look(&vm, true),
            Event::Open { address } if c.live && !screens.windows(&vm).opening => {
                c.launch = c.launch.wrapping_add(1);
                screens.open(&vm, &address)
            }
            // Only a window of the last list, and only an installed app with a helper that can open it.
            Event::Window { id, close } if c.live && !screens.windows(&vm).opening => {
                let windows = screens.windows(&vm);
                if !windows
                    .list
                    .is_some_and(|list| list.iter().any(|w| w.id == id))
                {
                    return Err(409);
                }
                if close {
                    screens.close_window(&vm, id);
                } else {
                    screens.show_window(&vm, id);
                }
            }
            Event::App { id } if c.live && !screens.windows(&vm).opening => {
                let apps = state.session.inside.apps(&vm);
                let app = apps.known().unwrap_or_default().iter().find(|a| a.id == id);
                let Some(app) = app.filter(|_| screens.windows(&vm).list.is_some()) else {
                    return Err(409);
                };
                c.launch = c.launch.wrapping_add(1);
                screens.open_app(&vm, &app.id, &app.name);
            }
            Event::Size { w, h } if c.live && !screens.windows(&vm).opening => {
                screens.size(&vm, w, h)
            }
            Event::Release => c.release(screens, &vm, tab),
            _ if !c.live => return Err(409),
            Event::Move { x, y } => screens.point(&vm, x, y),
            Event::Button { button, down } => c.button(screens, &vm, tab, button, down),
            Event::Key { key, down } => c.key(screens, &vm, tab, key, down),
            Event::Text { text } => screens.text(&vm, &text),
            Event::Scroll { dx, dy } => screens.scroll(&vm, dx, dy),
            _ => return Err(409),
        }
    }
    Ok(json!({}))
}

#[test]
fn both_address_fields_accept_hosts_and_local_ports_but_reject_credentials() {
    for input in ["localhost:3000", "example.com", "https://example.com/path"] {
        assert!(
            Event::Open {
                address: input.into()
            }
            .valid()
        );
    }
    for input in [
        "",
        "https://user@example.com",
        "file:///sample",
        "data:text/plain,invalid",
    ] {
        assert!(
            !Event::Open {
                address: input.into()
            }
            .valid()
        );
    }
}
