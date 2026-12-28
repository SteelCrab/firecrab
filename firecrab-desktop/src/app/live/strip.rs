//! The open windows above the picture, and the installed apps the screen can open.
use super::*;
use crate::app::chips::{self, Chip, Picked};
use crate::look::Mark;
use podbag_ui::Image;

/// An installed app with the icon that the window already decoded.
pub(in crate::app) struct App<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub icon: Option<Image>,
}

impl App<'_> {
    /// Sway names a window by its app id, which is usually the desktop file's name.
    fn owns(&self, window: &screen::WindowRow) -> bool {
        let app = window.app.as_str();
        !app.is_empty()
            && (self.id.eq_ignore_ascii_case(app)
                || self
                    .id
                    .rsplit('.')
                    .next()
                    .is_some_and(|last| last.eq_ignore_ascii_case(app)))
    }

    pub(super) fn mark(&self) -> Mark {
        self.icon.map_or(Mark::Icon(Icon::Win), Mark::Image)
    }
}

impl Screen {
    pub(super) fn strip(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        row: Rect,
        (windows, apps): (&screen::Windows, &[App]),
        agent: Option<(&str, podbag_ui::Color)>,
        w: Words,
    ) {
        let frame = frame_id(&self.vm);
        let id = frame.with("windows");
        let rtl = w.lang.rtl();
        let mut tabs = Vec::new();
        let list = windows.list.as_deref().unwrap_or_default();
        let new = self.sheet.shown(windows);
        let busy = windows.opening;
        for window in list {
            let app = apps.iter().find(|a| a.owns(window));
            let name = if !window.title.is_empty() {
                &window.title
            } else if let Some(app) = app {
                app.name
            } else if !window.app.is_empty() {
                &window.app
            } else {
                w.t("scene.all.screen")
            };
            let agent = agent.filter(|_| window.focused).map(|(provider, color)| {
                let note = w.fill("ai.screen.used", &[("agent", provider)]);
                (format!("{} · {note}", look::isolate(name)), color)
            });
            tabs.push(Chip {
                key: window.id,
                name,
                mark: app.map_or(Mark::Icon(Icon::Win), App::mark),
                chosen: window.focused && !new && !busy,
                agent,
                opening: false,
                close: w.fill("ai.screen.close_window", &[("name", name)]),
            });
        }
        // Older helpers can show the picture but cannot identify its windows.
        if windows.count > 0 && list.is_empty() {
            tabs.push(Chip {
                key: u64::MAX,
                name: w.t("scene.all.screen"),
                mark: Mark::Icon(Icon::Monitor),
                chosen: !new && !busy,
                agent: None,
                opening: false,
                close: String::new(),
            });
        }
        if new || busy {
            let name = if busy {
                windows
                    .host
                    .as_deref()
                    .unwrap_or_else(|| w.t("ai.screen.opening_any"))
            } else {
                w.t("ai.screen.new_tab")
            };
            let close = if windows.count > 0 && !busy {
                w.fill("ai.screen.close_window", &[("name", name)])
            } else {
                String::new()
            };
            tabs.push(Chip {
                key: 0,
                name,
                mark: Mark::Icon(Icon::Plus),
                chosen: true,
                close,
                agent: None,
                opening: busy,
            });
        }
        let mut room = row;
        let add = !new && !busy;
        if add {
            if rtl {
                room.cut_left(32.);
            } else {
                room.cut_right(32.);
            }
        }
        let (act, used) = chips::chips(ui, (id, room), &tabs, &mut self.strip, !busy, rtl);
        if add
            && chips::plus(
                ui,
                frame.with("add"),
                row,
                used,
                w.t("ai.screen.add_tab"),
                true,
                rtl,
            )
            .0
        {
            self.sheet.target = None;
            self.sheet.open = true;
            self.problem = None;
            ui.focus(Some(frame.with("empty-url")));
            ui.repaint();
        }
        match act {
            Some(Picked::Show(0)) => ui.focus(Some(frame.with("empty-url"))),
            Some(Picked::Show(key)) => {
                self.sheet.dismiss();
                if key != u64::MAX {
                    screens.show_window(&self.vm, key);
                }
            }
            Some(Picked::Close(0)) => {
                self.sheet.dismiss();
                ui.focus(None);
            }
            Some(Picked::Close(key)) => screens.close_window(&self.vm, key),
            None => (),
        }
    }
}
