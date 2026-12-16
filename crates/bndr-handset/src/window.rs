//! Geometry for a live Android window on the guest display. Coordinates are
//! relative to the 720×1600 surface; no app pixels pass through this module.
use crate::{gesture, motion};

pub const RESTORE: i32 = -1;

/// Scroll only the part still hidden after Android applies the IME insets.
/// The fixed display has a 48px navigation inset and a 56px status bar.
pub fn editor_pan(caret: i32, bottom: i32, inset: i32) -> i32 {
    if !(1..=800).contains(&inset) || !(0..=1600).contains(&caret) {
        return 0;
    }
    let line = bottom.clamp(caret, (caret + 68).min(1600));
    (line + 16 - (1600 - inset)).clamp(0, inset)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

const FULL: Rect = Rect {
    x: 0.,
    y: 0.,
    width: 720.,
    height: 1600.,
};
const CARD: Rect = Rect {
    x: 126.,
    y: 301.,
    width: 468.,
    height: 1040.,
};
const ICON: Rect = Rect {
    x: 62.,
    y: 1379.,
    width: 120.,
    height: 120.,
};

impl Rect {
    fn toward(self, to: Self, t: f32) -> Self {
        let blend = |from: f32, to: f32| from + (to - from) * t;
        Self {
            x: blend(self.x, to.x),
            y: blend(self.y, to.y),
            width: blend(self.width, to.width),
            height: blend(self.height, to.height),
        }
    }

    // Keep tall content centred as it meets the square dock icon. This
    // same path runs in reverse on launch, without stretching app pixels.
    fn to_icon(self, t: f32) -> Self {
        let center_y = self.y + self.height * 0.5;
        let mut result = self.toward(ICON, t);
        let square = ((t - 0.54) / 0.46).clamp(0., 1.);
        result.height = result.width * (1.0 + (1.0 - square) * (FULL.height / FULL.width - 1.0));
        result.y = center_y + (ICON.y + ICON.height * 0.5 - center_y) * t - result.height * 0.5;
        result
    }

    fn pack(self) -> i64 {
        let lane = |n: f32| i64::from(((n + if n < 0. { -0.5 } else { 0.5 }) as i16) as u16);
        lane(self.x) | (lane(self.y) << 16) | (lane(self.width) << 32) | (lane(self.height) << 48)
    }
}

fn drag(track: i32, start_x: i32, dx: i32, rise: i32) -> Rect {
    let (wide, tall) = (dx.unsigned_abs(), rise.unsigned_abs());
    match track {
        gesture::TRACK_BOTTOM if rise > 22 && tall > wide => {
            let t = motion::pull(rise - 22, 458);
            let mut r = FULL.toward(CARD, t);
            r.x += (dx as f32 * 0.52).clamp(-122., 122.) * t;
            let extra = (rise - 480).clamp(0, 1120) as f32;
            r.y -= extra * 0.28 / (1. + extra / 960.);
            r
        }
        gesture::TRACK_EDGE if wide > 16 && wide > tall && (start_x < 30) == (dx > 0) => {
            let distance = (wide.min(720) - 16) as f32;
            let t = distance / 704.;
            // Slide at full height. Shrinking a page here would expose an
            // unpainted strip above and below the previous page's far edge.
            let shift = distance * (0.97 - 0.08 * t);
            Rect {
                x: if dx > 0 { shift } else { -shift },
                ..FULL
            }
        }
        _ => FULL,
    }
}

/// Translate the previous Android window toward its final position as the
/// front window moves away. The off-screen edge stays covered in both
/// directions, including when a short drag springs back.
pub fn predecessor(distance: i32) -> i32 {
    let remaining = 720 - distance.unsigned_abs().min(720) as i32;
    let offset = -distance.signum() * (remaining * 19 / 100);
    let shade = remaining * 76 / 720;
    (offset as u16 as i32) | (shade << 16)
}

/// A live, resumed window enters from the dock or its card. Hold the
/// initial frame for preparation and stop transforming once full size.
pub fn opening(dock: bool, progress: f32) -> i64 {
    // Smooth both endpoints without the overshoot of the card release.
    let u = if progress.is_finite() {
        progress.clamp(0., 1.)
    } else {
        0.
    };
    let s = 1. - u;
    let t = (1. - s * s * s * s * (1. + 4. * u)).clamp(0., 1.);
    if t >= 1. {
        0
    } else if dock {
        FULL.to_icon(1. - t).pack()
    } else {
        CARD.toward(FULL, t).pack()
    }
}

/// Pack signed left, top, width and height in successive 16-bit lanes.
/// Zero means the normal untransformed live view. The release starts at the
/// exact last drag coordinates, regardless of time spent stopping the task.
pub fn placement(track: i32, start_x: i32, dx: i32, rise: i32, target: i32, progress: f32) -> i64 {
    let from = drag(track, start_x, dx, rise);
    if from == FULL {
        return 0;
    }
    let r = match target {
        gesture::HOME => from.to_icon(motion::ease(progress)),
        gesture::OVERVIEW => from.toward(CARD, motion::spring(progress)),
        RESTORE => from.toward(FULL, motion::ease(progress)),
        _ => from,
    };
    if r == FULL { 0 } else { r.pack() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gesture::*;
    #[test]
    fn pan_keeps_the_editor_visible_and_preserves_screen_bounds() {
        assert_eq!(editor_pan(1494, 1552, 524), 492);
        assert_eq!(editor_pan(990, 1044, 524), 0);
        assert_eq!(editor_pan(759, 1552, 524), 0);
        assert_eq!(editor_pan(1500, 1552, 0), 0);
        assert_eq!(editor_pan(i32::MAX, i32::MAX, 524), 0);
        for inset in [448, 524, 630] {
            for y in 0..=1600 {
                let delta = editor_pan(y, 1600, inset);
                assert!(delta <= inset && delta <= y);
                assert!(y - delta <= 1600 - inset);
            }
        }
    }
    #[test]
    fn release_is_continuous_and_lands_on_each_destination() {
        let pose = |target, t| placement(TRACK_BOTTOM, 350, -30, 658, target, t);
        for (target, destination) in [(HOME, ICON.pack()), (OVERVIEW, CARD.pack()), (RESTORE, 0)] {
            assert_eq!(pose(target, 0.), pose(NONE, 0.));
            assert_eq!(pose(target, 1.), destination);
            assert_eq!(pose(target, 100.), destination);
        }
        assert_eq!(placement(TRACK_BOTTOM, 355, 0, 480, NONE, 0.), CARD.pack());
    }
    #[test]
    fn opening_unfolds_from_the_icon_or_card_without_overshoot() {
        for (dock, source) in [(true, ICON), (false, CARD)] {
            assert_eq!(opening(dock, f32::NAN), source.pack());
            assert_eq!(opening(dock, 0.), source.pack());
            assert_eq!(opening(dock, 1.), 0);
            let mut last = (0, 0);
            for step in 0..=500 {
                let pose = opening(dock, step as f32 / 500.);
                let fields = if pose == 0 { FULL.pack() } else { pose };
                let x = fields as i16;
                let y = (fields >> 16) as i16;
                let w = (fields >> 32) as i16;
                let h = (fields >> 48) as i16;
                assert!(x >= 0 && y >= 0 && x + w <= 720 && y + h <= 1600);
                assert!(w >= last.0 && h >= last.1);
                last = (w, h);
            }
        }
    }

    #[test]
    fn previous_window_reaches_full_brightness_without_uncovering_the_edge() {
        for dx in 1..=720 {
            let a = predecessor(dx);
            let b = predecessor(-dx);
            assert_eq!(a as i16, -(b as i16));
            assert_eq!(a >> 16, b >> 16);
            assert!(i32::from(a as i16) + 720 >= dx);
            assert!(a >> 16 <= predecessor(dx - 1) >> 16);
        }
        assert_eq!(predecessor(720), 0);
        assert_eq!(predecessor(-720), 0);
    }
    #[test]
    fn wrong_direction_and_orthogonal_pulls_leave_the_window_alone() {
        for (edge, dx) in [(3, 290), (719, -290)] {
            assert_eq!(placement(TRACK_EDGE, edge, -dx, 0, NONE, 0.), 0);
            assert_eq!(placement(TRACK_EDGE, edge, dx, 310, NONE, 0.), 0);
            let position = placement(TRACK_EDGE, edge, dx, 12, NONE, 0.);
            assert_eq!((position as i16).signum(), dx.signum() as i16);
            assert_eq!((position >> 16) as i16, 0);
            assert_eq!((position >> 48) as i16, 1600);
            assert_eq!(placement(TRACK_EDGE, edge, dx, 12, RESTORE, 1.), 0);
        }
        for (dx, rise) in [(333, 36), (23, 21), (0, i32::MIN)] {
            assert_eq!(placement(TRACK_BOTTOM, 370, dx, rise, NONE, 0.), 0);
        }
    }
}
