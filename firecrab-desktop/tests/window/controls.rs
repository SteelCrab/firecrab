use super::*;

#[test]
fn the_title_switch_ignores_the_second_click_and_keeps_focus() {
    let (mock, mut w) = in_language(Mock::sample(), false);
    let power = Id::of("title-power");
    assert!(w.hitbox(Id::of("stop")).is_none());
    assert_eq!(w.texts().iter().filter(|t| *t == "Chat").count(), 1);
    w.click_id(power);
    w.click_id(power);
    assert_eq!(mock.asked(), [Action::Stop("1".into())]);
    assert_eq!(w.focused(), Some(power));
    w.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(mock.asked().last(), Some(&Action::Start("1".into())));
}

#[test]
fn both_chat_controls_return_from_manage_to_the_chosen_sandbox() {
    let (_, mut w) = in_language(Mock::interactive(), false);
    w.resize(1100., 900.);
    for shortcut in [true, false] {
        w.click_id(Id::of(("manage", "container")));
        if shortcut {
            w.press_key(KeyPress::shortcut('j'));
        } else {
            w.click_id(Id::of("chat-toggle"));
        }
        assert!(w.hitbox(Id::of("chat-title")).is_some());
        w.click_id(Id::of("chat-toggle"));
        assert!(w.hitbox(Id::of("chat-title")).is_none());
    }
}

fn context(w: &mut Window, vm: &str) -> Point {
    let row = w.hitbox(Id::of(("vm", vm))).unwrap();
    let at = Point::new(row.x + 26., row.y + 11.);
    w.right_click(at);
    at
}

#[test]
fn a_secondary_press_opens_at_the_pointer_without_choosing_the_target() {
    let (mock, mut w) = in_language(Mock::sample(), false);
    for width in [1000., 735.] {
        w.resize(width, 710.);
        let focus = w.focused();
        let at = context(&mut w, "2");
        let paper = w.hitbox(Id::of(("vm", "2")).with("menu")).unwrap();
        assert_eq!((paper.x, paper.y), (at.x, at.y));
        assert!(w.shows("Ubuntu 26.04"));
        w.press_key(KeyPress::named(NamedKey::Escape));
        assert_eq!(w.focused(), focus);
        assert!(mock.asked().is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn control_click_on_a_mac_keeps_the_selected_sandbox() {
    let (_, mut w) = in_language(Mock::sample(), false);
    let row = Id::of(("vm", "2"));
    let at = w.hitbox(row).unwrap();
    let pos = Point::new(at.x + 32., at.y + 14.);
    w.input(Synthetic::Modifiers(ModifiersState::CONTROL));
    w.click(pos);
    w.input(Synthetic::Modifiers(ModifiersState::empty()));
    let menu = w.hitbox(row.with("menu")).unwrap();
    assert_eq!((menu.x, menu.y), (pos.x, pos.y));
    assert!(w.shows("Ubuntu 26.04"));
}

#[test]
fn a_keyboard_menu_on_either_layout_can_put_the_cursor_in_cpu() {
    for width in [1000., 735.] {
        let (_, mut w) = in_language(Mock::sample(), false);
        w.resize(width, 710.);
        let row = Id::of(("vm", "2"));
        for _ in 0..50 {
            if w.focused() == Some(row) {
                break;
            }
            w.tab();
        }
        assert_eq!(w.focused(), Some(row));
        w.press_key(KeyPress::named(NamedKey::F10).with_mods(ModifiersState::SHIFT));
        assert!(w.hitbox(Id::of("menu-start")).is_some());
        w.press_key(KeyPress::named(NamedKey::Escape));
        assert_eq!(w.focused(), Some(row));
        w.press_key(KeyPress::named(NamedKey::ContextMenu));
        for key in [NamedKey::End, NamedKey::ArrowUp, NamedKey::Enter] {
            w.press_key(KeyPress::named(key));
        }
        assert_eq!(w.focused(), Some(Id::of(("edit-group", 0_usize))));
    }
}

#[test]
fn changing_the_list_closes_rename_and_never_targets_a_different_row() {
    for remove in [true, false] {
        let (mock, mut w) = in_language(Mock::sample(), false);
        context(&mut w, "2");
        w.click_id(Id::of("menu-rename"));
        w.press_key(KeyPress::char("dev"));
        w.press_key(KeyPress::named(NamedKey::Enter));
        assert!(w.shows("This name is taken."));
        w.press_key(KeyPress::shortcut('a'));
        w.press_key(KeyPress::char("unused"));
        let mut changed = mock.snapshot().unwrap();
        if remove {
            changed.vms.remove(1);
        } else {
            let mut vm = changed.vms[0].clone();
            vm.id = "new".into();
            vm.name = "other".into();
            changed.vms.push(vm);
        }
        w.message(Msg::Snapshot(Ok(changed)));
        assert!(w.hitbox(Id::of("sandbox-rename")).is_none());
        w.press_key(KeyPress::named(NamedKey::Enter));
        assert_eq!(mock.snapshot().unwrap().vms[1].name, "legacy");
    }
}

#[test]
fn the_picker_tracks_the_vm_and_closes_when_the_row_is_gone() {
    let (mock, mut w) = open(Mock::sample());
    context(&mut w, "2");
    w.click_id(Id::of(("sandbox-icon", "2")).with("change"));
    let picker = Id::of(("vm", "2")).with("icons");
    let y = w.hitbox(picker).unwrap().y;
    let mut snap = mock.snapshot().unwrap();
    snap.vms.swap(0, 1);
    w.message(Msg::Snapshot(Ok(snap.clone())));
    assert!(w.hitbox(picker).unwrap().y < y);
    snap.vms.remove(0);
    w.message(Msg::Snapshot(Ok(snap)));
    assert!(w.hitbox(picker).is_none());
}

#[test]
fn the_podbag_panel_waits_for_a_click_before_and_after_installation() {
    for id in ["1", "3"] {
        let (_, mut h) = in_language(Mock::sample(), false);
        h.click_id(Id::of(("vm", id)));
        h.click_id(Id::of((
            "section",
            firecrab_desktop::nav::Section::Containers,
        )));
        let about = Id::of(("engine", id)).with("about");
        let step = Id::of(("film-step", "podbag", 0_usize));
        assert!(h.hitbox(step).is_none());
        h.click_id(about);
        assert!(h.hitbox(step).is_some());
        h.click_id(about);
        assert!(h.hitbox(step).is_none());
        h.click_id(about);
        assert!(h.hitbox(step).is_some());
    }
}
