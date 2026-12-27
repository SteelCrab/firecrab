use super::ai::*;
use super::*;
pub(super) fn scene(several: bool) -> Scene {
    let mut scene = Scene {
        key: "ai/acct",
        length: 13.,
        steps: vec![
            (0., "scene.acct.step1"),
            (3.4, "scene.acct.step2"),
            (6., "scene.acct.step3"),
            (9.8, "scene.acct.step4"),
        ],
        parts: draw(several),
    };
    if !several {
        scene.length = 6.;
        scene.steps.truncate(2);
    }
    scene
}

fn draw(several: bool) -> Vec<Part> {
    let done = out(2.4, 2.7);
    let personal = path![(392, 103), (422, 103), (422, 65), (452, 65)];
    let work = path![(392, 183), (422, 183), (422, 65), (452, 65)];
    let fade = p(3.5, 3.9);
    let mut s = vec![
        layer(
            out(0., 0.4),
            vec![
                rect(12, 40, 164, 140, 10.),
                panel(12, 40, 164, 20., "top10", "soft"),
                text(94, 54.5, "scene.acct.page", "t2", 150.).mid(),
                layer(
                    done.inv(),
                    vec![
                        rect(30, 74, 128, 26, 6.).tint("sunken"),
                        text(94, 91.5, "ABCD-1234", "m", 118.)
                            .mid()
                            .typed(0.6, 9., 2.4),
                        bar(30, 110, 128, 26, 6., "ink"),
                        text(94, 127, "scene.acct.continue", "t", 122.)
                            .tint("page")
                            .mid(),
                    ],
                ),
                layer(
                    &done,
                    vec![
                        ok(94, 104, done.clone()),
                        text(94, 134, "scene.acct.connected", "b", 142.).mid(),
                    ],
                ),
            ],
        ),
        click(2., 110., 124., 2.6),
        wire(&path![(176, 110), (216, 110)], p(2.5, 2.9)).edge("ink", 1.5),
        rect(216, 18, 176, 254, 12.),
        crab(238, 42, 26.),
        text(258, 46.5, "scene.acct.title", "b", 127.),
        account(
            74,
            "Codex",
            p(6.1, 7.4).range(0.62, 1.),
            after(7.4 - 1.3 * (0.02_f64 / 0.38 / 8.).powf(0.25)),
        )
        .alpha(out(2.8, 3.2)),
    ];
    if several {
        s.push(
            account(
                154,
                "scene.acct.work",
                linear(9., 11.).range(0.12, 0.14),
                0.into(),
            )
            .alpha(out(0.4, 0.8)),
        );
    }
    s.extend([
        wire(&personal, p(3.5, 4.)).edge("ink", 1.5),
        wire(&work, p(7.6, 8.1)).edge("ink", 1.5),
        group(
            452,
            18,
            vec![
                rect(0, 0, 134, 94, 11.).edge("ink", 1.5),
                logo(13, 13, "ubuntu", 16., 1),
                text(37, 26, "dev", "b", 23.),
                text(121, 26, "scene.acct.one", "s", 60.)
                    .end()
                    .alpha(out(4.55, 4.85) * after(8.25).inv()),
                text(121, 26, "scene.acct.two", "s", 60.)
                    .end()
                    .alpha(after(8.25)),
                chat(40, "scene.acct.fix", "Codex").alpha(out(4.6, 4.9)),
                chat(64, "scene.acct.home", "scene.acct.work").alpha(out(8.7, 9.)),
            ],
        )
        .alpha(out(0.5, 0.9)),
        group(
            452,
            150,
            vec![
                rect(0, 0, 134, 94, 11.).edge("ink", 1.5),
                logo(13, 13, "alpine", 16., 1),
                text(37, 26, "build", "b", 85.),
                text(13, 54, "scene.acct.none", "s", 113.),
            ],
        )
        .alpha(out(0.6, 1.) * fade.inv() + fade * 0.6),
        travel(&personal, 4.05, 4.6),
        travel(&work, 8.15, 8.7),
        travel(&personal, 10., 10.6),
        back(&personal, 10.7, 11.3),
        travel(&personal, 11.4, 12.),
    ]);
    for (a, b, label) in [
        (7.4, 8., "scene.acct.limit"),
        (8., 9.7, "scene.acct.next_work"),
    ] {
        s.push(
            text(304, 258, label, "s", 162.)
                .mid()
                .alpha(p(3.2, 3.6) * during(a, b)),
        )
    }
    s.push(click(7.55, 318., 196., 8.3));
    s
}
fn account(y: i32, n: Key, amount: Num, full: Num) -> Part {
    let mut parts = vec![
        rect(0, 0, 152, 70, 9.),
        text(12, 44, "ai.gauge.week", "s", 125.),
        logo(12, 12, "openai", 16., 1),
        text(36, 24.5, n, "b", 66.),
        bar(12, 52, 128, 5, 2.5, "soft"),
    ];
    for (op, fg, fill) in [(full.inv(), "muted", "on"), (full, "amber", "amber")] {
        parts.push(layer(
            op,
            vec![
                text(140, 24.5, "{count}%", "s", 36.)
                    .end()
                    .number(amount.clone() * 100, "round")
                    .tint(fg),
                bar(12, 52, amount.clone() * 128, 5, 2.5, fill),
            ],
        ))
    }
    group(228, y, parts)
}
fn chat(y: i32, n: Key, who: Key) -> Part {
    group(
        6,
        y,
        vec![
            bar(0, 0, 122, 20, 6., "sunken"),
            text(6, 14, n, "t2", 66.),
            text(116, 14, who, "t", 39.).end(),
        ],
    )
}
