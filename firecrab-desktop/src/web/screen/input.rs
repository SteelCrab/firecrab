use super::{Holder, Instant, Mutex, State, Value, json, lock};
use serde::Deserialize;

pub(super) struct Owner {
    pub(super) tab: String,
    pub(super) last: Instant,
    pub(super) away: Option<Instant>,
}

impl Owner {
    pub(super) fn recoverable(&self, now: Instant) -> bool {
        self.away.is_some_and(|since| {
            now.saturating_duration_since(since) >= std::time::Duration::from_secs(3)
        })
    }

    pub(super) fn new(tab: &str) -> Self {
        Self {
            tab: tab.into(),
            last: Instant::now(),
            away: None,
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
    Take,
    Give,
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
        if !desk.screens.installed(&vm)
            || state
                .screen
                .channels
                .get(&vm)
                .and_then(|c| c.owner.as_ref())
                .is_some_and(|owner| owner.tab != tab)
        {
            return Ok(json!({"problem":words.t("screen.busy")}));
        }
        if !desk.screens.remove(&vm) {
            let key = desk.screens.problem(&vm).unwrap_or("screen.check_busy");
            return Ok(json!({"problem":words.t(key)}));
        }
        if let Some(c) = state.screen.channels.get_mut(&vm) {
            c.owner = None;
        }
        return Ok(json!({}));
    }
    if !super::can_watch(desk, &vm) {
        return Err(409);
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
    let now = Instant::now();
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
            Event::Take
                if c.live
                    && c.owner
                        .as_ref()
                        .is_none_or(|o| o.recoverable(now) || (o.tab == tab && !c.mine)) =>
            {
                screens.take(&vm);
                c.owner = Some(Owner::new(tab));
                c.last.clear();
            }
            Event::Give
                if c.owner
                    .as_ref()
                    .is_some_and(|o| o.tab == tab || o.recoverable(now)) =>
            {
                screens.release(&vm);
                screens.stop_paste(&vm);
                screens.give(&vm);
                c.owner = None;
                c.last.clear();
            }
            Event::Open { address }
                if c.live
                    && (c.holder == Some(Holder::Nobody) || screens.mine(&vm))
                    && c.owner.as_ref().is_none_or(|o| o.tab == tab) =>
            {
                screens.open(&vm, &address)
            }
            // Only a window of the last list, and only an installed app with a helper that can open it.
            Event::Window { id, close }
                if c.live
                    && (c.holder == Some(Holder::Nobody) || screens.mine(&vm))
                    && c.owner.as_ref().is_none_or(|o| o.tab == tab) =>
            {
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
            Event::App { id }
                if c.live
                    && (c.holder == Some(Holder::Nobody) || screens.mine(&vm))
                    && c.owner.as_ref().is_none_or(|o| o.tab == tab) =>
            {
                let apps = state.session.inside.apps(&vm);
                let app = apps.known().unwrap_or_default().iter().find(|a| a.id == id);
                let Some(app) = app.filter(|_| screens.windows(&vm).list.is_some()) else {
                    return Err(409);
                };
                screens.open_app(&vm, &app.id, &app.name);
            }
            Event::Size { w, h }
                if c.live
                    && (c.holder == Some(Holder::Nobody) || screens.mine(&vm))
                    && c.owner.as_ref().is_none_or(|o| o.tab == tab) =>
            {
                screens.size(&vm, w, h)
            }
            _ => {
                let owner = c.owner.as_mut().filter(|o| o.tab == tab).ok_or(409_u16)?;
                owner.last = now;
                match e {
                    Event::Release => {
                        screens.release(&vm);
                        screens.stop_paste(&vm);
                    }
                    _ if !c.live || !c.mine || !screens.mine(&vm) => return Err(409),
                    Event::Move { x, y } => screens.point(&vm, x, y),
                    Event::Button { button, down } => screens.button(&vm, &button, down),
                    Event::Key { key, down } => screens.key(&vm, key, down),
                    Event::Text { text } => screens.text(&vm, &text),
                    Event::Scroll { dx, dy } => screens.scroll(&vm, dx, dy),
                    _ => return Err(409),
                }
            }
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
