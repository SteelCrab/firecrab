//! Short, silent loops. All motion is expressed by bounded keyframes.
use super::*;

fn move_to(a: f64, b: f64, x: f64, y: f64) -> Num {
    Num::Keys(vec![(a, x, Curve::Io), (b, y, Curve::Io)])
}
fn show(t: f64, parts: Vec<Part>) -> Part {
    group(0, move_to(t, t + 0.35, 6., 0.), parts).alpha(out(t, t + 0.32))
}
fn pointer(x: f64, y: f64, t: f64) -> Part {
    sign(
        move_to(t - 1.4, t, 475., x),
        move_to(t - 1.4, t, 228., y),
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
