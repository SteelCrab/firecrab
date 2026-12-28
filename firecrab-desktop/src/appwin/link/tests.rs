use super::*;
use fc_wire::{MAX_PASTE, MAX_POPUPS, MAX_WINDOWS, VERSION};

fn window(id: u32) -> Guest {
    Guest::Window {
        id,
        title: "Demo".into(),
        app: "Example".into(),
        parent: None,
        frame: false,
        min: Size::default(),
        max: Size::default(),
    }
}
fn popup(id: u32) -> Guest {
    Guest::Popup {
        id,
        parent: 1,
        x: -10,
        y: 10,
        w: 60,
        h: 40,
    }
}
fn show(id: u32, w: u16, h: u16) -> Guest {
    Guest::Show {
        id,
        seq: 9,
        pw: w,
        ph: h,
        w,
        h,
    }
}
fn sandbox(packets: impl IntoIterator<Item = Guest>) -> Vec<u8> {
    let mut bytes = vec![];
    for packet in std::iter::once(Guest::Hello { version: VERSION }).chain(packets) {
        packet.write(&mut bytes).unwrap();
    }
    bytes
}
fn read(bytes: &[u8]) -> Result<Vec<Frame>, Failure> {
    let mut stream = Stream::default();
    let mut input = bytes;
    let mut frames = vec![];
    loop {
        match stream.read(&mut input)? {
            Message::Picture(frame) => frames.push(frame),
            Message::End => return Ok(frames),
            Message::Control(_) => {}
        }
    }
}

#[test]
fn a_fake_sandbox_opens_resizes_and_closes_a_menu_and_a_window() {
    let bytes = sandbox([
        window(1),
        show(1, 80, 60),
        popup(2),
        Guest::Rect {
            id: 2,
            x: 0,
            y: 0,
            w: 60,
            h: 40,
            bgra: vec![12; 60 * 40 * 4],
        },
        show(2, 60, 40),
        Guest::Gone { id: 2 },
        show(1, 130, 100),
        Guest::Gone { id: 1 },
        Guest::Ended {
            code: Some(0),
            lines: vec![],
        },
    ]);
    let frames = read(&bytes).unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[1].patches[0].data()[0], 12);
    assert_eq!(frames[2].size, Size { w: 130, h: 100 });
    assert!(matches!(
        read(&bytes[..bytes.len() - 1]),
        Err(Failure::Broken)
    ));
    assert!(matches!(read(&sandbox([popup(3)])), Err(Failure::Broken)));
    assert!(matches!(
        read(&sandbox([Guest::Hello { version: VERSION }])),
        Err(Failure::Broken)
    ));
    assert!(matches!(
        read(&bytes[sandbox([]).len()..]),
        Err(Failure::Broken)
    ));
}

#[test]
fn too_many_windows_or_too_many_pixels_stop_the_reader() {
    let windows = (1..=MAX_WINDOWS as u32 + 1).map(window);
    assert!(matches!(read(&sandbox(windows)), Err(Failure::Limit)));
    let popups = std::iter::once(window(1)).chain((2..=MAX_POPUPS as u32 + 2).map(popup));
    assert!(matches!(read(&sandbox(popups)), Err(Failure::Limit)));
    let huge = (1..=5).flat_map(|id| [window(id), show(id, 8000, 4000)]);
    assert!(matches!(read(&sandbox(huge)), Err(Failure::Limit)));
    for (w, h) in [(8193_u16, 1_u16), (8192, 4100)] {
        let mut data = sandbox([window(1), show(1, 1, 1)]);
        let end = data.len();
        data[end - 8..end - 6].copy_from_slice(&w.to_le_bytes());
        data[end - 6..end - 4].copy_from_slice(&h.to_le_bytes());
        assert!(matches!(read(&data), Err(Failure::Limit)));
    }
}

#[test]
fn impossible_positions_tiles_and_lengths_fail_before_drawing() {
    let mut data = sandbox([window(1), popup(2)]);
    let i = data.windows(3).position(|s| s == b"-10").unwrap();
    data.splice(i..i + 3, b"32769".iter().copied());
    let start = sandbox([window(1)]).len();
    let len = (data.len() - start - 4) as u32;
    data[start..start + 4].copy_from_slice(&len.to_le_bytes());
    assert!(matches!(read(&data), Err(Failure::Limit)));
    let mut data = sandbox([
        window(1),
        Guest::Rect {
            id: 1,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            bgra: vec![1; 4],
        },
    ]);
    data[start + 13..start + 15].copy_from_slice(&257u16.to_le_bytes());
    assert!(matches!(read(&data), Err(Failure::Limit)));
    assert!(matches!(read(&u32::MAX.to_le_bytes()), Err(Failure::Limit)));
    assert!(matches!(read(&0u32.to_le_bytes()), Err(Failure::Broken)));
}

#[test]
fn a_paste_limit_is_shared_by_all_its_chunks() {
    let mut stream = Stream::default();
    stream.read(&mut sandbox([]).as_slice()).unwrap();
    let mut data = Vec::new();
    let size = MAX_PASTE / 128;
    Guest::Data {
        aborted: false,
        serial: 8,
        last: false,
        bytes: vec![0; size],
    }
    .write(&mut data)
    .unwrap();
    for _ in 0..128 {
        stream.read(&mut data.as_slice()).unwrap();
    }
    assert!(matches!(
        stream.read(&mut data.as_slice()),
        Err(Failure::Limit)
    ));
}

#[test]
fn a_move_is_joined_only_with_a_move_to_the_same_window() {
    let writer = Writer::default();
    let motion = |id, x| Host::Move { id, x, y: 0. };
    for packet in [
        motion(3, 1.),
        motion(3, 2.),
        Host::Leave {},
        motion(3, 4.),
        motion(4, 5.),
    ] {
        writer.send(packet).unwrap();
    }
    writer.close();
    let mut bytes = Vec::new();
    writer.write(&mut bytes).unwrap();
    let mut input = &*bytes;
    for packet in [motion(3, 2.), Host::Leave {}, motion(3, 4.), motion(4, 5.)] {
        assert_eq!(Host::read(&mut input).unwrap(), packet);
    }
    assert!(input.is_empty());
}

#[test]
fn a_full_queue_can_replace_its_last_motion_but_times_out_on_another_packet() {
    let writer = Writer::default();
    let motion = |x| Host::Move { id: 3, x, y: 4. };
    writer.send(motion(1.)).unwrap();
    {
        let mut q = writer.0.0.lock().unwrap();
        let rest = MAX_PACKET - q.bytes;
        q.items.push_front((None, vec![0; rest]));
        q.bytes = MAX_PACKET;
    }
    assert_eq!(writer.enqueue(motion(2.), Duration::ZERO), Ok(()));
    assert_eq!(
        writer.enqueue(Host::Leave {}, Duration::ZERO),
        Err(Failure::NoAnswer)
    );
    let q = writer.0.0.lock().unwrap();
    assert_eq!(q.bytes, MAX_PACKET);
    assert_eq!(
        Host::read(&q.items.back().unwrap().1[..]).unwrap(),
        motion(2.)
    );
}
