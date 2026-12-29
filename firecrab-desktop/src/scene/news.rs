//! Short, silent loops. All motion is expressed by bounded keyframes.
use super::*;

fn move_to(a: f64, b: f64, x: f64, y: f64) -> Num {
    Num::Keys(vec![(a, x, Curve::Io), (b, y, Curve::Io)])
}
fn show(t: f64, parts: Vec<Part>) -> Part {
    group(0, move_to(t, t + 0.35, 6., 0.), parts).alpha(out(t, t + 0.32))
}
fn pointer(x: f64, y: f64, t: f64) -> Part {
    pointer_from((475., 228.), (x, y), t)
}

fn pointer_from((a, b): (f64, f64), (x, y): (f64, f64), t: f64) -> Part {
    sign(
        move_to(t - 1.4, t, a, x),
        move_to(t - 1.4, t, b, y),
        "pointer",
        19.,
        "ink",
        1.3,
    )
    .alpha(Num::Keys(vec![
        (t - 1.6, 0., Curve::Out),
        (t - 1.3, 1., Curve::Out),
        (t + 0.4, 1., Curve::Io),
        (t + 1., 0., Curve::Io),
    ]))
}

pub(crate) fn film(key: Key) -> Scene {
    let parts = match key {
        "usage" => usage(),
        "kernels" => kernels(),
        "images" => images(),
        "menu" => menu(),
        "keys" => keys(),
        "regular" => regular(),
        "icon" => return super::icon::scene(),
        "edit" => return super::edit::scene(10.),
        "chat" => vec![
            rect(8, 24, 584, 238, 14.).dash("4 4"),
            text(153, 54, "ai.work", "b", 256.).mid(),
            text(447, 54, "scene.all.chat", "b", 256.).mid(),
            group(-44, 65, tabs()).zoom(0.66),
            group(250, 65, chat()).zoom(0.66),
        ],
        "providers" => providers(),
        "inside" => inside(),
        "ssh" => ssh(),
        "terminal" => terminal(),
        "files" | "windows" | "account" => apps(key == "account"),
        "details" => details(),
        "new" => new(),
        "containers" => containers(),
        "ai" => ai(),
        _ => unreachable!("unknown release film {key}"),
    };
    Scene {
        key,
        length: 8.,
        steps: vec![],
        parts,
    }
}

fn window() -> Part {
    rect(90, 22, 420, 242, 13.)
}

fn usage() -> Vec<Part> {
    let mut rows = vec![
        window(),
        text(116, 54, "usage.all", "b", 132.),
        text(254, 54, "field.cpu", "s", 78.),
        text(340, 54, "field.memory", "s", 82.),
        text(426, 54, "field.disk", "s", 70.),
        bar(104, 68, 400, 1, 0., "line"),
        bar(104, 76, 400, 38, 7., "soft").alpha(out(4.2, 4.5)),
    ];
    for (i, (mark, name, [start, peak, end], memory, disk)) in [
        ("ubuntu", "dev", [20., 62., 38.], 44., 21.),
        ("debian", "web", [12., 24., 18.], 19., 32.),
        ("alpine", "data", [78., 91., 86.], 53., 49.),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 84 + i as i32 * 42;
        let t = 0.2 + i as f64 * 0.45;
        let cpu = Num::Keys(vec![
            (t, start * 0.66, Curve::Io),
            (t + 1.25, peak * 0.66, Curve::Io),
            (t + 2.6, end * 0.66, Curve::Io),
        ]);
        let mut row = vec![
            logo(116, y, mark, 22., 1),
            text(150, y + 15, name, "b", 68.),
        ];
        for (x, fill, colour) in [
            (254, cpu, if name == "data" { "amber" } else { "on" }),
            (340, move_to(t, t + 1., 0., memory), "ink2"),
            (426, move_to(t, t + 1., 0., disk), "ink2"),
        ] {
            row.push(bar(x, y + 8, 66, 6, 3., "soft"));
            if i == 0 {
                row.push(bar(x, y + 8, 66, 6, 3., "edge").alpha(out(4.2, 4.5)));
            }
            row.push(bar(x, y + 8, fill, 6, 3., colour));
        }
        let row = show(t, row);
        rows.push(if i == 0 {
            row
        } else {
            layer(move_to(4.2, 4.55, 1., 0.35), vec![row])
        });
    }
    rows.extend([
        pointer_from((228., 228.), (209., 96.), 3.9),
        text(116, 232, "dev", "b", 48.).alpha(out(4.2, 4.5)),
        wire(
            &path![
                (164, 240),
                (193, 240),
                (193, 234),
                (217, 234),
                (217, 224),
                (237, 224),
                (237, 230),
                (255, 230),
                (255, 211),
                (277, 211),
                (277, 219),
                (294, 219),
                (294, 215),
                (318, 215),
                (318, 236),
                (345, 236),
                (345, 229),
                (362, 229),
                (362, 233),
                (388, 233),
                (388, 220),
                (406, 220),
                (406, 212),
                (428, 212),
                (428, 217),
                (448, 217),
                (448, 234),
                (472, 234),
                (472, 227),
                (504, 227)
            ],
            linear(4.2, 6.6),
        )
        .edge("on", 2.5),
    ]);
    rows
}

fn kernels() -> Vec<Part> {
    let mut cards = Vec::new();
    for (y, mark, name, start, tick) in [
        (40, "ubuntu", "dev", 1., 2.3),
        (152, "debian", "web", 3.2, 5.7),
    ] {
        cards.push(rect(80, y, 440, 92, 12.));
        let mut old = vec![(start, 1., Curve::Io), (start + 0.25, 0., Curve::Io)];
        let mut new = vec![
            (start + 0.25, 0., Curve::Out),
            (start + 0.55, 1., Curve::Io),
        ];
        let mut x = vec![(start, 428., Curve::Io), (start + 1., 326., Curve::Io)];
        if name == "web" {
            x.extend([(4.7, 326., Curve::Io), (5.4, 428., Curve::Io)]);
            new.extend([(5.05, 1., Curve::Io), (5.3, 0., Curve::Io)]);
            old.extend([(5.3, 0., Curve::Out), (5.6, 1., Curve::Io)]);
            cards.push(
                sign(286, y + 46, "cross", 24., "amber", 2.).alpha(Num::Keys(vec![
                    (4.3, 0., Curve::Out),
                    (4.5, 1., Curve::Io),
                    (5.5, 1., Curve::Io),
                    (5.7, 0., Curve::Io),
                ])),
            );
        }
        let chip = |x, version, edge, opacity| {
            group(
                x,
                y + 30,
                vec![
                    rect(0, 0, 160, 32, 7.).edge(edge, 1.5),
                    text(80, 20, version, "m", 140.).mid(),
                ],
            )
            .alpha(Num::Keys(opacity))
        };
        cards.extend([
            logo(108, y + 34, mark, 24., 1),
            text(146, y + 50, name, "b", 110.),
            rect(318, y + 26, 176, 40, 8.).dash("4 4"),
            chip(326.into(), "Linux 7.3.7", "edge", old),
            chip(Num::Keys(x), "Linux 7.3.11", "ink", new),
            sign(286, y + 46, "tick", 24., "on", 2.).alpha(out(tick, tick + 0.25)),
        ]);
    }
    cards
}

fn images() -> Vec<Part> {
    let download = |end| Num::Keys(vec![(0.8, 0., Curve::Linear), (4., end, Curve::Linear)]);
    vec![
        window(),
        text(116, 54, "sidebar.linux_images", "b", 368.),
        bar(108, 68, 384, 1, 0., "line"),
        logo(116, 85, "ubuntu", 24., 1),
        text(152, 101, "Ubuntu 26.04", "b", 210.),
        text(484, 101, "1.2 GB", "m", 78.).end(),
        show(
            0.5,
            vec![
                logo(116, 135, "fedora", 24., 1),
                text(152, 151, "Fedora 44", "b", 90.),
                layer(
                    move_to(4., 4.1, 1., 0.),
                    vec![
                        bar(250, 144, 150, 6, 3., "soft"),
                        bar(250, 144, download(150.), 6, 3., "on"),
                        text(484, 144, "{count}%", "s", 72.)
                            .number(download(100.), "floor")
                            .end(),
                        text(484, 161, "24 MB/s", "s", 72.).end(),
                    ],
                ),
                text(484, 151, "1.4 GB", "m", 78.)
                    .end()
                    .alpha(out(4.1, 4.35)),
            ],
        ),
        bar(108, 184, 384, 1, 0., "line"),
        bar(314, 206, 172, 36, 8., "ink"),
        text(400, 228, "scene.news.new", "b", 154.)
            .mid()
            .tint("page"),
        pointer_from((541., 249.), (462., 233.), 5.2),
        group(
            move_to(5.5, 5.95, 97., 114.),
            204,
            vec![
                rect(0, 0, 164, 40, 8.),
                logo(12, 9, "fedora", 22., 1),
                text(46, 24, "work", "b", 84.),
                dot(145, 20, 4, "on"),
            ],
        )
        .alpha(out(5.5, 5.95)),
    ]
}

fn menu() -> Vec<Part> {
    let mut sizes = vec![rect(250, 34, 310, 220, 12.)];
    for (y, field, before, after, t) in [
        (76, "field.cpu", "2", "4", 4.2),
        (130, "field.memory", "4 GB", "8 GB", 5.),
        (184, "field.disk", "20 GB", "40 GB", 5.8),
    ] {
        sizes.extend([
            text(276, y + 4, field, "n", 134.),
            rect(430, y - 18, 104, 36, 7.),
            rect(430, y - 18, 104, 36, 7.)
                .edge("ink", 1.5)
                .alpha(out(t, t + 0.2)),
            text(482, y + 4, before, "m", 90.)
                .mid()
                .alpha(move_to(t, t + 0.12, 1., 0.)),
            text(482, y + 4, after, "m", 90.)
                .mid()
                .alpha(out(t + 0.12, t + 0.32)),
        ]);
    }
    sizes.push(sign(522, 229, "tick", 23., "on", 2.).alpha(out(6.6, 6.85)));
    let path = |a, b, c, t, end| {
        Num::Keys(vec![
            (0.1, a, Curve::Io),
            (1.45, b, Curve::Io),
            (t, b, Curve::Io),
            (end, c, Curve::Io),
        ])
    };
    vec![
        rect(40, 34, 176, 220, 12.),
        bar(48, 47, 160, 42, 7., "soft"),
        logo(60, 57, "ubuntu", 22., 1),
        text(94, 72, "dev", "b", 46.),
        logo(60, 105, "debian", 22., 1),
        text(94, 120, "web", "b", 46.),
        layer(
            Num::Keys(vec![
                (1.5, 0., Curve::Out),
                (1.75, 1., Curve::Io),
                (3.15, 1., Curve::Io),
                (3.3, 0., Curve::Io),
            ]),
            vec![
                rect(150, 84, 266, 116, 10.),
                bar(155, 125, 256, 34, 6., "soft").alpha(out(2.8, 2.95)),
                text(159, 112, "controls.rename", "s", 244.).tint("ink"),
                text(159, 146, "controls.resources", "s", 244.).tint("ink"),
                text(159, 180, "word.delete", "s", 244.).tint("amber"),
            ],
        ),
        sign(
            path(255., 165., 404., 1.8, 2.35),
            path(210., 85., 141., 2.35, 2.8),
            "pointer",
            14.,
            "ink",
            1.3,
        )
        .alpha(move_to(3.1, 3.3, 1., 0.)),
        show(3.3, sizes),
    ]
}

fn keys() -> Vec<Part> {
    vec![
        rect(210, 34, 366, 220, 12.),
        text(234, 65, "ssh.title", "b", 314.),
        group(
            move_to(0.6, 1.6, 24., 218.),
            move_to(0.6, 1.6, 96., 70.),
            vec![
                rect(0, 0, 150, 76, 10.).alpha(move_to(1.15, 1.6, 1., 0.)),
                sign(16, 27, "doc", 22., "ink", 1.5),
                text(48, 42, "id_ed25519", "m", 93.).alpha(move_to(2., 2.2, 1., 0.)),
                text(48, 42, "MacBook", "b", 240.).alpha(out(2.2, 2.5)),
            ],
        ),
        show(
            2.65,
            vec![
                bar(234, 136, 318, 1, 0., "line"),
                text(234, 170, "dev", "b", 180.),
                bar(520, 157, 30, 17, 8.5, "edge"),
                bar(520, 157, 30, 17, 8.5, "on").alpha(out(4., 4.25)),
                dot(move_to(4., 4.25, 528.5, 541.5), 165.5, 6.5, "white"),
                text(234, 218, "web", "b", 180.),
                bar(520, 205, 30, 17, 8.5, "edge"),
                dot(528.5, 213.5, 6.5, "white"),
            ],
        ),
        pointer_from((455., 217.), (537., 168.), 4.),
        show(
            5.4,
            vec![
                bar(24, 200, 170, 40, 8., "term"),
                text(36, 224, "ssh dev.firecrab", "m", 125.).tint("terminalText"),
                sign(175, 220, "tick", 18., "on", 2.).alpha(out(6.2, 6.45)),
            ],
        ),
    ]
}

fn regular() -> Vec<Part> {
    let mut cards = Vec::new();
    for (i, (mark, name)) in [
        ("ubuntu", "Ubuntu"),
        ("debian", "Debian"),
        ("fedora", "Fedora"),
        ("alpine", "Alpine"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 40 + i as i32 % 2 * 270;
        let y = 38 + i as i32 / 2 * 114;
        let t = 1.2 + i as f64 * 0.8;
        cards.extend([
            bar(x, y, 250, 96, 12., "term"),
            dot(x + 33, y + 28, 14, "white"),
            logo(x + 23, y + 18, mark, 20., 1),
            text(x + 59, y + 32, name, "b", 168.).tint("terminalTitle"),
            text(x + 22, y + 71, "root@dev:~#", "m", 204.)
                .tint("terminalText")
                .alpha(move_to(t, t + 0.16, 1., 0.)),
            text(x + 22, y + 71, "you@dev:~$", "m", 204.)
                .tint("on")
                .alpha(out(t + 0.16, t + 0.4)),
        ]);
    }
    cards
}

fn chat() -> Vec<Part> {
    vec![
        window(),
        show(
            0.25,
            vec![
                bar(222, 38, 272, 34, 10., "soft"),
                text(358, 60, "scene.all.prompt", "b", 254.).mid(),
            ],
        ),
        show(
            1.4,
            vec![
                sign(114, 88, "doc", 17., "muted", 1.5),
                text(144, 101, "session.ts", "m", 240.),
                text(484, 101, "+4  −1", "m", 80.).end().tint("on"),
            ],
        ),
        show(
            2.5,
            vec![
                text(116, 138, "$ npm test", "m", 220.),
                sign(466, 124, "tick", 18., "on", 2.),
            ],
        ),
        show(
            4.5,
            vec![
                bar(110, 154, 380, 90, 8., "term"),
                text(128, 178, "session     12 ✓", "m", 280.).tint("terminalText"),
                text(128, 201, "login       36 ✓", "m", 280.).tint("terminalText"),
                text(128, 226, "48 / 48  ✓", "m", 230.).tint("on"),
            ],
        ),
        pointer(197., 133., 4.25),
    ]
}

fn tabs() -> Vec<Part> {
    let mut calculator = vec![
        bar(192, 79, 216, 170, 10., "sunken"),
        text(388, 111, "128", "h", 140.).end(),
        bar(353, 126, 37, 104, 6., "hold"),
    ];
    for y in 0..3 {
        for x in 0..3 {
            calculator.push(bar(209 + 48 * x, 126 + 37 * y, 39, 30, 5., "edge"))
        }
    }
    vec![
        window(),
        bar(90, 65, 420, 1, 0., "line"),
        bar(101, 31, 136, 26, 7., "soft"),
        text(169, 49, "scene.app.editor", "b", 126.).mid(),
        sign(move_to(4.15, 4.45, 249., 376.), 35, "plus", 18., "ink", 2.),
        group(
            245,
            68,
            vec![
                rect(0, 0, 164, 108, 9.),
                bar(4, 37, 156, 33, 6., "soft").alpha(out(3.45, 3.8)),
                text(15, 25, "scene.news.terminal", "n", 135.),
                text(15, 59, "scene.news.calc", "b", 135.),
                text(15, 92, "scene.news.files", "n", 135.),
            ],
        )
        .alpha(Num::Keys(vec![
            (1.6, 0., Curve::Out),
            (1.9, 1., Curve::Io),
            (4., 1., Curve::Io),
            (4.15, 0., Curve::Io),
        ])),
        show(
            4.25,
            vec![
                bar(244, 31, 122, 26, 7., "ink"),
                text(305, 49, "scene.news.calc", "b", 112.)
                    .tint("page")
                    .mid(),
            ],
        ),
        show(4.25, calculator),
        sign(
            Num::Keys(vec![
                (0.3, 469., Curve::Io),
                (1.5, 259., Curve::Io),
                (2., 259., Curve::Io),
                (3.65, 312., Curve::Io),
            ]),
            Num::Keys(vec![
                (0.3, 216., Curve::Io),
                (1.5, 44., Curve::Io),
                (2., 44., Curve::Io),
                (3.65, 120., Curve::Io),
            ]),
            "pointer",
            19.,
            "ink",
            1.3,
        )
        .alpha(move_to(4.4, 4.8, 1., 0.)),
    ]
}

fn providers() -> Vec<Part> {
    let mut rows = vec![
        window(),
        text(116, 56, "ai.model", "b", 280.),
        bar(108, 72, 384, 1, 0., "line"),
    ];
    for (i, (mark, provider, model)) in [
        ("codex", "Codex", "GPT"),
        ("claude", "Claude", "Sonnet"),
        ("grok", "Grok", "Grok"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 97 + i as i32 * 58;
        rows.push(show(
            0.3 + i as f64 * 0.55,
            vec![
                logo(119, y - 10, mark, 26., 1),
                text(158, y + 9, provider, "b", 140.),
                text(328, y + 9, model, "n", 115.),
            ],
        ));
    }
    rows.push(pointer(362., 157., 3.7));
    rows.push(show(3.9, vec![sign(457, 147, "tick", 20., "on", 2.)]));
    rows
}

fn inside() -> Vec<Part> {
    vec![
        window(),
        sign(114, 39, "folder", 20., "ink", 1.6),
        text(145, 55, "~/work", "m", 170.),
        bar(344, 32, 151, 32, 7., "soft"),
        sign(355, 39, "terminal", 18., "ink", 1.8),
        text(384, 54, "scene.news.terminal", "b", 105.),
        pointer(413., 46., 1.9),
        show(
            2.1,
            vec![
                bar(105, 80, 390, 165, 8., "term"),
                text(125, 116, "dev:~/work$ npm test", "m", 350.).tint("terminalText"),
            ],
        ),
        show(
            3.5,
            vec![text(125, 155, "✓  48 / 48", "m", 350.).tint("on")],
        ),
        show(
            4.7,
            vec![text(125, 194, "dev:~/work$ ▋", "m", 350.).tint("terminalText")],
        ),
    ]
}

fn ssh() -> Vec<Part> {
    let key = |x, colour| {
        group(
            x,
            132,
            vec![
                dot(0, 0, 10, "none").edge(colour, 4),
                bar(9, -2, 30, 4, 2., colour),
                bar(34, 0, 4, 10, 2., colour),
                bar(25, 0, 4, 8, 2., colour),
            ],
        )
    };
    vec![
        rect(9, 52, 184, 184, 12.),
        rect(235, 52, 139, 184, 12.),
        rect(416, 52, 175, 184, 12.),
        text(101, 85, "scene.network.local", "b", 166.).mid(),
        text(304, 85, "scene.all.sandbox", "b", 125.).mid(),
        text(504, 85, "GitHub", "b", 150.).mid(),
        text(304, 194, "dev", "m", 120.).mid(),
        wire(&path![(193, 132), (235, 132)], 1).dash("3 5"),
        wire(&path![(374, 132), (416, 132)], 1).dash("3 5"),
        wire(&path![(193, 132), (235, 132)], p(1.5, 2.3)).edge("on", 3),
        key(move_to(0.7, 2.5, 87., 290.), "ink"),
        show(
            2.6,
            vec![
                bar(17, 171, 168, 36, 6., "term"),
                text(25, 194, "ssh dev.firecrab", "m", 151.).tint("terminalText"),
            ],
        ),
        wire(&path![(374, 132), (416, 132)], p(4., 4.8)).edge("on", 3),
        show(3.4, vec![key(move_to(3.7, 5.3, 290., 489.), "on")]),
        show(5.4, vec![sign(493, 174, "tick", 24., "on", 2.)]),
    ]
}

fn terminal() -> Vec<Part> {
    let mut s = vec![
        window(),
        text(120, 49, "scene.all.overview", "n", 100.),
        bar(228, 31, 124, 26, 6., "ink"),
        text(290, 49, "scene.news.terminal", "b", 112.)
            .mid()
            .tint("page"),
        text(369, 49, "scene.news.containers", "n", 124.),
        bar(91, 68, 418, 195, 9., "term"),
    ];
    for (i, line) in [
        "dev:~$ ls",
        "README.md   src   tests",
        "dev:~$ npm start",
        "✓  localhost:3000",
    ]
    .into_iter()
    .enumerate()
    {
        s.push(show(
            0.4 + i as f64 * 1.15,
            vec![
                text(116, 104 + i as i32 * 37, line, "m", 355.).tint(if i == 3 {
                    "on"
                } else {
                    "terminalText"
                }),
            ],
        ))
    }
    s
}

fn apps(account: bool) -> Vec<Part> {
    let mut s = vec![
        rect(30, 37, 217, 210, 12.),
        text(49, 67, "scene.news.apps", "b", 178.),
    ];
    for (i, (name, colour)) in [
        ("scene.news.files", "fedora"),
        ("scene.app.editor", "ubuntu"),
        ("GIMP", "muted"),
        ("scene.news.calc", "on"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 86 + i as i32 % 2 * 104;
        let y = 109 + i as i32 / 2 * 81;
        s.extend([
            dot(x, y, 19, colour),
            sign(x - 9, y - 10, "doc", 19., "white", 1.5),
            text(x, y + 40, name, "s", 100.).mid(),
        ])
    }
    let mut files = vec![
        rect(286, 59, 284, 170, 12.),
        text(
            428,
            87,
            if account {
                "/home/dev"
            } else {
                "scene.news.files"
            },
            "b",
            240.,
        )
        .mid(),
        bar(286, 101, 284, 1, 0., "line"),
    ];
    for (i, name) in ["src", "tests", "docs"].into_iter().enumerate() {
        let x = 312 + i as i32 * 84;
        files.extend([
            bar(x, 129, 24, 13, 3., "fedora"),
            bar(x, 134, 54, 38, 5., "fedora"),
            text(x + 27, 195, name, "m2", 78.).mid(),
        ])
    }
    s.extend([show(2.5, files), pointer(88., 109., 2.35)]);
    s
}

fn details() -> Vec<Part> {
    vec![
        window(),
        group(
            120,
            80,
            vec![
                text(0, 0, "HTTP 409", "m", 320.),
                text(0, 31, "vm_busy", "m", 320.),
                text(0, 62, "client.rs:221", "m", 320.),
            ],
        )
        .alpha(move_to(2., 2.4, 1., 0.)),
        show(
            2.45,
            vec![
                bar(115, 88, 370, 105, 10., "sunken"),
                text(139, 127, "command.busy", "b", 325.),
                text(139, 166, "scene.news.details", "n", 314.).tint("muted"),
            ],
        ),
    ]
}

fn new() -> Vec<Part> {
    let mut s = vec![
        rect(20, 34, 287, 219, 12.),
        text(42, 67, "scene.news.new", "h", 250.),
        bar(35, 87, 81, 81, 8., "soft").alpha(out(0.6, 0.95)),
        bar(140, 196, 150, 36, 7., "ink"),
        text(215, 219, "scene.news.create", "b", 140.)
            .mid()
            .tint("page"),
    ];
    for (i, (name, logo_name)) in [
        ("Ubuntu", "ubuntu"),
        ("Fedora", "fedora"),
        ("Debian", "debian"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 75 + i as i32 * 88;
        s.extend([
            logo(x - 17, 98, logo_name, 34., 1),
            text(x, 152, name, "n", 82.).mid(),
        ])
    }
    s.extend([
        show(
            3.2,
            vec![
                bar(334, 65, 245, 163, 11., "term"),
                logo(353, 87, "ubuntu", 22., 1),
                text(388, 103, "dev", "b", 140.).tint("white"),
                text(354, 146, "Ubuntu 26.04", "m", 198.).tint("terminalText"),
                text(354, 195, "dev:~$  ▍", "m", 192.).tint("white"),
            ],
        ),
        pointer(203., 212., 2.95),
    ]);
    s
}

fn containers() -> Vec<Part> {
    let mut s = vec![
        rect(32, 49, 254, 192, 12.),
        text(56, 82, "scene.news.containers", "h", 210.),
    ];
    for (i, (name, label)) in [("nginx", "web   nginx"), ("postgres", "db    postgres")]
        .into_iter()
        .enumerate()
    {
        let y = 127 + i as i32 * 63;
        s.extend([
            logo(56, y - 12, name, 24., 1),
            text(96, y + 4, label, "m", 113.),
            bar(218, y - 11, 42, 22, 11., "edge"),
            dot(229, y, 8, "white"),
        ])
    }
    s.extend([
        show(
            2.,
            vec![bar(218, 116, 42, 22, 11., "on"), dot(249, 127, 8, "white")],
        ),
        wire(&path![(260, 127), (337, 127)], p(2.3, 3.)).edge("on", 2.),
        show(
            3.,
            vec![
                rect(337, 63, 233, 172, 12.),
                bar(353, 77, 202, 26, 9., "soft"),
                text(454, 95, "localhost:8080", "m", 173.).mid(),
                logo(432, 134, "nginx", 44., 1),
                text(454, 205, "nginx", "b", 140.).mid(),
            ],
        ),
        pointer(238., 126., 1.9),
    ]);
    s
}

fn ai() -> Vec<Part> {
    vec![
        rect(34, 29, 532, 225, 13.).dash("4 4"),
        text(56, 59, "scene.all.chat", "b", 230.),
        show(
            0.5,
            vec![
                bar(52, 82, 260, 36, 10., "soft"),
                text(65, 105, "scene.all.prompt", "n", 230.),
            ],
        ),
        show(1.65, vec![text(59, 152, "scene.all.logs", "n", 246.)]),
        show(2.9, vec![text(59, 185, "scene.all.fixed", "n", 246.)]),
        show(
            4.1,
            vec![text(59, 219, "scene.all.tested", "b", 246.).tint("on")],
        ),
        bar(328, 68, 216, 156, 10., "sunken"),
        bar(353, 94, 165, 19, 5., "page"),
        bar(353, 130, 165, 19, 5., "page"),
        bar(353, 166, 165, 28, 6., "ink"),
        show(
            4.1,
            vec![
                bar(328, 68, 216, 156, 10., "page"),
                bar(328, 68, 216, 156, 10., "ontint"),
                sign(410, 120, "tick", 52., "on", 3.),
            ],
        ),
    ]
}
