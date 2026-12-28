use super::*;
use podbag_ui::winit::keyboard::{KeyCode, NativeKeyCode, PhysicalKey};

fn stroke(code: u32, base: char, text: &str) -> Stroke<'_> {
    Stroke {
        code,
        base: Some(base),
        logical: one(text),
        text: Some(text),
        ..Default::default()
    }
}

fn down(code: u32) -> Host {
    Host::Key { code, down: true }
}

#[test]
fn us_keys_only_send_a_new_layout_when_a_symbol_changes() {
    let mut keys = Keys::default();
    assert_eq!(keys.press(stroke(30, 'a', "a")).packets, [down(30)]);
    keys.release(30);
    keys.modifiers(ModifiersState::SHIFT);
    assert_eq!(keys.press(stroke(30, 'a', "A")).packets, [down(30)]);
    keys.release(30);
    keys.modifiers(ModifiersState::empty());
    for (code, base, text) in [
        (16, 'a', "a"),
        (21, 'z', "z"),
        (30, 'ф', "ф"),
        (31, 'ㄴ', "ㄴ"),
        (32, 'し', "し"),
    ] {
        let result = keys.press(stroke(code, base, text));
        assert!(
            matches!(result.packets.as_slice(),[Host::Layout {keys},Host::Key{code:c,down:true}] if *c==code && keys.iter().any(|k| k.0==code && k.1==Some(base)))
        );
        keys.release(code);
        assert_eq!(keys.press(stroke(code, base, text)).packets, [down(code)]);
        keys.release(code);
    }
}

#[test]
fn neither_caps_lock_nor_a_shortcut_rewrites_the_layout() {
    let mut keys = Keys::default();
    keys.locks(true, false);
    assert_eq!(keys.press(stroke(30, 'a', "A")).packets, [down(30)]);
    keys.blur();
    keys.locks(false, false);
    keys.modifiers(ModifiersState::CONTROL);
    assert_eq!(keys.press(stroke(46, 'с', "с")).packets, [down(46)]);
    assert!(keys.layout.is_empty());
}

#[test]
fn option_signs_and_altgr_are_levels_but_option_letters_are_shortcuts() {
    for mac in [false, true] {
        let mut keys = Keys {
            mac,
            ..Default::default()
        };
        keys.modifiers(ModifiersState::ALT);
        keys.press(Stroke {
            code: 100,
            graph: !mac,
            ..Default::default()
        });
        let input = keys.press(stroke(38, 'l', "@"));
        assert!(keys.sent.level3 && !keys.sent.alt);
        assert_eq!(keys.layout[&38][2], Some('@'));
        assert_eq!(input.packets.last(), Some(&down(38)));
        keys.release(38);
        if mac {
            assert_eq!(keys.press(stroke(31, 's', "ß")).packets, [down(31)]);
            assert!(keys.sent.alt);
        } else {
            keys.modifiers(ModifiersState::SHIFT | ModifiersState::ALT);
            keys.press(stroke(38, 'l', "Ł"));
            assert_eq!(keys.layout[&38][3], Some('Ł'));
        }
    }
}

#[test]
fn terminal_command_v_adds_shift_only_for_the_paste() {
    let mut keys = Keys {
        mac: true,
        terminal: true,
        ..Default::default()
    };
    keys.modifiers(ModifiersState::SUPER);
    assert_eq!(
        keys.press(Stroke {
            code: 125,
            ..Default::default()
        })
        .packets,
        [down(29)]
    );
    let input = keys.press(stroke(47, 'v', "v"));
    assert!(input.paste);
    assert!(keys.sent.ctrl && keys.sent.shift && !keys.sent.logo);
    keys.release(47);
    assert!(!keys.sent.shift);
    assert_eq!(keys.press(stroke(17, 'w', "w")).action, Some(Action::Close));
    assert_eq!(keys.press(stroke(16, 'q', "q")).action, Some(Action::Quit));
    assert!(keys.press(stroke(15, '\t', "\t")).packets.is_empty());
    keys.blur();
    keys.modifiers(ModifiersState::SHIFT);
    assert!(
        keys.press(Stroke {
            code: 110,
            ..Default::default()
        })
        .paste
    );
}

#[test]
fn composition_sends_just_the_result_and_blur_releases_remaining_input() {
    let mut keys = Keys::default();
    assert!(
        keys.press(Stroke {
            code: 40,
            dead: true,
            ..Default::default()
        })
        .packets
        .is_empty()
    );
    assert_eq!(
        keys.press(stroke(18, 'e', "é")).packets,
        [Host::Commit { text: "é".into() }]
    );
    assert!(keys.release(18).is_empty());
    keys.press(stroke(46, 'c', "c"));
    keys.button(272, true);
    assert!(keys.dragging());
    assert_eq!(
        keys.blur(),
        [
            Host::Key {
                code: 46,
                down: false
            },
            Host::Button {
                button: 272,
                down: false
            }
        ]
    );
    assert!(keys.blur().is_empty());
}

#[test]
fn korean_and_japanese_keys_have_physical_codes() {
    for (key, code) in [
        (KeyCode::Lang1, 122),
        (KeyCode::Lang2, 123),
        (KeyCode::KanaMode, 93),
        (KeyCode::Convert, 92),
        (KeyCode::IntlYen, 124),
        (KeyCode::IntlRo, 89),
        (KeyCode::KeyC, 46),
    ] {
        assert_eq!(code::evdev(PhysicalKey::Code(key)), Some(code));
    }
    for (raw, code) in [(0x66, 123), (0x68, 122)] {
        assert_eq!(
            code::evdev(PhysicalKey::Unidentified(NativeKeyCode::MacOS(raw))),
            Some(code)
        );
    }
}

#[test]
fn azerty_command_a_does_not_quit_the_application() {
    let mut keys = Keys {
        mac: true,
        ..Default::default()
    };
    keys.modifiers(ModifiersState::SUPER);
    assert_eq!(keys.press(stroke(16, 'a', "a")).action, None);
    assert_eq!(keys.press(stroke(30, 'q', "q")).action, Some(Action::Quit));
}

#[test]
fn a_different_letter_in_the_us_v_position_does_not_unlock_the_clipboard() {
    let mut keys = Keys::default();
    keys.modifiers(ModifiersState::CONTROL);
    assert!(!keys.press(stroke(47, 'k', "k")).paste);
    assert!(keys.press(stroke(52, 'v', "v")).paste);
}

#[test]
fn a_dead_key_before_shift_does_not_replace_the_shifted_level() {
    let mut keys = Keys::default();
    keys.press(Stroke {
        code: 40,
        dead: true,
        ..Default::default()
    });
    keys.modifiers(ModifiersState::SHIFT);
    keys.press(Stroke {
        code: 42,
        ..Default::default()
    });
    let input = keys.press(stroke(18, 'e', "É"));
    assert_eq!(input.packets, [Host::Commit { text: "É".into() }]);
    assert!(keys.layout.is_empty());
}

#[test]
fn option_stays_alt_for_a_sign_already_on_the_layout() {
    let mut keys = Keys {
        mac: true,
        ..Default::default()
    };
    keys.press(stroke(17, '@', "@"));
    keys.release(17);
    keys.modifiers(ModifiersState::ALT);
    let action = keys.press(stroke(38, 'l', "@"));
    assert_eq!(action.packets, [down(38)]);
    assert!(keys.sent.alt && !keys.sent.level3);
}

#[test]
fn a_native_drag_consuming_the_release_cannot_leave_a_button_down() {
    let mut keys = Keys::default();
    let left = |down| Some(Host::Button { button: 272, down });
    assert_eq!(keys.button(272, true), left(true));
    assert_eq!(keys.button(272, false), left(false));
    assert_eq!(keys.button(272, false), None);
    assert_eq!(keys.button(272, true), left(true));
}

#[test]
fn linux_corrects_both_locks_before_sending_the_first_key() {
    let mut keys = Keys {
        infer: true,
        ..Default::default()
    };
    let key = |code, logical| Stroke {
        code,
        logical,
        ..Default::default()
    };
    let first = keys.press(key(79, Some('1')));
    assert!(matches!(
        &first.packets[..],
        [
            Host::Mods { num: true, .. },
            Host::Key {
                code: 79,
                down: true
            }
        ]
    ));
    keys.release(79);
    assert!(matches!(
        &keys.press(key(79, None)).packets[..],
        [
            Host::Mods { num: false, .. },
            Host::Key {
                code: 79,
                down: true
            }
        ]
    ));
    let caps = keys.press(stroke(30, 'a', "A"));
    assert!(matches!(
        &caps.packets[..],
        [
            Host::Mods { caps: true, .. },
            Host::Key {
                code: 30,
                down: true
            }
        ]
    ));
    keys.release(30);
    keys.modifiers(ModifiersState::SHIFT);
    assert!(matches!(
        &keys.press(stroke(30, 'a', "A")).packets[..],
        [
            Host::Mods { caps: false, .. },
            Host::Key {
                code: 30,
                down: true
            }
        ]
    ));
    keys.press(key(58, None));
    keys.press(key(69, None));
    assert!(!keys.mods.num && !keys.mods.caps);
}

#[test]
fn a_media_key_never_reaches_the_guest_composition_slots() {
    for code in 200..=247 {
        assert_eq!(
            code::evdev(PhysicalKey::Unidentified(NativeKeyCode::Xkb(code))),
            None
        );
    }
}

#[test]
fn a_named_key_at_a_letter_position_keeps_its_name_on_press_and_release() {
    let mut keys = Keys::default();
    let named = |name| Stroke {
        code: 41,
        named: Some(name),
        ..Default::default()
    };
    assert_eq!(
        keys.press(named(NamedKey::ZenkakuHankaku)).packets,
        [down(85)]
    );
    assert_eq!(
        keys.release(41),
        [Host::Key {
            code: 85,
            down: false
        }]
    );
    assert!(keys.press(named(NamedKey::Help)).packets.is_empty());
    assert!(keys.release(41).is_empty());
    for (name, code) in [
        (NamedKey::Escape, 1),
        (NamedKey::F1, 59),
        (NamedKey::F12, 88),
        (NamedKey::F24, 194),
        (NamedKey::MediaPlayPause, 164),
    ] {
        assert_eq!(keys.press(named(name)).packets, [down(code)]);
        assert_eq!(keys.release(41), [Host::Key { code, down: false }]);
    }
}
