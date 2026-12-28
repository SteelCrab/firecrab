use std::sync::Arc;
use std::time::{Duration, Instant};

use fc_wire::{Failure, Host, Rect, Report, Size};
use podbag_ui::winit::dpi::{
    LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, Position,
};
use podbag_ui::winit::event_loop::ActiveEventLoop;
use podbag_ui::winit::monitor::MonitorHandle;
use podbag_ui::winit::window::{UserAttentionType, Window, WindowAttributes};

use super::draw::{Gpu, Layer, Surface};
use super::picture::Frame;
use super::scene::{self, Bounds};
use super::{App, Result, View, Wake, link, platform, preview};

pub(super) fn logical(size: Size) -> LogicalSize<u32> {
    LogicalSize::new(size.w.into(), size.h.into())
}

fn size(px: PhysicalSize<u32>, scale: f64) -> Size {
    let wh = px.to_logical::<f64>(scale);
    Size {
        w: (wh.width.round() as u16).max(1),
        h: (wh.height.round() as u16).max(1),
    }
}

fn scale120(scale: f64) -> u32 {
    (scale * 120.).round().max(1.) as u32
}

fn screen(monitor: &MonitorHandle) -> Host {
    Host::Screen {
        size: size(monitor.size(), monitor.scale_factor()),
        scale: scale120(monitor.scale_factor()),
    }
}

fn room(window: &Window, inside: bool) -> Rect {
    let scale = window.scale_factor();
    let inner = size(window.inner_size(), scale);
    if inside {
        return scene::room(0, 0, inner);
    }
    if let Some(room) = platform::room(window) {
        return room;
    }
    let (Some(m), Ok(at)) = (window.current_monitor(), window.inner_position()) else {
        return scene::room(0, 0, inner);
    };
    let origin = m.position();
    let delta = |a: i32, b: i32| ((f64::from(a) - f64::from(b)) / scale).round() as i32;
    scene::room(
        delta(origin.x, at.x),
        delta(origin.y, at.y),
        size(m.size(), scale),
    )
}

fn offset(window: &Window, x: i32, y: i32) -> Option<Position> {
    let at = window.inner_position().ok()?;
    Some(child_position(
        at,
        window.scale_factor(),
        x,
        y,
        cfg!(target_os = "macos"),
    ))
}

fn child_position(at: PhysicalPosition<i32>, scale: f64, x: i32, y: i32, mac: bool) -> Position {
    if mac {
        let origin = at.to_logical::<f64>(scale);
        return LogicalPosition::new(origin.x + f64::from(x), origin.y + f64::from(y)).into();
    }
    let delta = LogicalPosition::new(x, y).to_physical::<i32>(scale);
    PhysicalPosition::new(at.x.saturating_add(delta.x), at.y.saturating_add(delta.y)).into()
}

fn at_position(window: &Window, wanted: Position) -> bool {
    let Ok(actual) = window.outer_position() else {
        return false;
    };
    match wanted {
        Position::Physical(at) => actual == at,
        Position::Logical(at) => {
            let here = actual.to_logical::<f64>(window.scale_factor());
            (here.x - at.x).abs() <= 0.5 && (here.y - at.y).abs() <= 0.5
        }
    }
}

fn maximize(requested: bool, hidden: bool) -> (bool, bool) {
    (requested && !hidden, requested && hidden)
}

#[derive(Default)]
pub(super) struct Pace {
    last: Option<Instant>,
    pub(super) deadline: Option<Instant>,
}

impl Pace {
    fn ready(&mut self, now: Instant, rate: Option<u32>) -> bool {
        let millihertz = rate.filter(|&n| n != 0).unwrap_or(60_000);
        let interval = Duration::from_nanos(1_000_000_000_000u64.div_ceil(u64::from(millihertz)));
        self.deadline = self.last.map(|last| last + interval).filter(|&at| at > now);
        self.deadline.is_none()
    }
}

fn device_loss(retry: bool) -> Wake {
    if retry {
        Wake::Failed(Failure::Graphics)
    } else {
        Wake::Reset
    }
}

impl App {
    pub(super) fn monitor(&mut self, events: &ActiveEventLoop, window: Option<&Window>) -> Result {
        let monitor = window
            .and_then(Window::current_monitor)
            .or_else(|| events.primary_monitor())
            .or_else(|| events.available_monitors().next());
        let next = monitor.as_ref().map(screen).ok_or(Failure::NoScreen)?;
        if self.screen.as_ref() != Some(&next) {
            self.send(next.clone())?;
            self.screen = Some(next);
        }
        Ok(())
    }

    fn bounds(&self, id: u32, window: Option<&Window>) -> Bounds {
        let output = window
            .and_then(Window::current_monitor)
            .as_ref()
            .map(screen);
        let (mut extent, scale) = match output.as_ref().or(self.screen.as_ref()) {
            Some(Host::Screen { size, scale }) => (*size, *scale),
            _ => (Size { w: 1, h: 1 }, 120),
        };
        if preview() {
            extent.w = extent.w.min(650);
            extent.h = extent.h.min(440);
        }
        let limit = self
            .gpu
            .as_ref()
            .map_or(u32::from(fc_wire::MAX_SIDE), |g| g.limit);
        self.scene
            .windows
            .get(&id)
            .map(|top| top.bounds)
            .unwrap_or_default()
            .within(extent, scale, limit)
    }

    fn surface(&mut self, window: &Arc<Window>, popup: bool) -> Result<Surface> {
        let surface = self
            .instance
            .create_surface(window.clone())
            .map_err(|_| Failure::NoScreen)?;
        if self.gpu.is_none() {
            let proxy = self.proxy.clone();
            let retry = self.retried;
            self.gpu = Some(Gpu::open(&self.instance, Some(&surface), move || {
                let _ = proxy.send_event(device_loss(retry));
            })?);
        }
        let gpu = self.gpu.as_ref().ok_or(Failure::NoScreen)?;
        Surface::new(surface, gpu, popup)
    }

    pub(super) fn recover(&mut self) -> Result {
        // A lost device can report several errors before its last callback runs.
        if self.retried {
            return Ok(());
        }
        self.retried = true;
        let mut windows = vec![];
        for (&id, view) in &mut self.views {
            view.surface = None;
            windows.push((id, view.window.clone()));
        }
        self.gpu = None;
        for (id, window) in windows {
            let popup = !self.scene.windows.contains_key(&id);
            let surface = self
                .surface(&window, popup)
                .map_err(|_| Failure::Graphics)?;
            if let Some(view) = self.views.get_mut(&id) {
                view.surface = Some(surface);
            }
        }
        self.send(Host::Refresh {})
    }

    fn create(
        &mut self,
        events: &ActiveEventLoop,
        id: u32,
        attrs: WindowAttributes,
        parent: Option<u32>,
    ) -> Result {
        let owner = parent
            .and_then(|p| self.views.get(&p))
            .map(|v| v.window.clone());
        let attrs = platform::attributes(attrs, &self.args.key, owner.as_deref());
        let window = Arc::new(events.create_window(attrs).map_err(|_| Failure::NoScreen)?);
        let surface = self.surface(&window, parent.is_some())?;
        platform::created(&window, owner.as_deref());
        #[cfg(all(debug_assertions, target_os = "macos"))]
        if preview() {
            platform::preview(&window);
        }
        let view = View {
            window,
            surface: Some(surface),
            pace: Default::default(),
            edge: None,
            occluded: false,
            #[cfg(target_os = "macos")]
            drag: Default::default(),
        };
        view.cursor(&self.cursor);
        view.sync_ime(&self.scene, id, true);
        self.views.insert(id, view);
        Ok(())
    }

    fn open(&mut self, events: &ActiveEventLoop, id: u32) -> Result {
        if preview() && !self.views.is_empty() {
            return Err(Failure::Limit);
        }
        let bounds = self.bounds(id, None);
        let active =
            !preview() && (self.scene.may_focus(Instant::now()) || self.scene.active == Some(id));
        let first = self.scene.first.is_none();
        if first {
            self.scene.first = Some(id)
        }
        let top = self.scene.windows.get_mut(&id).ok_or(Failure::Broken)?;
        if first {
            top.state.size = self.args.size.map(|s| bounds.fit(s))
        }
        let initial = std::mem::take(&mut top.initial);
        let active = active && !initial.minimized;
        let requested = bounds.fit(top.state.size.unwrap_or(top.natural));
        let hidden = cfg!(target_os = "linux") && !self.inside && !active;
        let (initial_max, after_map) = maximize(initial.maximized, hidden);
        top.requested = Some(requested);
        let mut attrs = Window::default_attributes()
            .with_title(&top.title)
            .with_window_icon(self.icon.clone())
            .with_inner_size(logical(requested))
            .with_min_inner_size(logical(bounds.min))
            .with_max_inner_size(logical(bounds.max))
            .with_active(active)
            .with_maximized(initial_max)
            .with_decorations(top.frame);
        if preview() {
            let monitor = events.primary_monitor().ok_or(Failure::NoScreen)?;
            let origin = monitor.position().to_logical::<f64>(monitor.scale_factor());
            let extent = monitor.size().to_logical::<f64>(monitor.scale_factor());
            attrs = attrs
                .with_visible(false)
                .with_position(LogicalPosition::new(
                    origin.x + extent.width - f64::from(requested.w) - 40.,
                    origin.y + extent.height - f64::from(requested.h) - 72.,
                ));
        } else if let Some(parent) = top.parent.and_then(|p| self.views.get(&p)) {
            let window = &parent.window;
            let parent = size(window.inner_size(), window.scale_factor());
            let middle = |outer: u16, inner: u16| (i32::from(outer) - i32::from(inner)) / 2;
            if let Some(at) = offset(
                window,
                middle(parent.w, requested.w),
                middle(parent.h, requested.h),
            ) {
                attrs = attrs.with_position(at);
            }
        }
        #[cfg(target_os = "linux")]
        if hidden {
            attrs = attrs.with_visible(false);
        }
        self.create(events, id, attrs, None)?;
        let window = self.views[&id].window.clone();
        #[cfg(target_os = "linux")]
        if hidden {
            platform::inactive(&window);
            window.set_visible(true);
        }
        if after_map {
            window.set_maximized(true);
        }
        self.monitor(events, Some(&window))?;
        self.fit(id)?;
        if initial.minimized {
            window.set_minimized(true);
        }
        if active && !window.has_focus() {
            window.focus_window();
        }
        if window.has_focus() {
            self.focus(events, Some(id))?;
        } else if (!active || initial.attention) && !preview() {
            window.request_user_attention(Some(UserAttentionType::Informational));
        }
        Ok(())
    }

    pub(super) fn reframe(&mut self, events: &ActiveEventLoop, id: u32) -> Result {
        for p in self
            .scene
            .popups
            .iter()
            .rev()
            .filter(|p| self.scene.top(p.id) == Some(id))
        {
            self.views.remove(&p.id);
        }
        self.views.remove(&id);
        self.open(events, id)?;
        self.popups(events)?;
        self.views[&id].window.request_redraw();
        Ok(())
    }

    pub(super) fn fit(&mut self, id: u32) -> Result {
        let Some(view) = self.views.get(&id) else {
            return Ok(());
        };
        let window = &view.window;
        let bounds = self.bounds(id, Some(window));
        let Some(top) = self.scene.windows.get_mut(&id) else {
            return Ok(());
        };
        window.set_min_inner_size(Some(logical(bounds.min)));
        window.set_max_inner_size(Some(logical(bounds.max)));
        let wanted = bounds.fit(top.state.size.unwrap_or(top.natural));
        if top.state.size.is_some() || wanted != top.natural {
            top.state.size = Some(wanted)
        }
        let current = size(window.inner_size(), window.scale_factor());
        if wanted != current && !window.is_maximized() && window.fullscreen().is_none() {
            top.requested = Some(wanted);
            let _ = window.request_inner_size(logical(wanted));
        }
        self.geometry(id, false);
        Ok(())
    }

    pub(super) fn geometry(&mut self, id: u32, resized: bool) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let Some(top) = self.scene.windows.get_mut(&id) else {
            return;
        };
        let window = &view.window;
        let scale = window.scale_factor();
        let inner = window.inner_size();
        let zero = inner.width == 0 || inner.height == 0;
        top.state.asleep = view.occluded || zero || window.is_minimized() == Some(true);
        top.state.scale = scale120(scale);
        top.state.maximized = window.is_maximized();
        top.state.fullscreen = window.fullscreen().is_some();
        top.state.room = room(window, self.inside);
        if !zero && window.is_minimized() != Some(true) {
            let extent = size(inner, scale);
            if resized || top.state.maximized || top.state.fullscreen {
                top.resized(extent)
            }
            self.scene.remember_size(id, extent);
        }
    }

    pub(super) fn states(&mut self, events: &ActiveEventLoop, now: Instant) -> Result {
        let mut sent = false;
        // Let the guest move keyboard focus directly between siblings.
        if let Some(id) = self.scene.active
            && let Some(top) = self.scene.windows.get_mut(&id)
            && let Some(packet) = top.update(id, now)
        {
            sent = true;
            self.link.writer.send(packet)?;
        }
        for (&id, top) in &mut self.scene.windows {
            if top.state.scale > 0
                && let Some(packet) = top.update(id, now)
            {
                sent = true;
                self.link.writer.send(packet)?;
            }
        }
        if sent && !self.scene.popups.is_empty() {
            self.popups(events)?;
        }
        Ok(())
    }

    pub(super) fn popups(&mut self, events: &ActiveEventLoop) -> Result {
        if self.inside {
            for (&id, view) in &self.views {
                if self.scene.windows.contains_key(&id) {
                    view.window.request_redraw();
                }
            }
            return Ok(());
        }
        for p in self.scene.popups.iter().rev() {
            if self.scene.placement(p.id).is_none() {
                self.views.remove(&p.id);
            }
        }
        for popup in self.scene.popups.clone() {
            let id = popup.id;
            let Some((root, Rect { x, y, w, h }, _)) = self.scene.placement(id) else {
                continue;
            };
            let Some(owner) = self.views.get(&root) else {
                continue;
            };
            let Some(at) = offset(&owner.window, x, y) else {
                continue;
            };
            let wanted = self.bounds(id, Some(&owner.window)).fit(Size { w, h });
            if let Some(view) = self.views.get(&id) {
                let window = &view.window;
                if !at_position(window, at) {
                    window.set_outer_position(at);
                    view.sync_ime(&self.scene, id, false);
                }
                if size(window.inner_size(), window.scale_factor()) != wanted {
                    let _ = window.request_inner_size(logical(wanted));
                }
            } else if self.views.contains_key(&popup.parent) {
                let attrs = Window::default_attributes()
                    .with_title(&self.scene.windows[&root].title)
                    .with_active(false)
                    .with_visible(true)
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_resizable(false)
                    .with_position(at)
                    .with_inner_size(logical(wanted));
                self.create(events, id, attrs, Some(popup.parent))?;
                self.views[&id].window.request_redraw();
            }
        }
        Ok(())
    }

    pub(super) fn picture(&mut self, events: &ActiveEventLoop, frame: Frame) -> Result {
        let id = frame.id;
        let root = self.scene.top(id).ok_or(Failure::Broken)?;
        let new = !self.views.contains_key(&id);
        if let Some(top) = self.scene.windows.get_mut(&id) {
            top.picture(frame.size);
            let changed = top.natural != frame.size;
            top.natural = frame.size;
            if new {
                self.open(events, id)?
            } else if changed && top.state.size.is_none() {
                self.fit(id)?
            }
        } else if let Some(popup) = self.scene.popups.iter_mut().find(|p| p.id == id)
            && (popup.rect.w, popup.rect.h) != (frame.size.w, frame.size.h)
        {
            popup.rect.w = frame.size.w;
            popup.rect.h = frame.size.h;
            self.popups(events)?;
        }
        self.gpu.as_mut().ok_or(Failure::Broken)?.update(&frame);
        self.send(Host::Seen { id, seq: frame.seq })?;
        let target = if self.inside { root } else { id };
        if let Some(view) = self.views.get(&target)
            && !view.occluded
        {
            if preview() || (new && id == root) {
                self.paint(target)?;
            } else {
                view.window.request_redraw();
            }
        }
        self.states(events, Instant::now())
    }

    pub(super) fn paint(&mut self, id: u32) -> Result {
        let others = self
            .views
            .iter()
            .filter(|(n, _)| **n != id)
            .filter_map(|(_, v)| v.surface.as_ref().map(Surface::pixels))
            .sum();
        let Some(view) = self.views.get_mut(&id) else {
            return Ok(());
        };
        if view.occluded || view.window.is_minimized() == Some(true) {
            return Ok(());
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return Ok(());
        };
        let now = Instant::now();
        let rate = view
            .window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        if !view.pace.ready(now, rate) {
            return Ok(());
        }
        let mut layers = vec![Layer {
            crop: (0, 0),
            id,
            x: 0,
            y: 0,
            parent: None,
        }];
        for popup in &self.scene.popups {
            if popup.id == id {
                let Some((_, _, crop)) = self.scene.placement(id) else {
                    return Ok(());
                };
                layers[0] = Layer {
                    crop,
                    id,
                    x: popup.rect.x,
                    y: popup.rect.y,
                    parent: Some(popup.parent),
                };
            } else if self.inside
                && self.scene.visible(popup.id)
                && let Some((root, x, y)) = self.scene.origin(popup.id)
                && root == id
            {
                layers.push(Layer {
                    crop: (0, 0),
                    id: popup.id,
                    x,
                    y,
                    parent: Some(root),
                });
            }
        }
        let surface = view.surface.as_mut().ok_or(Failure::Graphics)?;
        match surface.present(gpu, &view.window, &layers, others) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(Failure::Graphics) if !self.retried => return self.recover(),
            Err(why) => return Err(why),
        }
        view.pace.last = Some(now);
        if !self.shown && self.scene.windows.contains_key(&id) {
            self.shown = true;
            link::report(Report::Shown);
        }
        Ok(())
    }

    pub(super) fn remove(&mut self, events: &ActiveEventLoop, id: u32) -> Result {
        if self.scene.active == Some(id) {
            self.focus(events, None)?
        }
        if self.scene.pointer == Some(id) {
            self.send(Host::Leave {})?
        }
        #[cfg(target_os = "macos")]
        if let Some(view) = self.views.get(&id)
            && !self.scene.windows.contains_key(&id)
        {
            platform::return_focus(&view.window);
        }
        self.views.remove(&id);
        self.scene.remove(id);
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.remove(id)
        }
        self.popups(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_child_keeps_its_position_across_mac_screens_with_different_scales() {
        let origin = PhysicalPosition::new(4200, 120);
        let at = child_position(origin, 2., 12, -7, true);
        assert_eq!(at.to_logical::<f64>(1.), LogicalPosition::new(2112., 53.));
        assert_eq!(at.to_logical::<f64>(2.), LogicalPosition::new(2112., 53.));
    }

    #[test]
    fn a_hidden_x11_window_maximizes_after_it_is_mapped() {
        assert_eq!(maximize(true, true), (false, true));
        assert_eq!(maximize(true, false), (true, false));
        assert_eq!(maximize(false, true), (false, false));
    }

    #[test]
    fn a_burst_waits_one_refresh_and_a_quiet_window_presents_immediately() {
        let now = Instant::now();
        let mut pace = Pace::default();
        assert!(pace.ready(now, Some(60_000)));
        pace.last = Some(now);
        for n in 1..=16 {
            assert!(!pace.ready(now + Duration::from_millis(n), Some(60_000)));
        }
        assert!(pace.ready(now + Duration::from_millis(17), Some(60_000)));
        pace.last = Some(now);
        assert!(pace.ready(now + Duration::from_millis(9), Some(120_000)));
        assert!(pace.ready(now + Duration::from_secs(1), None));
    }
}

#[cfg(test)]
#[test]
fn a_device_loss_asks_for_one_retry_instead_of_reporting_a_missing_desktop() {
    let wake = device_loss(false);
    assert!(matches!(wake, Wake::Reset));
    assert!(matches!(device_loss(true), Wake::Failed(Failure::Graphics)));
}
