use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "schedule",
        length: 11.6,
        steps: vec![
            (0., "scene.schedule.step1"),
            (2.9, "scene.schedule.step2"),
            (5.2, "scene.schedule.step3"),
            (7.4, "scene.schedule.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let left = 152.;
    let width = 572. - left;
    let x = |v: f64| left + width * v / 24.;
    let late = after(7.8);
    let hour = linear(0.6, 7.) * 24 * late.inv() + linear(8.2, 10.8).range(6., 15.) * &late;
    let wake = 8.2 + 2.6 * 5. / 9.;
    let on = during(3., 5.4) + after(wake);
    let mut s = vec![
        bar(left, 94, x(6.) - left, 34, 0., "night"),
        bar(x(19.), 94, 572. - x(19.), 34, 0., "night"),
        wire(&path![(left, 128), (572, 128)], 1).edge("ink", 2),
    ];
    for i in 0..=24 {
        let xx = x(i.into());
        s.push(
            wire(
                &path![(xx, 128), (xx, if i % 6 == 0 { 136 } else { 132 })],
                1,
            )
            .edge("wire", 1)
            .detail(),
        );
        if i % 6 == 0 {
            s.push(
                text(xx, 152, "scene.schedule.hour", "s", 50.)
                    .mid()
                    .number(i, "round"),
            )
        }
    }
    s.extend([
        text(16, 116, "scene.schedule.days", "b", 118.),
        text(16, 132, "Asia/Seoul", "s", 88.),
    ]);
    for (v, n, hit) in [
        (9., "scene.schedule.start", during(3., 7.8) + after(wake)),
        (18., "scene.schedule.stop", during(5.4, 7.8)),
    ] {
        let xx = x(v);
        s.push(wire(&path![(xx, 128), (xx, 82)], 1).edge("ink", 1.5));
        for (op, bg, fg) in [(hit.inv(), "page", "ink"), (hit, "ink", "page")] {
            s.push(
                group(
                    xx - 50.,
                    54,
                    vec![
                        rect(0, 0, 100, 28, 7.).edge("ink", 1).tint(bg),
                        text(50, 18.5, n, "b", 94.).mid().tint(fg),
                    ],
                )
                .alpha(op),
            )
        }
    }
    s.extend([
        logo(16, 199, "ubuntu", 18., &on),
        text(42, 206, "dev", "b", 64.),
        text(42, 221, "scene.service.on", "s", 64.).alpha(&on),
        text(42, 221, "scene.service.off", "s", 64.).alpha(on.inv()),
        rect(left, 190, width, 40, 9.),
        bar(
            x(9.),
            191,
            linear(3., 5.4) * (x(18.) - x(9.)),
            38,
            0.,
            "ontint",
        )
        .alpha(late.inv()),
        bar(
            x(11.),
            191,
            linear(wake, 10.8) * (x(15.) - x(11.)),
            38,
            0.,
            "ontint",
        ),
        layer(
            out(7.7, 8.1),
            vec![
                bar(x(8.), 94, x(11.) - x(8.), 136, 0., "night"),
                rect(x(8.), 94, x(11.) - x(8.), 136, 0.)
                    .tint("none")
                    .edge("wire", 1)
                    .dash("3 4"),
                text(x(9.5), 214, "scene.schedule.sleep", "s", 50.).mid(),
            ],
        ),
    ]);
    for (v, a, n) in [
        (9., 3., "scene.service.on"),
        (18., 5.4, "scene.service.off"),
        (11., wake, "scene.schedule.once"),
    ] {
        s.push(layer(
            if v == 11. { late.clone() } else { late.inv() },
            vec![
                ok(x(v), 210, out(a, a + 0.3)),
                text(x(v) + 14., 214, n, "s", 90.).alpha(p(a, a + 0.3)),
            ],
        ))
    }
    s.push(
        group(
            hour.clone() * (width / 24.) + left,
            0,
            vec![
                wire(&path![(0, 94), (0, 136)], 1).edge("ink", 1.5),
                wire(&path![(0, 159), (0, 199)], 1).edge("ink", 1.5),
                wire(&path![(0, 221), (0, 244)], 1).edge("ink", 1.5),
                crab(0, 128, 34.),
                bar(-24, 246, 48, 20, 6., "ink"),
                text(0, 260, "{count}", "m", 46.)
                    .mid()
                    .tint("page")
                    .number(hour, "clock"),
            ],
        )
        .alpha(p(7.1, 7.4).inv() + p(7.9, 8.2)),
    );
    s
}
