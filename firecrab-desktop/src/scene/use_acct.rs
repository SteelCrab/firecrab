use super::ai::*;
use super::*;
pub(super) fn scene(several: bool) -> Scene {
    let mut scene = Scene {
        key: "use/acct",
        length: 11.6,
        steps: vec![
            (0., "scene.use.acct.step1"),
            (4.3, "scene.use.acct.step2"),
            (7.6, "scene.use.acct.step3"),
            (9.4, "scene.use.acct.step4"),
        ],
        parts: draw(several),
    };
    if !several {
        scene.length = 9.4;
        scene.steps.truncate(3);
    }
    scene
}

fn draw(several: bool) -> Vec<Part> {
    let mut s = menu(3);
    let m = vis(1.25, 2.5);
    let code = vis(4.4, 7.5);
    let r = out(7.7, 8.1);
    let k = vis(2.75, 4.1);
    s.extend([
        text(170, 38, "scene.acct.title", "b", 300.),
        button(482, 20, 90, "scene.acct.add", true),
    ]);
    if several {
        s.push(account(false, several));
    }
    s.push(group(0, r.range(8., 0.), vec![account(true, several)]).alpha(r));
    let mut providers = vec![
        rect(410, 50, 162, 128, 10.),
        bar(415, 55, 152, 28, 7., "soft").alpha(after(2.1)),
    ];
    for (i, (ic, n)) in [
        ("openai", "Codex"),
        ("claude", "Claude"),
        ("gemini", "Gemini"),
        ("grok", "Grok"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = i as i32 * 30;
        providers.extend([
            logo(426, 61 + y, ic, 16., 1),
            text(452, 74 + y, n, "n", 112.),
        ])
    }
    s.push(group(0, m.range(-5., 0.), providers).alpha(m));
    let mut page = vec![
        rect(220, 78, 300, 150, 12.),
        panel(220, 78, 300, 24., "top12", "soft"),
        text(370, 94.5, "scene.acct.page", "t2", 272.).mid(),
        text(370, 126, "scene.acct.enter", "n", 266.).mid(),
    ];
    for (i, ch) in ["A", "B", "C", "D", "1", "2", "3", "4"]
        .into_iter()
        .enumerate()
    {
        let x = 250 + i as i32 * 30 + if i > 3 { 4 } else { -4 };
        page.extend([
            rect(x, 138, 26, 32, 6.).tint("sunken"),
            text(x + 13, 159, ch, "m", 20.)
                .mid()
                .alpha(after(5. + i as f64 * 0.13)),
        ])
    }
    page.extend([
        button(330, 186, 80, "scene.acct.next", true),
        rect(168, 240, 404, 30, 8.).tint("sunken"),
        text(182, 259.5, "scene.acct.code", "n", 120.),
        text(306, 259.5, "ABCD-1234", "m", 172.),
        now(546, 255),
    ]);
    s.extend([
        group(0, code.range(6., 0.), page).alpha(code),
        group(
            0,
            k.range(-5., 0.),
            vec![
                rect(410, 50, 162, 72, 10.),
                bar(415, 55, 152, 28, 7., "soft").alpha(after(3.55)),
                logo(426, 61, "ubuntu", 16., 1),
                text(452, 74, "dev", "n", 84.),
                sign(546, 62, "check", 14., "ink", 2.4).alpha(after(3.6)),
                logo(426, 91, "alpine", 16., 1),
                text(452, 104, "build", "n", 99.),
            ],
        )
        .alpha(k),
        pointer(
            &[
                (1.2, 527., 34., true),
                (2.15, 500., 72., true),
                (3.6, 500., 74., true),
                (7., 374., 200., true),
            ],
            7.5,
        ),
    ]);
    if several {
        s.push(click(10.15, 186., 158., 16.));
    }
    s
}
fn account(work: bool, several: bool) -> Part {
    let choice = if several { p(10.2, 10.4) } else { 1.into() };
    let (y, name, sub, os, tag, usage, on, selected) = if work {
        (
            if several { 128 } else { 62 },
            "scene.acct.work",
            "work@example.com",
            "ubuntu",
            p(8.1, 8.4),
            0.12,
            choice,
            if several { after(10.3) } else { 1.into() },
        )
    } else {
        (
            62,
            "scene.acct.personal",
            "me@example.com",
            "alpine",
            1.into(),
            0.81,
            choice.inv(),
            after(10.3).inv(),
        )
    };
    group(
        168,
        y,
        vec![
            rect(0, 0, 404, 58, 10.).alpha(selected.inv()),
            rect(0, 0, 404, 58, 10.).edge("ink", 1).alpha(selected),
            dot(18, 29, 6, "page").edge("faint", 1.5).detail(),
            dot(18, 29, on * 4, "ink").detail(),
            logo(34, 21, "openai", 16., 1),
            text(60, 26, name, "b", 148.),
            text(60, 43, sub, "s", 148.),
            group(
                214,
                17,
                vec![bar(0, 0, 24, 24, 6., "sunken"), logo(5, 5, os, 14., 1)],
            )
            .alpha(tag),
            bar(270, 27, 84, 5, 2.5, "soft"),
            bar(
                270,
                27,
                84. * usage,
                5,
                2.5,
                if work { "on" } else { "amber" },
            ),
            text(392, 33, "{count}%", "s", 35.)
                .end()
                .number(100. * usage, "round"),
        ],
    )
}
