#![cfg(target_os = "linux")]

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use fc_window::Server;
use fc_wire::{Guest, Host};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_subcompositor,
    wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_server::Display;

#[path = "client/selection.rs"]
mod selection;

#[derive(Default)]
struct Client {
    selection: selection::Selection,
    dismissed: usize,
    compositor: Option<wl_compositor::WlCompositor>,
    sub: Option<wl_subcompositor::WlSubcompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<xdg_wm_base::XdgWmBase>,
    presentation: Option<wp_presentation::WpPresentation>,
    globals: Vec<(String, u32)>,
    released: u32,
    frames: u32,
    shown: u32,
    tiled: bool,
    capabilities: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(
        s: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => s.compositor = Some(registry.bind(name, version, q, ())),
                "wl_subcompositor" => s.sub = Some(registry.bind(name, version, q, ())),
                "wl_shm" => s.shm = Some(registry.bind(name, version, q, ())),
                "xdg_wm_base" => s.shell = Some(registry.bind(name, version, q, ())),
                "wp_presentation" => s.presentation = Some(registry.bind(name, version, q, ())),
                _ => s.selection.bind(registry, q, &interface, name, version),
            }
            s.globals.push((interface, version));
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(
        _: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Client {
    fn event(
        s: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                s.capabilities = capabilities.len() >= 12
            }
            xdg_toplevel::Event::Configure { states, .. } => {
                assert!(s.capabilities);
                s.tiled = (5u32..=8).all(|v| states.chunks_exact(4).any(|b| b == v.to_ne_bytes()));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Client {
    fn event(
        s: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        s.released += 1;
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(
        s: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        s.frames += 1;
    }
}
impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, ()> for Client {
    fn event(
        s: &mut Self,
        _: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wp_presentation_feedback::Event::Presented { .. }) {
            s.shown += 1;
        }
    }
}

delegate_noop!(Client: ignore wl_surface::WlSurface);
delegate_noop!(Client: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(Client: ignore wl_subsurface::WlSubsurface);
delegate_noop!(Client: ignore wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore xdg_wm_base::XdgWmBase);
delegate_noop!(Client: ignore xdg_positioner::XdgPositioner);
impl Dispatch<xdg_popup::XdgPopup, ()> for Client {
    fn event(
        s: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, xdg_popup::Event::PopupDone) {
            s.dismissed += 1;
        }
    }
}
#[path = "client/popups.rs"]
mod popups;
delegate_noop!(Client: ignore wp_presentation::WpPresentation);

struct Pair {
    display: Display<Server>,
    server: Server,
    queue: EventQueue<Client>,
    client: Client,
}

impl Pair {
    fn new() -> Self {
        let (left, right) = UnixStream::pair().unwrap();
        let display = Display::new().unwrap();
        let mut handle = display.handle();
        let server = Server::new(&handle);
        handle.insert_client(left, Arc::new(())).unwrap();
        let connection = Connection::from_socket(right).unwrap();
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        let mut pair = Self {
            display,
            server,
            queue,
            client: Client::default(),
        };
        assert!(pair.turn());
        assert!(pair.turn());
        pair
    }

    fn turn(&mut self) -> bool {
        if self.queue.flush().is_err() {
            return false;
        }
        self.display.dispatch_clients(&mut self.server).unwrap();
        self.server.tick();
        self.display.flush_clients().unwrap();
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return false,
            }
        }
        self.queue.dispatch_pending(&mut self.client).is_ok()
    }

    fn surface(&self) -> wl_surface::WlSurface {
        self.client
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&self.queue.handle(), ())
    }

    fn window(
        &mut self,
    ) -> (
        wl_surface::WlSurface,
        xdg_surface::XdgSurface,
        xdg_toplevel::XdgToplevel,
    ) {
        let q = self.queue.handle();
        let s = self.surface();
        let x = self
            .client
            .shell
            .as_ref()
            .unwrap()
            .get_xdg_surface(&s, &q, ());
        let top = x.get_toplevel(&q, ());
        s.commit();
        assert!(self.turn());
        assert!(self.client.tiled);
        (s, x, top)
    }

    fn buffer(&self, seal: bool) -> (File, wl_buffer::WlBuffer) {
        let mut flags = MemfdFlags::CLOEXEC;
        if seal {
            flags |= MemfdFlags::ALLOW_SEALING;
        }
        let mut file = File::from(memfd_create("test", flags).unwrap());
        file.write_all(&[17; 64]).unwrap();
        let q = self.queue.handle();
        let pool = self
            .client
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), 64, &q, ());
        let b = pool.create_buffer(0, 4, 4, 16, wl_shm::Format::Xrgb8888, &q, ());
        pool.destroy();
        (file, b)
    }
}

#[test]
fn software_clients_see_the_required_globals_and_no_gpu_buffers() {
    let pair = Pair::new();
    for (name, version) in [
        ("wl_compositor", 6),
        ("wl_subcompositor", 1),
        ("wl_shm", 1),
        ("wl_seat", 9),
        ("wl_output", 4),
        ("wl_data_device_manager", 3),
        ("xdg_wm_base", 6),
        ("wp_presentation", 1),
        ("wp_viewporter", 1),
        ("wp_fractional_scale_manager_v1", 1),
        ("zxdg_output_manager_v1", 3),
        ("wp_cursor_shape_manager_v1", 1),
        ("zwp_text_input_manager_v3", 1),
        ("xdg_activation_v1", 1),
        ("zxdg_decoration_manager_v1", 1),
        ("zwp_primary_selection_device_manager_v1", 1),
    ] {
        assert!(
            pair.client.globals.contains(&(name.into(), version)),
            "{name}"
        );
    }
    assert!(
        !pair
            .client
            .globals
            .iter()
            .any(|(n, _)| n.contains("dmabuf") || n == "wl_drm" || n.contains("single_pixel"))
    );
}

#[test]
fn pixels_are_private_after_release_and_presentation_waits_for_seen() {
    let mut pair = Pair::new();
    let (s, xdg, top) = pair.window();
    let (file, b) = pair.buffer(true);
    let q = pair.queue.handle();
    top.set_title("Example".into());
    xdg.set_window_geometry(1, 1, 2, 2);
    s.attach(Some(&b), 0, 0);
    s.damage_buffer(0, 0, 4, 4);
    s.frame(&q, ());
    pair.client
        .presentation
        .as_ref()
        .unwrap()
        .feedback(&s, &q, ());
    s.commit();
    assert!(pair.turn());
    assert_eq!(pair.client.released, 1);
    assert_eq!(pair.client.frames, 1);
    assert_eq!(pair.client.shown, 0);
    assert!(file.set_len(0).is_err());
    file.write_all_at(&[0; 64], 0).unwrap();
    let packets: Vec<_> = pair.server.drain().collect();
    let [
        Guest::Window { title, .. },
        Guest::Rect { bgra, .. },
        Guest::Show {
            seq,
            id,
            pw: 2,
            ph: 2,
            ..
        },
    ] = &packets[..]
    else {
        panic!("{packets:?}");
    };
    assert_eq!(title, "Example");
    assert_eq!(bgra, &[17, 17, 17, 255].repeat(4));
    pair.server.input(Host::Seen { id: *id, seq: *seq });
    assert!(pair.turn());
    assert_eq!(pair.client.shown, 1);
}

#[test]
fn a_synchronized_child_gets_its_callback_even_without_pixels() {
    let mut pair = Pair::new();
    let (s, _, _) = pair.window();
    let sub = pair.surface();
    let q = pair.queue.handle();
    pair.client
        .sub
        .as_ref()
        .unwrap()
        .get_subsurface(&sub, &s, &q, ());
    sub.frame(&q, ());
    sub.commit();
    assert!(pair.turn());
    assert_eq!(pair.client.frames, 0);
    let (_, b) = pair.buffer(true);
    s.attach(Some(&b), 0, 0);
    s.commit();
    assert!(pair.turn());
    assert_eq!(pair.client.frames, 1);
}

#[test]
fn disjoint_damage_does_not_copy_the_gap_between_two_changes() {
    let mut pair = Pair::new();
    let (s, _, _) = pair.window();
    let (file, b) = pair.buffer(true);
    s.attach(Some(&b), 0, 0);
    s.commit();
    assert!(pair.turn());
    let before: Vec<_> = pair.server.drain().collect();
    let (id, seq) = before
        .iter()
        .find_map(|p| match *p {
            Guest::Show { id, seq, .. } => Some((id, seq)),
            _ => None,
        })
        .unwrap();
    pair.server.input(Host::Seen { id, seq });
    file.write_all_at(&[99; 64], 0).unwrap();
    s.attach(Some(&b), 0, 0);
    s.damage_buffer(0, 0, 1, 1);
    s.damage_buffer(3, 3, 1, 1);
    s.commit();
    assert!(pair.turn());
    while let Some(next) = pair.server.tick() {
        std::thread::park_timeout(next);
    }
    let after: Vec<_> = pair.server.drain().collect();
    let Guest::Rect { bgra, .. } = &after[0] else {
        panic!()
    };
    assert_eq!(bgra[0], 99);
    assert_eq!(bgra[60], 99);
    assert_eq!(bgra[20], 17);
}

#[test]
fn shrinking_an_unsealed_file_disconnects_only_its_client() {
    let mut pair = Pair::new();
    let (s, _, _) = pair.window();
    let (file, b) = pair.buffer(false);
    assert!(pair.turn());
    file.set_len(0).unwrap();
    s.attach(Some(&b), 0, 0);
    s.commit();
    assert!(!pair.turn());
    assert_eq!(pair.server.drain().count(), 0);
}

#[test]
fn enormous_strides_and_negative_offsets_are_refused_before_reading() {
    for (offset, w, stride) in [(0, i32::MAX, 4), (-1, 1, 4), (0, 4, i32::MAX), (0, 2, 4)] {
        let mut pair = Pair::new();
        let file = File::from(memfd_create("test", MemfdFlags::CLOEXEC).unwrap());
        file.set_len(64).unwrap();
        let q = pair.queue.handle();
        let pool = pair
            .client
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), 64, &q, ());
        pool.create_buffer(offset, w, 2, stride, wl_shm::Format::Argb8888, &q, ());
        assert!(!pair.turn());
    }
}

#[test]
fn a_buffer_before_the_first_configure_is_refused() {
    let mut pair = Pair::new();
    let s = pair.surface();
    let q = pair.queue.handle();
    let x = pair
        .client
        .shell
        .as_ref()
        .unwrap()
        .get_xdg_surface(&s, &q, ());
    x.get_toplevel(&q, ());
    let (_, b) = pair.buffer(true);
    s.attach(Some(&b), 0, 0);
    s.commit();
    assert!(!pair.turn());
}

#[test]
fn a_popup_with_an_unmapped_parent_gets_dismissed() {
    let mut pair = Pair::new();
    let (s, x, top) = pair.window();
    top.destroy();
    s.commit();
    let popup = pair.surface();
    let q = pair.queue.handle();
    let shell = pair.client.shell.as_ref().unwrap();
    let pos = shell.create_positioner(&q, ());
    pos.set_size(100, 100);
    pos.set_anchor_rect(0, 0, 1, 1);
    shell
        .get_xdg_surface(&popup, &q, ())
        .get_popup(Some(&x), &pos, &q, ());
    assert!(pair.turn());
    assert_eq!(pair.client.dismissed, 1);
}

#[test]
fn a_client_cannot_map_more_windows_than_the_peer_can_display() {
    let mut pair = Pair::new();
    for _ in 0..fc_wire::MAX_WINDOWS {
        let (s, _, _) = pair.window();
        let (_, b) = pair.buffer(true);
        s.attach(Some(&b), 0, 0);
        s.commit();
        assert!(pair.turn());
        pair.server.drain().for_each(drop);
    }
    let surface = pair.surface();
    let q = pair.queue.handle();
    let shell = pair.client.shell.as_ref().unwrap();
    let xdg = shell.get_xdg_surface(&surface, &q, ());
    xdg.get_toplevel(&q, ());
    surface.commit();
    assert!(!pair.turn());
}

#[test]
fn a_client_cannot_hold_thousands_of_surfaces() {
    let mut pair = Pair::new();
    for _ in 0..32 {
        for _ in 0..80 {
            pair.surface();
        }
        if !pair.turn() {
            return;
        }
    }
    panic!("connection remained open");
}

#[test]
fn a_shared_memory_pool_accepts_its_current_size() {
    let mut pair = Pair::new();
    let (file, _) = pair.buffer(true);
    let pool =
        pair.client
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), 64, &pair.queue.handle(), ());
    pool.resize(64);
    assert!(pair.turn());
}
