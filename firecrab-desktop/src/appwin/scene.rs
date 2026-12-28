use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use fc_wire::{Host, MAX_POSITION, Rect, Size, What};

const RESIZE: Duration = Duration::from_millis(100);

pub(super) fn title(title: &str, fallback: &str, sandbox: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars().filter(|c| {
            !c.is_control() && !matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}')
        }).take(200).collect()
    };
    let mut text = clean(title);
    if text.trim().is_empty() {
        text = clean(fallback);
    }
    format!("{} — {}", text.trim(), clean(sandbox))
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Bounds {
    pub min: Size,
    pub max: Size,
}

impl Bounds {
    pub fn within(self, screen: Size, scale: u32, limit: u32) -> Self {
        let side = (limit.saturating_mul(120) / scale.max(1)).clamp(1, u16::MAX as u32) as u16;
        let range = |min: u16, max: u16, edge: u16| {
            let high = side.min(edge.max(1));
            let low = min.clamp(1, high);
            (low, if max == 0 { high } else { max.clamp(low, high) })
        };
        let (left, right) = range(self.min.w, self.max.w, screen.w);
        let (top, bottom) = range(self.min.h, self.max.h, screen.h);
        Self {
            min: Size { w: left, h: top },
            max: Size {
                w: right,
                h: bottom,
            },
        }
    }

    pub fn fit(self, size: Size) -> Size {
        Size {
            w: size.w.clamp(self.min.w, self.max.w),
            h: size.h.clamp(self.min.h, self.max.h),
        }
    }
}

pub(super) fn room(x: i32, y: i32, size: Size) -> Rect {
    Rect {
        x: x.clamp(-MAX_POSITION, MAX_POSITION),
        y: y.clamp(-MAX_POSITION, MAX_POSITION),
        w: size.w,
        h: size.h,
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct State {
    pub size: Option<Size>,
    pub active: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub asleep: bool,
    pub scale: u32,
    pub room: Rect,
}

#[derive(Default)]
pub(super) struct Initial {
    pub maximized: bool,
    pub minimized: bool,
    pub attention: bool,
}

impl Initial {
    // A client can ask for these between WINDOW and its first SHOW.
    pub fn request(&mut self, what: What) {
        match what {
            What::Maximize => self.maximized = true,
            What::Restore => self.maximized = false,
            What::Minimize => self.minimized = true,
            What::Attention => self.attention = true,
            _ => {}
        }
    }
}

#[derive(Default)]
pub(super) struct Top {
    pub field: super::text::Field,
    pub initial: Initial,
    pub title: String,
    pub guest_title: String,
    pub parent: Option<u32>,
    pub natural: Size,
    pub bounds: Bounds,
    pub frame: bool,
    pub state: State,
    pub requested: Option<Size>,
    extent: Option<Size>,
    sent: Option<State>,
    waiting: Option<Instant>,
}

impl Top {
    pub fn resized(&mut self, size: Size) {
        // winit also tells us about our own requests, sometimes more than once.
        if self.requested != Some(size) || self.state.maximized || self.state.fullscreen {
            self.requested = None;
            self.state.size = Some(size);
        }
    }

    pub fn picture(&mut self, size: Size) {
        if self
            .sent
            .is_some_and(|last| last.size.is_none_or(|s| s == size))
        {
            self.waiting = None;
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        if self.sent == Some(self.state) {
            None
        } else {
            self.waiting
        }
    }

    pub fn update(&mut self, id: u32, now: Instant) -> Option<Host> {
        let mut next = self.state;
        if let Some(sent) = self.sent {
            if self.waiting.is_some_and(|time| now < time) {
                // A grab or a covered window must be reported even during a resize.
                next.size = sent.size;
                next.room = sent.room;
                next.scale = sent.scale;
                next.maximized = sent.maximized;
                next.fullscreen = sent.fullscreen;
            }
            if sent == next {
                return None;
            }
        }
        if self
            .sent
            .is_none_or(|sent| (sent.size, sent.scale) != (next.size, next.scale))
        {
            self.waiting = Some(now + RESIZE);
        }
        self.sent = Some(next);
        let State {
            size,
            active,
            maximized,
            fullscreen,
            asleep,
            scale,
            room,
        } = next;
        Some(Host::State {
            id,
            size,
            active,
            maximized,
            fullscreen,
            asleep,
            scale,
            room,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Popup {
    pub id: u32,
    pub parent: u32,
    pub rect: Rect,
}

pub(super) struct Scene {
    pub windows: BTreeMap<u32, Top>,
    pub popups: Vec<Popup>,
    pub active: Option<u32>,
    pub losing_focus: bool,
    check_focus: bool,
    pub pointer: Option<u32>,
    started: Instant,
    pub last_input: Option<Instant>,
    close: BTreeMap<Option<u32>, Instant>,
    pub first: Option<u32>,
    pub last_size: Option<Size>,
    size_owner: Option<u32>,
}

impl Scene {
    pub fn rename(&mut self, app: &str, name: &str) {
        for top in self.windows.values_mut() {
            top.title = title(&top.guest_title, app, name);
        }
    }

    pub fn new(started: Instant) -> Self {
        Self {
            windows: BTreeMap::new(),
            popups: Vec::new(),
            active: None,
            losing_focus: false,
            check_focus: false,
            pointer: None,
            started,
            last_input: None,
            close: BTreeMap::new(),
            first: None,
            last_size: None,
            size_owner: None,
        }
    }

    pub fn remember_size(&mut self, id: u32, extent: Size) {
        let Some(top) = self.windows.get_mut(&id) else {
            return;
        };
        top.extent = Some(extent);
        let area = |s: Size| u32::from(s.w) * u32::from(s.h);
        let largest = self
            .windows
            .iter()
            .filter(|(_, top)| top.parent.is_none())
            .filter_map(|(&id, top)| Some((id, top.extent?)))
            .max_by_key(|(_, size)| area(*size));
        // A splash can outlive the main window. Keep the closed window's
        // size unless a larger one appears. Allow a living owner to shrink.
        if let Some((owner, size)) = largest
            && (self
                .size_owner
                .is_some_and(|old| self.windows.contains_key(&old))
                || self.last_size.is_none_or(|old| area(size) > area(old)))
        {
            self.last_size = Some(size);
            self.size_owner = Some(owner);
        }
    }

    pub fn question(&self, last: Option<(u32, Instant)>, now: Instant) -> Option<u32> {
        self.windows
            .iter()
            .rev()
            .find_map(|(&id, top)| top.parent.map(|_| id))
            .or_else(|| {
                last.filter(|(id, at)| {
                    self.windows.contains_key(id)
                        && now.duration_since(*at) <= Duration::from_secs(60)
                })
                .map(|(id, _)| id)
            })
    }

    pub fn recent(&self, now: Instant, seconds: u64) -> bool {
        self.last_input
            .is_some_and(|t| now.duration_since(t) <= Duration::from_secs(seconds))
    }

    pub fn may_focus(&self, now: Instant) -> bool {
        self.first.is_none() && now.duration_since(self.started) <= Duration::from_secs(20)
            || self.recent(now, 5)
    }

    pub fn force_close(&mut self, id: Option<u32>, now: Instant) -> bool {
        self.close
            .insert(id, now)
            .is_some_and(|t| now.duration_since(t) <= Duration::from_secs(3))
    }

    pub fn check_focus(&mut self) -> bool {
        if !self.losing_focus {
            return false;
        }
        std::mem::replace(&mut self.check_focus, true)
    }

    pub fn focus(&mut self, id: Option<u32>) {
        self.losing_focus = false;
        self.check_focus = false;
        self.active = id;
        for (&key, top) in &mut self.windows {
            top.state.active = Some(key) == id;
        }
    }

    pub fn popup(&mut self, popup: Popup) {
        if let Some(old) = self.popups.iter_mut().find(|old| old.id == popup.id) {
            old.rect.x = popup.rect.x;
            old.rect.y = popup.rect.y;
        } else {
            self.popups.push(popup);
        }
    }

    // Limits admits only a living parent and disallows changing it.
    pub fn origin(&self, mut id: u32) -> Option<(u32, i32, i32)> {
        let (mut x, mut y) = (0, 0);
        for p in self.popups.iter().rev() {
            if p.id == id {
                id = p.parent;
                x += p.rect.x;
                y += p.rect.y;
            }
        }
        self.windows.contains_key(&id).then_some((id, x, y))
    }

    pub fn field(&self, id: u32) -> Option<(bool, Option<Rect>)> {
        let (root, x, y) = self.origin(id)?;
        let field = &self.windows[&root].field;
        let rect = field.rect.map(|r| Rect {
            x: r.x - x,
            y: r.y - y,
            ..r
        });
        Some((field.secret, rect))
    }

    pub fn top(&self, id: u32) -> Option<u32> {
        self.origin(id).map(|(root, ..)| root)
    }

    pub fn placement(&self, id: u32) -> Option<(u32, Rect, (i32, i32))> {
        let popup = self.popups.iter().find(|p| p.id == id)?;
        let (root, x, y) = self.origin(id)?;
        let room = self.windows.get(&root)?.sent?.room;
        let left = x.max(room.x);
        let top = y.max(room.y);
        let right = (x + i32::from(popup.rect.w)).min(room.x + i32::from(room.w));
        let bottom = (y + i32::from(popup.rect.h)).min(room.y + i32::from(room.h));
        if left >= right || top >= bottom || !self.visible(id) {
            return None;
        }
        let rect = Rect {
            x: left,
            y: top,
            w: (right - left) as u16,
            h: (bottom - top) as u16,
        };
        Some((root, rect, (left - x, top - y)))
    }

    pub fn visible(&self, id: u32) -> bool {
        self.top(id).is_some_and(|root| {
            root == id || self.active == Some(root) || self.pointer == Some(root)
        })
    }

    pub fn hit(&self, root: u32, x: f32, y: f32) -> (u32, f32, f32) {
        for popup in self.popups.iter().rev() {
            let Some((id, left, top)) = self.origin(popup.id) else {
                continue;
            };
            let (u, v) = (x - left as f32, y - top as f32);
            if root == id
                && (0.0..f32::from(popup.rect.w)).contains(&u)
                && (0.0..f32::from(popup.rect.h)).contains(&v)
                && self.visible(popup.id)
            {
                return (popup.id, u, v);
            }
        }
        (root, x, y)
    }

    pub fn remove(&mut self, id: u32) {
        self.close.remove(&Some(id));
        self.windows.remove(&id);
        self.popups.retain(|p| p.id != id);
        if self.pointer == Some(id) {
            self.pointer = None;
        }
        if self.active == Some(id) {
            self.active = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_rebuilds_every_top_title_including_the_fallback() {
        let mut scene = Scene::new(Instant::now());
        scene.windows.entry(1).or_default().guest_title = "a — dev".into();
        scene.windows.entry(2).or_default();
        scene.rename("Files", "dev");
        scene.rename("Files", "work");
        assert_eq!(scene.windows[&1].title, "a — dev — work");
        assert_eq!(scene.windows[&2].title, "Files — work");
    }

    #[test]
    fn a_title_cannot_change_the_direction_of_the_sandbox_name() {
        assert_eq!(title(" \n\u{202e}A\u{2067}B\0", "", "work"), "AB — work");
        assert_eq!(title("\t", "Files", "work"), "Files — work");
        assert_eq!(
            title(&"가".repeat(205), "", "lab"),
            format!("{} — lab", "가".repeat(200))
        );
    }

    #[test]
    fn a_window_and_its_minimum_fit_the_screen_and_the_device() {
        let bounds = Bounds {
            min: Size { w: 60000, h: 500 },
            max: Size { w: 1, h: 0 },
        }
        .within(Size { w: 4000, h: 1000 }, 240, 4096);
        assert_eq!(bounds.fit(Size::default()), Size { w: 2048, h: 500 });
        assert_eq!(
            bounds.fit(Size { w: 2049, h: 2000 }),
            Size { w: 2048, h: 1000 }
        );
        assert_eq!(room(80000, -80000, Size::default()).x, 32768);
    }

    #[test]
    fn only_the_last_resize_follows_a_picture_or_a_timeout() {
        let now = Instant::now();
        let mut top = Top::default();
        let size = |w| Size { w, h: 450 };
        top.requested = Some(size(400));
        top.resized(size(400));
        assert!(matches!(
            top.update(1, now),
            Some(Host::State { size: None, .. })
        ));
        top.picture(size(400));
        top.resized(size(410));
        assert!(top.update(1, now).is_some());
        top.resized(size(420));
        top.resized(size(430));
        assert!(top.update(1, now).is_none());
        top.state.active = true;
        assert!(matches!(
            top.update(1, now),
            Some(Host::State {
                size: Some(Size { w: 410, .. }),
                active: true,
                ..
            })
        ));
        top.picture(size(409));
        assert!(top.update(1, now).is_none());
        top.picture(size(410));
        assert!(matches!(
            top.update(1, now),
            Some(Host::State {
                size: Some(Size { w: 430, .. }),
                ..
            })
        ));
        top.resized(size(440));
        assert_eq!(top.deadline(), Some(now + RESIZE));
        assert!(top.update(1, now + RESIZE).is_some());
        assert!(top.deadline().is_none());
    }

    #[test]
    fn the_first_show_honors_the_last_initial_maximize_wish() {
        let mut initial = Initial::default();
        initial.request(What::Maximize);
        assert!(initial.maximized);
        initial.request(What::Restore);
        initial.request(What::Attention);
        assert!(initial.attention && !initial.maximized);
    }

    #[test]
    fn a_popup_gets_a_turn_to_take_focus_without_deactivating_the_app() {
        let mut scene = Scene::new(Instant::now());
        scene.windows.insert(1, Top::default());
        scene.focus(Some(1));
        scene.losing_focus = true;
        assert!(!scene.check_focus());
        scene.focus(Some(1));
        assert!(!scene.check_focus());
        assert!(scene.windows[&1].state.active);
        scene.losing_focus = true;
        assert!(!scene.check_focus());
        assert!(scene.check_focus());
        scene.focus(None);
        assert!(!scene.windows[&1].state.active);
    }

    #[test]
    fn a_new_popup_inherits_the_secret_field_and_the_location_of_its_caret() {
        let mut scene = Scene::new(Instant::now());
        let field = &mut scene.windows.entry(1).or_default().field;
        field.secret = true;
        field.rect = Some(Rect {
            x: 50,
            y: 70,
            w: 2,
            h: 18,
        });
        scene.popup(Popup {
            id: 2,
            parent: 1,
            rect: Rect {
                x: -20,
                y: 15,
                w: 90,
                h: 50,
            },
        });
        assert_eq!(
            scene.field(2),
            Some((
                true,
                Some(Rect {
                    x: 70,
                    y: 55,
                    w: 2,
                    h: 18
                })
            ))
        );
    }

    #[test]
    fn nested_menus_follow_their_parent_and_disappear_on_blur() {
        let mut scene = Scene::new(Instant::now());
        scene.windows.insert(1, Top::default());
        scene.focus(Some(1));
        for (id, parent, x) in [(2, 1, 40), (3, 2, -20)] {
            scene.popup(Popup {
                id,
                parent,
                rect: Rect {
                    x,
                    y: 10,
                    w: 90,
                    h: 50,
                },
            });
        }
        assert_eq!(scene.hit(1, 50., 30.), (3, 30., 10.));
        scene.pointer = Some(2);
        scene.focus(None);
        assert!(!scene.visible(3));
        scene.pointer = Some(1);
        assert!(scene.visible(3));
        scene.pointer = None;
        assert!(!scene.visible(2));
        assert_eq!(scene.hit(1, 50., 30.), (1, 50., 30.));
    }

    #[test]
    fn a_popup_is_clipped_to_the_last_room_sent_even_during_a_resize() {
        let now = Instant::now();
        let mut scene = Scene::new(now);
        let top = scene.windows.entry(1).or_default();
        top.state.room = Rect {
            x: -10,
            y: -5,
            w: 100,
            h: 80,
        };
        top.update(1, now);
        top.state.room = Rect {
            x: -80,
            y: -45,
            w: 600,
            h: 800,
        };
        scene.focus(Some(1));
        scene.popup(Popup {
            id: 2,
            parent: 1,
            rect: Rect {
                x: -30,
                y: -20,
                w: 0,
                h: 0,
            },
        });
        assert!(scene.placement(2).is_none());
        scene.popups[0].rect.w = 200;
        scene.popups[0].rect.h = 100;
        scene.popup(Popup {
            id: 2,
            parent: 1,
            rect: Rect {
                x: -30,
                y: -20,
                w: 1,
                h: 1,
            },
        });
        assert_eq!(
            scene.placement(2),
            Some((
                1,
                Rect {
                    x: -10,
                    y: -5,
                    w: 100,
                    h: 80
                },
                (20, 15)
            ))
        );
        scene.popups[0].rect.x = 500;
        assert!(scene.placement(2).is_none());
    }

    #[test]
    fn closing_a_dialog_and_a_window_are_two_different_wishes() {
        let now = Instant::now();
        let mut scene = Scene::new(now);
        assert!(!scene.force_close(Some(1), now));
        assert!(!scene.force_close(Some(2), now));
        assert!(!scene.force_close(None, now));
        assert!(scene.force_close(Some(1), now));
        scene.remove(1);
        assert!(!scene.force_close(Some(1), now));
        assert!(scene.force_close(None, now));
    }

    #[test]
    fn only_a_recent_action_can_raise_another_window_or_enter_fullscreen() {
        let start = Instant::now();
        let mut scene = Scene::new(start);
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(scene.may_focus(at(20)));
        assert!(!scene.may_focus(at(21)));
        scene.first = Some(4);
        assert!(!scene.may_focus(at(1)));
        scene.last_input = Some(at(2));
        assert!(scene.recent(at(4), 2));
        assert!(!scene.recent(at(5), 2));
        assert!(scene.may_focus(at(7)));
        assert!(!scene.may_focus(at(8)));
        assert!(!scene.force_close(None, at(8)));
        assert!(!scene.force_close(None, at(12)));
        assert!(scene.force_close(None, at(15)));
    }
}

#[test]
fn remember_the_largest_parentless_window_even_if_the_splash_lingers() {
    let mut scene = Scene::new(Instant::now());
    scene.first = Some(1);
    let main = Size { w: 900, h: 700 };
    let splash = Size { w: 320, h: 220 };
    for (id, extent, parent) in [
        (1, splash, None),
        (2, main, None),
        (3, Size { w: 1000, h: 900 }, Some(2)),
        (1, splash, None),
    ] {
        scene.windows.entry(id).or_default().parent = parent;
        scene.remember_size(id, extent);
    }
    assert_eq!(scene.last_size, Some(main));
    let smaller = Size { w: 800, h: 510 };
    scene.remember_size(2, smaller);
    scene.remove(2);
    scene.remember_size(1, splash);
    assert_eq!(scene.last_size, Some(smaller));
}

#[test]
fn a_second_quit_keeps_an_open_save_prompt_in_front() {
    let now = Instant::now();
    let mut scene = Scene::new(now);
    scene.windows.entry(1).or_default();
    scene.windows.entry(2).or_default().parent = Some(1);
    assert_eq!(scene.question(None, now), Some(2));
    let prompt = Some((2, now));
    assert_eq!(
        scene.question(prompt, now + Duration::from_secs(70)),
        Some(2)
    );
    scene.remove(2);
    assert_eq!(scene.question(prompt, now), None);
    let embedded = Some((1, now));
    assert_eq!(
        scene.question(embedded, now + Duration::from_secs(60)),
        Some(1)
    );
    assert_eq!(
        scene.question(embedded, now + Duration::from_secs(61)),
        None
    );
}
