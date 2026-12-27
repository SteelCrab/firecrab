use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "image",
        length: 8.4,
        steps: vec![
            (0., "scene.image.step1"),
            (3., "scene.image.step2"),
            (5., "scene.image.step3"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = vec![
        wire(&path![(146, 145), (234, 145)], p(0., 0.5)),
        node(18, 124, [128., 42.], "net", "Docker Hub", "ubuntu:26.04"),
    ];
    let merge = p(3.1, 4.1);
    let mut got = Num::from(0);
    for (i, mb) in [30, 19, 16, 11].into_iter().enumerate() {
        let i = i as f64;
        let a = 0.35 + i * 0.6;
        let v = p(a, a + 0.75);
        got = got + v.clone() * mb;
        let y = v.clone() * (merge.range(186. - i * 24., 137.) - 136) + 136;
        let fade = v.clone() * 4;
        let part = group(
            v.range(70., 238.),
            y,
            vec![
                rect(0, 0, 128, 18, 5.),
                bar(6, 6, 74. - 34. * i / 3., 6, 3., "wire"),
            ],
        )
        .zoom(v.range(0.45, 1.))
        .alpha(fade);
        s.push(layer(p(3.7, 4.1).inv(), vec![part]));
    }
    let d = out(3.7, 4.3);
    s.extend([
        text(302, 228, "{count} / 76 MB", "s", 154.)
            .mid()
            .number(got, "round")
            .alpha(vis(0.5, 3.3)),
        crab(302, hop(0.5, 4.2) + 86, 40.),
        group(
            d.range(238., 232.),
            d.range(117., 114.),
            vec![
                rect(0, 0, 140, 62, 9.),
                logo(12, 12, "ubuntu", 18., 1),
                text(38, 25, "Ubuntu 26.04", "b", 96.),
                text(12, 49, "scene.image.disk", "s", 118.),
            ],
        )
        .alpha(&d)
        .zoom(d.range(0.96, 1.)),
    ]);
    for (i, (name, y)) in [("dev", 44), ("shop", 186)].into_iter().enumerate() {
        let i = i as f64;
        let a = 5. + i * 0.55;
        let v = p(a, a + 0.9);
        let w = v.range(100., 130.);
        let line = p(4.6 + i * 0.2, 5. + i * 0.2);
        let op = out(0.2 + i * 0.1, 0.7 + i * 0.1) * 0.45 * line.inv() + &line;
        let (x, yy) = along(
            &path![(302, 145), (402, 145), (402, y + 45), (506, y + 45)],
            v,
        );
        s.extend([
            wire(
                &path![(372, 145), (402, 145), (402, y + 30), (430, y + 30)],
                line,
            ),
            group(
                430,
                y,
                vec![
                    rect(0, 0, 152, 62, 9.),
                    logo(11, 11, "ubuntu", 16., p(a + 0.9, a + 1.2)),
                    text(36, 24, name, "b", 92.),
                    light(138, 19, after(a + 1.1)),
                    rect(11, 38, 130, 14, 4.)
                        .dash("3 3")
                        .tint("none")
                        .alpha(p(a + 0.8, a + 1.).inv())
                        .detail(),
                ],
            )
            .alpha(op),
            rect(x - w.clone() * 0.5, yy - 7, w, 14, 4.)
                .tint("wire")
                .edge("none", 0)
                .alpha(after(a)),
            text(506, y + 49, "scene.image.copy", "tiny", 125.)
                .mid()
                .alpha(p(a + 0.8, a + 1.1)),
        ]);
    }
    s
}
