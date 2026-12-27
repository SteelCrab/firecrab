use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "use/all",
        length: 12.6,
        steps: vec![
            (0., "scene.use.all.step1"),
            (2., "scene.use.all.step2"),
            (5.8, "scene.use.all.step3"),
            (8.9, "scene.use.all.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = small_app();
    let w = out(1.5, 1.9);
    let sent = out(5.4, 5.9);
    let g = vis(9., 11.);
    s.extend([
        text(30, 66, "scene.all.sandbox", "s", 106.),
        row(74, "ubuntu", "dev", true).alpha(after(1.6).inv()),
        row(74, "ubuntu", "dev", false).alpha(after(1.6)),
        row(p(5.6, 6.).range(104., 134.), "alpine", "build", false),
        sign(122, 81, "plus", 14., "ink2", 2.),
        group(
            168,
            30,
            vec![
                text(2, 10, "dev", "b", 27.),
                text(30, 10, "scene.service.on", "s", 220.),
                bar(0, 24, 404, 88, 10., "term"),
                text(18, 54, "dev", "b", 258.).tint("terminalTitle"),
                text(18, 72, "scene.all.spec", "s", 236.).tint("terminalInfo"),
                bar(260, 56, 128, 24, 7., "terminalTitle"),
                text(324, 72.2, "terminal.open", "t", 122.)
                    .mid()
                    .tint("terminalButton"),
            ],
        )
        .alpha(w.inv()),
        group(
            190,
            w.range(82., 76.),
            vec![
                text(180, 14, "scene.all.delegate", "h", 350.).mid(),
                rect(0, 34, 360, 92, 12.),
                text(16, 60, "scene.all.placeholder", "n", 327.)
                    .tint("muted")
                    .alpha(after(2.3).inv()),
                text(16, 60, "scene.all.prompt", "n", 327.)
                    .typed(2.3, 11., 2.4)
                    .alpha(after(2.3)),
                sign(14, 97, "hand", 14., "ink2", 1.7),
                text(34, 108.5, "scene.ctl.ask_first", "s", 165.),
                logo(248, 97, "claude", 14., 1),
                text(267, 108.5, "Claude", "s", 55.),
                bar(324, 92, 24, 24, 12., "ink"),
                sign(329, 97, "arrow-up", 14., "page", 2.4),
            ],
        )
        .alpha(w * sent.inv()),
        layer(
            &sent,
            vec![
                bar(20, 104, 122, 28, 7., "soft"),
                logo(37, 110, "claude", 14., 1),
                text(89, 122, "scene.work.signin", "n", 64.).mid(),
                now(125, 118).alpha(after(11.6).inv()),
                dot(131, 118, 3, "on").alpha(after(11.6)).detail(),
                wire(&path![(318, 12), (318, 278)], 1).edge("line", 1),
                bar(178, 28, 128, 26, 9., "soft"),
                text(298, 45, "scene.all.timeout", "n", 113.).end(),
                text(156, 76, "scene.all.logs", "s", 156.).alpha(p(6.2, 6.5)),
                text(156, 94, "scene.all.changed", "s", 156.).alpha(p(7.9, 8.2)),
            ],
        ),
        group(
            0,
            g.range(5., 0.),
            vec![
                rect(160, 108, 146, 60, 8.).edge("amber", 1),
                text(170, 126, "scene.all.try", "n", 128.),
                button(170, 136, 68, "scene.ctl.once", true),
                button(244, 136, 44, "scene.ctl.deny", false),
            ],
        )
        .alpha(g),
    ]);
    let mut screen = vec![bar(0, 0, 238, 140, 9., "term")];
    for (i, n) in [
        "$ npm test",
        "✓ login",
        "✕ session 30s",
        "$ sed -i … session.ts",
        "✓ session 24h",
    ]
    .into_iter()
    .enumerate()
    {
        let a = 6.1 + i as f64 * 0.5;
        screen.push(
            text(14, 26 + i as i32 * 21, n, "m", 210.)
                .tint("terminalText")
                .alpha(p(a, a + 0.2) * after(8.9).inv()),
        )
    }
    screen.push(
        form(
            33,
            8,
            172.,
            mail().alpha(after(11.)),
            mask().alpha(0),
            0.into(),
            out(11.6, 11.9),
        )
        .alpha(after(8.9)),
    );
    s.extend([
        group(334, 30, screen).alpha(&sent),
        hold(
            334.,
            30.,
            238.,
            140.,
            sent * during(9., 11.).inv() * p(11.9, 12.2).inv(),
            "hold",
            10.,
        ),
    ]);
    for (i, (ic, n, a)) in [
        ("terminal", "npm test", 6.2),
        ("file-text", "session.ts", 7.6),
        ("monitor", "scene.all.login", 11.),
    ]
    .into_iter()
    .enumerate()
    {
        s.push(
            group(
                334,
                184 + i as i32 * 28,
                vec![
                    sign(4, 3, ic, 14., "ink2", 1.7),
                    text(26, 14.5, n, "n", 201.),
                ],
            )
            .alpha(out(a, a + 0.3)),
        )
    }
    s.extend([
        pointer(
            &[
                (1.4, 129., 88., true),
                (2.1, 300., 140., true),
                (5.3, 538., 180., true),
            ],
            5.8,
        ),
        click(10.6, 204., 150., 11.1),
    ]);
    s
}
