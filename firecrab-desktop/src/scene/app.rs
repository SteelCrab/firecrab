use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "app",
        length: 13.2,
        steps: vec![
            (0., "scene.app.step1"),
            (2.2, "scene.app.step2"),
            (5.2, "scene.app.step3"),
            (7.6, "scene.app.step4"),
            (9.4, "scene.app.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let line = path![(404, 145), (330, 145)];
    let back = path![(330, 145), (404, 145)];
    let off = p(10., 10.3) - p(11.3, 11.6);
    let stopped = during(10.15, 11.45);
    let run = out(1.1, 1.5) * p(8.7, 9.).inv() + out(11.8, 12.1);
    let b = out(0.2, 0.8);
    let mut s = vec![
        rect(14, 14, 316, 264, 12.),
        text(30, 37, computer(), "b", 250.),
        rect(34, 54, 150, 104, 8.).tint("sunken").detail(),
    ];
    for (i, c) in ["close", "minimize", "expand"].into_iter().enumerate() {
        s.push(dot(46 + i as i32 * 11, 66, 3.5, c).detail())
    }
    for (i, w) in [104, 88, 112, 60].into_iter().enumerate() {
        s.push(bar(48, 86 + i as i32 * 15, w, 5, 2.5, "soft"))
    }
    s.push(rect(96, 234, 152, 34, 10.).tint("sunken").detail());
    for i in 0..3 {
        s.push(bar(104 + i * 28, 240, 22, 22, 6., "soft"))
    }
    let dock = out(9.6, 10.1);
    let drag = p(3.7, 4.3);
    let x = drag.range(118., 130.);
    let y = drag.range(98., 84.);
    let size = p(4.4, 5.);
    let open = out(3.1, 3.5);
    let again = out(12.3, 12.7);
    s.extend([
        wire(&path![(191, 241), (191, 261)], 1)
            .edge("edge", 1)
            .detail(),
        group(
            198,
            dock.range(222., 240.) + Num::Hop(10.8, 11.9, 5.),
            vec![
                bar(0, 0, 22, 22, 6., "ubuntu"),
                sign(4, 4, "doc", 14., "white", 2.),
            ],
        )
        .alpha(dock),
        wire(&back, p(0.8, 1.2)).edge("ink", 1.5),
        window(x.clone(), y.clone(), size, open.clone(), true).alpha(open * out(8.3, 8.5).inv()),
        window(130.into(), 84.into(), 1.into(), again.clone(), false).alpha(again),
        group(
            0,
            b.range(8., 0.),
            vec![
                rect(404, 64, 182, 162, 12.)
                    .edge("edge", 1.5)
                    .alpha(&stopped),
                rect(404, 64, 182, 162, 12.)
                    .edge("ink", 1.5)
                    .alpha(stopped.inv()),
                logo(419, 80, "ubuntu", 16., off.inv() * p(0.6, 0.9)),
                text(443, 93, "dev", "b", 50.),
                text(572, 93, "scene.service.on", "s", 76.)
                    .end()
                    .alpha(stopped.inv()),
                text(572, 93, "scene.service.off", "s", 76.)
                    .end()
                    .alpha(during(10.15, 11.)),
                text(577, 110, "state.starting", "s", 164.)
                    .end()
                    .alpha(during(11., 11.45)),
            ],
        )
        .alpha(&b),
        rect(418, 122, 154, 46, 9.)
            .dash("4 4")
            .tint("none")
            .alpha(b.clone() * 0.8 * run.inv()),
        group(
            418,
            122,
            vec![
                rect(0, 0, 154, 46, 9.),
                sign(12, 15, "doc", 16., "ink2", 1.6),
                text(37, 27.5, "scene.app.editor", "b", 97.),
                dot(140, 23, 3, "on").detail(),
            ],
        )
        .alpha(run),
        text(495, 200, "gnome-text-editor", "m2", 154.)
            .mid()
            .alpha(during(1.164, 8.85) + after(11.848)),
    ]);
    for i in 0..4 {
        let a = 2.4 + f64::from(i) * 0.28;
        s.push(travel(&line, a, a + 0.6))
    }
    for i in 0..5 {
        let a = 5.45 + f64::from(i) * 0.32;
        s.extend([
            go(&back, a, a + 0.23, 3., "ink"),
            go(&line, a + 0.25, a + 0.45, 3., "ink"),
        ])
    }
    let mv = p(3.5, 3.9);
    s.extend([
        travel(&back, 8.45, 8.8),
        travel(&back, 10.95, 11.35),
        travel(&line, 12.05, 12.4),
        dot(367, 145, 18, "sunken").alpha(&b).detail(),
        crab(
            367,
            hop(2.4, 4.) + hop(5.4, 7.2) + hop(11., 12.3) + 145,
            40.,
        )
        .alpha(b),
        sign(
            x + mv.range(90., 60.),
            y + mv.range(42., 12.),
            "arrow",
            16.,
            "ink",
            1.2,
        )
        .alpha(vis(3.5, 5.)),
        sign(
            p(7.7, 8.2).range(250., 299.),
            p(7.7, 8.2).range(150., 96.),
            "arrow",
            16.,
            "ink",
            1.2,
        )
        .alpha(vis(7.7, 8.7)),
        sign(
            p(10.4, 10.75).range(250., 209.),
            p(10.4, 10.75).range(206., 252.),
            "arrow",
            16.,
            "ink",
            1.2,
        )
        .alpha(vis(10.4, 11.6)),
    ]);
    s
}
fn window(x: Num, y: Num, size: Num, open: Num, typing: bool) -> Part {
    let k = open.range(0.96, 1.);
    let w = size.range(152., 184.);
    let mut greeting = text(14, 50, "scene.app.hello", "n", 143.);
    if typing {
        greeting = greeting.typed(5.55, 5. / 1.6, 2.).alpha(after(5.2))
    }
    group(
        x + k.inv() * 92,
        y + k.inv() * 60,
        vec![
            rect(0, 0, &w, size.range(100., 122.), 10.).edge("wire", 1),
            panel(0, 0, &w, 26., "top10", "soft"),
            text(w.clone() * 0.5, 17.5, "scene.app.editor", "tiny", 108.).mid(),
            group(
                w - 14,
                13,
                vec![
                    dot(0, 0, 7, "page").detail(),
                    sign(0, 0, "closeX", 14., "ink2", 1.3),
                ],
            ),
            greeting,
        ],
    )
    .zoom(k)
}
