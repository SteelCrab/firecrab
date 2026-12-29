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

#[test]
fn a_host_warning_follows_the_whole_fraction_in_both_directions() {
    use crate::{host::Host, lang::Lang};
    for words in [Words::EN, Words { lang: Lang::Ar }] {
        let mock = Arc::new(Mock::sample());
        let app = Desktop::new(mock.clone(), Jobs::Inline, words);
        let mut h = Harness::new(UiView::new(app), 735., 660.);
        h.click_id(Id::of("all-sandboxes"));
        let mut data = mock.usage().unwrap();
        data.host.disk_used_mib = Some(463 * 1024);
        data.host.disk_total_mib = Some(500 * 1024);
        h.view_mut()
            .app
            .apply(crate::session::Msg::Usage(Box::new(Some(data))));
        h.repaint();
        let at = |label: &str| {
            let label = crate::look::isolate(label);
            let draw = h
                .scene()
                .layers
                .iter()
                .flat_map(|layer| &layer.texts)
                .find(|draw| draw.layout.text() == label)
                .unwrap_or_else(|| panic!("missing {label}"));
            (draw.x, draw.x + draw.layout.width)
        };
        let used = at(&words.count("unit.gb", 463));
        let capacity = at(&format!("/ {}", words.count("unit.gb", 500)));
        let high = at(words.t("usage.high"));
        assert!(used.1 <= capacity.0 && capacity.1 <= high.0 && high.1 <= 735.);
    }
}
