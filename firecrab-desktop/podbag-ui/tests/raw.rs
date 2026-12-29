use podbag_ui::testing::Harness;
use podbag_ui::ui::{Theme, Ui, UiApp, UiView};
use podbag_ui::winit::event::Ime;
use podbag_ui::winit::keyboard::{KeyCode, PhysicalKey};
use podbag_ui::{
    CursorIcon, Cx, FocusKind, Id, KeyPress, NamedKey, Point, Raw, RawButton, Rect, Synthetic,
};

const A: Id = Id(1);
const B: Id = Id(2);
const INSIDE: Point = Point::new(23., 17.);
const OUTSIDE: Point = Point::new(150., 110.);
const FIELD: Rect = Rect::new(10., 10., 100., 80.);

#[derive(Default)]
struct App {
    hidden: bool,
    events: Vec<Raw>,
    context: Option<Point>,
    shortcuts: usize,
    popup: bool,
    selected: bool,
    pair: bool,
    other: Vec<Raw>,
}
impl UiApp for App {
    type Message = Option<Id>;
    fn ui(&mut self, ui: &mut Ui) {
        if ui.shortcut('k', false) {
            self.shortcuts += 1;
        }
        if !self.hidden {
            self.events.extend(ui.raw_input(A, FIELD));
        }
        let rect = Rect::new(130., 10., 110., 50.);
        if self.pair {
            self.other.extend(ui.raw_input(B, rect));
        } else {
            ui.p.hitbox(rect, B, CursorIcon::Default);
            ui.focusable(B, FocusKind::Activate, rect, 0.);
        }
        if let Some(pos) = ui.right_clicked(B) {
            self.context = Some(pos);
        }
        if ui.clicked(B) && !self.pair {
            ui.set_selection(
                B,
                podbag_ui::selection::Selection::all("sample"),
                Some("sample".into()),
            );
            ui.open_popup(Some(B));
        }
        self.popup = ui.popup_open(B);
        self.selected = ui.selection(B).is_some();
    }
    fn message(&mut self, id: Option<Id>, cx: &mut Cx) {
        cx.focus(id);
    }
    fn theme(&self, _: bool) -> Theme {
        Theme::light()
    }
    fn close_requested(&mut self, cx: &mut Cx) {
        cx.hide_window();
    }
}
type Test = Harness<UiView<App>>;
fn field() -> Test {
    Harness::new(UiView::new(App::default()), 300., 190.)
}
fn take(h: &mut Test) -> Vec<Raw> {
    std::mem::take(&mut h.view_mut().app.events)
}
fn focused() -> Test {
    let mut h = field();
    h.click(INSIDE);
    assert_eq!(h.focused(), Some(A));
    take(&mut h);
    h
}

#[test]
fn a_context_press_does_not_click_or_blur_and_raw_fields_keep_the_right_button() {
    let mut h = focused();
    let pos = Point::new(153., 33.);
    h.right_click(pos);
    assert_eq!(h.view().app.context, Some(pos));
    assert!(!h.view().app.selected);
    assert_eq!(h.focused(), Some(A));
    h.right_click(INSIDE);
    let clicks: Vec<_> = take(&mut h)
        .into_iter()
        .filter_map(|e| match e {
            Raw::Button {
                button: RawButton::Secondary,
                down,
                ..
            } => Some(down),
            _ => None,
        })
        .collect();
    assert_eq!(clicks, [true, false]);
}

#[test]
fn raw_motion_preserves_order_and_tracks_every_button_outside_the_window() {
    for button in [RawButton::Primary, RawButton::Secondary, RawButton::Middle] {
        let mut h = field();
        h.click_id(B);
        h.input(Synthetic::Move(OUTSIDE));
        assert!(take(&mut h).is_empty());
        h.inputs([
            Synthetic::Move(INSIDE),
            Synthetic::Button {
                button,
                down: true,
                pos: INSIDE,
            },
            Synthetic::Move(Point::new(33., 32.)),
            Synthetic::Move(OUTSIDE),
            Synthetic::Leave,
        ]);
        let events = take(&mut h);
        assert_eq!(
            events,
            [
                Raw::Move(INSIDE),
                Raw::Button {
                    button,
                    down: true,
                    pos: INSIDE
                },
                Raw::Move(Point::new(33., 32.)),
                Raw::Move(OUTSIDE),
            ]
        );
        assert_eq!(
            h.focused(),
            Some(if button == RawButton::Primary { A } else { B })
        );
        h.input(Synthetic::Button {
            button,
            down: false,
            pos: OUTSIDE,
        });
        assert_eq!(
            take(&mut h),
            [Raw::Button {
                button,
                down: false,
                pos: OUTSIDE
            }]
        );
        h.input(Synthetic::Move(OUTSIDE));
        assert!(take(&mut h).is_empty());
    }
}

#[test]
fn the_focused_field_gets_navigation_keys_but_not_consumed_shortcuts() {
    let mut h = field();
    h.press_key(KeyPress::char("a"));
    assert!(take(&mut h).is_empty());
    h.tab();
    assert_eq!(h.focused(), Some(A));
    assert!(h.ime_enabled());
    assert_eq!(h.ime_area(), Some(FIELD.center(1., 1.)));
    h.input(Synthetic::Move(INSIDE));
    assert_eq!(h.ime_area(), Some(Rect::new(23., 17., 1., 1.)));
    take(&mut h);
    for name in [
        NamedKey::Tab,
        NamedKey::Enter,
        NamedKey::Escape,
        NamedKey::Space,
        NamedKey::ArrowLeft,
        NamedKey::ArrowRight,
        NamedKey::ArrowUp,
        NamedKey::ArrowDown,
    ] {
        let key = KeyPress::named(name);
        h.inputs([Synthetic::Key(key.clone()), Synthetic::KeyUp(key.clone())]);
        assert_eq!(
            take(&mut h),
            [
                Raw::Key {
                    key: key.clone(),
                    down: true
                },
                Raw::Key { key, down: false }
            ]
        );
    }
    h.shift_tab();
    assert!(matches!(
        take(&mut h).as_slice(),
        [Raw::Key { key, down: true }] if key.mods.shift_key()
    ));
    h.press_key(KeyPress::shortcut('k'));
    h.input(Synthetic::KeyUp(KeyPress::char("k")));
    assert!(take(&mut h).is_empty());
    assert_eq!(h.view().app.shortcuts, 1);
    assert_eq!(h.focused(), Some(A));
}

#[test]
fn left_and_right_modifiers_have_independent_releases() {
    let mut h = focused();
    let side = |code| KeyPress {
        physical_key: Some(PhysicalKey::Code(code)),
        ..KeyPress::named(NamedKey::Shift)
    };
    let left = side(KeyCode::ShiftLeft);
    let right = side(KeyCode::ShiftRight);
    h.inputs([
        Synthetic::Key(left.clone()),
        Synthetic::Key(right.clone()),
        Synthetic::KeyUp(left.clone()),
        Synthetic::KeyUp(right.clone()),
    ]);
    assert_eq!(
        take(&mut h),
        [
            Raw::Key {
                key: left.clone(),
                down: true
            },
            Raw::Key {
                key: right.clone(),
                down: true
            },
            Raw::Key {
                key: left,
                down: false
            },
            Raw::Key {
                key: right,
                down: false
            }
        ]
    );
}

#[test]
fn composition_delivers_the_ime_sequence_without_the_same_keystrokes() {
    let mut h = focused();
    let start = Ime::Preedit("한".into(), Some((0, 3)));
    let end = Ime::Commit("한".into());
    h.inputs([
        Synthetic::Ime(start.clone()),
        Synthetic::Key(KeyPress::named(NamedKey::Enter)),
        Synthetic::Ime(end.clone()),
        Synthetic::KeyUp(KeyPress::named(NamedKey::Enter)),
    ]);
    assert_eq!(take(&mut h), [Raw::Ime(start), Raw::Ime(end)]);
    h.press_key(KeyPress::char("a"));
    assert!(matches!(
        take(&mut h).as_slice(),
        [Raw::Key { down: true, .. }]
    ));
}

#[test]
fn losing_focus_hiding_and_removing_a_field_cancel_held_keys_and_buttons_once() {
    for reason in 0..5 {
        let mut h = focused();
        h.input(Synthetic::Press(INSIDE));
        h.press_key(KeyPress::char("x"));
        take(&mut h);
        match reason {
            0 => h.click_id(B),
            1 => h.message(Some(B)),
            2 => {
                h.window_focus(false);
                h.window_focus(false);
                h.window_focus(true);
            }
            3 => {
                h.close_window();
                h.reopen();
            }
            _ => {
                h.view_mut().app.hidden = true;
                h.repaint();
                h.input(Synthetic::Move(INSIDE));
                h.press_key(KeyPress::char("z"));
                assert!(take(&mut h).is_empty());
                h.view_mut().app.hidden = false;
                h.repaint();
            }
        }
        h.input(Synthetic::KeyUp(KeyPress::char("x")));
        h.input(Synthetic::Release(OUTSIDE));
        let events = take(&mut h);
        if reason == 0 {
            assert!(matches!(events.as_slice(), [Raw::Move(_), Raw::Blur]));
        } else {
            assert_eq!(events, [Raw::Blur], "reason {reason}");
        }
    }
}

#[test]
fn a_primary_raw_press_dismisses_popups_and_text_selection() {
    let mut h = field();
    h.click_id(B);
    assert!(h.view().app.popup && h.view().app.selected);
    h.input(Synthetic::Press(INSIDE));
    assert!(!h.view().app.popup && !h.view().app.selected);
    assert_eq!(h.focused(), Some(A));
    assert!(matches!(
        take(&mut h).last(),
        Some(Raw::Button { down: true, .. })
    ));
}

#[test]
fn the_first_composition_key_and_its_release_do_not_leak() {
    use podbag_ui::winit::keyboard::Key;
    let mut h = focused();
    for logical_key in [
        Key::Named(NamedKey::Process),
        Key::Dead(Some('^')),
        Key::Dead(None),
    ] {
        let key = KeyPress {
            logical_key,
            ..KeyPress::char("")
        };
        let start = Ime::Preedit("文".into(), None);
        let end = Ime::Commit("文".into());
        h.inputs([
            Synthetic::Key(key.clone()),
            Synthetic::Ime(start.clone()),
            Synthetic::Ime(end.clone()),
            Synthetic::KeyUp(key),
        ]);
        assert_eq!(take(&mut h), [Raw::Ime(start), Raw::Ime(end)]);
    }
}

#[test]
fn each_key_in_a_batch_stays_with_the_field_that_had_focus() {
    let mut h = focused();
    h.view_mut().app.pair = true;
    h.repaint();
    let x = KeyPress::char("x");
    let y = KeyPress::char("y");
    h.inputs([
        Synthetic::Key(x.clone()),
        Synthetic::Click(Point::new(141., 11.)),
        Synthetic::KeyUp(x.clone()),
        Synthetic::Key(y.clone()),
    ]);
    assert_eq!(take(&mut h), [Raw::Key { key: x, down: true }, Raw::Blur]);
    assert_eq!(
        h.view().app.other.last(),
        Some(&Raw::Key { key: y, down: true })
    );
    h.view_mut().app.hidden = true;
    h.inputs([
        Synthetic::Click(INSIDE),
        Synthetic::Key(KeyPress::char("q")),
    ]);
    h.view_mut().app.hidden = false;
    h.inputs([Synthetic::Move(INSIDE), Synthetic::Key(KeyPress::char("r"))]);
    assert_eq!(take(&mut h), [Raw::Blur]);
}

#[test]
fn a_custom_view_can_filter_a_key_before_passing_input_to_the_ui() {
    use podbag_ui::{Event, Paint, View};
    struct Wrapper(UiView<App>);
    impl View for Wrapper {
        type Message = Option<Id>;
        fn paint(&mut self, p: &mut Paint) {
            self.0.paint(p);
        }
        fn event(&mut self, e: Event<Self::Message>, cx: &mut Cx) {
            if !matches!(&e, Event::Key(k) if k.is(NamedKey::Escape)) {
                self.0.event(e, cx);
            }
        }
    }
    let mut h = Harness::new(Wrapper(UiView::new(App::default())), 300., 190.);
    h.click(INSIDE);
    h.view_mut().0.app.events.clear();
    let key = KeyPress::char("z");
    h.inputs([
        Synthetic::Key(KeyPress::named(NamedKey::Escape)),
        Synthetic::Key(key.clone()),
    ]);
    assert_eq!(h.view().0.app.events, [Raw::Key { key, down: true }]);
}

#[test]
fn a_window_state_change_ticks_before_any_other_paint() {
    #[derive(Default)]
    struct Monitor {
        frames: usize,
        changes: Vec<(usize, bool, bool)>,
        minimize: bool,
    }
    impl UiApp for Monitor {
        type Message = ();
        fn ui(&mut self, ui: &mut Ui) {
            self.frames += 1;
            if std::mem::take(&mut self.minimize) {
                ui.p.request_window(podbag_ui::WindowRequest::Minimize);
            }
        }
        fn tick(&mut self, cx: &mut Cx) -> bool {
            self.changes
                .push((self.frames, cx.window_seen(), cx.window_focused()));
            false
        }
        fn message(&mut self, _: (), _: &mut Cx) {}
        fn theme(&self, _: bool) -> Theme {
            Theme::light()
        }
        fn close_requested(&mut self, cx: &mut Cx) {
            cx.hide_window();
        }
    }
    let mut h = Harness::new(UiView::new(Monitor::default()), 300., 190.);
    let n = h.view().app.frames;
    h.inputs([
        Synthetic::WindowSeen(false),
        Synthetic::WindowSeen(false),
        Synthetic::WindowFocus(false),
        Synthetic::WindowSeen(true),
        Synthetic::WindowFocus(true),
    ]);
    assert_eq!(
        h.view().app.changes,
        [
            (n, false, true),
            (n, false, false),
            (n, true, false),
            (n, true, true)
        ]
    );
    h.close_window();
    assert_eq!(h.view().app.changes.last(), Some(&(n, false, false)));
    h.reopen();
    let before = h.view().app.frames;
    h.view_mut().app.minimize = true;
    h.repaint();
    assert_eq!(
        h.view().app.changes.last(),
        Some(&(before + 1, false, false))
    );
    // An occlusion notification cannot restore a minimized window.
    let ticks = h.view().app.changes.len();
    h.window_seen(false);
    h.window_seen(true);
    assert_eq!(h.view().app.changes.len(), ticks);
    h.window_focus(true);
    assert_eq!(h.view().app.changes.last(), Some(&(before + 1, true, true)));
}
