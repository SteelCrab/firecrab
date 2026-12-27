use super::ai::*;
use super::*;
pub(super) fn scene() -> Scene {
    Scene {
        key: "use/work",
        length: 10.6,
        steps: vec![
            (0., "scene.use.work.step1"),
            (2.2, "scene.use.work.step2"),
            (4., "scene.use.work.step3"),
            (7.4, "scene.use.work.step4"),
        ],
        parts: draw(),
    }
}
fn draw() -> Vec<Part> {
    let mut s = small_app();
    let mine = fade(3.1, 8.1, 0.2);
    let me = during(3.1, 8.1);
    s.extend([
        row(56, "ubuntu", "dev", false),
        bar(20, 86, 122, 28, 7., "soft"),
        logo(38, 92, "claude", 14., 1),
        text(90, 104, "scene.work.signin", "n", 64.).mid(),
        sign(124, 93, "pause", 13., "ink2", 1.7).alpha(&me),
        now(125, 100).alpha(me.inv()),
        text(170, 38, "dev", "b", 26.),
        text(198, 38, "scene.work.mine", "s", 270.).alpha(&me),
        text(198, 38, "scene.work.agent", "s", 270.)
            .tint("hold")
            .alpha(me.inv()),
        button(472, 20, 100, "scene.work.give", true).alpha(&me),
        button(472, 20, 100, "scene.work.take", true).alpha(me.inv()),
        form(
            250,
            58,
            240.,
            mail(),
            mask().typed(4.8, 6., 0.),
            during(6.6, 6.85),
            out(6.9, 7.2),
        ),
        hold(250., 58., 240., 163.2, mine.inv(), "hold", 10.),
        hold(250., 58., 240., 163.2, mine, "ink2", 10.),
        sign(
            track(1.6, 0., 370., 50.),
            track(1.3, std::f64::consts::FRAC_PI_2, 144., 26.),
            "pointer",
            16.,
            "hold",
            1.3,
        )
        .alpha(vis(0.2, 3.) + out(8.3, 8.55)),
        text(370, 246, "scene.work.wait", "s", 364.).mid().alpha(me),
        text(370, 246, "scene.work.resume", "s", 364.)
            .mid()
            .alpha(after(8.1)),
        text(370, 246, "scene.work.login", "s", 364.)
            .mid()
            .alpha(after(3.1).inv()),
        pointer(
            &[
                (3., 522., 33., true),
                (4.5, 340., 146., true),
                (6.6, 370., 186., true),
                (8., 522., 33., true),
            ],
            8.6,
        ),
    ]);
    s
}
fn track(rate: f64, phase: f64, center: f64, amplitude: f64) -> Num {
    Num::Keys(
        (0..=212)
            .map(|i| {
                let t = f64::from(i) * 0.05;
                (
                    t,
                    center + amplitude * (t * rate + phase).sin(),
                    Curve::Linear,
                )
            })
            .collect(),
    )
}
