use std::io::Cursor;
use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode};
use ratatui::style::Color;

use super::*;
use crate::distro::Logo;
use crate::mock::Mock;
use crate::session::Jobs;
use crate::settings::{Settings, Store};
use crate::words::Words;

fn app(protocol: Protocol, store: Store) -> Tui {
    let mut app = Tui::new(Arc::new(Mock::sample()), Jobs::Inline, store, Words::EN);
    app.pictures.protocol = Some(protocol);
    app
}

fn key(app: &mut Tui, key: KeyCode) {
    app.event(Event::Key(key.into()));
}

fn draw(app: &mut Tui, w: u16, h: u16) -> (Buffer, String) {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut output = Vec::new();
    let frame = terminal
        .draw(|frame| {
            app.draw(frame);
            app.pictures.upload(&mut output).unwrap()
        })
        .unwrap();
    (frame.buffer.clone(), String::from_utf8(output).unwrap())
}

fn kitty_images(wire: &str) -> HashMap<u32, (u16, u16, Vec<u8>)> {
    let mut data = String::new();
    let mut images = HashMap::new();
    let mut id = 0;
    for chunk in wire.split_terminator("\x1b\\") {
        let (keys, part) = chunk
            .strip_prefix("\x1b_G")
            .unwrap()
            .split_once(';')
            .unwrap_or((&chunk[3..], ""));
        let args: HashMap<_, _> = keys
            .split(',')
            .map(|arg| arg.split_once('=').unwrap())
            .collect();
        assert_eq!(args["q"], "2");
        match args.get("a") {
            Some(&"t") => {
                assert_eq!(args["f"], "100");
                id = args["i"].parse::<u32>().unwrap();
            }
            Some(&"p") => {
                assert_eq!(args["i"], id.to_string());
                assert_eq!(args["U"], "1");
                let png = STANDARD.decode(&data).unwrap();
                images.insert(
                    id,
                    (args["c"].parse().unwrap(), args["r"].parse().unwrap(), png),
                );
                data.clear();
                continue;
            }
            _ => assert_eq!(args.len(), 2),
        }
        assert!(part.len() <= 4096 && part.len().is_multiple_of(4));
        if args["m"] == "1" {
            assert_eq!(part.len(), 4096);
        }
        data.push_str(part);
    }
    assert!(data.is_empty());
    images
}

#[test]
fn every_kitty_cell_selects_the_right_pixel_tile_even_after_a_partial_repaint() {
    let mut app = app(Protocol::Kitty, Store::sample());
    let (buf, wire) = draw(&mut app, 80, 24);
    let images = kitty_images(&wire);
    assert_eq!(images.len(), 4);
    let marks = "\u{305}\u{30d}\u{30e}\u{310}\u{312}\u{33d}\u{33e}\u{33f}\u{346}\u{34a}\u{34b}\u{34c}\u{350}\u{351}\u{352}\u{357}\u{35b}\u{363}";
    for (x, y, picture) in [
        (6, 0, Picture::Tab(Logo::Ubuntu, true)),
        (15, 0, Picture::Tab(Logo::Debian, false)),
        (27, 0, Picture::Tab(Logo::Fedora, true)),
        (8, 3, Picture::Logo(Logo::Ubuntu, true)),
    ] {
        let (w, h) = picture.cells();
        let id = picture.id();
        assert_eq!(images[&u32::from(id)], (w, h, picture.png()));
        for (dy, row) in marks.chars().take(h as usize).enumerate() {
            for (dx, column) in marks.chars().take(w as usize).enumerate() {
                let cell = &buf[(x + dx as u16, y + dy as u16)];
                assert_eq!(cell.symbol(), format!("\u{10eeee}{row}{column}"));
                assert_eq!(cell.fg, Color::Indexed(id));
            }
        }
    }
    assert!(draw(&mut app, 80, 24).1.is_empty());
    assert!(draw(&mut app, 63, 24).1.is_empty());
    assert_eq!(kitty_images(&draw(&mut app, 64, 20).1), images);
    app.pictures.reset();
    assert_eq!(kitty_images(&draw(&mut app, 64, 20).1), images);
}

fn number(wire: &mut &str) -> usize {
    let end = wire
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(wire.len());
    let (word, rest) = wire.split_at(end);
    *wire = rest;
    word.parse().unwrap()
}

fn read_sixel(data: &str) -> (usize, usize, Vec<u8>) {
    let mut wire = data
        .strip_prefix("\x1bP0;1;0q\"1;1;")
        .unwrap()
        .strip_suffix("\x1b\\")
        .unwrap();
    let width = number(&mut wire);
    wire = wire.strip_prefix(';').unwrap();
    let height = number(&mut wire);
    let mut pixels = vec![0; width * height];
    let (mut x, mut y, mut ink, mut repeat) = (0, 0, 0, 1);
    while let Some(&byte) = wire.as_bytes().first() {
        wire = &wire[1..];
        match byte {
            b'#' => {
                ink = number(&mut wire) as u8 + 1;
                while let Some(rest) = wire.strip_prefix(';') {
                    wire = rest;
                    assert!(number(&mut wire) <= 100);
                }
            }
            b'!' => repeat = number(&mut wire),
            b'$' => x = 0,
            b'-' => {
                x = 0;
                y += 6;
            }
            b'?'..=b'~' => {
                assert!(x + repeat <= width && y + 6 <= height);
                for k in 0..6 {
                    if (byte - b'?') & (1 << k) != 0 {
                        let start = (y + k) * width + x;
                        pixels[start..start + repeat].fill(ink);
                    }
                }
                x += repeat;
                repeat = 1;
            }
            _ => panic!("unexpected sixel byte {byte}"),
        }
    }
    assert_eq!(y + 6, height);
    (width, height, pixels)
}

#[test]
fn sixel_keeps_every_logo_pixel_and_stops_inside_its_cells() {
    for logo in Logo::ALL {
        let large = Picture::Logo(logo, true);
        let (_, _, _, pixels) = large.raster();
        let data = sixel::encode(large, (10, 20));
        assert_eq!(read_sixel(&data), (180, 180, pixels));
        let tab = sixel::encode(Picture::Tab(logo, false), (9, 17));
        let (w, h, pixels) = read_sixel(&tab);
        assert_eq!((w, h), (18, 12));
        assert!(pixels.contains(&1) && pixels.contains(&0));
    }
    let (w, h, pixels) = read_sixel(&sixel::encode(Picture::Crab, (10, 20)));
    assert_eq!((w, h), (240, 198));
    for ink in 0..=4 {
        assert!(pixels.contains(&ink));
    }
}

#[test]
fn the_codex_knot_fits_in_two_chat_cells() {
    let mut app = app(Protocol::Kitty, Store::sample());
    app.pictures.light = Some(false);
    app.session.attach_ai(Mock::chats(Words::EN));
    let (_, wire) = draw(&mut app, 160, 45);
    let pic = Picture::provider(crate::ai::Provider::Codex, Some(false), false).unwrap();
    assert_eq!(kitty_images(&wire)[&u32::from(pic.id())], (2, 1, pic.png()));
    let (w, h, pixels) = read_sixel(&sixel::encode(pic.clone(), (12, 24)));
    assert_eq!((w, h), (24, 24));
    assert_eq!(pixels[12 * w + 12], 0);
    assert!(pixels.contains(&1));
    assert_eq!(pic.raster().2.len(), 1);

    let mut ids = std::collections::HashSet::new();
    for mark in crate::marks::MARKS.iter() {
        for dark in [false, true] {
            assert!(ids.insert(Picture::Mark(mark, dark).id()));
            let pic = Picture::Mark(mark, dark);
            let png = resvg::tiny_skia::Pixmap::decode_png(&pic.png()).unwrap();
            assert_eq!((png.width(), png.height()), (40, 40));
            let (_, _, palette, mask) = pic.raster();
            assert!(!palette.is_empty(), "{}", mark.key);
            assert!(mask.contains(&0) && mask.contains(&1), "{}", mark.key);
        }
    }
}

#[test]
fn changing_the_palette_leaves_the_shape_and_transparency_intact() {
    for logo in Logo::ALL {
        for tab in [false, true] {
            for on in [false, true] {
                let pic = if tab {
                    Picture::Tab(logo, on)
                } else {
                    Picture::Logo(logo, on)
                };
                let data = iterm::encode(pic.clone());
                let (header, file) = data.strip_suffix('\x07').unwrap().split_once(':').unwrap();
                let png = STANDARD.decode(file).unwrap();
                let (w, h, colors, mask) = pic.raster();
                assert_eq!((w, h), if tab { (40, 40) } else { (180, 180) });
                assert!(header.contains(&format!(
                    "inline=1;size={};width={};height={};preserveAspectRatio=1",
                    png.len(),
                    pic.cells().0,
                    pic.cells().1
                )));
                let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
                let mut pixels = vec![0; w * h];
                reader.next_frame(&mut pixels).unwrap();
                let info = reader.info();
                let palette = info.palette.as_deref().unwrap();
                let opacity = info.trns.as_deref().unwrap();
                if !on || logo == Logo::Linux {
                    assert_eq!(colors, [[0x8a, 0x87, 0x7c]]);
                }
                for (pixel, ink) in pixels.into_iter().zip(mask) {
                    let index = pixel as usize;
                    assert_eq!(opacity[index] >= 128, ink != 0);
                    if ink != 0 {
                        assert_eq!(&palette[index * 3..index * 3 + 3], colors[0]);
                    }
                }
            }
        }
    }
}

#[test]
fn tips_and_dialogs_rewrite_only_the_cells_that_changed() {
    for protocol in [Protocol::Kitty, Protocol::Iterm, Protocol::Sixel(10, 20)] {
        let mut app = app(protocol, Store::sample());
        let (before, _) = draw(&mut app, 80, 24);
        key(&mut app, KeyCode::Char('t'));
        let (tip, wire) = draw(&mut app, 80, 24);
        assert!(wire.is_empty());
        assert!(before.diff(&tip).iter().all(|&(_, y, _)| y >= 21));
        key(&mut app, KeyCode::Tab);
        let (tab, _) = draw(&mut app, 80, 24);
        assert!(
            tip.diff(&tab)
                .iter()
                .all(|&(x, y, _)| y != 0 || ![6, 7, 15, 16, 27, 28].contains(&x))
        );
        key(&mut app, KeyCode::Tab);
        let (tab, _) = draw(&mut app, 80, 24);
        key(&mut app, KeyCode::Char('v'));
        let (dialog, _) = draw(&mut app, 80, 24);
        assert_eq!(dialog[(6, 0)].symbol(), "●");
        assert_eq!(dialog[(0, 2)], tab[(0, 2)], "blank space outside the panel");
        assert!(
            dialog
                .content
                .iter()
                .all(|c| c.diff_option == CellDiffOption::None)
        );
        assert_eq!(
            tab.diff(&dialog)
                .iter()
                .filter(|&&(x, y, _)| (8..26).contains(&x) && (3..12).contains(&y))
                .count(),
            18 * 9
        );
        key(&mut app, KeyCode::Esc);
        assert_eq!(draw(&mut app, 80, 24).0, tab);
    }
}

#[test]
fn the_last_tip_needs_a_terminal_that_can_show_pictures() {
    let mut app = app(Protocol::Iterm, Store::sample());
    let place = app.place();
    draw(&mut app, 80, 24);
    app.hints.next_tip(&place, true);
    assert_eq!(app.hints.tip(&place), Some(TIP));
    draw(&mut app, 80, 19);
    assert_ne!(app.hints.tip(&place), Some(TIP));
    app.pictures.protocol = None;
    draw(&mut app, 80, 24);
    assert_ne!(app.hints.tip(&place), Some(TIP));
}

#[test]
fn the_first_steps_show_the_crab_until_the_next_page() {
    let mut app = app(Protocol::Kitty, Store::memory(Settings::default()));
    let (buf, wire) = draw(&mut app, 80, 24);
    let images = kitty_images(&wire);
    assert_eq!(
        images[&u32::from(Picture::Crab.id())],
        (24, 10, Picture::Crab.png())
    );
    assert_eq!(buf[(3, 5)].fg, Color::Indexed(Picture::Crab.id()));
    key(&mut app, KeyCode::Enter);
    let (next, _) = draw(&mut app, 80, 24);
    assert!(
        next.content
            .iter()
            .all(|cell| !cell.symbol().starts_with('\u{10eeee}'))
    );
}

#[test]
fn the_first_frame_uses_the_saved_choice() {
    let mut store = Store::sample();
    store.set_pictures(Choice::Text);
    let mut app = app(Protocol::Kitty, store);
    assert!(draw(&mut app, 80, 24).1.is_empty());
    key(&mut app, KeyCode::Char('v'));
    assert!(matches!(app.dialog, Some(Dialog::Pictures(1))));
}

#[test]
fn a_warning_below_the_actions_leaves_the_whole_logo_in_place() {
    let mut app = app(Protocol::Kitty, Store::sample());
    app.apply(crate::session::Msg::Snapshot(crate::host::Host::snapshot(
        &Mock::with_notice(),
    )));
    for (width, height) in [(64, 20), (80, 24)] {
        let (buf, _) = draw(&mut app, width, height);
        let left = if width == 80 { 5 } else { 0 };
        for y in 3..12 {
            for x in left + 3..left + 21 {
                assert_eq!(
                    buf[(x, y)].fg,
                    Color::Indexed(Picture::Logo(Logo::Ubuntu, true).id())
                );
            }
        }
        assert!((14..height).any(|y| buf[(left + 2, y)].symbol() == "!"));
    }
}

#[test]
fn a_film_places_each_logo_next_to_its_name() {
    let mut app = app(Protocol::Kitty, Store::sample());
    app.reduced = true;
    draw(&mut app, 104, 30);
    key(&mut app, KeyCode::Char('/'));
    app.event(Event::Paste("image import".into()));
    key(&mut app, KeyCode::Enter);
    let (buf, _) = draw(&mut app, 104, 30);
    let logo = Color::Indexed(Picture::Tab(Logo::Debian, true).id());
    let (x, y) = (0..30)
        .find_map(|y| (30..101).find(|&x| buf[(x, y)].fg == logo).map(|x| (x, y)))
        .unwrap();
    assert_eq!(buf[(x + 3, y)].symbol(), "D");
}

#[test]
fn the_korean_sidebar_leaves_room_for_the_name_of_a_stopped_sandbox() {
    let mut app = Tui::new(
        Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::KO,
    );
    app.pictures.protocol = Some(Protocol::Kitty);
    let (buf, _) = draw(&mut app, 104, 30);
    let y = app.hits.iter().find_map(|(rect, hit)|
        matches!(hit, crate::tui::Hit::Link(crate::tui::sidebar::Link::Sandbox(id)) if id == "2").then_some(rect.y)
    ).unwrap();
    let row: String = (0..25)
        .map(|x| buf[(x, y)].symbol())
        .filter(|s| *s != " ")
        .collect();
    assert!(row.contains("legacy") && row.contains("꺼짐"), "{row}");
}

#[test]
fn a_reversed_chat_row_has_its_own_picture_with_the_opposite_ink() {
    use crate::ai::Provider;
    use crate::marks::Mark;
    use crate::tui::sidebar::Link;
    for light in [false, true] {
        let mut app = app(Protocol::Kitty, Store::sample());
        app.pictures.light = Some(light);
        let chats = Mock::chats(Words::EN);
        let id = chats
            .chats("3")
            .iter()
            .find(|h| h.provider == Provider::Codex)
            .unwrap()
            .chat
            .clone();
        app.session.attach_ai(chats);
        let (_, wire) = draw(&mut app, 160, 45);
        let mark = Mark::provider(Provider::Codex);
        let normal = Picture::Mark(mark, !light);
        assert_eq!(kitty_images(&wire)[&u32::from(normal.id())].2, normal.png());
        app.bar.focus = Some(Link::Chat("3".into(), id));
        let (_, wire) = draw(&mut app, 160, 45);
        let selected = Picture::Mark(mark, light);
        assert_eq!(
            kitty_images(&wire)[&u32::from(selected.id())].2,
            selected.png()
        );
    }
}

#[test]
fn a_colourless_mark_stays_text_without_a_known_background() {
    let mut app = app(Protocol::Kitty, Store::sample());
    app.session.attach_ai(Mock::chats(Words::EN));
    let (buf, _) = draw(&mut app, 160, 45);
    assert!(buf.content.iter().any(|cell| cell.symbol() == "◇"));
}

#[test]
fn the_containers_heading_and_engine_use_the_colour_bag() {
    let mut app = app(Protocol::Kitty, Store::sample());
    key(&mut app, KeyCode::Char('2'));
    let (_, wire) = draw(&mut app, 120, 36);
    let png = include_bytes!("../../../assets/terminal/podbag.png");
    assert!(
        kitty_images(&wire)
            .values()
            .any(|(w, h, p)| (*w, *h) == (2, 1) && p == png)
    );
    app.nav.containers(crate::nav::Tab::Engine);
    app.pictures.reset();
    let (_, wire) = draw(&mut app, 120, 42);
    assert!(kitty_images(&wire).values().any(|(_, _, p)| p == png));
}

#[test]
fn choosing_by_name_changes_the_sandbox_and_container_and_escape_keeps_the_choice() {
    use KeyCode::*;
    let mut app = app(Protocol::Kitty, Store::sample());
    for (key_name, section) in [("vm:1", None), ("container:1/web", Some(Char('2')))] {
        if let Some(section) = section {
            key(&mut app, section);
            draw(&mut app, 120, 36);
        }
        key(&mut app, Char('i'));
        key(&mut app, Down);
        key(&mut app, Enter);
        assert_eq!(
            app.hints.icons().chosen(key_name).unwrap().value(),
            "line:globe"
        );
        key(&mut app, Char('i'));
        key(&mut app, Down);
        key(&mut app, Esc);
        assert_eq!(
            app.hints.icons().chosen(key_name).unwrap().value(),
            "line:globe"
        );
    }
}

#[test]
fn a_png_chosen_in_the_window_is_visible_on_a_terminal_that_supports_pictures() {
    let mut store = Store::sample();
    let art =
        crate::identity::Art::png(include_bytes!("../../../assets/terminal/podbag.png")).unwrap();
    let target = crate::identity::Target {
        key: "vm:1".into(),
        default: crate::identity::Art::Logo("ubuntu"),
    };
    store.set_icon(&target, Some(art.clone())).unwrap();
    let mut app = app(Protocol::Kitty, store);
    let (_, wire) = draw(&mut app, 90, 30);
    let images = kitty_images(&wire);
    for large in [true, false] {
        let pic = Picture::Chosen(art.clone(), true, large);
        assert!(
            images
                .values()
                .any(|(w, h, bytes)| (*w, *h) == pic.cells() && bytes == &pic.png())
        );
    }
}
