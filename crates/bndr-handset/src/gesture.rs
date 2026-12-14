//! Navigation on the guest's 720 × 1600 logical surface. Only an idle
//! input poll can establish a hold. A slow frame between MOVE and UP never
//! counts as a hold if UP is already in the broker's queue.
pub const NONE: i32 = 0;
pub const BACK: i32 = 2;
pub const OVERVIEW: i32 = 3;
pub const HOME: i32 = 7;
pub const SHADE: i32 = 8;
pub const QUICK_SWITCH: i32 = 12;
pub const TRACK_EDGE: i32 = 1;
pub const TRACK_TOP: i32 = 2;
pub const TRACK_BOTTOM: i32 = 3;

pub fn moved(x: i32, y: i32, anchor_x: i32, anchor_y: i32) -> bool {
    x.abs_diff(anchor_x) > 16 || y.abs_diff(anchor_y) > 16
}
pub fn held(idle_start: i64, last_poll: i64) -> bool {
    idle_start >= 0 && last_poll.saturating_sub(idle_start) >= 220
}
pub fn release(track: i32, start_x: i32, dx: i32, dy: i32, has_peer: bool, held: bool) -> i32 {
    let (wide, tall) = (dx.unsigned_abs(), dy.unsigned_abs());
    match track {
        TRACK_EDGE if wide > 132 && wide > tall && (start_x < 30) == (dx > 0) => BACK,
        TRACK_TOP if dy > 144 && tall > wide => SHADE,
        TRACK_BOTTOM if has_peer && wide >= 176 && wide > tall => QUICK_SWITCH,
        TRACK_BOTTOM if dy < -165 && tall > wide => {
            if dy <= -480 && !held {
                HOME
            } else {
                OVERVIEW
            }
        }
        _ => NONE,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direction_and_thresholds_are_unambiguous() {
        for (x, dx, action) in [
            (9, 170, BACK),
            (698, -170, BACK),
            (8, -170, NONE),
            (700, 170, NONE),
            (9, 132, NONE),
        ] {
            assert_eq!(release(TRACK_EDGE, x, dx, 1, false, false), action);
        }
        assert_eq!(release(TRACK_TOP, 360, 0, 145, false, false), SHADE);
        assert_eq!(release(TRACK_TOP, 360, 190, 145, false, false), NONE);
        for dx in [-176, 176] {
            assert_eq!(release(TRACK_BOTTOM, 360, dx, -50, false, false), NONE);
            assert_eq!(
                release(TRACK_BOTTOM, 360, dx, -50, true, false),
                QUICK_SWITCH
            )
        }
    }
    #[test]
    fn queued_up_does_not_turn_into_a_hold() {
        let up = |dy, paused| release(TRACK_BOTTOM, 360, 0, dy, false, paused);
        assert_eq!(up(-864, held(-1, 5000)), HOME);
        assert_eq!(up(-864, held(3800, 3950)), HOME);
        assert!(!moved(364, 713, 360, 720));
        assert!(moved(360, 520, 360, 720));
        assert_eq!(up(-871, held(3800, 4060)), OVERVIEW);
        assert_eq!(up(-1064, false), HOME);
        assert_eq!(up(-479, false), OVERVIEW);
        assert_eq!(up(-480, false), HOME);
        assert_eq!(up(-165, false), NONE);
        assert_eq!(up(-1064, held(5800, 6250)), OVERVIEW)
    }
}
