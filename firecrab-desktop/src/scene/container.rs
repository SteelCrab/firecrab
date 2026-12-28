use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "container",
        length: 12.6,
        steps: vec![
            (0., "scene.container.step1"),
            (2.4, "scene.container.step2"),
            (5.2, "scene.container.step3"),
            (7.2, "scene.container.step4"),
            (9.6, "scene.container.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let f = out(0.2, 0.9);
    let soft = p(5., 5.4).range(1., 0.35);
    let old = p(9.9, 10.3).inv();
    let new = out(10.6, 11.1);
    let mut s = vec![
        group(
            0,
            f.range(8., 0.),
            vec![
                rect(196, 12, 392, 268, 13.).tint("none").edge("ink", 1.5),
                logo(212, 25, "ubuntu", 16., p(0.6, 1.)),
                text(236, 38, "dev", "b", 116.),
                logo(480, 25, "podbag", 15., 1.)
                    .tint("ink")
                    .alpha(p(1., 1.5)),
                text(574, 38, "podbag 0.6.1", "s", 180.)
                    .end()
                    .alpha(p(1., 1.5)),
            ],
        )
        .alpha(&f),
        node(12, 64, [124., 42.], "get", "Docker Hub", "").alpha(out(1.6, 2.1)),
        node(
            12,
            211,
            [150., 42.],
            "globe",
            "guide.browser",
            "localhost:8080",
        )
        .alpha(p(7.2, 7.5).range(0.45, 1.) * out(1.6, 2.1)),
    ];
    for (l, mb, y, a) in [("nginx", "61 MB", 85, 2.5), ("postgres", "158 MB", 175, 3.)] {
        s.push(
            wire(
                &path![(136, 85), (176, 85), (176, y), (214, y)],
                p(a - 0.2, a + 0.2),
            )
            .alpha(&soft),
        );
        for i in 0..3 {
            let b = a + f64::from(i) * 0.18;
            let (x, yy) = along(
                &path![(158, 85), (176, 85), (176, y), (250, y)],
                p(b, b + 0.75),
            );
            s.push(
                rect(x - 22, yy - 5, 44, 10, 3.)
                    .tint("wire")
                    .edge("none", 0)
                    .alpha(during(b, b + 0.75)),
            )
        }
        let v = out(a + 0.9, a + 1.3);
        s.extend([
            group(
                214,
                y - 22,
                vec![
                    bar(12, 39, 116, 16, 5., "soft"),
                    rect(6, 35, 128, 14, 6.).tint("soft").detail(),
                    rect(0, 0, 140, 44, 9.),
                    logo(12, 14, l, 16., 1),
                    text(37, 19.5, l, "b", 98.),
                    text(37, 34, mb, "s", 98.),
                ],
            )
            .alpha(&v)
            .zoom(v.range(0.96, 1.)),
            wire(&path![(354, y), (408, y)], p(a + 1.2, a + 1.6)).alpha(&soft),
        ]);
    }
    let db = path![(490, 114), (490, 146)];
    let web = path![(162, 232), (380, 232), (380, 85), (408, 85)];
    s.extend([
        card(56, "nginx", "web", "nginx 1.29", 4.3).alpha(out(3.9, 4.3)),
        wire(
            &path![(490, 204), (490, 226)],
            p(4.7, 5.) * after(10.3).inv() + p(11., 11.4),
        )
        .edge("ink", 2),
        rect(408, 146, 164, 58, 9.)
            .tint("none")
            .dash("4 4")
            .alpha(after(9.9) * new.inv()),
        card(146, "postgres", "db", "postgres 17.6", 4.8).alpha(out(4.4, 4.8) * old),
        card(
            new.range(140., 146.),
            "postgres",
            "db",
            "postgres 17.7",
            11.1,
        )
        .alpha(new),
        layer(
            out(4.6, 5.),
            vec![
                panel(466, 226, 48, 40., "cylinder", "ontint").main(),
                text(524, 244, "db-data", "m", 70.),
                text(524, 260, "scene.container.data", "s", 70.),
            ],
        ),
        wire(&db, p(5.3, 5.7)).edge("ink", 1.5),
        text(498, 134, "db:5432", "m2", 87.).alpha(p(5.5, 5.8)),
        travel(&db, 5.8, 6.3),
        back(&db, 6.4, 6.9),
        wire(&web, p(7.3, 8.)).edge("ink", 1.5),
        text(222, 250, "8080 → web:80", "m2", 146.).alpha(p(7.6, 8.)),
        travel(&web, 8.1, 8.7),
        back(&web, 8.75, 9.3),
        ok(128, 211, out(9.2, 9.5)),
        dot(196, 232, 17, "sunken").alpha(&f).detail(),
        crab(196, hop(8., 9.3) + 232, 38.).alpha(f),
    ]);
    s
}
fn card(y: impl Into<Num>, l: Key, n: Key, sub: Key, a: f64) -> Part {
    group(
        408,
        y,
        vec![
            rect(0, 0, 164, 58, 9.),
            logo(13, 13, l, 16., p(a, a + 0.3)),
            text(38, 25.5, n, "b", 100.),
            text(13, 46, sub, "s", 138.),
            light(150, 20, after(a + 0.15)),
        ],
    )
}
