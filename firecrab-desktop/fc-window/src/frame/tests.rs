use super::*;
use crate::surface::Surface;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use wayland_server::Display;

fn display() -> (Display<Server>, Server, UnixStream) {
    let display = Display::new().unwrap();
    let mut h = display.handle();
    let mut s = Server::new(&h);
    let (server, client) = UnixStream::pair().unwrap();
    let peer = h.insert_client(server, Arc::new(())).unwrap();
    let object = peer.create_resource::<_, _, Server>(&h, 6, 1u32).unwrap();
    let mut surface = Surface::new(object, 1);
    surface.top = Some(peer.create_resource::<_, _, Server>(&h, 6, 1u32).unwrap());
    surface.image = crate::picture::Image {
        w: 1,
        h: 1,
        bytes: vec![255; 4],
    };
    s.surfaces.insert(1, surface);
    s.dirty(1);
    (display, s, client)
}

#[test]
fn a_title_change_does_not_delay_the_next_key() {
    let (_display, mut server, _client) = display();
    let now = Instant::now();
    server.paint(1, now);
    server.seen(1, 1);
    server.drain().for_each(drop);
    let surface = server.surfaces.get_mut(&1).unwrap();
    surface.shell.sent = None;
    server.dirty(1);
    server.paint(1, now + Duration::from_secs(1));
    assert!(matches!(server.drain().next(), Some(Guest::Window { .. })));
    assert_eq!(server.frames[&1].last, Some(now));
}

#[test]
fn a_third_picture_waits_for_seen_and_includes_the_latest_change() {
    let (_display, mut server, _client) = display();
    let now = Instant::now();
    let pixel = |s: &mut Server, byte| {
        let window = s.surfaces.get_mut(&1).unwrap();
        window.image.bytes[0] = byte;
        window.damage.add(window.bounds());
        s.dirty(1);
    };
    server.draw(now);
    pixel(&mut server, 1);
    assert!(server.draw(now + Duration::from_millis(16)).is_some());
    server.draw(now + Duration::from_millis(17));
    pixel(&mut server, 2);
    server.draw(now + Duration::from_millis(34));
    assert_eq!(
        server
            .drain()
            .filter(|p| matches!(p, Guest::Show { .. }))
            .count(),
        2
    );
    pixel(&mut server, 3);
    server.seen(1, 1);
    server.draw(now + Duration::from_millis(35));
    let packets: Vec<_> = server.drain().collect();
    assert!(
        matches!(&packets[..], [Guest::Rect { bgra, .. }, Guest::Show { seq: 3, .. }] if bgra[0] == 3)
    );
}

#[test]
fn a_sleeping_window_can_draw_once_a_second() {
    let (_display, mut server, _client) = display();
    let now = Instant::now();
    server.draw(now);
    let s = server.surfaces.get_mut(&1).unwrap();
    s.state.asleep = true;
    s.image.bytes[0] = 1;
    s.damage.add(s.bounds());
    server.dirty(1);
    assert_eq!(
        server.draw(now + Duration::from_millis(999)),
        Some(Duration::from_millis(1))
    );
    assert_eq!(server.draw(now + Duration::from_secs(1)), None);
    assert_eq!(
        server
            .drain()
            .filter(|p| matches!(p, Guest::Show { .. }))
            .count(),
        2
    );
}

#[test]
fn a_device_reset_gets_a_full_picture_even_when_no_pixels_changed() {
    let (_display, mut server, _client) = display();
    let now = Instant::now();
    server.draw(now);
    server.drain().for_each(drop);
    server.seen(1, 1);
    server.input(fc_wire::Host::Refresh {});
    server.draw(now + Duration::from_secs(1));
    let packets: Vec<_> = server.drain().collect();
    assert!(matches!(&packets[..], [Guest::Rect{bgra,..},Guest::Show{seq:2,..}] if bgra==&[255;4]));
}
