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
    s.extend([
        row(56, "ubuntu", "dev", false),
        bar(20, 86, 122, 28, 7., "soft"),
        logo(38, 92, "claude", 14., 1),
        text(90, 104, "scene.work.signin", "n", 64.).mid(),
        now(121, 100),
        text(164, 38, "scene.all.chat", "b", 138.),
        bar(180, 56, 118, 26, 8., "soft"),
        text(288, 73, "scene.work.signin", "n", 98.).end(),
        chat_step(164, 100, "monitor", "scene.work.looking", 134.),
        chat_step(164, 124, "pointer", "scene.work.input", 134.),
        now(168, 159),
        screen_tab(324, 23),
        form(
            324,
            58,
            240.,
            mail(),
            mask().typed(4.8, 6., 0.),
            during(6.6, 6.85),
            out(6.9, 7.2),
        ),
        hold(324., 58., 240., 163.2, 1.into(), "hold", 10.),
        hold(320., 54., 248., 171.2, during(4.5, 8.), "ink2", 13.),
        sign(
            track(0.94, 0., 444., 58.),
            track(0.81, std::f64::consts::FRAC_PI_2, 144., 28.),
            "pointer",
            16.,
            "hold",
            1.3,
        ),
        dot(327, 238, 3., "hold"),
        text(336, 242, "scene.work.agent", "s", 228.).tint("hold"),
        text(324, 261, "scene.work.together", "s", 246.).alpha(during(3.1, 8.1)),
        text(324, 261, "scene.work.resume", "s", 246.).alpha(after(8.1)),
        text(324, 261, "scene.work.login", "s", 246.).alpha(after(3.1).inv()),
        pointer(
            &[
                (3.55, 526., 198., false),
                (4.5, 414., 146., true),
                (6.6, 444., 185., true),
                (8., 565., 207., false),
            ],
            8.,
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
