use super::*;

#[test]
fn empty_preedit_does_not_lose_or_repeat_a_korean_or_japanese_commit() {
    for text in ["한글", "にほんご"] {
        let mut field = Field::default();
        assert!(field.input(Ime::Enabled).is_empty());
        assert_eq!(
            field.input(Ime::Preedit(text.into(), Some((3, 3)))),
            [Host::Preedit {
                text: text.into(),
                cursor: 3
            }]
        );
        assert!(field.composing);
        assert_eq!(
            field.input(Ime::Preedit(String::new(), None)),
            [Host::Preedit {
                text: String::new(),
                cursor: -1
            }]
        );
        assert_eq!(
            field.input(Ime::Commit(text.into())),
            [Host::Commit { text: text.into() }]
        );
        assert!(!field.composing);
        field.secret = true;
        assert!(field.input(Ime::Commit(text.into())).is_empty());
        assert!(field.input(Ime::Preedit(text.into(), None)).is_empty());
    }
}

#[test]
fn a_large_commit_is_split_only_between_characters() {
    let text = "글\0".repeat(30000);
    let mut joined = String::new();
    for packet in Field::default().input(Ime::Commit(text.clone())) {
        packet.write(std::io::sink()).unwrap();
        if let Host::Commit { text } = packet {
            joined.push_str(&text);
        }
    }
    assert_eq!(joined, text);
}

#[test]
fn typing_and_focus_alone_never_authorize_a_paste() {
    let now = Instant::now();
    let mut access = Access::default();
    access.offer(None, true);
    assert!(access.read_until(1, now).is_none());
    access.offer(Some(now), true);
    assert!(access.read_until(1, now).is_none());
    assert!(access.read_until(2, now + GRACE).is_some());
    assert!(
        access
            .read_until(2, now + GRACE + Duration::from_nanos(1))
            .is_none()
    );
    access.blur();
    assert!(access.read_until(2, now).is_none());
}

#[test]
fn clipboard_data_needs_a_recent_copy_and_the_requested_serial() {
    let (jobs, receive) = mpsc::sync_channel(1);
    let mut clipboard = Clipboard {
        access: Access::default(),
        jobs,
        copying: None,
    };
    let types = [Format::Text];
    assert!(clipboard.copied(4, &types, true).is_none());
    clipboard.offer(None, true);
    assert!(clipboard.copied(4, &types, false).is_none());
    assert_eq!(
        clipboard.copied(4, &types, true),
        Some(Host::Want {
            serial: 4,
            format: Format::Text
        })
    );
    clipboard.data(6, true, false, vec![1]).unwrap();
    clipboard.data(4, false, false, vec![2]).unwrap();
    assert!(receive.try_recv().is_err());
    clipboard.data(4, true, false, vec![3]).unwrap();
    assert!(matches!(receive.try_recv(),Ok(Job::Copy(c)) if c.bytes == [2,3]));
    clipboard.copied(5, &types, true);
    clipboard.blur();
    clipboard.data(5, true, false, vec![1]).unwrap();
    assert!(receive.try_recv().is_err());
}

#[test]
fn a_large_png_header_does_not_allocate_a_large_picture() {
    let mut bytes = vec![];
    png::Encoder::new(&mut bytes, 65535, 65535)
        .write_header()
        .unwrap()
        .finish()
        .unwrap();
    assert!(png(&bytes).is_none());
}

#[test]
fn a_pending_focus_change_blocks_clipboard_requests_until_the_popup_has_focus() {
    let mut clipboard = Clipboard {
        access: Access::default(),
        jobs: mpsc::sync_channel(1).0,
        copying: None,
    };
    let now = Instant::now();
    clipboard.offer(Some(now), true);
    clipboard.suspend();
    assert!(clipboard.copied(8, &[Format::Text], true).is_none());
    assert!(clipboard.access.read_until(1, now).is_none());
    clipboard.resume();
    assert!(clipboard.access.read_until(1, now).is_some());
    clipboard.blur();
    assert!(clipboard.access.read_until(1, now).is_none());
}

#[test]
fn clicking_and_pasting_do_not_replace_a_local_file_selection() {
    let mut access = Access::default();
    let now = Instant::now();
    access.offer(None, true);
    let original = access.serial;
    access.offer(Some(now), false);
    access.offer(Some(now), false);
    assert_eq!(access.serial, original);
    assert!(access.read_until(original, now).is_some());
}

#[test]
fn only_the_latest_copy_is_written_even_if_an_older_transfer_is_pending() {
    let (jobs, receive) = mpsc::sync_channel(2);
    let mut board = Clipboard {
        access: Access::default(),
        jobs,
        copying: None,
    };
    board.offer(None, true);
    board.copied(1, &[Format::Text], true);
    board.data(1, false, false, vec![1]).unwrap();
    assert!(matches!(
        board.copied(2, &[Format::Text], true),
        Some(Host::Want { serial: 2, .. })
    ));
    board.data(1, true, false, vec![2]).unwrap();
    board.data(2, true, false, vec![3]).unwrap();
    assert!(matches!(receive.try_recv(),Ok(Job::Copy(c)) if c.bytes == [3]));
    assert!(receive.try_recv().is_err());
}

#[test]
fn a_spreadsheet_selection_is_shared_as_text_when_available() {
    let mut board = Clipboard {
        access: Access::default(),
        jobs: mpsc::sync_channel(1).0,
        copying: None,
    };
    board.offer(None, true);
    assert!(matches!(
        board.copied(9, &[Format::Png, Format::Text], true),
        Some(Host::Want {
            format: Format::Text,
            ..
        })
    ));
}

#[test]
fn only_an_external_change_replaces_the_clipboard() {
    static COUNT: AtomicU32 = AtomicU32::new(4);
    let mut access = Access {
        counter: Some(|| Some(u64::from(COUNT.load(Ordering::Relaxed)))),
        ..Access::default()
    };
    assert!(access.offer(None, true).is_some());
    assert!(access.offer(None, false).is_none());
    access.blur();
    assert!(access.offer(None, true).is_none());
    COUNT.store(5, Ordering::Relaxed);
    *access.seen.lock().unwrap() = Some(5);
    assert!(access.offer(Some(Instant::now()), false).is_none());
    COUNT.store(6, Ordering::Relaxed);
    assert!(access.offer(Some(Instant::now()), false).is_some());
    assert_eq!(access.serial, 2);
    let mut wayland = Access::default();
    assert!(wayland.offer(None, true).is_some());
    assert!(wayland.offer(None, false).is_none());
    wayland.blur();
    assert!(wayland.offer(None, true).is_some());
}

#[test]
fn an_interrupted_text_copy_cannot_overwrite_the_clipboard_with_a_prefix() {
    let (jobs, receive) = mpsc::sync_channel(1);
    let mut board = Clipboard {
        access: Access::default(),
        jobs,
        copying: None,
    };
    board.offer(None, true);
    board.copied(1, &[Format::Text], true);
    board.data(1, false, false, b"partial".to_vec()).unwrap();
    board.data(1, true, true, vec![]).unwrap();
    assert!(receive.try_recv().is_err());
}
