use podbag_ui::Rect;

pub(super) fn seen_parts(label: Rect, fronts: &[(Rect, f32)]) -> Vec<(Rect, f32)> {
    let mut parts = vec![(label, 1.)];
    for &(front, opacity) in fronts {
        if opacity <= 0. {
            continue;
        }
        for i in (0..parts.len()).rev() {
            let (r, strength) = parts[i];
            let cut = r.intersect(&front);
            if cut.w == 0. || cut.h == 0. {
                continue;
            }
            parts.swap_remove(i);
            let outside = [
                r.with_h(cut.y - r.y),
                Rect::new(r.x, cut.bottom(), r.w, r.bottom() - cut.bottom()),
                Rect::new(r.x, cut.y, cut.x - r.x, cut.h),
                Rect::new(cut.right(), cut.y, r.right() - cut.right(), cut.h),
            ];
            for piece in outside {
                if piece.w > 0. && piece.h > 0. {
                    parts.push((piece, strength));
                }
            }
            let remaining = strength * (1. - opacity);
            if remaining >= 0.02 {
                parts.push((cut, remaining));
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_can_hide_only_the_end_of_a_label() {
        let label = Rect::new(10., 10., 60., 12.);
        let dialog = Rect::new(40., 0., 90., 60.);
        assert_eq!(
            seen_parts(label, &[(dialog, 1.)]),
            [(label.with_w(30.), 1.)]
        );
    }

    #[test]
    fn each_veil_fades_only_the_part_under_it() {
        let label = Rect::new(0., 0., 80., 20.);
        let middle = Rect::new(10., 4., 60., 12.);
        let parts = seen_parts(label, &[(middle, 0.72), (label, 0.5)]);
        let mut area = 0.;
        for (r, strength) in parts {
            area += r.w * r.h;
            if r == middle {
                assert!((strength - 0.14).abs() < 0.001);
            } else {
                assert_eq!(strength, 0.5);
                let overlap = r.intersect(&middle);
                assert_eq!(overlap.w * overlap.h, 0.);
            }
        }
        assert_eq!(area, label.w * label.h);
        assert!(seen_parts(label, &[(label, 0.9), (label, 0.9)]).is_empty());
    }
}
