//! One local event loop for the windows of one sandbox application.

mod draw;
mod input;
mod keys;
mod link;
mod picture;
mod scene;
mod text;
mod windows;

#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]
#[cfg_attr(windows, path = "platform/windows.rs")]
#[cfg_attr(target_os = "linux", path = "platform/linux.rs")]
mod platform;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use fc_wire::{Args, Failure, Guest, Host, Rect, Report, Size};
use podbag_ui::winit::application::ApplicationHandler;
use podbag_ui::winit::event::WindowEvent;
use podbag_ui::winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use podbag_ui::winit::window::{Cursor, Icon, ResizeDirection, Window, WindowId};

use link::{Link, Message, report};
use scene::{Bounds, Popup, Scene};

type Result<T = ()> = std::result::Result<T, Failure>;

enum Wake {
    Failed(Failure),
    Reset,
    Read,
    Closed,
    Quit,
}

struct View {
    surface: Option<draw::Surface>,
    pace: windows::Pace,
    window: Arc<Window>,
    occluded: bool,
    edge: Option<ResizeDirection>,
    #[cfg(target_os = "macos")]
    drag: platform::Drag,
}

struct App {
    args: Args,
    name_file: Option<(std::path::PathBuf, Instant)>,
    icon: Option<Icon>,
    link: Link,
    proxy: EventLoopProxy<Wake>,
    scene: Scene,
    views: BTreeMap<u32, View>,
    gpu: Option<draw::Gpu>,
    retried: bool,
    instance: wgpu::Instance,
    screen: Option<Host>,
    inside: bool,
    shown: bool,
    keys: keys::Keys,
    clipboard: text::Clipboard,
    cursor: Option<Cursor>,
    pressed: Option<u32>,
    #[cfg(target_os = "macos")]
    clicks: input::Clicks,
    quit_until: Option<Instant>,
    question: Option<(u32, Instant)>,
    #[cfg(all(debug_assertions, target_os = "macos"))]
    preview_end: Option<Instant>,
}

pub fn run() {
    let start = Instant::now();
    let args = std::env::args_os()
        .nth(2)
        .and_then(|s| serde_json::from_str::<Args>(s.to_str()?).ok());
    if let Err(why) = args
        .ok_or(Failure::Broken)
        .and_then(|args| start_app(args, start))
    {
        report(Report::Failed { why });
    }
}

fn preview() -> bool {
    #[cfg(all(debug_assertions, target_os = "macos"))]
    {
        std::env::var_os("FC_WINDOW_PREVIEW").is_some()
    }
    #[cfg(not(all(debug_assertions, target_os = "macos")))]
    {
        false
    }
}

fn start_app(args: Args, start: Instant) -> Result {
    let mut builder = EventLoop::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSProcessInfo, NSString};
        NSProcessInfo::processInfo().setProcessName(&NSString::from_str(&args.app));
        platform::prepare(&mut builder, preview());
    }
    #[cfg(windows)]
    platform::identity(&args.key);
    let events = builder.build().map_err(|_| Failure::NoScreen)?;
    let proxy = events.create_proxy();
    let link = Link::start(proxy.clone())?;
    let quit = proxy.clone();
    crate::guest::apps::quit::listen(move || quit.send_event(Wake::Quit).is_ok())
        .map_err(|_| Failure::Broken)?;
    report(Report::Listening);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
        Box::new(events.owned_display_handle()),
    ));
    let icon = args.icon.as_ref().and_then(|path| {
        if std::fs::metadata(path).ok()?.len() > fc_wire::MAX_PASTE as u64 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let image = text::png(&bytes)?;
        #[cfg(target_os = "macos")]
        if !preview() {
            platform::identity(&bytes)
        }
        Icon::from_rgba(image.rgba, image.width, image.height).ok()
    });
    #[cfg(target_os = "macos")]
    {
        let quit = proxy.clone();
        crate::macos::on_quit(move || {
            let _ = quit.send_event(Wake::Quit);
        });
    }
    #[cfg(not(target_os = "linux"))]
    let inside = preview();
    #[cfg(target_os = "linux")]
    let inside = {
        use podbag_ui::winit::platform::wayland::EventLoopExtWayland;
        events.is_wayland()
    };
    let counter = if inside {
        None
    } else {
        Some(platform::clipboard_count as fn() -> Option<u64>)
    };
    let clipboard = text::Clipboard::new(link.writer.clone(), counter, proxy.clone())?;
    let mut app = App {
        name_file: std::env::var_os("FC_WINDOW_NAME").map(|p| (p.into(), start)),
        keys: keys::Keys::new(args.terminal),
        args,
        icon,
        link,
        proxy,
        clipboard,
        scene: Scene::new(start),
        views: BTreeMap::new(),
        gpu: None,
        retried: false,
        instance,
        screen: None,
        inside,
        shown: false,
        cursor: Some(Cursor::default()),
        pressed: None,
        #[cfg(target_os = "macos")]
        clicks: Default::default(),
        quit_until: None,
        question: None,
        #[cfg(all(debug_assertions, target_os = "macos"))]
        preview_end: preview().then_some(start + std::time::Duration::from_secs(18)),
    };
    events.run_app(&mut app).map_err(|_| Failure::NoScreen)
}

impl App {
    fn send(&self, packet: Host) -> Result {
        self.link.writer.send(packet)
    }

    fn finish(&mut self, events: &ActiveEventLoop, end: Option<Report>) {
        if events.exiting() {
            return;
        }
        if let Some(Size { w, h }) = self.scene.last_size {
            report(Report::Size { w, h })
        }
        if let Some(event) = end {
            report(event)
        }
        events.exit();
        #[cfg(target_os = "macos")]
        crate::macos::reply_to_quit(true);
    }

    fn receive(&mut self, events: &ActiveEventLoop) -> Result {
        let Ok(message) = self.link.messages.try_recv() else {
            return Ok(());
        };
        let packet = match message? {
            Message::Picture(frame) => return self.picture(events, frame),
            Message::Control(packet) => packet,
            Message::End => {
                self.finish(events, None);
                return Ok(());
            }
        };
        let before = self.scene.windows.len();
        match packet {
            Guest::Hello { .. } => self.monitor(events, None)?,
            Guest::Window {
                id,
                title,
                parent,
                frame,
                min,
                max,
                ..
            } => {
                let top = self.scene.windows.entry(id).or_default();
                let changed = top.frame != frame;
                top.title = scene::title(&title, &self.args.app, &self.args.sandbox);
                top.guest_title = title;
                top.parent = parent;
                top.frame = frame;
                let bounds = Bounds { min, max };
                let refit = top.bounds != bounds;
                top.bounds = bounds;
                if changed && self.views.contains_key(&id) {
                    self.reframe(events, id)?;
                } else if let Some(view) = self.views.get(&id) {
                    view.window.set_title(&top.title);
                    if refit {
                        self.fit(id)?;
                    }
                }
            }
            Guest::Popup {
                id, parent, x, y, ..
            } => {
                self.scene.popup(Popup {
                    id,
                    parent,
                    rect: Rect { x, y, w: 0, h: 0 },
                });
                self.popups(events)?;
            }
            Guest::Gone { id } => self.remove(events, id)?,
            Guest::Ask { id, what, edge } => self.ask(id, what, edge)?,
            Guest::Cursor { shape } => self.cursor(
                (shape != "hidden" && shape != "none")
                    .then(|| Cursor::Icon(shape.parse().unwrap_or_default())),
            ),
            Guest::CursorPicture {
                w,
                h,
                hot_x,
                hot_y,
                scale,
                bgra,
            } => {
                let custom = input::custom(Size { w, h }, (hot_x, hot_y), scale, &bgra);
                let cursor = custom
                    .map(|source| Cursor::Custom(events.create_custom_cursor(source)))
                    .unwrap_or_default();
                self.cursor(Some(cursor));
            }
            Guest::Field {
                on,
                id,
                rect,
                secret,
            } => self.field(id, on.then_some(rect), on && secret)?,
            Guest::Copied { types, serial } => {
                if let Some(want) =
                    self.clipboard
                        .copied(serial, &types, self.scene.recent(Instant::now(), 2))
                {
                    self.send(want)?;
                }
            }
            Guest::Want { serial, format } => {
                self.clipboard.want(serial, format, Instant::now())?
            }
            Guest::Data {
                serial,
                last,
                aborted,
                bytes,
            } => self.clipboard.data(serial, last, aborted, bytes)?,
            Guest::Ended { code, lines } => {
                self.finish(events, Some(Report::Ended { code, lines }))
            }
            Guest::Show { .. } | Guest::Rect { .. } => return Err(Failure::Broken),
        }
        let count = self.scene.windows.len();
        if count != before {
            report(Report::Windows { count });
        }
        Ok(())
    }

    fn refuse_quit(&mut self, id: u32, now: Instant) {
        self.quit_until = None;
        self.question = Some((id, now));
        if let Some(view) = self.views.get(&id) {
            view.window.set_minimized(false);
            view.window.focus_window();
        }
        report(Report::Question { open: true });
        #[cfg(target_os = "macos")]
        crate::macos::reply_to_quit(false);
    }

    fn request_quit(&mut self, events: &ActiveEventLoop) -> Result {
        let now = Instant::now();
        if let Some(id) = self.scene.question(self.question, now) {
            self.refuse_quit(id, now);
        } else if self.scene.windows.is_empty() {
            self.finish(events, None);
        } else if self.quit_until.is_none() {
            // Leave time for the reply before the front's five second limit.
            self.quit_until = Some(now + std::time::Duration::from_secs(4));
            for &id in self.scene.windows.keys() {
                self.send(Host::Shut { id })?;
            }
        }
        Ok(())
    }

    fn tick(&mut self, events: &ActiveEventLoop) -> Result {
        let now = Instant::now();
        #[cfg(target_os = "macos")]
        for packet in self.clicks.take() {
            self.send(packet)?;
        }
        // Defer focus loss until a popup or another window can report focus.
        if self.scene.check_focus() {
            let focused = self
                .views
                .iter()
                .find(|(_, v)| v.window.has_focus())
                .and_then(|(&id, _)| self.scene.top(id));
            self.focus(events, focused)?;
        }
        self.states(events, now)?;
        for view in self.views.values_mut() {
            if view.pace.deadline.is_some_and(|at| now >= at) {
                view.pace.deadline = None;
                view.window.request_redraw();
            }
        }
        let deadline = self
            .scene
            .windows
            .values()
            .filter_map(scene::Top::deadline)
            .chain(self.views.values().filter_map(|v| v.pace.deadline))
            .min();
        if self.question.is_some() && self.scene.question(self.question, now).is_none() {
            self.question = None;
            report(Report::Question { open: false });
        }
        if let Some(until) = self.quit_until {
            if let Some(id) = self.scene.question(None, now) {
                self.refuse_quit(id, now);
            } else if let Some(answer) = quit_answer(now, until, self.scene.windows.is_empty()) {
                if answer {
                    self.finish(events, None);
                    return Ok(());
                }
                if let Some(&id) = self.scene.windows.keys().next_back() {
                    self.refuse_quit(id, now);
                }
            }
        }
        if let Some((path, next)) = &mut self.name_file
            && now >= *next
        {
            *next = now + std::time::Duration::from_secs(1);
            if let Some(name) = crate::guest::apps::read_name(path)
                && name != self.args.sandbox
            {
                self.args.sandbox = name;
                self.scene.rename(&self.args.app, &self.args.sandbox);
                for (id, top) in &self.scene.windows {
                    if let Some(view) = self.views.get(id) {
                        view.window.set_title(&top.title);
                    }
                }
            }
        }
        let deadline = deadline
            .into_iter()
            .chain(self.quit_until)
            .chain(self.name_file.as_ref().map(|(_, at)| *at))
            .min();
        #[cfg(all(debug_assertions, target_os = "macos"))]
        let deadline = deadline.into_iter().chain(self.preview_end).min();
        #[cfg(all(debug_assertions, target_os = "macos"))]
        if self.preview_end.is_some_and(|end| now >= end) {
            self.finish(events, None);
        }
        events.set_control_flow(if self.scene.losing_focus {
            ControlFlow::Poll
        } else {
            deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
        Ok(())
    }
}

fn quit_answer(now: Instant, until: Instant, empty: bool) -> Option<bool> {
    if empty {
        Some(true)
    } else if now >= until {
        Some(false)
    } else {
        None
    }
}

#[test]
fn logout_waits_for_the_last_window_but_returns_control_for_a_save_prompt() {
    let now = Instant::now();
    let until = now + std::time::Duration::from_secs(5);
    assert_eq!(quit_answer(now, until, false), None);
    assert_eq!(quit_answer(now, until, true), Some(true));
    assert_eq!(quit_answer(until, until, false), Some(false));
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, events: &ActiveEventLoop, wake: Wake) {
        if events.exiting() {
            return;
        }
        let result = match wake {
            Wake::Read => self.receive(events),
            Wake::Failed(why) => Err(why),
            Wake::Reset => self.recover(),
            Wake::Closed => {
                self.finish(events, None);
                Ok(())
            }
            Wake::Quit => self.request_quit(events),
        };
        if let Err(why) = result {
            self.finish(events, Some(Report::Failed { why }));
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        if events.exiting() {
            return;
        }
        let Some((&id, _)) = self
            .views
            .iter()
            .find(|(_, view)| view.window.id() == window)
        else {
            return;
        };
        if let Err(why) = self.event(events, id, event) {
            self.finish(events, Some(Report::Failed { why }));
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if !events.exiting()
            && let Err(why) = self.tick(events)
        {
            self.finish(events, Some(Report::Failed { why }));
        }
    }
}
