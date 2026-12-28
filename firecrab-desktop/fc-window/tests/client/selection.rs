use super::*;
use std::io::Read;
use wayland_client::event_created_child;
use wayland_client::protocol::{
    wl_data_device,
    wl_data_device_manager::{DndAction, WlDataDeviceManager},
    wl_data_offer::WlDataOffer,
    wl_data_source, wl_pointer,
    wl_seat::WlSeat,
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1 as PrimaryManager,
    zwp_primary_selection_device_v1 as primary_device,
    zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1 as PrimaryOffer,
    zwp_primary_selection_source_v1 as primary_source,
};

#[derive(Default)]
pub(super) struct Selection {
    pub(super) seat: Option<WlSeat>,
    cancelled: bool,
    data: Option<WlDataDeviceManager>,
    primary: Option<PrimaryManager>,
    pub(super) button: u32,
    pointer_events: Vec<&'static str>,
    drag: Option<WlDataOffer>,
    clipboard: Option<WlDataOffer>,
    selected: Option<PrimaryOffer>,
    dropped: bool,
    finished: bool,
}

impl Selection {
    pub(super) fn bind(
        &mut self,
        registry: &wl_registry::WlRegistry,
        q: &QueueHandle<Client>,
        interface: &str,
        name: u32,
        version: u32,
    ) {
        match interface {
            "wl_seat" => self.seat = Some(registry.bind(name, version, q, ())),
            "wl_data_device_manager" => self.data = Some(registry.bind(name, version, q, ())),
            "zwp_primary_selection_device_manager_v1" => {
                self.primary = Some(registry.bind(name, version, q, ()))
            }
            _ => {}
        }
    }
}

delegate_noop!(Client: ignore WlSeat);
delegate_noop!(Client: ignore WlDataDeviceManager);
delegate_noop!(Client: ignore WlDataOffer);
delegate_noop!(Client: ignore PrimaryManager);
delegate_noop!(Client: ignore PrimaryOffer);

impl Dispatch<wl_pointer::WlPointer, ()> for Client {
    fn event(
        s: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let name = match event {
            wl_pointer::Event::Button { serial, state, .. } => {
                s.selection.button = serial;
                if state == wayland_client::WEnum::Value(wl_pointer::ButtonState::Released) {
                    "up"
                } else {
                    "down"
                }
            }
            wl_pointer::Event::Motion { .. } => "motion",
            wl_pointer::Event::Leave { .. } => "leave",
            _ => return,
        };
        s.selection.pointer_events.push(name);
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Client {
    event_created_child!(Client, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())
    ]);
    fn event(
        s: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                offer.accept(serial, Some("text/plain".into()));
                offer.set_actions(DndAction::Move, DndAction::Move);
                s.selection.drag = Some(offer);
            }
            wl_data_device::Event::Drop => s.selection.dropped = true,
            wl_data_device::Event::Selection { id } => s.selection.clipboard = id,
            _ => {}
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Client {
    fn event(
        s: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => File::from(fd).write_all(b"tab").unwrap(),
            wl_data_source::Event::Cancelled => s.selection.cancelled = true,
            wl_data_source::Event::DndFinished => s.selection.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<primary_device::ZwpPrimarySelectionDeviceV1, ()> for Client {
    event_created_child!(Client, primary_device::ZwpPrimarySelectionDeviceV1, [
        primary_device::EVT_DATA_OFFER_OPCODE => (PrimaryOffer, ())
    ]);
    fn event(
        s: &mut Self,
        _: &primary_device::ZwpPrimarySelectionDeviceV1,
        event: primary_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_device::Event::Selection { id } = event {
            s.selection.selected = id;
        }
    }
}

impl Dispatch<primary_source::ZwpPrimarySelectionSourceV1, ()> for Client {
    fn event(
        _: &mut Self,
        _: &primary_source::ZwpPrimarySelectionSourceV1,
        event: primary_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_source::Event::Send { fd, .. } = event {
            File::from(fd).write_all(b"selected").unwrap();
        }
    }
}

fn pressed() -> (Pair, wl_surface::WlSurface) {
    let (pair, surface, _) = press_in_window();
    (pair, surface)
}

fn press_in_window() -> (Pair, wl_surface::WlSurface, u32) {
    let mut pair = Pair::new();
    let (s, _, _) = pair.window();
    let (_, buffer) = pair.buffer(true);
    pair.client
        .selection
        .seat
        .as_ref()
        .unwrap()
        .get_pointer(&pair.queue.handle(), ());
    s.attach(Some(&buffer), 0, 0);
    s.commit();
    assert!(pair.turn());
    let id = pair
        .server
        .drain()
        .find_map(|p| match p {
            Guest::Show { id, .. } => Some(id),
            _ => None,
        })
        .unwrap();
    pair.server.input(Host::State {
        id,
        size: None,
        active: true,
        maximized: false,
        fullscreen: false,
        asleep: false,
        scale: 120,
        room: fc_wire::Rect::default(),
    });
    pair.server.input(Host::Move { id, x: 1., y: 1. });
    pair.server.input(Host::Button {
        button: 272,
        down: true,
    });
    assert!(pair.turn());
    assert_ne!(pair.client.selection.button, 0);
    (pair, s, id)
}

#[test]
fn a_drag_outside_releases_the_button_before_the_pointer_leaves() {
    for moved in [false, true] {
        let (mut pair, _surface, id) = press_in_window();
        pair.client.selection.pointer_events.clear();
        pair.server.input(Host::Leave {});
        if moved {
            pair.server.input(Host::Move { id, x: -4., y: 1. });
        }
        pair.server.input(Host::Button {
            button: 272,
            down: false,
        });
        assert!(pair.turn());
        let expected: &[&str] = if moved {
            &["motion", "up", "leave"]
        } else {
            &["up", "leave"]
        };
        assert_eq!(pair.client.selection.pointer_events, expected);
    }
}

#[test]
fn a_tab_can_move_inside_a_window_without_using_the_host_clipboard() {
    let (mut pair, surface) = pressed();
    let q = pair.queue.handle();
    let c = &pair.client.selection;
    let manager = c.data.as_ref().unwrap();
    let device = manager.get_data_device(c.seat.as_ref().unwrap(), &q, ());
    let source = manager.create_data_source(&q, ());
    source.offer("text/plain".into());
    source.set_actions(DndAction::Move);
    device.start_drag(Some(&source), &surface, None, c.button);
    assert!(pair.turn());
    assert!(pair.turn());
    pair.server.input(Host::Button {
        button: 272,
        down: false,
    });
    assert!(pair.turn());
    assert!(pair.client.selection.dropped);
    let offer = pair.client.selection.drag.as_ref().unwrap();
    let (mut reader, writer) = UnixStream::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    offer.receive("text/plain".into(), writer.as_fd());
    offer.finish();
    assert!(pair.turn());
    let mut buf = [0; 3];
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"tab");
    assert!(pair.client.selection.finished);
    assert_eq!(pair.server.drain().count(), 0);
}

#[test]
fn clipboard_bytes_are_requested_only_for_the_current_offer() {
    let (mut pair, _) = pressed();
    let q = pair.queue.handle();
    let c = &pair.client.selection;
    c.data
        .as_ref()
        .unwrap()
        .get_data_device(c.seat.as_ref().unwrap(), &q, ());
    assert!(pair.turn());
    let mut offers = vec![];
    for serial in 1..=2 {
        pair.server.input(Host::Offer {
            serial,
            types: vec![fc_wire::Format::Png],
        });
        assert!(pair.turn());
        offers.push(pair.client.selection.clipboard.take().unwrap());
    }
    assert_eq!(pair.server.drain().count(), 0);
    let (mut reader, writer) = UnixStream::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    offers[0].receive("image/png".into(), writer.as_fd());
    assert!(pair.turn());
    assert_eq!(pair.server.drain().count(), 0);
    offers[1].receive("image/png".into(), writer.as_fd());
    assert!(pair.turn());
    assert_eq!(
        pair.server.drain().collect::<Vec<_>>(),
        vec![Guest::Want {
            serial: 2,
            format: fc_wire::Format::Png
        }]
    );
    drop(writer);
    for (bytes, last) in [(b"\x89P", false), (b"NG", true)] {
        pair.server.input(Host::Data {
            serial: 2,
            last,
            bytes: bytes.to_vec(),
        });
    }
    let mut buf = vec![];
    reader.read_to_end(&mut buf).unwrap();
    assert_eq!(&buf, b"\x89PNG");
}

#[test]
fn publishing_the_same_copy_again_does_not_cancel_its_source() {
    let (mut pair, _) = pressed();
    let q = pair.queue.handle();
    let c = &pair.client.selection;
    let manager = c.data.as_ref().unwrap();
    let device = manager.get_data_device(c.seat.as_ref().unwrap(), &q, ());
    let source = manager.create_data_source(&q, ());
    source.offer("text/plain".into());
    device.set_selection(Some(&source), c.button);
    device.set_selection(Some(&source), c.button);
    assert!(pair.turn());
    assert!(!pair.client.selection.cancelled);
    assert_eq!(
        pair.server
            .drain()
            .filter(|p| matches!(p, Guest::Copied { .. }))
            .count(),
        1
    );
}

#[test]
fn the_primary_selection_stays_inside_the_application() {
    let (mut pair, _) = pressed();
    let q = pair.queue.handle();
    let c = &pair.client.selection;
    let manager = c.primary.as_ref().unwrap();
    let device = manager.get_device(c.seat.as_ref().unwrap(), &q, ());
    let source = manager.create_source(&q, ());
    source.offer("text/plain".into());
    device.set_selection(Some(&source), c.button);
    assert!(pair.turn());
    let offer = pair.client.selection.selected.as_ref().unwrap();
    let (mut reader, writer) = UnixStream::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    offer.receive("text/plain".into(), writer.as_fd());
    assert!(pair.turn());
    let mut buf = [0; 8];
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"selected");
    assert_eq!(pair.server.drain().count(), 0);
}

#[test]
fn a_drag_that_arrives_after_release_gets_cancelled() {
    let (mut pair, surface) = pressed();
    let q = pair.queue.handle();
    let c = &pair.client.selection;
    let manager = c.data.as_ref().unwrap();
    let device = manager.get_data_device(c.seat.as_ref().unwrap(), &q, ());
    let source = manager.create_data_source(&q, ());
    source.offer("text/plain".into());
    device.start_drag(Some(&source), &surface, None, c.button);
    pair.server.input(Host::Button {
        button: 272,
        down: false,
    });
    assert!(pair.turn());
    assert!(pair.client.selection.cancelled);
}
