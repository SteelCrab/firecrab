use super::*;

#[test]
fn inactive_sandboxes_are_folded_after_the_running_ones_on_both_pages() {
    for group in ["app", "container"] {
        let (_, mut h) = in_language(
            sample(|s| {
                s.vms.swap(0, 1);
                for i in 4..10 {
                    s.vms
                        .push(vm(&i.to_string(), "inactive", "ubuntu", VmState::Stopped));
                }
            }),
            false,
        );
        h.resize(1150., 1450.);
        h.click_id(Id::of(("manage", group)));
        assert!(!h.shows(Words::EN.t("guest.off")));
        assert!(h.shows("Sandboxes that are off"));
        let toggle = Id::of("manage-off");
        let power = Id::of(("off-start", "2"));
        assert!(h.hitbox(power).is_none());
        h.click_id(toggle);
        assert!(h.hitbox(power).unwrap().y > h.hitbox(toggle).unwrap().y);
        assert_eq!(h.hitbox(power).unwrap().h, 26.);
        h.click_id(toggle);
        assert!(h.hitbox(power).is_none());
        h.click_id(Id::of("filter"));
        h.press_key(KeyPress::named(NamedKey::ArrowDown));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(h.shows(Words::EN.t("guest.off")));
        assert!(!h.shows("Sandboxes that are off"));
    }
}

#[test]
fn when_all_sandboxes_are_off_the_first_one_can_be_started_at_once() {
    let (mock, mut h) = open(sample(|s| {
        for vm in &mut s.vms {
            vm.state = VmState::Stopped;
        }
    }));
    h.resize(1000., 1060.);
    h.click_id(Id::of(("manage", "container")));
    assert!(h.shows("꺼진 샌드박스"));
    h.click_id(Id::of(("off-start", "1")));
    assert!(matches!(mock.asked().as_slice(),[Action::Start(id)] if id=="1"));
}

#[test]
fn the_page_heading_matches_the_linux_images_entry_in_both_languages() {
    for korean in [true, false] {
        let (_, mut h) = in_language(Mock::sample(), korean);
        h.resize(735., 950.);
        h.click_id(Id::of("manage-more"));
        h.click_id(Id::of(("manage", "image")));
        let w = if korean { Words::KO } else { Words::EN };
        assert!(h.shows(w.t("sidebar.linux_images")));
    }
}

#[test]
fn a_small_movement_on_the_edge_preserves_the_sidebar_when_space_returns() {
    for width in [700., 1000.] {
        let (_, mut h) = open(Mock::sample());
        h.resize(width, 660.);
        let id = Id::of("sidebar-handle");
        let x = h.hitbox(id).unwrap().x + 4.;
        h.drag(Point::new(x, 250.), Point::new(x + 2., 250.));
        h.resize(1030., 660.);
        assert_eq!(h.hitbox(id).unwrap().x + 4., 212.);
    }
}

#[test]
fn the_menu_keeps_clicks_that_cross_the_sidebar_edge() {
    let (_, mut h) = open(Mock::sample());
    h.resize(700., 660.);
    h.click_id(Id::of("menu"));
    let r = h.hitbox(Id::of("all-commands")).unwrap();
    h.click(Point::new(52., r.y + r.h / 2.));
    assert!(h.hitbox(Id::of("all-commands")).is_none());
    assert!(h.hitbox(Id::of(("group", "image"))).is_some());
}

#[test]
fn a_long_list_of_container_images_only_paints_visible_rows() {
    use firecrab_desktop::{
        guest::{
            Place,
            podbag::{Act, Podbag},
            shell::Stop,
        },
        nav::Section,
    };
    let mock = Mock::sample();
    let guest = Place::from(&mock.snapshot().unwrap().vms[0]);
    let pod = mock.guests.sample_podbag().unwrap();
    for i in 0..80 {
        let act = Act::Pull(format!("example{i}:v1"));
        let plan = pod.plan(&guest, &act).unwrap();
        pod.apply(&guest, &act, &plan, &Stop::default(), &mut |_| {})
            .unwrap();
    }
    let (_, mut h) = in_language(mock, false);
    h.click_id(Id::of(("section", Section::Images)));
    let drawn = |h: &Window| {
        h.texts()
            .iter()
            .filter(|s| s.starts_with("example"))
            .count()
    };
    assert!((1..16).contains(&drawn(&h)));
    h.input(Synthetic::Scroll(
        Point::new(500., 305.),
        ScrollDelta::Pixels(0., -11000.),
    ));
    assert!((1..16).contains(&drawn(&h)));
}

#[test]
fn an_empty_linux_image_table_has_no_column_titles() {
    let mock = Mock::sample();
    let label = {
        let mut tables = mock.tables.lock().unwrap();
        let table = tables.get_mut("image list").unwrap();
        table.items.clear();
        table.columns[0].title(Words::EN).to_owned()
    };
    let (_, mut h) = in_language(mock, false);
    h.resize(1050., 1060.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "image")));
    assert!(h.texts().iter().all(|t| t != &label));
}

#[test]
fn a_new_default_network_is_announced_even_without_alternatives() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().networks.clear();
    let (_, mut h) = in_language(mock, false);
    h.click_id(Id::of("new"));
    assert!(h.shows("sandbox · made now"));
}

#[test]
fn an_image_named_like_its_alias_uses_a_single_label() {
    let mock = Mock::sample();
    let images = firecrab_desktop::commands::Table::read(
        "image list",
        "ALIAS\tVERSION\tINSTALLED\tMIN_DISK_GIB\ndemo\tsha256:41496c33df82abcf\tyes\t0",
        "",
    )
    .unwrap();
    mock.tables
        .lock()
        .unwrap()
        .insert("image list".into(), images);
    let (_, mut h) = in_language(mock, false);
    h.resize(1050., 1060.);
    h.click_id(Id::of("manage-more"));
    h.click_id(Id::of(("manage", "image")));
    assert_eq!(h.texts().iter().filter(|s| s.as_str() == "demo").count(), 1);
    assert!(h.shows("41496c33df82"));
    assert!(h.shows("Installed"));
}

#[test]
fn an_exact_postgres_tag_precedes_the_installed_alpine_variant() {
    use firecrab_desktop::{
        guest::{
            Place,
            podbag::{Act, Podbag},
            shell::Stop,
        },
        nav::Section,
    };
    let mock = Mock::sample();
    let guest = Place::from(&mock.snapshot().unwrap().vms[0]);
    let pod = mock.guests.sample_podbag().unwrap();
    let act = Act::Pull("postgres:17-alpine".into());
    let plan = pod.plan(&guest, &act).unwrap();
    pod.apply(&guest, &act, &plan, &Stop::default(), &mut |_| {})
        .unwrap();
    let (_, mut h) = in_language(mock, false);
    h.resize(1060., 1060.);
    h.click_id(Id::of(("section", Section::Containers)));
    h.click_id(Id::of("add-container"));
    let field = Id::of("container-image");
    h.click_id(field);
    h.press_key(KeyPress::char("postgres:17"));
    let exact = h.hitbox(field.with("postgres:17")).unwrap();
    let variant = h.hitbox(field.with("postgres:17-alpine")).unwrap();
    assert!(exact.y < variant.y);
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("postgres:17"));
    assert!(!h.shows("postgres:17-alpine"));
}
