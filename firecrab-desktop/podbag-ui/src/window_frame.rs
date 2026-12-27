//! The part of a window frame painted by the app.

use winit::window::ResizeDirection;

use crate::{Point, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WindowFrame {
    /// The system draws the frame outside the content (or the window is fullscreen).
    #[default]
    System,
    /// macOS places its rightmost traffic light at this rectangle inside the content.
    Overlay(Rect),
    /// The app draws the caption buttons and provides resize borders.
    Client { maximized: bool },
}

impl WindowFrame {
    pub(crate) fn resize_direction(self, size: (f32, f32), p: Point) -> Option<ResizeDirection> {
        use ResizeDirection::*;
        const BORDER: f32 = 5.;
        if !matches!(self, Self::Client { maximized: false })
            || !Rect::new(0., 0., size.0, size.1).contains(p)
        {
            return None;
        }
        let left = p.x < BORDER;
        let right = p.x >= size.0 - BORDER;
        let top = p.y < BORDER;
        let bottom = p.y >= size.1 - BORDER;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(NorthWest),
            (_, true, true, _) => Some(NorthEast),
            (true, _, _, true) => Some(SouthWest),
            (_, true, _, true) => Some(SouthEast),
            (true, _, _, _) => Some(West),
            (_, true, _, _) => Some(East),
            (_, _, true, _) => Some(North),
            (_, _, _, true) => Some(South),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ResizeDirection::*;

    #[test]
    fn only_a_restored_client_frame_has_resize_borders() {
        let size = (560., 480.);
        let frame = WindowFrame::Client { maximized: false };
        for (x, y, expected) in [
            (1., 1., NorthWest),
            (280., 1., North),
            (559., 1., NorthEast),
            (559., 240., East),
            (559., 479., SouthEast),
            (280., 479., South),
            (1., 479., SouthWest),
            (1., 240., West),
        ] {
            let p = Point::new(x, y);
            assert_eq!(frame.resize_direction(size, p), Some(expected));
            assert_eq!(
                WindowFrame::Client { maximized: true }.resize_direction(size, p),
                None
            );
            assert_eq!(WindowFrame::System.resize_direction(size, p), None);
        }
        assert_eq!(frame.resize_direction(size, Point::new(10., 20.)), None);
        assert_eq!(frame.resize_direction(size, Point::new(-1., 100.)), None);
    }
}
