use super::*;

#[test]
fn a_flip_keeps_the_offset_and_changes_both_anchor_and_gravity() {
    let p = Positioner {
        anchored: true,
        rect: Area::new(80, 70, 12, 14),
        size: (30, 40),
        anchor: (1, 1),
        gravity: (1, 1),
        offset: (2, 4),
        adjustments: 4 | 8,
        reactive: true,
    };
    assert_eq!(
        p.place(Area::new(0, 0, 100, 100)),
        Area::new(52, 34, 30, 40)
    );
    assert_eq!(
        p.place(Area::new(0, 0, 200, 200)),
        Area::new(94, 88, 30, 40)
    );
}

#[test]
fn a_failed_flip_slides_before_it_reduces_the_size() {
    let p = Positioner {
        anchored: true,
        rect: Area::new(50, 60, 1, 1),
        size: (80, 150),
        anchor: (1, 1),
        gravity: (1, 1),
        offset: (0, 0),
        adjustments: 63,
        reactive: false,
    };
    assert_eq!(
        p.place(Area::new(0, 0, 100, 100)),
        Area::new(20, 0, 80, 100)
    );
}

#[test]
fn a_nested_popup_can_use_space_above_its_parent() {
    let p = Positioner {
        anchored: true,
        rect: Area::new(0, 0, 10, 20),
        size: (40, 30),
        anchor: (-1, -1),
        gravity: (-1, -1),
        offset: (0, 0),
        adjustments: 63,
        reactive: false,
    };
    assert_eq!(
        p.place(Area::new(-100, -80, 200, 200)),
        Area::new(-40, -30, 40, 30)
    );
}
