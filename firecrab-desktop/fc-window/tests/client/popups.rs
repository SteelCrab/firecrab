use super::*;

fn mapped(pair: &mut Pair) -> (u32, xdg_surface::XdgSurface) {
    let (surface, x, _) = pair.window();
    let (_, b) = pair.buffer(true);
    surface.attach(Some(&b), 0, 0);
    surface.commit();
    assert!(pair.turn());
    let id = shown(pair);
    active(pair, id, true);
    (id, x)
}

fn active(pair: &mut Pair, id: u32, active: bool) {
    pair.server.input(Host::State {
        id,
        size: None,
        active,
        maximized: false,
        fullscreen: false,
        asleep: false,
        scale: 120,
        room: fc_wire::Rect::default(),
    });
}

fn shown(pair: &mut Pair) -> u32 {
    pair.server
        .drain()
        .find_map(|p| {
            if let Guest::Show { id, .. } = p {
                Some(id)
            } else {
                None
            }
        })
        .unwrap()
}

fn popup(
    pair: &mut Pair,
    parent: &xdg_surface::XdgSurface,
    anchor: i32,
    serial: u32,
) -> (
    wl_surface::WlSurface,
    xdg_surface::XdgSurface,
    xdg_popup::XdgPopup,
) {
    let surface = pair.surface();
    let q = pair.queue.handle();
    let shell = pair.client.shell.as_ref().unwrap();
    let pos = shell.create_positioner(&q, ());
    pos.set_size(4, 4);
    pos.set_anchor_rect(2, 2, anchor, anchor);
    let x = shell.get_xdg_surface(&surface, &q, ());
    let popup = x.get_popup(Some(parent), &pos, &q, ());
    popup.grab(pair.client.selection.seat.as_ref().unwrap(), serial);
    surface.commit();
    assert!(pair.turn());
    (surface, x, popup)
}

fn menu(
    pair: &mut Pair,
    parent: &xdg_surface::XdgSurface,
) -> (
    u32,
    wl_surface::WlSurface,
    xdg_surface::XdgSurface,
    xdg_popup::XdgPopup,
) {
    let (surface, x, role) = popup(pair, parent, 1, 1);
    let (_, b) = pair.buffer(true);
    surface.attach(Some(&b), 0, 0);
    surface.commit();
    assert!(pair.turn());
    (shown(pair), surface, x, role)
}

#[test]
fn a_dismissed_menu_releases_a_buffer_already_in_flight() {
    let mut pair = Pair::new();
    let (id, parent) = mapped(&mut pair);
    let (_, surface, _, _) = menu(&mut pair, &parent);
    let before = pair.client.released;
    let (_, b) = pair.buffer(true);
    surface.attach(Some(&b), 0, 0);
    surface.commit();
    active(&mut pair, id, false);
    assert!(pair.turn());
    assert_eq!(pair.client.dismissed, 1);
    assert_eq!(pair.client.released, before + 1);
}

#[test]
fn switching_windows_releases_the_first_menu_before_the_second_grab() {
    let mut pair = Pair::new();
    let (b, second) = mapped(&mut pair);
    let (a, first) = mapped(&mut pair);
    menu(&mut pair, &first);
    active(&mut pair, b, true);
    active(&mut pair, a, false);
    menu(&mut pair, &second);
    assert_eq!(pair.client.dismissed, 1);
}

#[test]
fn a_submenu_of_a_dismissed_menu_closes_immediately() {
    let mut pair = Pair::new();
    let (id, parent) = mapped(&mut pair);
    let (_, _, x, _) = menu(&mut pair, &parent);
    active(&mut pair, id, false);
    popup(&mut pair, &x, 1, 1);
    assert_eq!(pair.client.dismissed, 2);
}

#[test]
fn a_grab_with_no_input_serial_gets_popup_done() {
    let mut pair = Pair::new();
    let (_, parent) = mapped(&mut pair);
    popup(&mut pair, &parent, 1, 0);
    assert_eq!(pair.client.dismissed, 1);
}

#[test]
fn a_menu_can_be_anchored_at_a_single_point() {
    let mut pair = Pair::new();
    let (_, parent) = mapped(&mut pair);
    popup(&mut pair, &parent, 0, 1);
    assert_eq!(pair.client.dismissed, 0);
}

#[test]
fn a_still_pointer_can_click_the_window_after_its_menu_closes() {
    let mut pair = Pair::new();
    let (_, parent) = mapped(&mut pair);
    let (id, _, _, role) = menu(&mut pair, &parent);
    pair.client
        .selection
        .seat
        .as_ref()
        .unwrap()
        .get_pointer(&pair.queue.handle(), ());
    assert!(pair.turn());
    pair.server.input(Host::Move { id, x: 1., y: 1. });
    assert!(pair.turn());
    role.destroy();
    assert!(pair.turn());
    pair.server.input(Host::Button {
        button: 272,
        down: true,
    });
    assert!(pair.turn());
    assert_ne!(pair.client.selection.button, 0);
}
