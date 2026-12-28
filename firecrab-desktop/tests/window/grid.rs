use firecrab_desktop::look::{
    self,
    grid::{Caption, PICTURE_ROW, ROW, Row},
};
use podbag_ui::{
    CursorIcon, Cx, Id, Rect,
    testing::Harness,
    ui::{Theme, Ui, UiApp, UiView},
};

struct List(f32);

impl UiApp for List {
    type Message = ();
    fn theme(&self, dark: bool) -> Theme {
        look::window(dark)
    }
    fn message(&mut self, _: (), _: &mut Cx) {}
    fn ui(&mut self, ui: &mut Ui) {
        let mut y = 0.;
        for i in 0..4 {
            let h = if i == 0 { ROW } else { PICTURE_ROW };
            let row = Row::new(Rect::new(24., y, self.0, h), 96.);
            let label = if i == 1 {
                "59 م.ب."
            } else {
                "المفتاح"
            };
            ui.caption(row.name, label, ui.style(), ui.theme.ink);
            ui.p.hitbox(row.name, Id::of(("name", i)), CursorIcon::Default);
            ui.p.hitbox(row.state, Id::of(("state", i)), CursorIcon::Default);
            if i % 2 == 0 {
                ui.p.rounded(row.state.with_w(6.).center_v(6.), 3., ui.theme.ink);
            }
            if i != 1 {
                ui.p.hitbox(row.button, Id::of(("action", i)), CursorIcon::Pointer);
            }
            if i != 2 {
                ui.p.hitbox(row.end, Id::of(("end", i)), CursorIcon::Pointer);
            }
            y += h;
        }
    }
}

#[test]
fn empty_cells_do_not_shift_the_other_rows_or_right_align_a_caption() {
    for width in [400., 560., 635., 736., 952.] {
        let window = Harness::new(UiView::new(List(width)), width + 48., 220.);
        let cell = |name, i: i32| window.hitbox(Id::of((name, i))).unwrap();
        assert_eq!(cell("name", 0).x, 68.);
        assert_eq!(cell("end", 0).right(), 24. + width);
        for i in 1..4 {
            for name in ["name", "state", "action", "end"] {
                if let Some(rect) = window.hitbox(Id::of((name, i))) {
                    assert_eq!(rect.x, cell(name, 0).x);
                }
            }
        }
        let lines = &window.scene().layers[0].texts;
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[1].layout.text(), "\u{2067}59 م.ب.\u{2069}");
        for text in lines {
            assert_eq!(text.x, 68.);
            assert!(text.clip.w <= text.layout.width.ceil() + 1.);
        }
    }
}
