//! Geometry for a live Android window on the guest display. Coordinates are
//! relative to the 720×1600 surface; no app pixels pass through this module.
use crate::{gesture, motion};

pub const RESTORE: i32 = -1;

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
            let inset = t * 18.;
            let shift = distance * (0.93 - 0.18 * t);
            Rect {
                x: inset + if dx > 0 { shift } else { -shift },
                y: inset * 1600. / 720.,
                width: FULL.width - 2. * inset,
                height: FULL.height - 2. * inset * 1600. / 720.,
            }
        }
        _ => FULL,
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
        gesture::HOME => {
            // Keep the app's aspect ratio until it is small enough to blend
            // into the square icon. The renderer centre-crops the card.
            let t = motion::ease(progress);
            let center_y = from.y + from.height * 0.5;
            let mut result = from.toward(ICON, t);
            let square = ((t - 0.54) / 0.46).clamp(0., 1.);
            result.height = result.width * (1.0 + (1.0 - square) * (1600. / 720. - 1.0));
            result.y = center_y + (1439. - center_y) * t - result.height * 0.5;
            result
        }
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
    fn wrong_direction_and_orthogonal_pulls_leave_the_window_alone() {
        for (edge, dx) in [(3, 290), (719, -290)] {
            assert_eq!(placement(TRACK_EDGE, edge, -dx, 0, NONE, 0.), 0);
            assert_eq!(placement(TRACK_EDGE, edge, dx, 310, NONE, 0.), 0);
            let position = placement(TRACK_EDGE, edge, dx, 12, NONE, 0.);
            assert_eq!((position as i16).signum(), dx.signum() as i16);
            assert_eq!(placement(TRACK_EDGE, edge, dx, 12, RESTORE, 1.), 0);
        }
        for (dx, rise) in [(333, 36), (23, 21), (0, i32::MIN)] {
            assert_eq!(placement(TRACK_BOTTOM, 370, dx, rise, NONE, 0.), 0);
        }
    }
}
