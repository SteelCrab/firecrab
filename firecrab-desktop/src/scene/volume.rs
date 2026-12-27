use super::*;

pub(super) fn scene() -> Scene {
    Scene {
        key: "volume",
        length: 11.,
        steps: vec![
            (0., "scene.volume.step1"),
            (1.7, "scene.volume.step2"),
            (4., "scene.volume.step3"),
            (6., "scene.volume.step4"),
            (7.9, "scene.volume.step5"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let x = p(1.7, 2.4).range(300., 148.) + p(8., 8.8) * 304;
    let gone = p(6.2, 6.8);
    let mut s = vec![];
    for (n, cable) in [(148, p(1.8, 2.5) * after(6.2).inv()), (452, p(8.7, 9.2))] {
        s.extend([
            wire(&path![(n, 186), (n, 92)], &cable).edge("ink", 2),
            text(n + 10, 143, "/data", "m", 90.).alpha(cable),
        ]);
    }
    let v = out(0., 0.5);
    s.extend([
        sandbox(
            76,
            gone.range(40., 50.),
            [144., 52.],
            "dev",
            "ubuntu",
            "",
            p(2.9, 3.3),
        )
        .alpha(gone.inv()),
        group(
            76,
            40,
            vec![
                rect(0, 0, 144, 52, 9.).tint("none").dash("4 4"),
                text(72, 31, "scene.volume.deleted", "s", 130.).mid().main(),
            ],
        )
        .alpha(gone),
        sandbox(380, 40, [144., 52.], "shop", "ubuntu", "", p(9.5, 9.9)),
        group(
            &x,
            v.range(8., 0.),
            vec![
                panel(-62, 184, 124, 72., "cylinder", "page").main(),
                text(0, 246, "data · 20 GB", "s", 115.).mid().main(),
            ],
        )
        .alpha(&v),
        crab(x.clone() + 84, hop(1.7, 2.4) + hop(8., 8.8) + 238, 38.).alpha(v),
    ]);
    for i in 0..3 {
        let a = 4.1 + f64::from(i) * 0.45;
        let v = p(a, a + 0.7);
        s.push(
            sign(
                x.clone() - 31 + i * 22,
                v.range(96., 205.),
                "file",
                18.,
                "ink",
                1.6,
            )
            .alpha(v * 5),
        )
    }
    for i in 0..3 {
        let a = 9.9 + f64::from(i) * 0.18;
        s.push(go(&path![(452, 186), (452, 92)], a, a + 0.5, 3., "ink"))
    }
    s
}
