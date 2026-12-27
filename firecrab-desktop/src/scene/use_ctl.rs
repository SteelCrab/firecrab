use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "use/ctl",
        length: 10.4,
        steps: vec![
            (0., "scene.use.ctl.step1"),
            (2.6, "scene.use.ctl.step2"),
            (5.2, "scene.use.ctl.step3"),
            (8., "scene.use.ctl.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = menu(2);
    let q = vis(5.3, 7.8);
    let switch = 8.45;
    let other = after(switch);
    let custom = during(1.5, switch);
    s.extend([
        text(170, 38, "scene.ctl.title", "b", 288.),
        rect(486, 22, 86, 26, 7.),
        layer(
            other.inv(),
            vec![
                logo(495, 28, "ubuntu", 14., 1),
                text(515, 39.5, "dev", "n", 35.),
            ],
        ),
        layer(
            other,
            vec![
                logo(495, 28, "alpine", 14., 1),
                text(515, 39.5, "build", "n", 35.),
            ],
        ),
        sign(552, 29, "chevron-down", 12., "ink2", 1.7),
        bar(168, 58, 404, 32, 9., "soft"),
    ]);
    for (i, n) in [
        "scene.ctl.view",
        "scene.ctl.ask_first",
        "scene.ctl.approve",
        "scene.ctl.all",
    ]
    .into_iter()
    .enumerate()
    {
        let x = 170. + i as f64 * 100.5;
        let sel = match i {
            1 => during(1.5, 3.9),
            2 => custom.inv(),
            _ => 0.into(),
        };
        s.extend([
            bar(x, 60, 99, 28, 7., "page").alpha(&sel),
            text(x + 49.5, 78.5, n, "b", 95.).mid().alpha(&sel),
            text(x + 49.5, 78.5, n, "n", 95.).mid().alpha(sel.inv()),
        ])
    }
    for (i, (ic, n)) in [
        ("terminal", "scene.ctl.command"),
        ("file-text", "scene.ctl.file"),
        ("container", "scene.ctl.container"),
        ("globe", "scene.network.internet"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 102 + i as i32 * 42;
        s.extend([
            icon(176, y + 11, ic),
            text(202, f64::from(y) + 23.5, n, "n", 215.),
            bar(432, y + 5, 140, 28, 8., "soft"),
        ]);
        let ask = match i {
            1 => during(1.5, 3.9),
            2 => during(7.1, switch).inv(),
            _ => custom.clone(),
        };
        for (k, n) in ["scene.ctl.ask", "scene.ctl.allow", "scene.ctl.block"]
            .into_iter()
            .enumerate()
        {
            let selected = match k {
                0 => ask.clone(),
                1 => ask.inv(),
                _ => 0.into(),
            };
            let x = 434. + k as f64 * 45.5;
            s.extend([
                bar(x, y + 7, 45, 24, 6., "page").alpha(&selected),
                text(x + 22.5, y + 23, n, "t2", 41.).mid().alpha(&selected),
                text(x + 22.5, y + 23, n, "t2", 41.)
                    .mid()
                    .tint("muted")
                    .alpha(selected.inv()),
            ])
        }
        if i < 3 {
            s.push(
                wire(&path![(176, y + 42), (572, y + 42)], 1)
                    .edge("line", 1)
                    .detail(),
            )
        }
    }
    s.extend([
        bar(151, 13, 436, 264, 11., "page").alpha(q.clone() * 0.72),
        group(
            0,
            q.range(6., 0.),
            vec![
                rect(214, 94, 300, 92, 11.).edge("amber", 1),
                text(230, 120, "scene.all.restart", "b", 270.),
                text(230, 137, "podbag restart api", "m2", 270.),
                button(230, 150, 76, "scene.ctl.once", true),
                button(312, 150, 104, "scene.ctl.always", false),
                button(422, 150, 50, "scene.ctl.deny", false),
            ],
        )
        .alpha(q),
        pointer(
            &[
                (1.45, 322., 76., true),
                (3.85, 498., 164., true),
                (7.1, 364., 164., true),
            ],
            7.8,
        ),
        click(8.25, 540., 38., 16.),
    ]);
    s
}
