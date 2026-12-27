use super::ai::*;
use super::*;
pub(super) fn scene(folder: bool) -> Scene {
    Scene {
        key: "ai/ctl",
        length: 14.,
        steps: vec![
            (0., "scene.ctl.step1"),
            (2.3, "scene.ctl.step2"),
            (4.8, "scene.ctl.step3"),
            (8.3, "scene.ctl.step4"),
            (
                10.9,
                if folder {
                    "scene.ctl.step5"
                } else {
                    "scene.ctl.step5_plain"
                },
            ),
        ],
        parts: draw(folder),
    }
}
fn draw(folder: bool) -> Vec<Part> {
    let wall = out(11., 11.5);
    let dim = wall.range(1., 0.3);
    let mut s = vec![];
    let mut table = vec![
        rect(186, 18, 206, 254, 12.),
        crab(208, 42, 26.),
        text(228, 46.5, "scene.ctl.title", "b", 115.),
        text(378, 46.5, "dev", "s", 32.).end(),
    ];
    let mut checks = vec![
        rect(0, 0, 136, 108, 12.).edge("ink", wall.range(1.5, 3.)),
        logo(14, 14, "ubuntu", 16., 1),
        text(38, 27, "dev", "b", 88.),
    ];
    let mut chips = vec![];
    for (i, (ic, name, state, a, b, request, w)) in [
        (
            "terminal",
            "scene.ctl.command",
            "scene.ctl.allow",
            2.9,
            3.4,
            "npm test",
            58,
        ),
        (
            "file-text",
            "scene.ctl.file",
            "scene.ctl.allow",
            3.9,
            4.4,
            "session.ts",
            66,
        ),
        (
            "container",
            "scene.ctl.container",
            "scene.ctl.ask",
            5.5,
            7.2,
            "scene.ctl.restart",
            78,
        ),
        (
            "box",
            "scene.ctl.shutdown",
            "scene.ctl.block",
            9.,
            9.9,
            "scene.ctl.shutdown",
            122,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 87 + i as i32 * 47;
        let delay = i as f64 * 0.08;
        let left = path![(130, 146), (158, 146), (158, y), (186, y)];
        let right = path![(392, y), (420, y), (420, 146), (450, 146)];
        s.push(wire(&left, p(0.3 + delay, 0.9 + delay)).alpha(&dim));
        if i < 3 {
            s.push(wire(&right, p(0.5 + delay, 1.1 + delay)).alpha(&dim));
            let end = [3.8, 4.8, 7.9][i];
            let yy = 50 + i as i32 * 20;
            checks.extend([
                ok(22, yy, out(end, end + 0.3)),
                text(
                    38,
                    yy + 4,
                    ["npm test", "session.ts", "scene.ctl.api"][i],
                    "m2",
                    92.,
                )
                .alpha(p(end, end + 0.3)),
            ]);
            chips.push(moving(&right, [3.2, 4.2, 7.25][i], end, request, w))
        } else {
            let mut reverse = left;
            reverse.reverse();
            chips.push(moving(&reverse, 9.7, 10.4, "scene.ctl.blocked", 38))
        }
        chips.push(moving(
            &left,
            [2.3, 3.3, 4.95, 8.4][i],
            [2.95, 3.95, 5.6, 9.1][i],
            request,
            w,
        ));
        table.push(bar(194, y - 19, 190, 38, 8., "soft").alpha(vis(a, b)));
        if i == 2 {
            table.push(hold(
                196.,
                f64::from(y - 17),
                186.,
                34.,
                vis(a, b),
                "amber",
                9.,
            ))
        }
        let (bg, edge, fg) = match i {
            3 => ("ink", "none", "page"),
            2 => ("amberbg", "none", "amber"),
            _ => ("page", "edge", "ink"),
        };
        table.extend([
            icon(198, y - 8, ic),
            text(218, f64::from(y) + 4.5, name, "n", 116.),
            rect(336, y - 11, 42, 22, 6.)
                .tint(bg)
                .edge(edge, 1)
                .detail(),
            text(357, y + 4, state, "t2", 38.).mid().tint(fg),
        ])
    }
    let wait = during(5.6, 7.2);
    let no = during(9.6, 10.9);
    s.extend([
        layer(out(0.1, 0.6) * wall.inv() + dim * wall, table),
        node(12, 120, [118., 52.], "claude", "Claude", "")
            .alpha(out(0., 0.5) * wait.inv() * no.inv()),
        node(
            12,
            120,
            [118., 52.],
            "claude",
            "Claude",
            "scene.ctl.blocked",
        )
        .alpha(no),
        node(
            12,
            120,
            [118., 52.],
            "claude",
            "Claude",
            "scene.all.waiting",
        )
        .alpha(wait),
        group(450, 92, checks).alpha(out(0.3, 0.8)),
    ]);
    s.extend(chips);
    let q = vis(5.8, 7.2);
    s.extend([
        group(
            0,
            q.range(5., 0.),
            vec![
                rect(436, 212, 150, 62, 9.).edge("amber", 1),
                text(448, 231, "scene.all.restart", "n", 132.),
                button(448, 241, 68, "scene.ctl.once", true),
                button(522, 241, 44, "scene.ctl.deny", false),
            ],
        )
        .alpha(q),
        click(6.8, 486., 255., 7.2),
        cross(186, 228, vis(9.1, 9.9)),
    ]);
    if folder {
        let link = path![(518, 200), (518, 226)];
        s.extend([
            wire(&link, p(11.3, 11.6)).edge("ink", 2),
            node(
                450,
                226,
                [136., 46.],
                "folder",
                "~/work/shop",
                "scene.ctl.folder",
            )
            .alpha(out(11.4, 11.8)),
            travel(&link, 11.9, 12.3),
            back(&link, 12.4, 12.8),
        ]);
    }
    s
}
fn moving(path: &[Point], a: f64, b: f64, n: Key, w: i32) -> Part {
    let (x, y) = along(path, p(a, b));
    let half = f64::from(w) * 0.5;
    group(
        x - half,
        y - 10,
        vec![
            rect(0, 0, w, 20, 6.).edge("ink", 1),
            text(half, 13.8, n, "t2", f64::from(w) - 4.).mid(),
        ],
    )
    .alpha(out(a, a + 0.15) * out(b, b + 0.1).inv())
}
