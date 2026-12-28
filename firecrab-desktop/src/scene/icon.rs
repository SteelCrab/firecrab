use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "icon",
        length: 7.8,
        steps: vec![
            (0., "scene.icon.step1"),
            (2.1, "scene.icon.step2"),
            (5., "scene.icon.step3"),
        ],
        parts: draw(),
    }
}

// The release reader only accepts constants and bounded keyframes.
fn visible(start: f64, end: f64, duration: f64) -> Num {
    Num::Keys(vec![
        (start, 0., Curve::Out),
        (start + duration, 1., Curve::Out),
        (end, 1., Curve::Out),
        (end + duration * 0.7, 0., Curve::Out),
    ])
}

fn pointer() -> Part {
    let position = |a: f64, b, offset| {
        Num::Keys(vec![
            (1.4, a + offset, Curve::Io),
            (1.9, a, Curve::Io),
            (4.3, a, Curve::Io),
            (4.8, b, Curve::Io),
        ])
    };
    let click = |rest, down| {
        Num::Keys(
            [1.95, 4.85]
                .into_iter()
                .flat_map(|t| {
                    [
                        (t, rest, Curve::Out),
                        (t + 0.10, down, Curve::Out),
                        (t + 0.12, down, Curve::Out),
                        (t + 0.19, rest, Curve::Out),
                    ]
                })
                .collect(),
        )
    };
    group(
        position(265., 385., 34.),
        position(149., 238., 30.),
        vec![
            dot(0, 0, click(0., 10.), "ink")
                .alpha(click(0., 0.14))
                .detail(),
            sign(0, 0, "pointer", 16., "ink", 1.3),
        ],
    )
    .alpha(visible(1.4, 5.2, 0.25))
    .zoom(click(1., 0.92))
}

fn draw() -> Vec<Part> {
    let previous = Num::Keys(vec![(5., 1., Curve::Out), (5.25, 0., Curve::Out)]);
    let mut parts = vec![
        rect(16, 12, 568, 264, 13.).tint("page").edge("edge", 1.),
        rect(28, 24, 145, 240, 9.).tint("soft"),
        text(48, 54, "Firecrab", "b", 108.),
        rect(36, 72, 129, 36, 8.).tint("page"),
        text(76, 95, "dev", "b", 80.),
        logo(48, 122, "debian", 18., 1.).main(),
        text(76, 136, "web", "n", 80.),
        text(196, 53, "feature.icon", "b", 360.),
        rect(194, 72, 368, 178, 10.).tint("term"),
        text(324, 132, "dev", "b", 192.).tint("terminalTitle"),
        text(324, 160, "Ubuntu 26.04", "m", 200.).tint("terminalTitle"),
        text(324, 186, "4 CPU   8 GB", "m", 200.).tint("terminalTitle"),
        group(
            520,
            92,
            vec![
                dot(0, 0, 2., "terminalTitle"),
                dot(7, 0, 2., "terminalTitle"),
                dot(14, 0, 2., "terminalTitle"),
            ],
        ),
        ai::hold(
            213.,
            113.,
            86.,
            86.,
            visible(0.7, 2.1, 0.25),
            "terminalTitle",
            12.,
        ),
        ai::hold(36., 72., 129., 36., visible(5.2, 7.65, 0.35), "nginx", 9.),
    ];
    for (name, opacity) in [("ubuntu", previous), ("nginx", out(5., 5.25))] {
        parts.push(logo(48, 81, name, 18., 1.).main().alpha(&opacity));
        parts.push(logo(220, 120, name, 72., 1.).main().alpha(opacity));
    }
    let mut tiles = vec![
        rect(0, 0, 304, 101, 10.).tint("page").edge("edge", 1.),
        rect(8, 8, 36, 36, 8.).tint("none").edge("ink", 2.),
        logo(15, 15, "ubuntu", 22., 1.),
        rect(8, 50, 288, 1, 0.).tint("edge"),
        rect(152, 57, 36, 36, 8.).tint("soft").alpha(out(4., 4.4)),
    ];
    for (i, name) in [
        "globe",
        "box",
        "shield-check",
        "terminal",
        "host",
        "folder",
        "lock",
    ]
    .into_iter()
    .enumerate()
    {
        tiles.push(sign(51 + 36 * i as i32, 15, name, 22., "ink2", 1.6));
    }
    for (i, name) in ["debian", "alpine", "fedora", "postgres", "nginx"]
        .into_iter()
        .enumerate()
    {
        tiles.push(logo(15 + 36 * i as i32, 64, name, 22., 1.).main());
    }
    tiles.push(text(206, 82, "+", "b", 26.).mid());
    parts.push(group(211, 159, tiles).alpha(visible(2.1, 5., 0.17)));
    parts.push(pointer());
    parts
}
