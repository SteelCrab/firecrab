use super::*;

pub(super) fn hold(x: f64, y: f64, w: f64, h: f64, op: Num, c: Key, r: f64) -> Part {
    rect(x - 2., y - 2., w + 4., h + 4., r)
        .tint("none")
        .edge(c, 2)
        .alpha(op)
}
pub(super) fn button(x: i32, y: i32, w: i32, n: Key, on: bool) -> Part {
    let (fill, edge, fg) = if on {
        ("ink", "ink", "page")
    } else {
        ("page", "edge", "ink")
    };
    group(
        x,
        y,
        vec![
            rect(0, 0, w, 24, 7.).edge(edge, 1).tint(fill),
            text(w as f64 * 0.5, 16.2, n, "t2", w as f64 - 6.)
                .mid()
                .tint(fg),
        ],
    )
}
pub(super) fn chip(x: i32, y: i32, w: i32, n: Key, ic: Key, on: bool) -> Part {
    let mut mark = if matches!(ic, "ubuntu" | "alpine") {
        logo(9, 7, ic, 14., 1)
    } else {
        sign(9, 7, ic, 14., "ink2", 1.7)
    };
    if on && let Kind::Logo { colour, .. } | Kind::Sign { colour, .. } = &mut mark.kind {
        *colour = "page"
    }
    let (fill, edge, fg) = if on {
        ("ink", "ink", "page")
    } else {
        ("page", "edge", "ink")
    };
    group(
        x,
        y,
        vec![
            rect(0, 0, w, 28, 8.).edge(edge, 1).tint(fill),
            mark,
            text(29, 18.3, n, "n", w as f64 - 33.).tint(fg),
        ],
    )
}

pub(super) fn pointer(keys: &[(f64, f64, f64, bool)], end: f64) -> Part {
    let (start, x, y, _) = keys[0];
    let (mut x, mut y) = (Num::from(x + 34.), Num::from(y + 30.));
    let mut click = Num::from(0);
    let mut last = [0., 0.];
    for &(a, cx, cy, press) in keys {
        let k = p(a - 0.55, a - 0.05);
        if a == start {
            x = k.range(cx + 34., cx);
            y = k.range(cy + 30., cy);
        } else {
            x = x + k.clone() * (cx - last[0]);
            y = y + k * (cy - last[1]);
        }
        if press {
            click = click + fade(a, a + 0.12, 0.1)
        }
        last = [cx, cy];
    }
    group(
        x,
        y,
        vec![
            dot(0, 0, click.clone() * 10, "ink")
                .alpha(click.clone() * 0.14)
                .detail(),
            sign(0, 0, "pointer", 16., "ink", 1.3),
        ],
    )
    .alpha(vis(start - 0.55, end))
    .zoom(click.range(1., 0.92))
}
pub(super) fn click(t: f64, x: f64, y: f64, end: f64) -> Part {
    pointer(&[(t, x, y, true)], end)
}
pub(super) fn now(x: i32, y: i32) -> Part {
    group(
        x,
        y,
        (0..3)
            .map(|i| dot(i * 6, 0, 1.8, "muted").detail())
            .collect(),
    )
}

pub(super) fn form(x: i32, y: i32, w: f64, mail: Part, mask: Part, press: Num, done: Num) -> Part {
    group(
        x,
        y,
        vec![
            rect(0, 0, 200, 136, 8.),
            panel(0, 0, 200, 20., "top8", "soft"),
            text(100, 14, "localhost:3000", "m2", 180.).mid(),
            layer(
                &done,
                vec![
                    ok(100, 66, done.clone()),
                    text(100, 96, "scene.work.signed", "b", 178.).mid(),
                ],
            ),
            layer(
                done.inv(),
                vec![
                    rect(30, 32, 140, 24, 6.).tint("sunken"),
                    mail,
                    rect(30, 62, 140, 24, 6.).tint("sunken"),
                    mask,
                    bar(30, 94, 140, 24, 6., "ink"),
                    bar(30, 94, 140, 24, 6., "ink2").alpha(press),
                    text(100, 110, "scene.work.signin", "t", 130.)
                        .mid()
                        .tint("page"),
                ],
            ),
        ],
    )
    .zoom(w / 200.)
}
pub(super) fn mail() -> Part {
    text(38, 48, "me@example.com", "t2", 126.)
}
pub(super) fn mask() -> Part {
    text(38, 79, "••••••••", "t2", 126.)
}

pub(super) fn small_app() -> Vec<Part> {
    vec![
        rect(12, 12, 576, 266, 12.),
        panel(12, 12, 138, 266., "sidebar", "soft").alpha(0.55),
        crab(32, 32, 22.),
        text(48, 36.5, "Firecrab", "b", 90.),
    ]
}
pub(super) fn row(y: impl Into<Num>, ic: Key, n: Key, on: bool) -> Part {
    let mark = if matches!(ic, "ubuntu" | "alpine") {
        logo(30, 6, ic, 15., 1)
    } else {
        sign(30, 6, ic, 15., "ink2", 1.7)
    };
    let mut parts = vec![];
    if on {
        parts.push(bar(20, 0, 122, 28, 7., "soft"))
    }
    parts.extend([mark, text(52, 18.5, n, if on { "b" } else { "n" }, 85.)]);
    group(0, y, parts)
}
pub(super) fn menu(which: usize) -> Vec<Part> {
    let mut s = small_app();
    let mut y = 56;
    for (i, (ic, n)) in [
        ("layout-grid", "scene.all.overview"),
        ("calendar-clock", "scene.auto.title"),
        ("shield-check", "scene.ctl.title"),
        ("users", "scene.acct.title"),
    ]
    .into_iter()
    .enumerate()
    {
        if n == "scene.auto.title" && i != which {
            continue;
        }
        s.push(row(y, ic, n, i == which));
        y += 30;
    }
    s
}

pub(super) fn screen_tab(x: i32, y: i32) -> Part {
    group(
        x,
        y,
        vec![
            bar(0, 0, 128, 23, 6., "soft"),
            sign(6, 5, "globe", 13., "ink2", 1.7),
            text(24, 16, "localhost:3000", "m2", 79.),
            dot(106, 11.5, 2.7, "hold"),
            text(116, 16, "×", "n", 11.),
            sign(134, 4, "plus", 15., "ink2", 1.8),
        ],
    )
}
pub(super) fn chat_step(x: i32, y: i32, icon: Key, label: Key, width: f64) -> Part {
    group(
        x,
        y,
        vec![
            sign(0, 0, icon, 13., "ink2", 1.6),
            text(18, 11, label, "s", width - 18.),
        ],
    )
}
