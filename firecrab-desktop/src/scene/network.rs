use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "network",
        length: 10.2,
        steps: vec![
            (0., "scene.network.step1"),
            (2.6, "scene.network.step2"),
            (4.4, "scene.network.step3"),
            (6.2, "scene.network.step4"),
            (8.1, "scene.network.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = vec![
        wire(&path![(169, 41), (209, 41), (209, 92)], p(0.5, 1.)),
        wire(
            &path![(169, 237), (185, 237), (185, 92), (209, 92)],
            p(0.6, 1.2),
        )
        .dash("3 4"),
    ];
    for (y, name, ip, x, a) in [
        (92, "sandbox", "172.31.240.0/24", 279.78125, 0.1),
        (214, "lab", "172.31.10.0/24", 246.84375, 0.3),
    ] {
        let v = p(a, a + 0.8);
        s.extend([
            wire(&path![(209, y), (584, y)], &v).edge("ink", 2.5),
            layer(
                v,
                vec![
                    text(225, y - 10, name, "b", x - 226.),
                    text(x, y - 10, ip, "s", 150.),
                    dot(209, y, 5.5, "page").edge("ink", 2),
                ],
            ),
        ]);
    }
    s.extend([
        node(61, 20, [108., 42.], "net", "scene.network.internet", ""),
        node(
            16,
            216,
            [153., 42.],
            "laptop",
            "scene.network.local",
            "localhost",
        ),
    ]);
    for (i, (n, l, x, y, ip)) in [
        ("dev", "ubuntu", 229, 92, "172.31.240.2"),
        ("web-test", "fedora", 371, 92, "172.31.240.3"),
        ("db", "debian", 229, 214, "172.31.10.2"),
    ]
    .into_iter()
    .enumerate()
    {
        let a = 0.9 + i as f64 * 0.25;
        let v = out(a, a + 0.5);
        s.extend([
            wire(&path![(x + 62, y), (x + 62, y + 18)], &v),
            sandbox(
                x,
                v.range(26., 18.) + y,
                [128., 42.],
                n,
                l,
                ip,
                p(a + 0.4, a + 0.7),
            )
            .alpha(v),
        ])
    }
    let peer = path![(291, 110), (291, 92), (433, 92), (433, 110)];
    let net = path![(291, 110), (291, 92), (209, 92), (209, 41), (169, 41)];
    s.extend([
        travel(&peer, 2.8, 3.7),
        back(&peer, 3.8, 4.3),
        travel(
            &path![(291, 110), (291, 92), (209, 92), (209, 156)],
            4.7,
            5.6,
        ),
        cross(209, 156, vis(5.55, 6.2)),
        wire(&path![(209, 98), (209, 208)], vis(4.5, 6.2)).dash("2 5"),
        travel(&net, 6.4, 7.4),
        back(&net, 7.45, 8.),
        dot(209, 62, 16, "sunken").detail(),
        crab(209, hop(6.7, 7.7) + 60, 36.).alpha(p(0.6, 1.1)),
        travel(
            &path![(169, 237), (185, 237), (185, 92), (433, 92), (433, 110)],
            8.4,
            9.6,
        ),
        text(16, 275, "8080 → web-test:80", "s", 150.).alpha(p(8.2, 8.5)),
    ]);
    s
}
