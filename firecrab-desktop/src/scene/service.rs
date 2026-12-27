use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "service",
        length: 9.6,
        steps: vec![
            (
                0.,
                if cfg!(target_os = "windows") {
                    "scene.service.pc"
                } else {
                    "scene.service.step1"
                },
            ),
            (2.4, "scene.service.step2"),
            (4.6, "scene.service.step3"),
            (7., "scene.service.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let stop = p(7.3, 7.7) - p(8.7, 9.1);
    let live = stop.inv();
    let off = during(7.5, 8.9);
    let g = out(0.3, 1.1);
    let sv = out(2.5, 2.9) * stop.range(1., 0.5);
    let mut s = vec![
        rect(10, 12, 580, 266, 14.).tint("none"),
        text(26, 36, computer(), "b", 180.),
        group(
            0,
            g.range(8., 0.),
            vec![
                rect(232, 46, 342, 216, 12.)
                    .edge("ink", 1.5)
                    .alpha(off.inv()),
                rect(232, 46, 342, 216, 12.).edge("edge", 1.5).alpha(&off),
                logo(246, 58, "debian", 15., p(1., 1.5) * &live),
                text(268, 70, "scene.service.linux", "b", 82.),
                text(352, 70, "scene.service.off", "s", 209.).alpha(&off),
                text(352, 70, "state.starting", "s", 209.).alpha(after(1.9).inv()),
                text(352, 70, "scene.service.spec", "s", 209.).alpha(after(1.9) * off.inv()),
                bar(268, 80, linear(0.6, 1.9) * 90, 3, 1.5, "ink2").alpha(after(1.9).inv()),
            ],
        )
        .alpha(g),
        node(28, 132, [128., 42.], "crab", "scene.service.app", ""),
        wire(&path![(156, 153), (250, 153)], p(2.9, 3.4) * off.inv()).edge("ink", 2),
        layer(
            p(3., 3.4) * &live,
            vec![
                text(162, 143, "localhost", "m2", 84.),
                text(162, 172, ":5523", "m2", 84.),
            ],
        ),
        node(
            250,
            132,
            [114., 42.],
            "crab",
            "group.service.name",
            "scene.service.on",
        )
        .alpha(sv.clone() * off.inv()),
        node(
            250,
            132,
            [114., 42.],
            "crab",
            "group.service.name",
            "scene.service.off",
        )
        .alpha(sv * off),
    ];
    for (i, (n, l)) in SYSTEMS.into_iter().enumerate() {
        let a = 4.7 + i as f64 * 0.2;
        let y = 90 + i as i32 * 56;
        s.extend([
            wire(
                &path![(364, 153), (388, 153), (388, y + 21), (432, y + 21)],
                p(a - 0.1, a + 0.35),
            ),
            sandbox(432, y, [126., 42.], n, l, "", p(a + 0.3, a + 0.6) * &live)
                .alpha(out(a, a + 0.4) * stop.range(1., 0.6)),
        ])
    }
    s.push(travel(
        &path![(156, 153), (388, 153), (388, 111), (432, 111)],
        5.7,
        6.6,
    ));
    s
}
