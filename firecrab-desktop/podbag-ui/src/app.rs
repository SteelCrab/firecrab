//! The window and the event loop (winit), and the GPU rendering of each frame.
//!
//! Frames are painted only on demand (`ControlFlow::Wait`): after an event the view
//! marks with `Cx::notify`, when the hovered hitbox changes, on resize and scale
//! changes, for timers the view asked for, and for frame callbacks.

use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Icon, Theme, Window, WindowId, WindowLevel};

use crate::geom::{Point, Rect};
use crate::gpu::Gpu;
use crate::host::{Event, Host, NavButton, Synthetic, View, WindowRequest};
use crate::image::ImageData;
use crate::input::{Clipboard, KeyPress, ScrollDelta};
use crate::scene::Id;
use crate::text::{Fonts, TextSystem, load_fonts};

static START: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since the app started (debug logs).
fn since_start() -> f64 {
    START.get().map_or(0., |s| s.elapsed().as_secs_f64() * 1e3)
}

pub struct WindowOptions {
    pub title: String,
    /// Logical size.
    pub width: f64,
    pub height: f64,
    pub min_size: Option<(f64, f64)>,
    /// Share the title bar with the app. This hitbox is its draggable background.
    pub titlebar_drag: Option<Id>,
    /// The widget focused at start.
    pub focus: Option<Id>,
    /// Timing and frame logs on stderr.
    pub debug: bool,
    /// Bring the window to the front and give it the keyboard when it opens.
    pub activate: bool,
    /// Keep the window above the others.
    pub always_on_top: bool,
    /// The window's icon (title bar and taskbar on Windows and Linux; macOS takes the
    /// app bundle's).
    pub icon: Option<ImageData>,
    /// Linux: the X11 class and the Wayland app id, which tie the window to the app's
    /// `.desktop` file (its name without `.desktop`) for the dock and taskbar icon.
    pub app_id: Option<String>,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            width: 1024.,
            height: 768.,
            min_size: None,
            titlebar_drag: None,
            focus: None,
            debug: false,
            activate: true,
            always_on_top: false,
            icon: None,
            app_id: None,
        }
    }
}

enum UserEvent<M> {
    Message(M),
    Synthetic(Synthetic),
    /// macOS: the Dock icon was clicked.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Reopen,
}

/// Sends messages (and synthetic input) to the view from any thread.
pub struct Proxy<M: 'static>(EventLoopProxy<UserEvent<M>>);

impl<M: 'static> Clone for Proxy<M> {
    fn clone(&self) -> Self {
        Proxy(self.0.clone())
    }
}

impl<M: 'static> Proxy<M> {
    /// Send a message to the view (wakes the loop). False once the loop is gone.
    pub fn send(&self, m: M) -> bool {
        self.0.send_event(UserEvent::Message(m)).is_ok()
    }

    /// Feed synthetic input, for automated UI tests and demos.
    pub fn synthetic(&self, s: Synthetic) -> bool {
        self.0.send_event(UserEvent::Synthetic(s)).is_ok()
    }
}

pub struct App<M: 'static> {
    event_loop: EventLoop<UserEvent<M>>,
    fonts: JoinHandle<Fonts>,
}

impl<M: Send + 'static> App<M> {
    /// Starts loading fonts on a thread right away, in parallel with window and GPU setup.
    pub fn new() -> Self {
        START.get_or_init(Instant::now);
        let fonts = std::thread::spawn(load_fonts);
        let event_loop = EventLoop::with_user_event().build().expect("event loop");
        #[cfg(target_os = "macos")]
        {
            let proxy = event_loop.create_proxy();
            crate::macos::on_reopen(move || {
                let _ = proxy.send_event(UserEvent::Reopen);
            });
        }
        Self { event_loop, fonts }
    }

    pub fn proxy(&self) -> Proxy<M> {
        Proxy(self.event_loop.create_proxy())
    }

    /// Open the window and run until it closes. `build` makes the view once the
    /// window exists.
    pub fn run<V: View<Message = M>>(self, opts: WindowOptions, build: impl FnOnce() -> V) {
        self.event_loop.set_control_flow(ControlFlow::Wait);
        let mut runner = Runner {
            normal_size: LogicalSize::new(opts.width, opts.height),
            opts,
            build: Some(build),
            fonts: Some(self.fonts),
            host: None,
            live: None,
            maximized: false,
        };
        self.event_loop.run_app(&mut runner).expect("event loop");
    }
}

impl<M: Send + 'static> Default for App<M> {
    fn default() -> Self {
        Self::new()
    }
}

struct Runner<V: View, B> {
    opts: WindowOptions,
    build: Option<B>,
    fonts: Option<JoinHandle<Fonts>>,
    // The host processes tray messages and timers even without a Wayland window.
    host: Option<Host<V>>,
    live: Option<Live>,
    // The size to restore after leaving maximized mode, including after a tray reopen.
    normal_size: LogicalSize<f64>,
    maximized: bool,
}

struct Live {
    gpu: Gpu,
    cursor: CursorIcon,
    ime_allowed: bool,
    ime_area: Option<Rect>,
    debug: bool,
    titlebar: Option<Id>,
    drag_start: Option<Point>,
    // Last, so it is dropped after the GPU surface.
    window: Arc<Window>,
}

impl<V: View, B: FnOnce() -> V> Runner<V, B> {
    fn open_window(&mut self, el: &ActiveEventLoop) {
        let t = Instant::now();
        let o = &self.opts;
        let size = self.normal_size;
        let mut attrs = Window::default_attributes()
            .with_title(o.title.clone())
            .with_inner_size(size)
            .with_maximized(self.maximized)
            .with_active(o.activate);
        #[cfg(target_os = "macos")]
        if o.titlebar_drag.is_some() {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs = attrs
                .with_fullsize_content_view(true)
                .with_titlebar_transparent(true)
                .with_title_hidden(true);
        }
        #[cfg(any(windows, target_os = "linux"))]
        if o.titlebar_drag.is_some() {
            attrs = attrs.with_decorations(false);
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_undecorated_shadow(true);
            }
        }
        if o.always_on_top {
            attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
        }
        if let Some(icon) = &o.icon {
            match Icon::from_rgba(icon.rgba.clone(), icon.width, icon.height) {
                Ok(icon) => attrs = attrs.with_window_icon(Some(icon)),
                Err(e) => eprintln!("window icon: {e}"),
            }
        }
        if let Some((w, h)) = o.min_size {
            attrs = attrs.with_min_inner_size(LogicalSize::new(w, h));
        }
        // One setting for both X11 and Wayland.
        #[cfg(target_os = "linux")]
        if let Some(id) = &o.app_id {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attrs = attrs.with_name(id.clone(), id.clone());
        }
        if let Some(m) = el.primary_monitor() {
            let s = m.scale_factor();
            let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
            let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
            attrs = attrs.with_position(LogicalPosition::new(
                mx + (mw - size.width) / 2.,
                my + (mh - size.height) / 2.,
            ));
        }
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        let t_window = t.elapsed();
        let gpu = Gpu::new(window.clone(), el.owned_display_handle());
        let t_gpu = t.elapsed();
        let host = self.host.get_or_insert_with(|| {
            let fonts = self
                .fonts
                .take()
                .expect("fonts")
                .join()
                .expect("font thread");
            if o.debug {
                eprintln!(
                    "{:.1} ms: window {:.1} ms, gpu {:.1} ms ({}), fonts {:.1} ms: {} faces, {:?}, {}; waited {:.1} ms",
                    since_start(),
                    t_window.as_secs_f64() * 1e3,
                    (t_gpu - t_window).as_secs_f64() * 1e3,
                    gpu.adapter_info,
                    fonts.load_ms,
                    fonts.faces,
                    fonts.family,
                    fonts.strategy,
                    (t.elapsed() - t_gpu).as_secs_f64() * 1e3,
                );
            }
            let view = (self.build.take().expect("view"))();
            let mut host = Host::new(view, TextSystem::new(fonts), Clipboard::default());
            host.focus = o.focus;
            host
        });
        host.dark = window.theme() == Some(Theme::Dark);
        host.scale = window.scale_factor() as f32;
        let size = window.inner_size();
        host.size = (
            size.width as f32 / host.scale,
            size.height as f32 / host.scale,
        );
        host.window_focus(window.has_focus());
        window.set_ime_allowed(false);
        window.request_redraw();
        self.live = Some(Live {
            gpu,
            cursor: CursorIcon::Default,
            ime_allowed: false,
            ime_area: None,
            debug: o.debug,
            titlebar: o.titlebar_drag,
            drag_start: None,
            window,
        });
    }

    fn apply_window_requests(&mut self, el: &ActiveEventLoop) {
        while let Some(host) = &mut self.host {
            let Some(request) = host.take_window_request() else {
                break;
            };
            if request == WindowRequest::Show && self.live.is_none() {
                self.open_window(el);
                continue;
            }
            let Some(live) = &self.live else { continue };
            match request {
                WindowRequest::Show => {
                    live.window.set_visible(true);
                    live.window.set_minimized(false);
                    live.window.focus_window();
                    host.window_focus(live.window.has_focus());
                }
                WindowRequest::Hide => {
                    // winit cannot hide a Wayland toplevel. Dropping its surface and
                    // window unmaps it while the host keeps the view and tray alive.
                    #[cfg(target_os = "linux")]
                    if winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(el) {
                        self.maximized = live.window.is_maximized();
                        host.pointer_left();
                        host.mods = Default::default();
                        self.live = None;
                        continue;
                    }
                    live.window.set_visible(false);
                }
                WindowRequest::Minimize => live.window.set_minimized(true),
                WindowRequest::Maximize(on) => live.window.set_maximized(on),
                WindowRequest::Close => host.close_requested(),
            }
        }
    }

    fn after_input(&mut self, el: &ActiveEventLoop) {
        self.apply_window_requests(el);
        let Some(host) = &mut self.host else { return };
        if host.quit {
            el.exit();
        }
        let Some(live) = &mut self.live else { return };
        if let Some(path) = host.capture.take()
            && let Err(e) = live.capture(host, &path)
        {
            eprintln!("capture {}: {e}", path.display());
        }
        if host.dirty {
            live.window.request_redraw();
        }
        if host.cursor != live.cursor {
            live.cursor = host.cursor;
            live.window.set_cursor(live.cursor);
        }
    }
}

impl<V: View, B: FnOnce() -> V> ApplicationHandler<UserEvent<V::Message>> for Runner<V, B> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.host.is_none() {
            self.open_window(el);
        }
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(host)) = (cause, &mut self.host)
            && host.wake_at.is_some_and(|w| w <= Instant::now())
        {
            host.wake_at = None;
            host.dispatch(Event::Timer);
            self.after_input(el);
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(host) = &mut self.host {
            host.view.exiting();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let flow = match self.host.as_ref().and_then(|host| host.wake_at) {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
        el.set_control_flow(flow);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent<V::Message>) {
        let Some(host) = &mut self.host else { return };
        match ev {
            UserEvent::Message(m) => host.dispatch(Event::Message(m)),
            UserEvent::Synthetic(s) => host.synthetic(s),
            UserEvent::Reopen => host.reopen(),
        }
        self.after_input(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let (Some(live), Some(host)) = (&mut self.live, &mut self.host) else {
            return;
        };
        if live.window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => host.close_requested(),
            WindowEvent::Resized(size) => {
                if let Some(minimized) = live.window.is_minimized() {
                    host.window_minimized(minimized);
                }
                if size.width > 0
                    && size.height > 0
                    && !live.window.is_maximized()
                    && live.window.fullscreen().is_none()
                {
                    self.normal_size = size.to_logical(live.window.scale_factor());
                }
                live.gpu.resize(size.width, size.height);
                host.size = (
                    size.width as f32 / host.scale,
                    size.height as f32 / host.scale,
                );
                host.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Moved to a display with another scale: same logical size, new pixels.
                // A `Resized` with the new physical size follows.
                host.scale = scale_factor as f32;
                let size = live.window.inner_size();
                live.gpu.resize(size.width, size.height);
                host.size = (
                    size.width as f32 / host.scale,
                    size.height as f32 / host.scale,
                );
                host.dirty = true;
            }
            WindowEvent::ThemeChanged(theme) => {
                host.dark = theme == Theme::Dark;
                host.dirty = true;
            }
            WindowEvent::Occluded(covered) => {
                host.window_occluded(covered);
                if !covered && host.dirty {
                    live.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                // `frame` asks for the next redraw itself; an occluded window must not
                // spin on redraw requests until it shows again.
                live.frame(host);
                self.apply_window_requests(el);
                if self.host.as_ref().is_some_and(|host| host.quit) {
                    el.exit();
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => host.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                let pos = Point::new(
                    position.x as f32 / host.scale,
                    position.y as f32 / host.scale,
                );
                host.pointer_moved(pos);
                if live
                    .drag_start
                    .is_some_and(|start| start.distance(pos) >= 4.)
                {
                    live.drag_start = None;
                    let _ = live.window.drag_window();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                host.pointer_left();
                live.drag_start = None;
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    live.drag_start = None;
                }
                host.window_focus(focused);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                live.primary_button(host, state);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if matches!(host.window_frame, crate::WindowFrame::Client { .. })
                && live.titlebar == host.hover =>
            {
                if let Some(pos) = host.pointer {
                    live.window
                        .show_window_menu(LogicalPosition::new(pos.x, pos.y));
                }
            }
            WindowEvent::MouseInput {
                state,
                button: button @ (MouseButton::Right | MouseButton::Middle),
                ..
            } => {
                let button = if button == MouseButton::Right {
                    crate::RawButton::Secondary
                } else {
                    crate::RawButton::Middle
                };
                host.mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: button @ (MouseButton::Back | MouseButton::Forward),
                ..
            } => {
                let nav = if button == MouseButton::Back {
                    NavButton::Back
                } else {
                    NavButton::Forward
                };
                host.dispatch(Event::Nav(nav));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => ScrollDelta::Lines(x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        ScrollDelta::Pixels(p.x as f32 / host.scale, p.y as f32 / host.scale)
                    }
                };
                host.scroll(delta);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = KeyPress::from_winit(&event, host.mods);
                host.dispatch(Event::Key(key));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                host.key_up(KeyPress::from_winit(&event, host.mods));
            }
            WindowEvent::Ime(ime) => host.dispatch(Event::Ime(ime)),
            _ => {}
        }
        self.after_input(el);
    }
}

impl Live {
    fn primary_button<V: View>(&mut self, host: &mut Host<V>, state: ElementState) {
        use crate::WindowFrame;
        self.drag_start = None;
        if state == ElementState::Released {
            host.button(false);
            return;
        }
        let Some(pos) = host.pointer else { return };
        if let Some(edge) = host.window_frame.resize_direction(host.size, pos) {
            let _ = self.window.drag_resize_window(edge);
            return;
        }
        if self.titlebar.is_some() && self.titlebar == host.hover {
            match host.window_frame {
                #[cfg(target_os = "macos")]
                WindowFrame::Overlay(_) => {
                    crate::macos::titlebar_press(&self.window);
                    return;
                }
                WindowFrame::Client { maximized } => {
                    // Wait for movement before handing the pointer to the window manager.
                    // A stationary first click must still allow a second click to maximize.
                    if host.titlebar_double_click(pos) {
                        self.window.set_maximized(!maximized);
                    } else {
                        self.drag_start = Some(pos);
                    }
                    return;
                }
                _ => {}
            }
        }
        host.button(true);
    }

    /// Paint now and save the window's content as PNG, without presenting it.
    fn capture<V: View>(
        &mut self,
        host: &mut Host<V>,
        path: &std::path::Path,
    ) -> std::io::Result<()> {
        self.update_frame(host);
        // Paint until the layout settles: some sizes come from the previous frame.
        for _ in 0..4 {
            host.paint();
            if !host.dirty {
                break;
            }
        }
        let clear = host.view.background();
        let rgba = self
            .gpu
            .capture(&host.scene, &mut host.text.fonts, host.scale, clear);
        let (w, h) = self.gpu.size();
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut png = png::Encoder::new(file, w, h);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .and_then(|mut out| out.write_image_data(&rgba))
            .map_err(std::io::Error::other)
    }

    fn update_frame<V: View>(&mut self, host: &mut Host<V>) {
        use crate::WindowFrame;
        host.window_frame = WindowFrame::System;
        if self.titlebar.is_none() || self.window.fullscreen().is_some() {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(button) = crate::macos::titlebar_controls(&self.window) {
            host.window_frame = WindowFrame::Overlay(button);
        }
        #[cfg(any(windows, target_os = "linux"))]
        if !self.window.is_decorated() {
            host.window_frame = WindowFrame::Client {
                maximized: self.window.is_maximized(),
            };
        }
    }

    fn frame<V: View>(&mut self, host: &mut Host<V>) {
        if self.debug && host.frame_callbacks_pending() {
            eprintln!("{:.1} ms: frame callbacks", since_start());
        }
        host.frame_start();
        // A hidden window paints when it shows again.
        if !host.dirty || !host.visible {
            return;
        }
        // Occluded windows get no surface texture (wgpu on macOS); Occluded(false) retries.
        let target = match self.gpu.acquire() {
            Ok(t) => t,
            Err(retry) => {
                if self.debug {
                    eprintln!(
                        "{:.1} ms: no surface texture (retry {retry})",
                        since_start()
                    );
                }
                if retry {
                    self.window.request_redraw();
                }
                return;
            }
        };
        let t = Instant::now();
        self.update_frame(host);
        host.paint();
        let t_paint = t.elapsed();
        let clear = host.view.background();
        self.gpu.render(
            target,
            &host.scene,
            &mut host.text.fonts,
            host.scale,
            clear,
            &self.window,
        );
        let allow = host.ime_area.is_some();
        if allow != self.ime_allowed {
            self.ime_allowed = allow;
            self.window.set_ime_allowed(allow);
        }
        if host.ime_area != self.ime_area {
            self.ime_area = host.ime_area;
            if let Some(r) = host.ime_area {
                self.window.set_ime_cursor_area(
                    LogicalPosition::new(r.x, r.y),
                    LogicalSize::new(r.w, r.h),
                );
            }
        }
        if host.cursor != self.cursor {
            self.cursor = host.cursor;
            self.window.set_cursor(self.cursor);
        }
        if host.dirty || host.frame_callbacks_pending() {
            self.window.request_redraw();
        }
        if self.debug {
            eprintln!(
                "{:.1} ms: frame: paint {:.2} ms, render {:.2} ms, {} quads, {} texts",
                since_start(),
                t_paint.as_secs_f64() * 1e3,
                (t.elapsed() - t_paint).as_secs_f64() * 1e3,
                host.scene.quad_count(),
                host.scene.text_count(),
            );
        }
    }
}
