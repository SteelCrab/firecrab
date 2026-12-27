use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "host",
        length: 8.6,
        steps: vec![
            (0., "scene.host.step1"),
            (2.4, "scene.host.step2"),
            (4.6, "scene.host.step3"),
            (6.6, "scene.host.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let y = p(2.6, 3.3).range(59., 145.);
    let first = path![(196, 145), (256, 145), (256, 59), (338, 59)];
    let next = path![(196, 145), (256, 145), (338, 145)];
    let mut line = wire(&first, p(0.3, 0.9)).edge("ink", 2);
    if let Kind::Line { points, .. } = &mut line.kind {
        points[2][1] = y.clone();
        points[3][1] = y;
    }
    let mut s = vec![line];
    for (i, (name, url, ic)) in [
        ("scene.network.local", "http://127.0.0.1:5523", "laptop"),
        ("mini", "http://127.0.0.1:15523", "host"),
        ("office", "https://10.0.4.20:5523", "lock"),
    ]
    .into_iter()
    .enumerate()
    {
        let sel = match i {
            0 => after(2.95).inv(),
            1 => after(2.95),
            _ => 0.into(),
        };
        s.push(group(
            338,
            30 + i as i32 * 86,
            vec![
                layer(
                    sel.inv(),
                    vec![
                        rect(0, 0, 246, 58, 10.),
                        sign(14, 20, ic, 18., "muted", 1.6),
                    ],
                ),
                layer(
                    sel,
                    vec![
                        rect(0, 0, 246, 58, 10.).edge("ink", 2),
                        sign(14, 20, ic, 18., "ink", 1.6),
                        text(232, 26, "scene.host.current", "s", 74.).end(),
                    ],
                ),
                text(40, 26, name, "b", 112.),
                text(40, 43, url, "m2", 190.),
            ],
        ))
    }
    s.extend([
        rect(16, 48, 180, 194, 11.),
        crab(41, 68, 26.),
        text(60, 72.5, "Firecrab", "b", 120.),
        text(30, 96, "scene.all.sandbox", "s", 143.),
    ]);
    for (i, (n, l, on)) in [
        ("dev", "ubuntu", 1),
        ("legacy", "debian", 0),
        ("web-test", "fedora", 1),
        ("build", "alpine", 1),
        ("db", "debian", 1),
    ]
    .into_iter()
    .enumerate()
    {
        let op = if i < 3 {
            out(4.6, 4.9).inv()
        } else {
            out(4.9, 5.2)
        };
        let offset = if i < 3 { Num::from(0) } else { op.inv() * 6 };
        s.push(
            group(
                30,
                offset + 108 + i as i32 % 3 * 36,
                vec![
                    logo(0, 6, l, 16., on),
                    text(26, 18.5, n, "n", 106.),
                    light(146, 14, on.into()),
                ],
            )
            .alpha(op),
        )
    }
    s.extend([
        travel(&first, 1., 1.6),
        back(&first, 1.65, 2.2),
        travel(&next, 3.6, 4.1),
        back(&next, 4.15, 4.7),
    ]);
    s
}
