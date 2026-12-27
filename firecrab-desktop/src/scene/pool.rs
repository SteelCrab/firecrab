use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "pool",
        length: 10.,
        steps: vec![
            (0., "scene.pool.step1"),
            (2.4, "scene.pool.step2"),
            (4.2, "scene.pool.step3"),
            (7., "scene.pool.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let count = after(1.5987) + after(1.8987) - after(2.5) + after(5.8);
    let mv = p(2.6, 3.5);
    let gone = p(7.2, 7.8);
    let left = linear(3.5, 12.5).inv();
    let cr = p(3.9, 4.4) - p(5.9, 6.4);
    vec![
        rect(16, 36, 330, 190, 12.).tint("none").dash("5 5"),
        text(32, 62, "workers", "b", 148.),
        text(330, 62, "scene.pool.count", "s", 140.)
            .end()
            .number(count, "round"),
        rect(414, 36, 170, 190, 12.).tint("none"),
        text(430, 62, "scene.pool.borrow", "s", 146.),
        rect(32, 96, 142, 74, 9.).tint("none").dash("3 4"),
        rect(188, 96, 142, 74, 9.).tint("none").dash("3 4"),
        text(32, 204, "scene.pool.spec", "s", 256.),
        group(32, 96, card("3f9a21c0", 0.6, false)),
        group(188, 96, card("c07d44e1", 4.5, false)).alpha(out(4.4, 4.7)),
        group(
            mv.range(188., 428.),
            gone.range(96., 110.),
            card("81bc09d2", 0.3, true),
        )
        .alpha(gone.inv())
        .zoom(gone.range(1., 0.96)),
        group(
            428,
            186,
            vec![
                bar(0, 0, 142, 4, 2., "soft"),
                bar(0, 0, left.clone() * 142, 4, 2., "ink"),
                text(0, 22, "scene.pool.left", "s", 145.).number(left * 10, "floor"),
            ],
        )
        .alpha(vis(3.5, 7.1)),
        crab(
            cr.range(320., 259.),
            cr.range(201., 82.) + hop(0.3, 1.9) + hop(4.4, 5.8),
            36.,
        ),
        text(499, 137, "scene.pool.empty", "s", 142.)
            .mid()
            .alpha(p(2.7, 3.).inv() + p(7.7, 8.1)),
    ]
}
fn card(id: Key, a: f64, moves: bool) -> Vec<Part> {
    let boot = linear(a, a + 1.3);
    let ready = after(a + 1.3);
    let mut parts = vec![
        rect(0, 0, 142, 74, 9.),
        logo(12, 12, "ubuntu", 16., &ready),
        text(36, 25, id, "m", 78.),
        layer(
            ready.inv(),
            vec![
                bar(12, 50, 118, 5, 2.5, "soft"),
                bar(12, 50, boot * 118, 5, 2.5, "ink2"),
            ],
        ),
        light(128, 20, ready.clone()),
    ];
    let idle = text(12, 55, "scene.pool.idle", "s", 120.);
    if moves {
        parts.extend([
            idle.alpha(during(a + 1.3, 3.05)),
            text(12, 55, "172.31.240.21", "s", 120.).alpha(after(3.05)),
        ])
    } else {
        parts.push(idle.alpha(ready))
    }
    parts
}
