use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "ai/auto",
        length: 13.6,
        steps: vec![
            (0., "scene.auto.step1"),
            (2.8, "scene.auto.step2"),
            (4.6, "scene.auto.step3"),
            (7.6, "scene.auto.step4"),
            (10.6, "scene.auto.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let off = p(12.2, 12.6);
    let live = off.inv() * after(4.2);
    let mut s = vec![];
    for (i, (ic, n, sub)) in [
        ("clock", "scene.auto.daily", "scene.auto.check"),
        ("git-pull-request", "scene.auto.pr", "scene.auto.review"),
        ("container", "scene.auto.unhealthy", "scene.auto.revive"),
        ("slack", "scene.auto.slack", "scene.auto.bot"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 22 + i as i32 * 60;
        let d = i as f64 * 0.1;
        let path = path![(172, y + 23), (196, y + 23), (196, 145), (236, 145)];
        let mut op = out(0.1 + d, 0.5 + d);
        if i == 0 {
            s.extend([
                wire(&path, p(0.4, 1.)).alpha(after(1.4).inv()),
                wire(&path, 1).edge("ink", 1.5).alpha(after(1.4)),
            ])
        } else {
            s.push(wire(&path, p(0.4 + d, 1. + d)));
            op = op * after(1.6).range(1., 0.55)
        }
        s.push(node(12, y, [160., 46.], ic, n, sub).alpha(op));
        if i == 0 {
            s.push(
                rect(12, y, 160, 46, 9.)
                    .tint("none")
                    .edge("ink", 1)
                    .alpha(after(1.4)),
            )
        }
    }
    let on = during(4.2, 12.4);
    s.extend([
        wire(&path![(236, 145), (322, 145)], p(0.9, 1.3)).edge("ink", 1.5),
        group(
            322,
            34,
            vec![
                rect(0, 0, 266, 186, 13.)
                    .tint("none")
                    .edge("ink", 1.5)
                    .alpha(&on),
                rect(0, 0, 266, 186, 13.)
                    .tint("none")
                    .edge("edge", 1.5)
                    .alpha(on.inv()),
                logo(16, 14, "ubuntu", 16., live),
                text(40, 27, "dev", "b", 40.),
                text(250, 27, "scene.service.off", "s", 108.)
                    .end()
                    .alpha(after(2.9).inv() + after(12.4)),
                text(250, 27, "state.starting", "s", 164.)
                    .end()
                    .alpha(during(2.9, 4.2)),
                text(250, 27, "scene.service.on", "s", 108.).end().alpha(on),
                layer(
                    during(2.9, 4.4),
                    vec![
                        bar(16, 42, 234, 3, 1.5, "soft"),
                        bar(16, 42, linear(3.2, 4.2) * 234, 3, 1.5, "ink2"),
                    ],
                ),
            ],
        )
        .alpha(out(0.3, 0.7)),
    ]);
    for (a, b, n) in [
        (4.4, 7.7, "scene.all.working"),
        (7.7, 9.7, "scene.all.permission"),
        (9.7, 10.6, "scene.all.working"),
        (10.6, 14., "scene.auto.done"),
    ] {
        s.push(
            node(338, 92, [112., 52.], "claude", "Claude", n)
                .alpha(out(4.4, 4.8) * off.inv() * during(a, b)),
        )
    }
    s.push(
        rect(338, 92, 112, 52, 9.)
            .edge("amber", 1)
            .tint("none")
            .alpha(during(7.7, 9.7)),
    );
    for (i, (ic, n, a, b)) in [
        ("terminal", "npm outdated", 5., 5.8),
        ("file-text", "package.json", 5.9, 6.7),
        ("terminal", "npm test", 6.8, 7.6),
        ("git-pull-request", "scene.auto.create", 9.8, 10.5),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 84. + i as f64 * 30.;
        let d = out(b, b + 0.25);
        s.extend([
            group(
                468,
                y,
                vec![
                    sign(0, 0, ic, 14., "ink2", 1.7).alpha(d.inv()),
                    ok(7, 7, d),
                    text(18, 11, n, "m2", 90.).tint("ink"),
                ],
            )
            .alpha(out(a - 0.1, a + 0.2) * off.inv()),
            hold(462., y - 5., 118., 23., vis(a, b) * off.inv(), "hold", 7.),
        ])
    }
    let n = vis(8., 9.8);
    let r = out(10.8, 11.3);
    let ask = path![(322, 145), (252, 145), (252, 96)];
    s.extend([
        group(
            0,
            n.range(-6., 0.),
            vec![
                rect(196, 22, 112, 74, 9.).edge("amber", 1),
                sign(206, 31, "bell", 14., "amber", 1.7),
                text(226, 42, "scene.auto.ask", "t2", 79.),
                button(206, 60, 68, "scene.ctl.once", true),
            ],
        )
        .alpha(n),
        click(9.3, 240., 76., 9.8),
        travel(
            &path![(172, 45), (196, 45), (196, 145), (322, 145)],
            1.5,
            2.8,
        ),
        travel(&ask, 7.7, 8.1),
        back(&ask, 9.4, 9.9),
        group(
            0,
            r.range(6., 0.),
            vec![
                rect(322, 232, 266, 46, 9.),
                logo(334, 247, "claude", 16., 1),
                text(358, 252, "scene.auto.check", "b", 191.),
                text(358, 267, "scene.auto.summary", "s", 191.),
                ok(568, 255, r.clone()),
            ],
        )
        .alpha(r),
        gate(252, 145, 36., 1.5, 3.6, p(0.8, 1.2)),
    ]);
    s
}
