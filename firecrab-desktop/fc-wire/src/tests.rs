use super::*;

const SIZE: Size = Size { w: 420, h: 300 };
const ROOM: Rect = Rect {
    x: -20,
    y: 5,
    w: 820,
    h: 600,
};

fn window(id: u32) -> Guest {
    Guest::Window {
        id,
        title: "Window".into(),
        app: "app".into(),
        parent: None,
        frame: true,
        min: SIZE,
        max: Size::default(),
    }
}

fn popup(id: u32) -> Guest {
    Guest::Popup {
        id,
        parent: 1,
        x: -2,
        y: 10,
        w: 20,
        h: 30,
    }
}

fn show(id: u32, pw: u16, ph: u16) -> Guest {
    Guest::Show {
        id,
        seq: 4,
        pw,
        ph,
        w: 10,
        h: 20,
    }
}

fn rect() -> Guest {
    Guest::Rect {
        id: 1,
        x: 2,
        y: 0,
        w: 4,
        h: 5,
        bgra: vec![90; 80],
    }
}

fn check<T: PartialEq + std::fmt::Debug>(
    p: T,
    bytes: Vec<u8>,
    read: impl Fn(&[u8]) -> io::Result<T>,
) {
    assert_eq!(read(&bytes).unwrap(), p);
    for n in 0..bytes.len() {
        assert!(read(&bytes[..n]).is_err(), "{p:?} cut at {n}");
        let mut changed = bytes.clone();
        for value in [0, 1, 128, 255, !bytes[n]] {
            changed[n] = value;
            // A mutation can also be a valid packet, for example another id.
            let _ = read(&changed);
        }
    }
}

#[test]
fn every_packet_survives_a_round_trip_and_no_cut_packet_is_accepted() {
    use Guest::*;
    for p in [
        Hello { version: 1 },
        window(1),
        popup(2),
        rect(),
        show(1, 20, 40),
        Gone { id: 2 },
        Ask {
            id: 1,
            what: What::Resize,
            edge: Some(Edge::TopRight),
        },
        Cursor {
            shape: "hidden".into(),
        },
        CursorPicture {
            w: 3,
            h: 1,
            hot_x: 1,
            hot_y: 0,
            scale: 2,
            bgra: vec![255; 12],
        },
        Field {
            on: true,
            id: 1,
            rect: ROOM,
            secret: false,
        },
        Copied {
            types: vec![Format::Text, Format::Png],
            serial: 1,
        },
        Want {
            serial: 1,
            format: Format::Text,
        },
        Data {
            serial: 1,
            last: true,
            aborted: true,
            bytes: vec![],
        },
        Data {
            aborted: false,
            serial: 1,
            last: false,
            bytes: vec![3, 4],
        },
        Ended {
            code: None,
            lines: vec!["끝".into()],
        },
    ] {
        let mut bytes = vec![];
        p.write(&mut bytes).unwrap();
        check(p, bytes, |s| Guest::read(s));
    }
    for p in [
        Host::Start {
            version: 1,
            dir: "run".into(),
            script: "true".into(),
            user: None,
        },
        Host::Screen {
            size: SIZE,
            scale: 150,
        },
        Host::State {
            id: 9,
            size: Some(SIZE),
            active: true,
            maximized: false,
            fullscreen: false,
            asleep: false,
            scale: 120,
            room: ROOM,
        },
        Host::Shut { id: 1 },
        Host::Seen { id: 1, seq: 2 },
        Host::Move {
            id: 1,
            x: 1.5,
            y: -2.0,
        },
        Host::Leave {},
        Host::Button {
            button: 272,
            down: true,
        },
        Host::Scroll {
            x: 2.5,
            y: 0.,
            steps_x: 120,
            steps_y: 0,
            end: false,
        },
        Host::Key {
            code: 12,
            down: false,
        },
        Host::Mods {
            shift: true,
            ctrl: true,
            alt: false,
            logo: true,
            level3: false,
            caps: false,
            num: true,
        },
        Host::Layout {
            keys: vec![(30, Some('a'), Some('A'), None, None)],
        },
        Host::Preedit {
            text: "가".into(),
            cursor: 3,
        },
        Host::Commit { text: "가".into() },
        Host::Offer {
            serial: 1,
            types: vec![Format::Png],
        },
        Host::Want {
            serial: 1,
            format: Format::Png,
        },
        Host::Refresh {},
        Host::Data {
            serial: 1,
            last: true,
            bytes: vec![],
        },
    ] {
        let mut bytes = vec![];
        p.write(&mut bytes).unwrap();
        check(p, bytes, |s| Host::read(s));
    }
}

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut v = ((body.len() + 1) as u32).to_le_bytes().to_vec();
    v.push(kind);
    v.extend(body);
    v
}

#[test]
fn readers_skip_unknown_packets_and_fields() {
    let mut data = frame(240, b"future");
    data.extend(frame(1, br#"{"extra":[{}],"version":1}"#));
    assert_eq!(
        Guest::read(&*data).unwrap(),
        Guest::Hello { version: VERSION }
    );
}

#[test]
fn impossible_lengths_tiles_and_pictures_are_rejected() {
    for bytes in [
        vec![0; 4],
        vec![255; 4],
        frame(1, &vec![0; MAX_CONTROL + 1]),
        frame(1, b"[1]"),
        frame(5, &[1; 17]),
        frame(13, &[1, 1, 1, 1, 3]),
        frame(4, &[255; 20]),
        frame(9, &[0; 9]),
    ] {
        assert!(Guest::read(&*bytes).is_err());
    }
    let mut bytes = vec![];
    rect().write(&mut bytes).unwrap();
    for w in [0, 1, 5, 257, u16::MAX] {
        bytes[13..15].copy_from_slice(&w.to_le_bytes());
        assert!(Guest::read(&*bytes).is_err());
    }
    for p in [
        show(1, 8193, 2),
        show(1, 1, 0),
        show(1, 8192, 5000),
        popup(1),
    ] {
        assert!(p.write(io::sink()).is_err());
    }
    let mut limits = Limits::default();
    limits.check(&window(1)).unwrap();
    limits.check(&rect()).unwrap();
    assert!(limits.check(&show(1, 5, 10)).is_err());
}

#[test]
fn a_popup_needs_a_live_parent_and_each_kind_has_its_own_limit() {
    let mut limits = Limits::default();
    limits.check(&window(1)).unwrap();
    limits.check(&Guest::Gone { id: 1 }).unwrap();
    assert!(limits.check(&popup(2)).is_err());
    for id in 1..=32 {
        limits.check(&window(id)).unwrap();
    }
    limits.check(&window(1)).unwrap();
    assert!(limits.check(&window(33)).is_err());
    for id in 100..164 {
        limits.check(&popup(id)).unwrap();
    }
    assert!(limits.check(&popup(164)).is_err());
}

#[test]
fn a_large_paste_or_a_group_of_large_pictures_cannot_exhaust_memory() {
    let mut limits = Limits::default();
    for id in 1..=4 {
        limits.check(&window(id)).unwrap();
        limits.check(&show(id, 8000, 4000)).unwrap();
    }
    limits.check(&window(5)).unwrap();
    assert!(limits.check(&show(5, 1, 1)).is_err());
    let chunk = Guest::Data {
        aborted: false,
        serial: 9,
        last: false,
        bytes: vec![0; 512 * 1024],
    };
    for _ in 0..128 {
        limits.check(&chunk).unwrap();
    }
    assert!(limits.check(&chunk).is_err());
}

#[test]
fn driver_messages_cannot_be_confused_with_reports() {
    let report = Report::Ended {
        code: Some(1),
        lines: vec!["\nfc: ".into()],
    };
    let mut bytes = vec![];
    report.write(&mut bytes).unwrap();
    let line = String::from_utf8(bytes).unwrap();
    assert_eq!(line.lines().count(), 1);
    assert!(Report::parse(&line) == Some(report));
    assert!(Report::parse(line.trim_start_matches(PREFIX)).is_none());
}

#[test]
fn short_binary_bodies_are_distinct_from_the_end_of_a_stream() {
    for (kind, len) in [(36, 8), (37, 12), (13, 5)] {
        let p = frame(kind, &vec![0; len - 1]);
        assert_eq!(
            Host::read(p.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn an_interrupted_copy_has_an_explicit_last_packet() {
    let mut bytes = vec![];
    Guest::Data {
        serial: 3,
        last: true,
        aborted: false,
        bytes: vec![],
    }
    .write(&mut bytes)
    .unwrap();
    bytes[9] = 2;
    assert!(Guest::read(&*bytes).is_ok());
    assert!(Host::read(&*bytes).is_err());
    bytes[9] = 3;
    assert!(Guest::read(&*bytes).is_err());
}

#[test]
fn a_request_for_fresh_pictures_is_a_bounded_control_packet() {
    let packet = frame(47, b"{}");
    assert!(Host::read(&*packet).is_ok());
    let mut too_large = vec![b' '; MAX_CONTROL + 1];
    too_large[..2].copy_from_slice(b"{}");
    assert!(Host::read(&*frame(47, &too_large)).is_err());
}

#[test]
fn aborted_copies_must_be_empty_final_packets_and_end_their_serial() {
    let mut limits = Limits::default();
    let data = |serial, last, aborted, bytes| Guest::Data {
        serial,
        last,
        aborted,
        bytes,
    };
    assert!(data(1, false, true, vec![]).write(io::sink()).is_err());
    assert!(data(1, true, true, vec![1]).write(io::sink()).is_err());
    limits.check(&data(1, false, false, vec![1])).unwrap();
    limits.check(&data(1, true, true, vec![])).unwrap();
    limits.check(&data(2, true, false, vec![1])).unwrap();
}
