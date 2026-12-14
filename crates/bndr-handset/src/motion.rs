//! Finite, continuous timing functions with a resting velocity of zero.
fn unit(progress: f32) -> f32 {
    if !progress.is_finite() {
        0.0
    } else {
        progress.clamp(0.0, 1.0)
    }
}
/// A smooth release with a single gentle overshoot. The quartic tail lands
/// exactly at rest, including on frame-skipping displays.
pub fn spring(progress: f32) -> f32 {
    let t = unit(progress);
    let s = 1.0 - t;
    1.0 - s * s * s * s * (1.0 + 4.0 * t - 13.5 * t * t)
}
/// A critically damped-looking transition for things that must not overshoot.
pub fn ease(progress: f32) -> f32 {
    let s = 1.0 - unit(progress);
    1.0 - s * s * s * s
}
/// Normalize a pull to a reveal fraction, limiting travel after the threshold.
pub fn pull(distance: i32, full: i32) -> f32 {
    (distance as f32 / full.max(1) as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curves_are_bounded_and_land_exactly() {
        for curve in [spring, ease] {
            assert_eq!(curve(-1.0), 0.0);
            assert_eq!(curve(f32::NAN), 0.0);
            assert_eq!(curve(0.0), 0.0);
            assert_eq!(curve(1.0), 1.0);
            assert_eq!(curve(2.0), 1.0);
        }
        let mut previous = 0.0;
        for i in 0..=1000 {
            let t = i as f32 / 1000.0;
            assert!((0.0..=1.17).contains(&spring(t)));
            let next = ease(t);
            assert!((previous..=1.0).contains(&next));
            previous = next;
        }
        assert!(spring(0.5) > 1.0 && ease(0.5) < 1.0)
    }
}
