use std::collections::HashMap;
use std::os::fd::{AsFd, OwnedFd};

use fc_wire::{Format, Guest, MAX_PASTE};
use rustix::event::{PollFd, PollFlags};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::{Errno, read, write};
use rustix::pipe::{PipeFlags, pipe_with};
use wayland_protocols::wp::primary_selection::zv1::server::{
    zwp_primary_selection_device_manager_v1::{
        self, ZwpPrimarySelectionDeviceManagerV1 as PrimaryManager,
    },
    zwp_primary_selection_device_v1::{self, ZwpPrimarySelectionDeviceV1 as PrimaryDevice},
    zwp_primary_selection_offer_v1::{self, ZwpPrimarySelectionOfferV1 as PrimaryOffer},
    zwp_primary_selection_source_v1::{self, ZwpPrimarySelectionSourceV1 as PrimarySource},
};
use wayland_server::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::{Server, number};

const TEXT: &[&str] = &[
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "TEXT",
    "STRING",
];
fn format(mime: &str) -> Option<Format> {
    if TEXT.iter().any(|n| mime.eq_ignore_ascii_case(n)) {
        Some(Format::Text)
    } else if mime == "image/png" {
        Some(Format::Png)
    } else {
        None
    }
}

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WlDataDeviceManager, _>(3, ());
    h.create_global::<Server, PrimaryManager, _>(1, ());
}

#[derive(Default)]
struct Source {
    mimes: Vec<String>,
    actions: Option<DndAction>,
}

impl Source {
    fn add(&mut self, mime: String) {
        if self.mimes.len() < 128 && mime.len() <= 256 && !self.mimes.contains(&mime) {
            self.mimes.push(mime);
        }
    }

    fn mime(&self, kind: Format) -> Option<&String> {
        self.mimes.iter().find(|m| format(m) == Some(kind))
    }
}

struct Copy {
    fd: OwnedFd,
    serial: u32,
    total: usize,
}

struct Paste {
    fd: OwnedFd,
    serial: u32,
    data: Vec<u8>,
    sent: usize,
    last: bool,
}

impl Paste {
    fn flush(&mut self) -> bool {
        while self.sent < self.data.len() {
            match write(&self.fd, &self.data[self.sent..]) {
                Ok(0) => return false,
                Ok(n) => self.sent += n,
                Err(Errno::AGAIN | Errno::INTR) => return true,
                Err(_) => return false,
            }
        }
        !self.last
    }
}

enum Offer {
    Clipboard(u32),
    Drag(u32),
}

struct Drag {
    root: u32,
    source: Option<WlDataSource>,
    device: WlDataDevice,
    offer: Option<WlDataOffer>,
    target: Option<u32>,
    accepted: bool,
    action: DndAction,
    dropped: bool,
}

#[derive(Default)]
pub(crate) struct Selection {
    devices: Vec<WlDataDevice>,
    primary_devices: Vec<PrimaryDevice>,
    sources: HashMap<u32, Source>,
    primary: Option<PrimarySource>,
    local: Option<WlDataSource>,
    remote: Vec<Format>,
    serial: u32,
    copy: Option<Copy>,
    paste: Option<Paste>,
    drag: Option<Drag>,
}

impl Selection {
    fn mimes(&self, source: &impl Resource) -> &[String] {
        self.sources.get(&number(source)).map_or(&[], |s| &s.mimes)
    }

    fn cancel(&mut self) {
        if let Some(old) = self.local.take()
            && old.is_alive()
        {
            old.cancelled();
        }
        self.remote.clear();
    }

    fn source_actions(&self, source: &WlDataSource) -> DndAction {
        self.sources
            .get(&number(source))
            .and_then(|s| s.actions)
            .unwrap_or(DndAction::Copy)
    }
}

impl Server {
    fn focused(&self, device: &impl Resource) -> bool {
        self.seat
            .focus
            .is_some_and(|id| self.same_client(id, device))
    }

    fn offer(&self, device: &WlDataDevice, data: Offer) -> Option<WlDataOffer> {
        let offer = device
            .client()?
            .create_resource::<WlDataOffer, _, Self>(&self.handle, device.version(), data)
            .ok()?;
        device.data_offer(&offer);
        Some(offer)
    }

    fn notify(&self, device: &WlDataDevice) {
        if !self.focused(device) {
            return;
        }
        let c = &self.selection;
        if c.local.is_none() && c.remote.is_empty() {
            device.selection(None);
            return;
        }
        let Some(offer) = self.offer(device, Offer::Clipboard(c.serial)) else {
            return;
        };
        if let Some(source) = &c.local {
            for mime in c.mimes(source) {
                offer.offer(mime.clone());
            }
        } else {
            if c.remote.contains(&Format::Text) {
                for mime in TEXT {
                    offer.offer((*mime).into());
                }
            }
            if c.remote.contains(&Format::Png) {
                offer.offer("image/png".into());
            }
        }
        device.selection(Some(&offer));
    }

    fn notify_primary(&self, device: &PrimaryDevice) {
        if !self.focused(device) {
            return;
        }
        let Some(source) = &self.selection.primary else {
            device.selection(None);
            return;
        };
        let Some(client) = device.client() else {
            return;
        };
        let Ok(offer) =
            client.create_resource::<PrimaryOffer, _, Self>(&self.handle, 1, number(source))
        else {
            return;
        };
        device.data_offer(&offer);
        for mime in self.selection.mimes(source) {
            offer.offer(mime.clone());
        }
        device.selection(Some(&offer));
    }

    pub(crate) fn selection_focus(&self) {
        for d in &self.selection.devices {
            self.notify(d);
        }
        for d in &self.selection.primary_devices {
            self.notify_primary(d);
        }
    }

    pub(crate) fn host_offer(&mut self, serial: u32, types: Vec<Format>) {
        self.selection.cancel();
        self.selection.serial = serial;
        self.selection.remote = types;
        for d in &self.selection.devices {
            self.notify(d);
        }
    }

    fn select(&mut self, source: Option<WlDataSource>) {
        if source.is_some() && self.selection.local == source {
            return;
        }
        self.selection.cancel();
        let serial = self.serial();
        self.selection.serial = serial;
        self.selection.local = source;
        if let Some(source) = &self.selection.local
            && let Some(info) = self.selection.sources.get(&number(source))
        {
            let types: Vec<_> = [Format::Text, Format::Png]
                .into_iter()
                .filter(|t| info.mime(*t).is_some())
                .collect();
            if !types.is_empty() {
                self.packets.push_back(Guest::Copied { types, serial });
            }
        }
        for d in &self.selection.devices {
            self.notify(d);
        }
    }

    fn receive(&mut self, serial: u32, mime: String, fd: OwnedFd) {
        let c = &mut self.selection;
        if serial != c.serial {
            return;
        }
        if let Some(source) = &c.local {
            if c.mimes(source).contains(&mime) {
                source.send(mime, fd.as_fd());
            }
            return;
        }
        let Some(format) = format(&mime) else {
            return;
        };
        if !c.remote.contains(&format) || c.paste.is_some() {
            return;
        }
        if fcntl_getfl(&fd)
            .and_then(|f| fcntl_setfl(&fd, f | OFlags::NONBLOCK))
            .is_err()
        {
            return;
        }
        c.paste = Some(Paste {
            fd,
            serial,
            data: vec![],
            sent: 0,
            last: false,
        });
        self.packets.push_back(Guest::Want { serial, format });
    }

    pub(crate) fn paste(&mut self, serial: u32, bytes: Vec<u8>, last: bool) {
        let Some(p) = &mut self.selection.paste else {
            return;
        };
        if serial != p.serial || p.last {
            return;
        }
        if bytes.len() > MAX_PASTE - p.data.len() {
            self.selection.paste = None;
            return;
        }
        p.data.extend(bytes);
        p.last = last;
        if !p.flush() {
            self.selection.paste = None;
        }
    }

    pub(crate) fn copy(&mut self, serial: u32, kind: Format) {
        let c = &mut self.selection;
        if let Some(old) = c.copy.take() {
            self.packets.push_back(Guest::Data {
                serial: old.serial,
                last: true,
                aborted: true,
                bytes: vec![],
            });
        }
        if serial == c.serial
            && let Some(source) = &c.local
            && source.is_alive()
            && let Some(mime) = c.sources.get(&number(source)).and_then(|s| s.mime(kind))
            && let Ok((fd, out)) = pipe_with(PipeFlags::CLOEXEC)
            && fcntl_setfl(&fd, OFlags::NONBLOCK).is_ok()
        {
            source.send(mime.clone(), out.as_fd());
            c.copy = Some(Copy {
                fd,
                serial,
                total: 0,
            });
        } else {
            self.packets.push_back(Guest::Data {
                serial,
                last: true,
                aborted: true,
                bytes: vec![],
            });
        }
    }

    pub fn transfer_fds<'a>(&'a self, fds: &mut Vec<PollFd<'a>>) {
        if let Some(c) = &self.selection.copy {
            fds.push(PollFd::new(&c.fd, PollFlags::IN));
        }
        if let Some(p) = &self.selection.paste
            && p.sent < p.data.len()
        {
            fds.push(PollFd::new(&p.fd, PollFlags::OUT));
        }
    }

    pub(crate) fn transfer(&mut self) {
        if let Some(p) = &mut self.selection.paste
            && !p.flush()
        {
            self.selection.paste = None;
        }
        let Some(c) = &mut self.selection.copy else {
            return;
        };
        let mut buf = [0; 65536];
        for _ in 0..16 {
            let (n, aborted) = match read(&c.fd, &mut buf) {
                Ok(n) if n <= MAX_PASTE - c.total => (n, false),
                Err(Errno::AGAIN | Errno::INTR) => break,
                _ => (0, true),
            };
            c.total += n;
            self.packets.push_back(Guest::Data {
                serial: c.serial,
                bytes: buf[..n].to_vec(),
                last: n == 0,
                aborted,
            });
            if n == 0 {
                self.selection.copy = None;
                break;
            }
        }
    }

    pub(crate) fn dragging(&self) -> bool {
        self.selection.drag.as_ref().is_some_and(|d| !d.dropped)
    }

    fn start_drag(
        &mut self,
        device: WlDataDevice,
        source: Option<WlDataSource>,
        origin: u32,
        serial: u32,
    ) {
        let Some(root) = self.root(origin).filter(|_| {
            self.seat.pointer == Some(origin)
                && !self.seat.buttons.is_empty()
                && serial == self.seat.button_serial
        }) else {
            if let Some(source) = source {
                source.cancelled();
            }
            return;
        };
        self.selection.drag = Some(Drag {
            root,
            source,
            device,
            offer: None,
            target: None,
            accepted: false,
            action: DndAction::empty(),
            dropped: false,
        });
        let hit = self.seat.position.and_then(|(n, x, y)| self.hit(n, x, y));
        self.drag_motion(hit);
    }

    pub(crate) fn drag_motion(&mut self, hit: Option<(u32, f64, f64)>) {
        let Some(mut d) = self.selection.drag.take() else {
            return;
        };
        let hit = hit.filter(|(id, _, _)| self.root(*id) == Some(d.root));
        let target = hit.map(|p| p.0);
        if target != d.target {
            if d.target.is_some() {
                d.device.leave();
            }
            d.target = target;
            d.accepted = false;
            d.offer = None;
            if let Some((id, x, y)) = hit {
                let serial = self.serial();
                if let Some(source) = &d.source
                    && let Some(offer) = self.offer(&d.device, Offer::Drag(number(source)))
                {
                    for mime in self.selection.mimes(source) {
                        offer.offer(mime.clone());
                    }
                    if offer.version() >= 3 {
                        offer.source_actions(self.selection.source_actions(source));
                    } else {
                        d.action = DndAction::Copy;
                    }
                    d.offer = Some(offer);
                }
                if let Some(s) = self.surfaces.get(&id) {
                    d.device.enter(serial, &s.object, x, y, d.offer.as_ref());
                }
            }
        } else if let Some((_, x, y)) = hit {
            d.device.motion(self.time(), x, y);
        }
        self.selection.drag = Some(d);
    }

    pub(crate) fn drop_drag(&mut self) {
        let Some(mut d) = self.selection.drag.take() else {
            return;
        };
        if d.target.is_some() && (d.source.is_none() || (d.accepted && !d.action.is_empty())) {
            d.device.drop();
            if let Some(source) = &d.source
                && source.version() >= 3
            {
                source.dnd_drop_performed();
            }
            d.dropped = true;
        } else if let Some(source) = &d.source {
            source.cancelled();
        }
        if d.target.is_some() {
            d.device.leave();
        }
        if d.dropped && d.source.is_some() {
            self.selection.drag = Some(d);
        }
    }

    fn drag_request(&mut self, offer: &WlDataOffer, id: u32, req: wl_data_offer::Request) {
        use wl_data_offer::Request::*;
        let Some(d) = &self.selection.drag else {
            return;
        };
        let Some(source) = d.source.clone() else {
            return;
        };
        if number(&source) != id || d.offer.as_ref() != Some(offer) {
            return;
        }
        let actions = self.selection.source_actions(&source);
        let Some(d) = &mut self.selection.drag else {
            return;
        };
        match req {
            Accept { mime_type, .. } => {
                d.accepted = mime_type.is_some();
                source.target(mime_type);
            }
            Receive { mime_type, fd } => source.send(mime_type, fd.as_fd()),
            SetActions {
                dnd_actions: WEnum::Value(dst),
                preferred_action: WEnum::Value(pref),
            } => {
                let common = actions & dst;
                d.action = [pref, DndAction::Copy, DndAction::Move, DndAction::Ask]
                    .into_iter()
                    .find(|v| v.bits().count_ones() == 1 && common.contains(*v))
                    .unwrap_or_else(DndAction::empty);
                offer.action(d.action);
                if source.version() >= 3 {
                    source.action(d.action);
                }
            }
            Finish if d.dropped => {
                if source.version() >= 3 {
                    source.dnd_finished();
                }
                self.selection.drag = None;
            }
            Destroy if d.dropped => {
                if source.version() >= 3 {
                    source.cancelled();
                }
                self.selection.drag = None;
            }
            _ => {}
        }
    }
}

global!(WlDataDeviceManager);
requests!(WlDataDeviceManager, (), |s, _o, req, _d, init| {
    match req {
        wl_data_device_manager::Request::GetDataDevice { id, .. } => {
            let device = init.init(id, ());
            s.notify(&device);
            s.selection.devices.push(device);
        }
        wl_data_device_manager::Request::CreateDataSource { id } => {
            let n = s.serial();
            init.init(id, n);
            s.selection.sources.insert(n, Source::default());
        }
        _ => {}
    }
});
requests!(
    WlDataDevice,
    (),
    |s, device, req, _d, _i| {
        match req {
            wl_data_device::Request::SetSelection { source, serial }
                if s.focused(device) && serial != 0 =>
            {
                s.select(source)
            }
            wl_data_device::Request::StartDrag {
                source,
                origin,
                serial,
                ..
            } => s.start_drag(device.clone(), source, number(&origin), serial),
            _ => {}
        }
    },
    |s, obj, _v| {
        s.selection.devices.retain(|d| d != obj);
    }
);

requests!(WlDataOffer, Offer, |s, obj, req, offer, _i| {
    match offer {
        Offer::Clipboard(serial) => {
            if let wl_data_offer::Request::Receive { mime_type, fd } = req
                && s.focused(obj)
            {
                s.receive(*serial, mime_type, fd);
            }
        }
        Offer::Drag(id) => s.drag_request(obj, *id, req),
    }
});

requests!(
    WlDataSource,
    u32,
    |s, _o, req, n, _init| {
        if let Some(source) = s.selection.sources.get_mut(n) {
            match req {
                wl_data_source::Request::Offer { mime_type } => source.add(mime_type),
                wl_data_source::Request::SetActions {
                    dnd_actions: WEnum::Value(actions),
                } => source.actions = Some(actions),
                _ => {}
            }
        }
    },
    |s, obj, n| {
        s.selection.sources.remove(n);
        if s.selection.local.as_ref() == Some(obj) {
            s.selection.local = None;
        }
        if s.selection.drag.as_ref().and_then(|d| d.source.as_ref()) == Some(obj) {
            s.selection.drag = None;
        }
    }
);

global!(PrimaryManager);
requests!(PrimaryManager, (), |s, _o, req, _d, init| {
    match req {
        zwp_primary_selection_device_manager_v1::Request::GetDevice { id, .. } => {
            let d = init.init(id, ());
            s.notify_primary(&d);
            s.selection.primary_devices.push(d);
        }
        zwp_primary_selection_device_manager_v1::Request::CreateSource { id } => {
            let n = s.serial();
            init.init(id, n);
            s.selection.sources.insert(n, Source::default());
        }
        _ => {}
    }
});

requests!(
    PrimaryDevice,
    (),
    |s, device, req, _d, _init| {
        if let zwp_primary_selection_device_v1::Request::SetSelection { source, serial } = req
            && s.focused(device)
            && serial != 0
        {
            if let Some(old) = s.selection.primary.take()
                && old.is_alive()
            {
                old.cancelled();
            }
            s.selection.primary = source;
            for d in &s.selection.primary_devices {
                s.notify_primary(d);
            }
        }
    },
    |s, obj, _d| {
        s.selection.primary_devices.retain(|d| d != obj);
    }
);

requests!(
    PrimarySource,
    u32,
    |s, _o, req, n, _init| {
        if let zwp_primary_selection_source_v1::Request::Offer { mime_type } = req
            && let Some(source) = s.selection.sources.get_mut(n)
        {
            source.add(mime_type);
        }
    },
    |s, obj, n| {
        s.selection.sources.remove(n);
        if s.selection.primary.as_ref() == Some(obj) {
            s.selection.primary = None;
        }
    }
);

requests!(PrimaryOffer, u32, |s, obj, req, n, _init| {
    if let zwp_primary_selection_offer_v1::Request::Receive { mime_type, fd } = req
        && s.focused(obj)
        && let Some(source) = &s.selection.primary
        && number(source) == *n
        && s.selection.mimes(source).contains(&mime_type)
    {
        source.send(mime_type, fd.as_fd());
    }
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_request_finishes_a_stalled_transfer_first() {
        let d = wayland_server::Display::<Server>::new().unwrap();
        let mut server = Server::new(&d.handle());
        let (fd, _out) = pipe_with(PipeFlags::NONBLOCK).unwrap();
        server.selection.copy = Some(Copy {
            fd,
            serial: 1,
            total: 0,
        });
        server.copy(2, Format::Text);
        let mut packets = server.drain();
        assert!(matches!(
            packets.next(),
            Some(Guest::Data {
                serial: 1,
                last: true,
                ..
            })
        ));
        assert!(matches!(
            packets.next(),
            Some(Guest::Data {
                serial: 2,
                last: true,
                ..
            })
        ));
    }

    #[test]
    fn an_overflow_marks_the_final_packet_as_incomplete() {
        let d = wayland_server::Display::<Server>::new().unwrap();
        let mut server = Server::new(&d.handle());
        let (fd, out) = pipe_with(PipeFlags::NONBLOCK).unwrap();
        server.selection.copy = Some(Copy {
            fd,
            serial: 1,
            total: MAX_PASTE,
        });
        write(out, b"x").unwrap();
        server.transfer();
        let mut bytes = vec![];
        server.drain().next().unwrap().write(&mut bytes).unwrap();
        assert_eq!(bytes[9], 2);
    }
}
