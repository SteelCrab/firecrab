use super::*;

impl Part {
    fn new(x: impl Into<Num>, y: impl Into<Num>, kind: Kind<Num>) -> Self {
        Self {
            x: x.into(),
            y: y.into(),
            opacity: 1.into(),
            scale: 1.into(),
            main: true,
            kind,
        }
    }
    pub(super) fn main(mut self) -> Self {
        self.main = true;
        self
    }
    pub(super) fn detail(mut self) -> Self {
        self.main = false;
        if let Kind::Group { parts } = &mut self.kind {
            for part in parts {
                part.main = false
            }
        }
        self
    }
    pub(super) fn alpha(mut self, n: impl Into<Num>) -> Self {
        self.opacity = n.into();
        self
    }
    pub(super) fn zoom(mut self, n: impl Into<Num>) -> Self {
        self.scale = n.into();
        self
    }
    pub(super) fn edge(mut self, c: Key, v: impl Into<Num>) -> Self {
        match &mut self.kind {
            Kind::Rect { edge, width, .. } | Kind::Dot { edge, width, .. } => {
                *edge = c;
                *width = v.into()
            }
            Kind::Line { colour, width, .. } => {
                *colour = c;
                *width = v.into()
            }
            _ => unreachable!(),
        }
        self
    }
    pub(super) fn tint(mut self, c: Key) -> Self {
        match &mut self.kind {
            Kind::Rect { fill, .. } | Kind::Sign { fill, .. } => *fill = c,
            Kind::Text { colour, .. } | Kind::Logo { colour, .. } => *colour = c,
            _ => unreachable!(),
        }
        self
    }
    pub(super) fn dash(mut self, d: Key) -> Self {
        match &mut self.kind {
            Kind::Rect { dashed, .. } | Kind::Line { dashed, .. } => *dashed = d,
            _ => unreachable!(),
        }
        self
    }
    fn align(mut self, a: Key) -> Self {
        if let Kind::Text { align, .. } = &mut self.kind {
            *align = a
        }
        self
    }
    pub(super) fn mid(self) -> Self {
        self.align("middle")
    }
    pub(super) fn end(self) -> Self {
        self.align("end")
    }
    pub(super) fn number(mut self, n: impl Into<Num>, how: Key) -> Self {
        if let Kind::Text { number, format, .. } = &mut self.kind {
            *number = Some(n.into());
            *format = how
        }
        self
    }
    pub(super) fn typed(mut self, a: f64, cps: f64, hz: f64) -> Self {
        if let Kind::Text { letters, caret, .. } = &mut self.kind {
            *letters = Some(linear(a, a + 16.) * (16. * cps));
            if hz > 0. {
                *caret = Some(
                    Num::Keys(
                        (0..=(16. * hz) as u32)
                            .flat_map(|i| {
                                let t = i as f64 / hz;
                                [
                                    (t, (1 - i % 2) as f64, Curve::Linear),
                                    (t, (i % 2) as f64, Curve::Linear),
                                ]
                            })
                            .collect(),
                    ) * after(a - 0.3),
                );
            }
        }
        self
    }
}

pub(super) fn group(x: impl Into<Num>, y: impl Into<Num>, parts: Vec<Part>) -> Part {
    Part::new(x, y, Kind::Group { parts })
}
pub(super) fn layer(opacity: impl Into<Num>, parts: Vec<Part>) -> Part {
    group(0, 0, parts).alpha(opacity)
}
pub(super) fn rect(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    h: impl Into<Num>,
    round: f64,
) -> Part {
    Part::new(
        x,
        y,
        Kind::Rect {
            w: w.into(),
            h: h.into(),
            round,
            fill: "page",
            edge: "edge",
            width: 1.into(),
            dashed: "",
        },
    )
}
pub(super) fn bar(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    h: impl Into<Num>,
    r: f64,
    c: Key,
) -> Part {
    rect(x, y, w, h, r).tint(c).edge("none", 0).detail()
}
pub(super) fn dot(x: impl Into<Num>, y: impl Into<Num>, radius: impl Into<Num>, fill: Key) -> Part {
    Part::new(
        x,
        y,
        Kind::Dot {
            radius: radius.into(),
            fill,
            edge: "none",
            width: 0.into(),
        },
    )
}
pub(super) fn light(x: impl Into<Num>, y: impl Into<Num>, lit: Num) -> Part {
    group(
        x,
        y,
        vec![
            dot(0, 0, 3, "faint").alpha(lit.inv()).detail(),
            dot(0, 0, 3, "on").alpha(lit).detail(),
        ],
    )
}
pub(super) fn text(
    x: impl Into<Num>,
    y: impl Into<Num>,
    value: Key,
    style: Key,
    room: f64,
) -> Part {
    let colour = match style {
        "s" | "m2" => "muted",
        "t" => "ink2",
        _ => "ink",
    };
    let part = Part::new(
        x,
        y,
        Kind::Text {
            value,
            style,
            align: "start",
            colour,
            room,
            number: None,
            format: "",
            letters: None,
            caret: None,
        },
    );
    if matches!(style, "s" | "m2" | "t" | "t2" | "tiny") {
        part.detail()
    } else {
        part
    }
}
pub(super) fn sign(
    x: impl Into<Num>,
    y: impl Into<Num>,
    name: Key,
    size: f64,
    colour: Key,
    stroke: f64,
) -> Part {
    Part::new(
        x,
        y,
        Kind::Sign {
            name,
            w: size.into(),
            h: size.into(),
            colour,
            stroke,
            fill: "none",
        },
    )
    .detail()
}
pub(super) fn panel(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    h: f64,
    name: Key,
    fill: Key,
) -> Part {
    Part::new(
        x,
        y,
        Kind::Sign {
            name,
            w: w.into(),
            h: h.into(),
            colour: "ink",
            stroke: 1.5,
            fill,
        },
    )
    .detail()
}
pub(super) fn icon(x: impl Into<Num>, y: impl Into<Num>, name: Key) -> Part {
    sign(x, y, name, 16., "ink2", 1.7)
}
pub(super) fn logo(
    x: impl Into<Num>,
    y: impl Into<Num>,
    name: Key,
    size: f64,
    lit: impl Into<Num>,
) -> Part {
    Part::new(
        x,
        y,
        Kind::Logo {
            name,
            colour: if crate::marks::Mark::named(name).is_some() {
                "ink"
            } else {
                name
            },
            size,
            lit: lit.into(),
        },
    )
    .detail()
}
pub(super) fn crab(x: impl Into<Num>, y: impl Into<Num>, size: f64) -> Part {
    Part::new(x, y, Kind::Crab { size })
}
pub(super) fn gate(x: i32, y: i32, size: f64, a: f64, b: f64, op: Num) -> Part {
    group(
        x,
        y,
        vec![
            dot(0, 0, size * 0.46, "sunken").detail(),
            crab(0, hop(a, b), size),
        ],
    )
    .alpha(op)
}

pub(super) fn wire(path: &[Point], part: impl Into<Num>) -> Part {
    let points = path
        .iter()
        .map(|[x, y]| [Num::from(*x), Num::from(*y)])
        .collect();
    Part::new(
        0,
        0,
        Kind::Line {
            points,
            part: part.into(),
            colour: "wire",
            width: 1.5.into(),
            dashed: "",
        },
    )
}
pub(super) fn go(path: &[Point], a: f64, b: f64, r: f64, c: Key) -> Part {
    let (x, y) = along(path, p(a, b));
    dot(x, y, r, c).alpha(out(a, a + 0.12) * out(b, b + 0.12).inv())
}
pub(super) fn travel(path: &[Point], a: f64, b: f64) -> Part {
    go(path, a, b, 4., "ink")
}
pub(super) fn back(path: &[Point], a: f64, b: f64) -> Part {
    travel(&path.iter().rev().copied().collect::<Vec<_>>(), a, b)
}
pub(super) fn ok(x: impl Into<Num>, y: impl Into<Num>, op: Num) -> Part {
    group(
        x,
        y,
        vec![
            dot(0, 0, 8, "ink").detail(),
            sign(0, 0, "tick", 16., "page", 1.7),
        ],
    )
    .zoom(op.range(0.8, 1.))
    .alpha(op)
}
pub(super) fn cross(x: i32, y: i32, op: Num) -> Part {
    group(
        x,
        y,
        vec![
            dot(0, 0, 8, "sunken").detail(),
            sign(0, 0, "cross", 16., "amber", 2.),
        ],
    )
    .alpha(op)
}
pub(super) fn node(
    x: impl Into<Num>,
    y: impl Into<Num>,
    size: [f64; 2],
    ic: Key,
    n: Key,
    sub: Key,
) -> Part {
    let [w, h] = size;
    let mark = match ic {
        "crab" => crab(20, h * 0.5, 24.),
        "claude" | "slack" => logo(11, h * 0.5 - 8., ic, 16., 1),
        _ => sign(
            11,
            h * 0.5 - 8.,
            ic,
            16.,
            "ink2",
            if h == 42. { 1.6 } else { 1.7 },
        ),
    };
    let mut parts = vec![
        rect(0, 0, w, h, 9.),
        mark,
        text(
            36,
            h * 0.5 + if sub.is_empty() { 4.5 } else { -2.5 },
            n,
            "b",
            w - 41.,
        ),
    ];
    if !sub.is_empty() {
        parts.push(text(36, h * 0.5 + 12., sub, "s", w - 40.))
    }
    group(x, y, parts)
}
pub(super) fn sandbox(
    x: impl Into<Num>,
    y: impl Into<Num>,
    size: [f64; 2],
    n: Key,
    l: Key,
    sub: Key,
    lit: Num,
) -> Part {
    let [w, h] = size;
    let mut parts = vec![
        rect(0, 0, w, h, 9.),
        logo(11, h * 0.5 - 8., l, 16., &lit),
        text(
            36,
            h * 0.5 + if sub.is_empty() { 4.5 } else { -2.5 },
            n,
            "b",
            w - 56.,
        ),
        light(w - 12., h * 0.5 - if sub.is_empty() { 0. } else { 7. }, lit),
    ];
    if !sub.is_empty() {
        parts.push(text(36, h * 0.5 + 12., sub, "s", w - 41.))
    }
    group(x, y, parts)
}

pub(super) const SYSTEMS: [(Key, Key); 3] =
    [("dev", "ubuntu"), ("web-test", "fedora"), ("db", "debian")];
pub(super) fn computer() -> Key {
    if cfg!(target_os = "macos") {
        "scene.app.mac"
    } else if cfg!(target_os = "windows") {
        "scene.app.pc"
    } else {
        "scene.network.local"
    }
}
