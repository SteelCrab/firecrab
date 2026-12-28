use podbag_ui::winit::keyboard::{KeyCode::*, NativeKeyCode, PhysicalKey};

// Linux input-event-codes.h numbers. Rows are consecutive in the AT keyboard's scan order.
pub(super) fn evdev(key: PhysicalKey) -> Option<u32> {
    let key = match key {
        PhysicalKey::Code(code) => code,
        PhysicalKey::Unidentified(NativeKeyCode::MacOS(0x66)) => return Some(123),
        PhysicalKey::Unidentified(NativeKeyCode::MacOS(0x68)) => return Some(122),
        PhysicalKey::Unidentified(NativeKeyCode::Xkb(raw)) if (1..200).contains(&raw) => {
            return Some(raw);
        }
        _ => return None,
    };
    const ROWS: &[(u32, &[podbag_ui::winit::keyboard::KeyCode])] = &[
        (
            1,
            &[
                Escape, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
                Digit0, Minus, Equal, Backspace,
            ],
        ),
        (
            15,
            &[
                Tab,
                KeyQ,
                KeyW,
                KeyE,
                KeyR,
                KeyT,
                KeyY,
                KeyU,
                KeyI,
                KeyO,
                KeyP,
                BracketLeft,
                BracketRight,
                Enter,
            ],
        ),
        (
            29,
            &[
                ControlLeft,
                KeyA,
                KeyS,
                KeyD,
                KeyF,
                KeyG,
                KeyH,
                KeyJ,
                KeyK,
                KeyL,
                Semicolon,
                Quote,
                Backquote,
            ],
        ),
        (
            42,
            &[
                ShiftLeft, Backslash, KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM, Comma, Period,
                Slash, ShiftRight,
            ],
        ),
        (
            55,
            &[
                NumpadMultiply,
                AltLeft,
                Space,
                CapsLock,
                F1,
                F2,
                F3,
                F4,
                F5,
                F6,
                F7,
                F8,
                F9,
                F10,
            ],
        ),
        (
            69,
            &[
                NumLock,
                ScrollLock,
                Numpad7,
                Numpad8,
                Numpad9,
                NumpadSubtract,
                Numpad4,
                Numpad5,
                Numpad6,
                NumpadAdd,
                Numpad1,
                Numpad2,
                Numpad3,
                Numpad0,
                NumpadDecimal,
            ],
        ),
        (
            85,
            &[
                Lang5,
                IntlBackslash,
                F11,
                F12,
                IntlRo,
                Lang3,
                Lang4,
                Convert,
                KanaMode,
                NonConvert,
            ],
        ),
        (
            96,
            &[
                NumpadEnter,
                ControlRight,
                NumpadDivide,
                PrintScreen,
                AltRight,
            ],
        ),
        (
            102,
            &[
                Home, ArrowUp, PageUp, ArrowLeft, ArrowRight, End, ArrowDown, PageDown, Insert,
                Delete,
            ],
        ),
        (
            113,
            &[
                AudioVolumeMute,
                AudioVolumeDown,
                AudioVolumeUp,
                Power,
                NumpadEqual,
            ],
        ),
        (119, &[Pause]),
        (
            121,
            &[
                NumpadComma,
                Lang1,
                Lang2,
                IntlYen,
                SuperLeft,
                SuperRight,
                ContextMenu,
            ],
        ),
        (
            163,
            &[
                MediaTrackNext,
                MediaPlayPause,
                MediaTrackPrevious,
                MediaStop,
            ],
        ),
        (
            183,
            &[F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24],
        ),
    ];
    row(key, ROWS)
}

fn row<T: PartialEq>(key: T, rows: &[(u32, &[T])]) -> Option<u32> {
    rows.iter().find_map(|(start, keys)| {
        keys.iter()
            .position(|k| *k == key)
            .map(|i| start + i as u32)
    })
}

pub(super) fn named(name: podbag_ui::winit::keyboard::NamedKey) -> Option<u32> {
    use podbag_ui::winit::keyboard::NamedKey::*;
    Some(match name {
        Escape => 1,
        Backspace => 14,
        Tab => 15,
        Enter => 28,
        Control => 29,
        Shift => 42,
        Alt => 56,
        CapsLock => 58,
        NumLock => 69,
        ScrollLock => 70,
        ZenkakuHankaku => 85,
        Katakana => 90,
        Hiragana => 91,
        Convert => 92,
        KanaMode | HiraganaKatakana => 93,
        NonConvert => 94,
        PrintScreen => 99,
        AltGraph => 100,
        Home => 102,
        ArrowUp => 103,
        PageUp => 104,
        ArrowLeft => 105,
        ArrowRight => 106,
        End => 107,
        ArrowDown => 108,
        PageDown => 109,
        Insert => 110,
        Delete => 111,
        AudioVolumeMute => 113,
        AudioVolumeDown => 114,
        AudioVolumeUp => 115,
        Pause => 119,
        HangulMode => 122,
        HanjaMode => 123,
        Super => 125,
        ContextMenu => 127,
        _ => {
            return row(
                name,
                &[
                    (59, &[F1, F2, F3, F4, F5, F6, F7, F8, F9, F10]),
                    (87, &[F11, F12]),
                    (
                        163,
                        &[
                            MediaTrackNext,
                            MediaPlayPause,
                            MediaTrackPrevious,
                            MediaStop,
                        ],
                    ),
                    (
                        183,
                        &[F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24],
                    ),
                ],
            );
        }
    })
}

pub(super) fn us(code: u32) -> Option<(char, char)> {
    let (start, plain, shift) = match code {
        2..=13 => (2, "1234567890-=", "!@#$%^&*()_+"),
        16..=27 => (16, "qwertyuiop[]", "QWERTYUIOP{}"),
        30..=41 => (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        43..=53 => (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
        57 => (57, " ", " "),
        _ => return None,
    };
    let i = (code - start) as usize;
    Some((plain.as_bytes()[i].into(), shift.as_bytes()[i].into()))
}
