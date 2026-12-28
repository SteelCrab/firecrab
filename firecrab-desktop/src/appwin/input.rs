use std::time::Instant;

use fc_wire::{Edge, Host, MAX_POSITION, Rect, Size, What};
use podbag_ui::winit::dpi::{LogicalPosition, PhysicalPosition, PhysicalSize};
use podbag_ui::winit::event::{Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use podbag_ui::winit::event_loop::ActiveEventLoop;
use podbag_ui::winit::window::{
    Cursor, CustomCursor, CustomCursorSource, Fullscreen, ImePurpose, ResizeDirection,
    UserAttentionType,
};

use super::keys::Action;
#[cfg(any(windows, target_os = "macos"))]
use super::platform;
use super::windows::logical;
use super::{App, Result, Scene, View, preview};

pub(super) fn custom(
    size: Size,
    hot: (u16, u16),
    scale: u8,
    bgra: &[u8],
) -> Option<CustomCursorSource> {
    let step = if cfg!(target_os = "macos") {
        u16::from(scale)
    } else {
        1
    };
    let (w, h) = (size.w.div_ceil(step), size.h.div_ceil(step));
    let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
    for y in 0..h {
        for x in 0..w {
            let start = (usize::from(y * step) * usize::from(size.w) + usize::from(x * step)) * 4;
            let &[b, g, r, a] = bgra.get(start..)?.first_chunk::<4>()?;
            let channel = |v| (u16::from(v) * 255 / u16::from(a.max(1))).min(255) as u8;
            rgba.extend([channel(r), channel(g), channel(b), a]);
        }
    }
    CustomCursor::from_rgba(rgba, w, h, hot.0 / step, hot.1 / step).ok()
}

fn edge(size: PhysicalSize<u32>, pos: PhysicalPosition<f64>) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let x = pos.x;
    let y = pos.y;
    let horizontal = if x < 6. {
        -1
    } else if x >= f64::from(size.width) - 6. {
        1
    } else {
        0
    };
    let vertical = if y < 6. {
        -1
    } else if y >= f64::from(size.height) - 6. {
        1
    } else {
        0
    };
    Some(match (horizontal, vertical) {
        (-1, -1) => NorthWest,
        (1, -1) => NorthEast,
        (-1, 1) => SouthWest,
        (1, 1) => SouthEast,
        (0, -1) => North,
        (0, 1) => South,
        (-1, 0) => West,
        (1, 0) => East,
        _ => return None,
    })
}

#[cfg(not(target_os = "macos"))]
fn direction(edge: Edge) -> ResizeDirection {
    use ResizeDirection::*;
    match edge {
        Edge::Top => North,
        Edge::Bottom => South,
        Edge::Left => West,
        Edge::Right => East,
        Edge::TopLeft => NorthWest,
        Edge::TopRight => NorthEast,
        Edge::BottomLeft => SouthWest,
        Edge::BottomRight => SouthEast,
    }
}

fn button(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 272,
        MouseButton::Right => 273,
        MouseButton::Middle => 274,
        MouseButton::Back => 275,
        MouseButton::Forward => 276,
        MouseButton::Other(n) => 272 + u32::from(n),
    }
}

fn clamp(value: f32) -> f32 {
    if !value.is_finite() {
        return 0.;
    }
    value.clamp(-(MAX_POSITION as f32), MAX_POSITION as f32)
}

fn scroll(delta: MouseScrollDelta, phase: TouchPhase, scale: f64, mac: bool) -> Host {
    let (x, y, steps_x, steps_y) = match delta {
        MouseScrollDelta::PixelDelta(p) => {
            let pos = p.to_logical::<f32>(scale);
            (-pos.x, -pos.y, 0, 0)
        }
        MouseScrollDelta::LineDelta(x, y) => {
            let ticks = |v: f32| if mac { 0 } else { (-v * 120.).round() as i32 };
            (-x * 10., -y * 10., ticks(x), ticks(y))
        }
    };
    Host::Scroll {
        x: clamp(x),
        y: clamp(y),
        steps_x,
        steps_y,
        end: !mac && matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled),
    }
}

impl View {
    pub(super) fn sync_ime(&self, scene: &Scene, id: u32, reset: bool) {
        let Some((secret, area)) = scene.field(id) else {
            return;
        };
        if reset {
            self.window.set_ime_purpose(if secret {
                ImePurpose::Password
            } else {
                ImePurpose::Normal
            });
            self.window.set_ime_allowed(!secret);
        }
        if let Some(r) = area {
            self.window.set_ime_cursor_area(
                LogicalPosition::new(r.x, r.y),
                logical(Size {
                    w: r.w.max(1),
                    h: r.h.max(1),
                }),
            );
        }
    }

    pub(super) fn cursor(&self, cursor: &Option<Cursor>) {
        let current = self
            .edge
            .map(|e| Cursor::Icon(e.into()))
            .or_else(|| cursor.clone());
        self.window.set_cursor_visible(current.is_some());
        if let Some(cursor) = current {
            self.window.set_cursor(cursor)
        }
    }
}

impl App {
    pub(super) fn cursor(&mut self, cursor: Option<Cursor>) {
        self.cursor = cursor;
        for view in self.views.values() {
            view.cursor(&self.cursor);
        }
    }

    fn packets(&self, packets: impl IntoIterator<Item = Host>) -> Result {
        for packet in packets {
            self.send(packet)?
        }
        Ok(())
    }

    fn offer(&mut self, gesture: Option<Instant>, entering: bool) -> Result {
        let packet = self.clipboard.offer(gesture, entering);
        self.packets(packet)
    }

    pub(super) fn focus(&mut self, events: &ActiveEventLoop, root: Option<u32>) -> Result {
        if self.scene.active == root {
            if self.scene.losing_focus && root.is_some() {
                self.clipboard.resume();
            }
            self.scene.focus(root);
            return Ok(());
        }
        let entering = self.scene.active.is_none();
        if let Some(old) = self.scene.active {
            #[cfg(target_os = "macos")]
            {
                let clicks = self.clicks.take();
                self.packets(clicks)?;
            }
            let release = self.keys.blur();
            self.packets(release)?;
            self.pressed = None;
            if root.is_none() {
                self.clipboard.blur();
            }
            if let Some(top) = self.scene.windows.get_mut(&old) {
                let clear = top.field.clear();
                self.packets(clear)?;
            }
            #[cfg(target_os = "macos")]
            if let Some(view) = self.views.get_mut(&old) {
                view.drag = Default::default();
                platform::discard(&view.window);
            }
        }
        self.scene.focus(root);
        self.states(events, Instant::now())?;
        self.popups(events)?;
        if root.is_some() {
            self.offer(None, entering)?;
            self.locks()?;
        }
        Ok(())
    }

    fn locks(&mut self) -> Result {
        #[cfg(any(target_os = "macos", windows))]
        {
            let (caps, num) = platform::locks();
            let packets = self.keys.locks(caps, num);
            self.packets(packets)?;
        }
        Ok(())
    }

    pub(super) fn close(&mut self, events: &ActiveEventLoop, one: Option<u32>) -> Result {
        if self.scene.force_close(one, Instant::now()) || self.scene.windows.is_empty() {
            self.finish(events, None);
        } else {
            for &id in self.scene.windows.keys() {
                if one.is_none_or(|wanted| wanted == id) {
                    self.send(Host::Shut { id })?
                }
            }
        }
        Ok(())
    }

    fn shortcut(&mut self, events: &ActiveEventLoop, id: u32, action: Action) -> Result {
        match action {
            Action::Close => self.close(events, Some(id))?,
            Action::Quit => self.request_quit(events)?,
            Action::Hide => {
                #[cfg(target_os = "macos")]
                platform::hide();
            }
            Action::Minimize => self.views[&id].window.set_minimized(true),
            Action::Next => {
                let windows = self
                    .scene
                    .windows
                    .keys()
                    .filter(|key| self.views.contains_key(key));
                if let Some(next) = windows
                    .clone()
                    .find(|&&key| key > id)
                    .or_else(|| windows.into_iter().next())
                {
                    self.views[next].window.focus_window();
                }
            }
            Action::System => {}
        }
        Ok(())
    }

    pub(super) fn ask(&mut self, id: u32, what: What, edge: Option<Edge>) -> Result {
        if preview() {
            return Ok(());
        }
        let Some(top) = self.scene.windows.get_mut(&id) else {
            return Ok(());
        };
        let Some(view) = self.views.get_mut(&id) else {
            top.initial.request(what);
            return Ok(());
        };
        let window = &view.window;
        match what {
            What::Move | What::Resize => {
                if self.pressed != Some(id) || !self.keys.dragging() {
                    return Ok(());
                }
                #[cfg(windows)]
                if !platform::dragging() {
                    return Ok(());
                }
                #[cfg(target_os = "macos")]
                let started = view.drag.start(window, edge);
                #[cfg(not(target_os = "macos"))]
                let started = if let Some(edge) = edge {
                    window.drag_resize_window(direction(edge)).is_ok()
                } else {
                    window.drag_window().is_ok()
                };
                if started {
                    // A native grab can consume the button-up event.
                    self.pressed = None;
                    let release = self.keys.button(272, false);
                    self.packets(release)?;
                }
            }
            What::Maximize => window.set_maximized(true),
            What::Restore => window.set_maximized(false),
            What::Fullscreen
                if self.scene.active == Some(id) && self.scene.recent(Instant::now(), 2) =>
            {
                window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            What::Fullscreen => {}
            What::Window => window.set_fullscreen(None),
            What::Minimize => window.set_minimized(true),
            What::Attention => {
                window.request_user_attention(Some(UserAttentionType::Informational))
            }
        }
        Ok(())
    }

    pub(super) fn field(&mut self, id: u32, rect: Option<Rect>, secret: bool) -> Result {
        let Some((root, x, y)) = self.scene.origin(id) else {
            return Ok(());
        };
        let Some(top) = self.scene.windows.get_mut(&root) else {
            return Ok(());
        };
        let field = &mut top.field;
        let reset = secret != field.secret || rect.is_none();
        let clear = if reset { field.clear() } else { None };
        field.rect = rect.map(|r| Rect {
            x: r.x + x,
            y: r.y + y,
            ..r
        });
        field.secret = secret;
        self.packets(clear)?;
        for (&key, view) in &self.views {
            if self.scene.top(key) != Some(root) {
                continue;
            }
            #[cfg(target_os = "macos")]
            if reset {
                platform::discard(&view.window);
            }
            view.sync_ime(&self.scene, key, reset);
        }
        Ok(())
    }

    fn motion(&mut self, events: &ActiveEventLoop, id: u32, pos: PhysicalPosition<f64>) -> Result {
        let Some(view) = self.views.get_mut(&id) else {
            return Ok(());
        };
        #[cfg(target_os = "macos")]
        if view.drag.moved(&view.window) {
            return Ok(());
        }
        let zone = if !cfg!(target_os = "macos")
            && self
                .scene
                .windows
                .get(&id)
                .is_some_and(|top| !top.frame && !top.state.maximized && !top.state.fullscreen)
        {
            edge(view.window.inner_size(), pos)
        } else {
            None
        };
        if view.edge != zone {
            view.edge = zone;
            view.cursor(&self.cursor);
        }
        let at = pos.to_logical::<f32>(view.window.scale_factor());
        let changed = self.scene.pointer.replace(id) != Some(id);
        if changed {
            self.popups(events)?;
        }
        let (id, x, y) = if self.inside {
            self.scene.hit(id, at.x, at.y)
        } else {
            let (_, _, (x, y)) = self.scene.placement(id).unwrap_or_default();
            (id, at.x + x as f32, at.y + y as f32)
        };
        self.send(Host::Move {
            id,
            x: clamp(x),
            y: clamp(y),
        })
    }

    fn click(&mut self, id: u32, root: u32, button: u32, down: bool) -> Result {
        if down {
            let now = Instant::now();
            self.scene.last_input = Some(now);
            if self.scene.active == Some(root) && !self.scene.losing_focus {
                self.offer(Some(now), false)?
            }
            let Some(view) = self.views.get(&id) else {
                return Ok(());
            };
            if button == 272 {
                if let Some(edge) = view.edge {
                    let _ = view.window.drag_resize_window(edge);
                    return Ok(());
                }
                self.pressed = Some(id);
            }
            #[cfg(target_os = "macos")]
            {
                let composing = self.scene.windows[&root].field.composing;
                if let Some(view) = self.views.get_mut(&id) {
                    view.drag.press(&view.window, composing);
                }
            }
        } else if button == 272 {
            self.pressed = None;
            #[cfg(target_os = "macos")]
            if let Some(view) = self.views.get_mut(&id) {
                view.drag = Default::default();
            }
        }
        let packet = self.keys.button(button, down);
        // AppKit queues the IME commit from the press until this callback returns.
        #[cfg(target_os = "macos")]
        let packet = packet.and_then(|packet| {
            self.clicks
                .send(packet, down && self.scene.windows[&root].field.composing)
        });
        self.packets(packet)
    }

    fn ime(&mut self, root: u32, event: Ime) -> Result {
        let Some(top) = self.scene.windows.get_mut(&root) else {
            return Ok(());
        };
        let was = top.field.composing;
        let packets = top.field.input(event);
        if !was && top.field.composing {
            let releases = self.keys.release_keys();
            self.packets(releases)?;
        }
        self.packets(packets)
    }

    pub(super) fn event(
        &mut self,
        events: &ActiveEventLoop,
        id: u32,
        event: WindowEvent,
    ) -> Result {
        let Some(root) = self.scene.top(id) else {
            return Ok(());
        };
        match event {
            WindowEvent::CloseRequested => self.close(events, Some(root))?,
            WindowEvent::RedrawRequested => self.paint(id)?,
            WindowEvent::Focused(true) => self.focus(events, Some(root))?,
            WindowEvent::Focused(false) if self.scene.active == Some(root) => {
                self.scene.losing_focus = true;
                self.clipboard.suspend();
            }
            WindowEvent::Resized(_)
            | WindowEvent::Moved(_)
            | WindowEvent::ScaleFactorChanged { .. }
                if id == root =>
            {
                let window = self.views[&id].window.clone();
                self.monitor(events, Some(&window))?;
                if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                    self.fit(id)?;
                }
                self.geometry(id, matches!(event, WindowEvent::Resized(_)));
                self.popups(events)?;
                window.request_redraw();
            }
            WindowEvent::Occluded(occluded) => {
                if let Some(view) = self.views.get_mut(&id) {
                    view.occluded = occluded;
                    if !occluded {
                        view.window.request_redraw();
                    }
                }
                self.geometry(id, false);
            }
            WindowEvent::CursorMoved { position, .. } => self.motion(events, id, position)?,
            WindowEvent::CursorEntered { .. } => {
                self.scene.pointer = Some(id);
                self.popups(events)?;
            }
            WindowEvent::CursorLeft { .. } if self.scene.pointer == Some(id) => {
                self.scene.pointer = None;
                self.send(Host::Leave {})?;
                self.popups(events)?;
            }
            WindowEvent::MouseInput {
                state, button: b, ..
            } => self.click(id, root, button(b), state.is_pressed())?,
            WindowEvent::MouseWheel { delta, phase, .. } => {
                self.send(scroll(
                    delta,
                    phase,
                    self.views[&id].window.scale_factor(),
                    cfg!(target_os = "macos"),
                ))?;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if self.scene.active == Some(root) && !self.scene.losing_focus && !event.repeat => {
                let now = Instant::now();
                if event.state.is_pressed() {
                    self.scene.last_input = Some(now)
                }
                let composing = self.scene.windows[&root].field.composing;
                let input = self.keys.event(&event, composing);
                if input.paste {
                    self.offer(Some(now), false)?;
                }
                if let Some(action) = input.action {
                    self.shortcut(events, root, action)?;
                }
                self.packets(input.packets)?;
                self.locks()?;
            }
            WindowEvent::ModifiersChanged(mods) if self.scene.active == Some(root) => {
                let packets = self.keys.modifiers(mods.state());
                self.packets(packets)?;
                self.locks()?;
            }
            WindowEvent::Ime(event) if self.scene.active == Some(root) => self.ime(root, event)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_pixel_edge_stays_six_on_a_scaled_window() {
        let size = PhysicalSize::new(1200, 900);
        assert_eq!(
            edge(size, PhysicalPosition::new(5., 6.)),
            Some(ResizeDirection::West)
        );
        assert_eq!(edge(size, PhysicalPosition::new(6., 6.)), None);
        assert_eq!(
            edge(size, PhysicalPosition::new(1194., 894.)),
            Some(ResizeDirection::SouthEast)
        );
    }

    #[test]
    fn pixel_scrolling_tracks_scale_and_mac_momentum_has_no_end() {
        let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(4., -6.));
        assert_eq!(
            scroll(delta, TouchPhase::Ended, 2., true),
            Host::Scroll {
                x: -2.,
                y: 3.,
                steps_x: 0,
                steps_y: 0,
                end: false
            }
        );
        assert_eq!(
            scroll(
                MouseScrollDelta::LineDelta(0., -0.5),
                TouchPhase::Moved,
                1.,
                false
            ),
            Host::Scroll {
                x: 0.,
                y: 5.,
                steps_x: 0,
                steps_y: 60,
                end: false
            }
        );
    }

    #[test]
    fn a_retina_cursor_keeps_its_hotspot_inside_the_image() {
        assert!(custom(Size { w: 5, h: 5 }, (4, 4), 2, &[128; 100]).is_some());
    }
}

#[cfg(any(windows, test))]
pub(super) fn primary_button(swapped: bool) -> MouseButton {
    if swapped {
        MouseButton::Right
    } else {
        MouseButton::Left
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
pub(super) struct Clicks(Vec<Host>);

#[cfg(any(target_os = "macos", test))]
impl Clicks {
    fn send(&mut self, packet: Host, composing: bool) -> Option<Host> {
        if composing || !self.0.is_empty() {
            self.0.push(packet);
            None
        } else {
            Some(packet)
        }
    }

    pub(super) fn take(&mut self) -> Vec<Host> {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
#[test]
fn a_swapped_primary_press_is_the_physical_right_button() {
    assert_eq!(primary_button(false), MouseButton::Left);
    assert_eq!(primary_button(true), MouseButton::Right);
}

#[cfg(test)]
#[test]
fn clicking_another_field_waits_for_the_composed_syllable() {
    let mut field = super::text::Field::default();
    field.input(Ime::Preedit("한".into(), None));
    let mut clicks = Clicks::default();
    let mut sent = vec![];
    for down in [true, false] {
        sent.extend(clicks.send(Host::Button { button: 272, down }, field.composing && down));
    }
    sent.extend(field.input(Ime::Commit("한".into())));
    sent.extend(clicks.take());
    assert!(
        matches!(&sent[..],[Host::Preedit{..},Host::Commit{text},Host::Button{down:true,..},Host::Button{down:false,..}] if text=="한")
    );
}
