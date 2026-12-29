use super::*;

pub(super) fn scene() -> Scene {
    let images = path![(120, 77), (264, 77), (264, 233), (300, 233)];
    let port = path![(248, 168), (273, 168), (273, 121), (300, 121)];
    let dim = p(11.8, 12.2).range(1., 0.35);
    let mut parts = vec![
        rect(132, 12, 460, 266, 13.),
        text(146, 35, "scene.network.local", "s", 228.),
        rect(282, 44, 294, 220, 11.).tint("sunken").edge("ink", 1.5),
        logo(300, 57, "ubuntu", 18., 1),
        text(326, 71, "scene.all.sandbox", "b", 177.),
        text(557, 71, "dev", "s", 48.).end(),
        group(
            300,
            211,
            vec![
                rect(0, 0, 258, 44, 9.).edge("podbag", 1.6),
                logo(14, 11, "podbag", 22., 1).tint("ink"),
                text(46, 27, "Podbag", "b", 192.),
            ],
        )
        .alpha(out(3.6, 4.2)),
        group(
            4,
            54,
            vec![
                rect(0, 0, 116, 46, 9.),
                text(58, 28, "Docker Hub", "b", 106.).mid(),
            ],
        )
        .alpha(out(7.2, 7.5) * &dim),
        wire(&images, p(7.5, 8.3)).edge("podbag", 1.6).alpha(&dim),
        node(
            143,
            144,
            [105., 48.],
            "globe",
            "guide.browser",
            "localhost:8080",
        )
        .alpha(out(11.8, 12.2)),
        wire(&port, p(12.2, 13.)).edge("on", 1.6),
        go(&port, 12.4, 13.1, 3., "on"),
    ];
    for i in 0..3 {
        let start = 7.6 + f64::from(i) * 0.18;
        let (x, y) = along(&images, p(start, start + 1.));
        parts.push(
            rect(x - 10, y - 5, 20, 10, 3.)
                .tint("podbag")
                .edge("none", 0)
                .alpha(during(start, start + 1.)),
        );
    }
    for (x, name, image, at) in [(300, "web", "nginx", 8.8), (436, "db", "postgres", 9.3)] {
        let center = x + 61;
        parts.push(wire(&path![(center, 211), (center, 153)], p(at, at + 0.3)));
        parts.push(
            group(
                x,
                89,
                vec![
                    rect(0, 0, 122, 64, 9.),
                    logo(10, 21, image, 22., 1),
                    text(40, 28, name, "b", 76.),
                    text(40, 45, image, "s", 76.),
                ],
            )
            .alpha(out(at + 0.2, at + 0.6)),
        );
    }
    Scene {
        key: "podbag",
        length: 15.4,
        steps: vec![
            (0., "scene.podbag.step1"),
            (3.6, "scene.podbag.step2"),
            (7.2, "scene.podbag.step3"),
            (11.8, "scene.podbag.step4"),
        ],
        parts,
    }
}
