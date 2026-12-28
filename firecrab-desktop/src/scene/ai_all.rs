use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "ai/all",
        length: 14.6,
        steps: vec![
            (0., "scene.all.step1"),
            (2.4, "scene.all.step2"),
            (5.3, "scene.all.step3"),
            (8.4, "scene.all.step4"),
            (11.6, "scene.all.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let b = out(0.2, 0.9);
    let me = out(12.5, 12.8);
    let up = path![(311, 170), (311, 245), (188, 245)];
    let say = path![(188, 144), (252, 144)];
    let mut s = vec![
        group(
            0,
            b.range(8., 0.),
            vec![
                rect(232, 14, 356, 264, 13.).tint("none").edge("ink", 1.5),
                logo(248, 27, "ubuntu", 16., 1),
                text(272, 40, "dev", "b", 110.),
                text(572, 40, "scene.all.sandbox", "s", 168.).end(),
            ],
        )
        .alpha(&b),
        rect(12, 14, 176, 180, 11.),
        crab(32, 35, 24.),
        text(50, 39.5, "scene.all.chat", "b", 130.),
        wire(&say, p(1.2, 1.6)).edge("ink", 1.5),
        wire(&up, p(1.4, 2.)),
        node(
            12,
            222,
            [176., 46.],
            "globe",
            "scene.all.provider",
            "scene.network.internet",
        )
        .alpha(out(1.4, 1.8)),
    ];
    for (i, (ic, n, sub, a, e)) in [
        ("terminal", "scene.ctl.command", "npm test", 5.5, 6.8),
        ("file-text", "scene.ctl.file", "session.ts", 7., 8.2),
        ("container", "scene.ctl.container", "api", 10.9, 11.6),
        ("monitor", "scene.all.screen", "localhost:3000", 11.7, 16.),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 54. + i as f64 * 54.;
        let v = out(1.5 + i as f64 * 0.12, 1.9 + i as f64 * 0.12);
        let path = path![(370, 144), (398, 144), (398, y + 23.), (426, y + 23.)];
        let item = node(426, y, [146., 46.], ic, n, sub);
        s.push(wire(&path, &v));
        if i == 3 {
            s.extend([
                item.alpha(v * after(12.548).inv()),
                node(426, y, [146., 46.], ic, n, "scene.work.shared").alpha(after(12.548)),
                hold(422., y - 4., 154., 54., me.clone(), "ink2", 13.),
            ])
        } else {
            s.push(item.alpha(v))
        }
        s.extend([
            hold(426., y, 146., 46., vis(a, e), "hold", 10.),
            go(&path, a - 0.35, a, 4., "hold"),
        ])
    }
    for (a, e, state) in [
        (0., 2.9, "scene.all.ready"),
        (2.9, 5.4, "scene.all.thinking"),
        (5.4, 8.5, "scene.all.working"),
        (8.5, 10.7, "scene.all.permission"),
        (10.7, 16., "scene.all.working"),
    ] {
        s.push(
            node(252, 118, [118., 52.], "claude", "Claude", state)
                .alpha(out(0.9, 1.4) * during(a, e)),
        )
    }
    let q = out(2.5, 2.8);
    let ask = vis(9., 11.2);
    s.extend([
        rect(252, 118, 118, 52, 9.)
            .edge("amber", 1)
            .tint("none")
            .alpha(during(8.5, 10.7)),
        group(
            0,
            q.range(5., 0.),
            vec![
                bar(76, 54, 102, 26, 9., "soft"),
                text(168, 71.3, "scene.all.fix", "n", 87.).end(),
            ],
        )
        .alpha(q),
        chat_step(24, 89, "terminal", "scene.all.tested", 152.).alpha(p(6.8, 7.1)),
        chat_step(24, 109, "file-text", "scene.all.fixed", 152.).alpha(p(8.2, 8.5)),
        group(
            0,
            ask.range(5., 0.),
            vec![
                rect(22, 130, 156, 56, 8.).edge("amber", 1),
                text(32, 147, "scene.all.restart", "n", 140.),
                button(32, 155, 68, "scene.ctl.once", true),
                button(106, 155, 44, "scene.ctl.deny", false),
            ],
        )
        .alpha(ask),
        chat_step(24, 129, "container", "scene.all.restarted", 152.).alpha(p(11.6, 11.9)),
        screen_tab(24, 157).alpha(out(11.7, 12.)),
        travel(&say, 2.9, 3.4),
        travel(&up, 3.5, 4.2),
        back(&up, 4.4, 5.1),
        back(&say, 8.55, 9.),
        travel(&say, 10.35, 10.8),
        gate(232, 144, 34., 8.5, 10.7, b),
        click(10.15, 70., 168., 10.6),
        click(12.5, 520., 246., 16.),
    ]);
    s
}
