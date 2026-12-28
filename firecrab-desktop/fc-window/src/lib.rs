//! One Wayland display for an application and its child processes.
#![cfg(target_os = "linux")]
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use fc_wire::{Guest, Host, Size};
use rustix::time::{ClockId, clock_gettime};
use wayland_server::{DisplayHandle, Resource};

macro_rules! global {
    ($ty:ty) => {
        global!($ty, |_state, _resource| {});
    };
    ($ty:ty, |$state:ident, $resource:ident| $body:block) => {
        impl wayland_server::GlobalDispatch<$ty, ()> for crate::Server {
            fn bind(
                $state: &mut Self,
                _: &wayland_server::DisplayHandle,
                _: &wayland_server::Client,
                new: wayland_server::New<$ty>,
                _: &(),
                init: &mut wayland_server::DataInit<'_, Self>,
            ) {
                let $resource = init.init(new, ());
                $body
            }
        }
    };
}

macro_rules! requests {
    ($ty:ty, $data:ty, |$state:ident, $obj:ident, $req:ident, $value:ident, $init:ident | $body:block
        $(, |$s:ident, $o:ident, $v:ident| $destroy:block)?) => {
        impl wayland_server::Dispatch<$ty, $data> for crate::Server {
            fn request(
                $state: &mut Self,
                _: &wayland_server::Client,
                $obj: &$ty,
                $req: <$ty as wayland_server::Resource>::Request,
                $value: &$data,
                _: &wayland_server::DisplayHandle,
                $init: &mut wayland_server::DataInit<'_,Self>
            ) {
                $body
            }
            $(fn destroyed($s: &mut Self, _: wayland_server::backend::ClientId, $o: &$ty, $v: &$data) $destroy)?
        }
    };
}

mod decoration;
mod frame;
mod keys;
mod output;
mod picture;
mod popup;
mod presentation;
mod seat;
mod selection;
mod shell;
mod shm;
mod surface;
mod text;
mod viewport;

use frame::Frame;
use output::Output;
use surface::Surface;

pub struct Server {
    handle: DisplayHandle,
    selection: selection::Selection,
    surfaces: HashMap<u32, Surface>,
    regions: HashMap<u32, surface::Region>,
    positioners: HashMap<u32, popup::Positioner>,
    popups: Vec<u32>,
    tokens: VecDeque<String>,
    frames: HashMap<u32, Frame>,
    output: Output,
    seat: seat::Seat,
    texts: HashMap<u32, text::Input>,
    last_field: Option<Guest>,
    packets: VecDeque<Guest>,
    next: u32,
    pixels: usize,
}

impl Server {
    pub fn new(handle: &DisplayHandle) -> Self {
        shm::register(handle);
        surface::register(handle);
        output::register(handle);
        viewport::register(handle);
        presentation::register(handle);
        shell::register(handle);
        decoration::register(handle);
        seat::register(handle);
        text::register(handle);
        selection::register(handle);
        Self {
            handle: handle.clone(),
            selection: selection::Selection::default(),
            surfaces: HashMap::new(),
            regions: HashMap::new(),
            positioners: HashMap::new(),
            popups: vec![],
            tokens: VecDeque::new(),
            frames: HashMap::new(),
            output: Output::default(),
            seat: seat::Seat::default(),
            texts: HashMap::new(),
            last_field: None,
            packets: VecDeque::new(),
            next: 0,
            pixels: 0,
        }
    }

    fn serial(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        self.next
    }

    fn time(&self) -> u32 {
        let now = clock_gettime(ClockId::Monotonic);
        (now.tv_sec as u32)
            .wrapping_mul(1000)
            .wrapping_add((now.tv_nsec / 1_000_000) as u32)
    }

    pub fn drain(&mut self) -> impl Iterator<Item = Guest> + '_ {
        self.packets.drain(..)
    }

    pub fn input(&mut self, packet: Host) {
        match packet {
            Host::Screen { size, scale } => self.screen(size, scale),
            Host::State {
                id,
                size,
                active,
                maximized,
                fullscreen,
                asleep,
                scale,
                room,
            } => {
                let Some(s) = self.surfaces.get_mut(&id) else {
                    return;
                };
                let old = s.state;
                s.state = shell::State {
                    size,
                    active,
                    maximized,
                    fullscreen,
                    asleep,
                    scale: scale.min(1920),
                    room,
                };
                if old.scale != s.state.scale {
                    self.scale_tree(id);
                    self.dirty(id);
                }
                if active {
                    if self.grab().is_some_and(|n| self.toplevel(n).0 != id) {
                        self.dismiss_grabs();
                    }
                    self.focus(Some(self.grab().unwrap_or(id)));
                } else if self.seat.focus.is_some_and(|n| self.toplevel(n).0 == id) {
                    self.dismiss_grabs();
                    self.focus(None);
                }
                if old.room != room || old.size != size {
                    self.reactive(id);
                }
                if (old.active, old.maximized, old.fullscreen, old.size)
                    != (active, maximized, fullscreen, size)
                {
                    self.configure(id);
                }
            }
            Host::Shut { id } => {
                if let Some(top) = self.surfaces.get(&id).and_then(|s| s.top.as_ref()) {
                    top.close();
                }
            }
            Host::Refresh {} => self.refresh(),
            Host::Seen { id, seq } => self.seen(id, seq),
            Host::Offer { serial, types } => self.host_offer(serial, types),
            Host::Want { serial, format } => self.copy(serial, format),
            Host::Data {
                serial,
                last,
                bytes,
            } => self.paste(serial, bytes, last),
            other => self.seat_input(other),
        }
    }

    pub fn tick(&mut self) -> Option<Duration> {
        self.transfer();
        self.draw(Instant::now())
    }
}

fn number(resource: &impl Resource) -> u32 {
    resource.data::<u32>().copied().unwrap_or_default()
}

fn size(w: i32, h: i32) -> Size {
    Size {
        w: w.clamp(0, 65535) as u16,
        h: h.clamp(0, 65535) as u16,
    }
}
