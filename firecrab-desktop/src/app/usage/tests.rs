use super::*;
use crate::mock::Mock;
use podbag_ui::{testing::Harness, ui::UiView};

#[test]
fn the_first_link_sorts_and_opens_the_overview_in_either_sidebar() {
    for width in [735., 1000.] {
        let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let mut h = Harness::new(UiView::new(app), width, 660.);
        assert!(h.hitbox(Id::of("usage-cpu")).is_some());
        h.click_id(Id::of("all-sandboxes"));
        let row = |name: &str| Id::of(("usage-row", name));
        assert!(h.hitbox(row("1")).unwrap().y < h.hitbox(row("3")).unwrap().y);
        h.click_id(Id::of(("usage-sort", 0_usize)));
        assert!(h.hitbox(row("3")).unwrap().y < h.hitbox(row("1")).unwrap().y);
        h.click_id(row("3"));
        assert_eq!(h.view().app.session.chosen().unwrap().id, "3");
        assert!(h.hitbox(Id::of("usage-cpu")).is_some());
        h.window_seen(false);
        assert!(h.view().app.usage.hidden);
        h.window_seen(true);
        h.click_id(Id::of("all-sandboxes"));
        h.click_id(row("2"));
        assert!(h.hitbox(Id::of("usage-cpu")).is_none());
    }
}

#[test]
fn the_table_and_overview_keep_their_columns_in_arabic_and_german_at_735() {
    use crate::lang::Lang;
    for lang in [Lang::Ar, Lang::De] {
        let w = Words { lang };
        let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, w);
        let mut h = Harness::new(UiView::new(app), 735., 660.);
        h.click_id(Id::of("all-sandboxes"));
        let row = |name: &str| Id::of(("usage-row", name));
        let mut end = 0.;
        for i in 0_usize..3 {
            let header = h.hitbox(Id::of(("usage-sort", i))).unwrap();
            assert!(header.x >= end && header.right() <= 735.);
            end = header.right();
        }
        h.click_id(row("1"));
        let graph = h.hitbox(Id::of("usage-cpu")).unwrap();
        assert!(graph.w > 60. && graph.right() < 735.);
        h.click_id(Id::of("edit"));
        assert!(h.hitbox(Id::of("usage-cpu")).is_none());
    }
}
