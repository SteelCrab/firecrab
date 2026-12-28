use rustix::time::{ClockId, clock_gettime};
use wayland_protocols::wp::presentation_time::server::{
    wp_presentation::{self, WpPresentation},
    wp_presentation_feedback::Kind,
};
use wayland_server::{DisplayHandle, Resource};

use crate::{Server, number};
pub(crate) use wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::WpPresentationFeedback as Feedback;

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WpPresentation, _>(1, ());
}

pub(crate) fn discard(feedback: impl IntoIterator<Item = Feedback>) {
    for f in feedback {
        if f.is_alive() {
            f.discarded();
        }
    }
}

pub(crate) fn present(seq: u32, feedback: Vec<Feedback>) {
    let now = clock_gettime(ClockId::Monotonic);
    for f in feedback {
        if f.is_alive() {
            f.presented(
                (now.tv_sec >> 32) as u32,
                now.tv_sec as u32,
                now.tv_nsec as u32,
                16_666_667,
                0,
                seq,
                Kind::empty(),
            );
        }
    }
}

global!(WpPresentation, |_s, obj| {
    obj.clock_id(ClockId::Monotonic as u32);
});
requests!(WpPresentation, (), |s, _o, req, _d, init| {
    if let wp_presentation::Request::Feedback { surface, callback } = req {
        let feedback = init.init(callback, ());
        if let Some(sf) = s.surfaces.get_mut(&number(&surface)) {
            sf.feedback_request(feedback);
        } else {
            feedback.discarded();
        }
    }
});
requests!(Feedback, (), |_s, _o, _r, _d, _i| {});
