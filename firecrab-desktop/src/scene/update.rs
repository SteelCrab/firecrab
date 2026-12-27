use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "update",
        length: 9.6,
        steps: vec![
            (0., "scene.update.step1"),
            (2.5, "scene.update.step2"),
            (4.4, "scene.update.step3"),
            (6.8, "scene.update.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let restart = vis(5., 6.3);
    let down = during(
        5. + 0.25 * (1. - 0.5_f64.powf(0.25)),
        6.3 + 0.175 * (1. - 0.5_f64.powf(0.25)),
    );
    let mut s = vec![
        wire(&path![(134, 79), (216, 79)], p(0.1, 0.6)),
        wire(&path![(272, 79), (366, 79)], p(0.2, 0.7)),
        node(16, 58, [118., 42.], "get", "GitHub", "scene.update.new"),
        dot(244, 79, 26, "page").edge("edge", 1),
        bar(225, 94, linear(2.6, 3.6) * 38, 3, 1.5, "ink"),
        text(244, 123, "SHA-256", "m2", 88.).mid(),
        sign(244, 79, "verified", 22., "ink", 2.2).alpha(out(3.6, 3.9)),
        sign(
            linear(0.7, 2.3).range(139., 233.),
            68,
            "box",
            22.,
            "ink",
            1.7,
        )
        .alpha(vis(0.6, 3.5)),
        text(175, 67, "{count} MB", "s", 66.)
            .mid()
            .number(linear(0.7, 2.3) * 41, "round")
            .alpha(vis(0.7, 2.5)),
        sign(p(4.5, 5.1).range(233., 355.), 68, "box", 22., "ink", 1.7).alpha(vis(4.4, 5.05)),
        group(
            366,
            44,
            vec![
                rect(0, 0, 218, 70, 11.).edge("ink", 1.5).alpha(down.inv()),
                rect(0, 0, 218, 70, 11.)
                    .edge("ink", 1.5)
                    .dash("5 5")
                    .alpha(&down),
                crab(27, hop(5.1, 6.3) + 35, 30.).alpha(restart.range(1., 0.35)),
                text(50, 21, "scene.update.service", "b", 156.),
                text(50, 55, "scene.update.restart", "s", 147.).alpha(&down),
                text(50, 55, "scene.service.on", "s", 147.).alpha(down.inv()),
                text(50, 37, "scene.update.current", "s", 156.).alpha(p(5.4, 5.7).inv()),
                text(50, 37, "scene.update.new", "s", 156.).alpha(p(5.6, 5.9)),
            ],
        ),
    ];
    for (i, (n, l)) in SYSTEMS.into_iter().enumerate() {
        let x = 28 + i as i32 * 190;
        let elapsed = ["scene.update.dev", "scene.update.web", "scene.update.db"][i];
        s.push(
            wire(
                &path![(475, 114), (475, 150), (x + 82, 150), (x + 82, 186)],
                1,
            )
            .alpha(restart.range(1., 0.18)),
        );
        let mut box_parts = sandbox(x, 186, [164., 54.], n, l, elapsed, 1.into());
        if let Kind::Group { parts } = &mut box_parts.kind
            && let Some(label) = parts.pop()
        {
            parts.push(label.number(linear(0., 10.) * 10 + 12 + i as i32 * 9, "floor"))
        }
        s.push(box_parts);
    }
    s
}
