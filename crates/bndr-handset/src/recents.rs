//! Eligibility of a software window frame for a task thumbnail.
//! Only a *completed*, private-overlay-free paint may be reused. A chooser
//! can close between the last frame and the Android pause transaction.

pub const HIDE: i32 = 0;
pub const REUSE: i32 = 1;
pub const REPAINT: i32 = 2;

pub fn card(complete: bool, protected: bool, overlay_in_frame: bool, overlay_open: bool) -> i32 {
    if protected || overlay_open || !complete {
        HIDE
    } else if overlay_in_frame {
        REPAINT
    } else {
        REUSE
    }
}

/// Launcher history is scoped to the current session. A hold starts
/// after substantial upward travel within the area above Android's bar.
pub fn overview_edge(start_from_bottom: i32, dx: i32, rise: i32) -> bool {
    (9..=94).contains(&start_from_bottom)
        && rise >= 70
        && u64::from(dx.unsigned_abs()) * 2 < rise as u64
}

pub const STAY: i32 = 0;
pub const OLDER: i32 = 1;
pub const NEWER: i32 = 2;
pub const REMOVE: i32 = 3;
pub const EXIT: i32 = 4;
pub const OPEN: i32 = 5;

pub fn deck_action(dx: i32, dy: i32, width: i32, elapsed: i64, axis: i32) -> i32 {
    if width <= 0 || elapsed < 0 {
        return STAY;
    }
    let wide = i64::from(dx).abs();
    let tall = i64::from(dy).abs();
    let quick = elapsed < 320;
    match axis {
        0 if wide < 10 && tall < 10 && elapsed < 650 => OPEN,
        1 if wide > tall && (wide * 4 > i64::from(width) || quick && wide >= 40) => {
            if dx > 0 {
                OLDER
            } else {
                NEWER
            }
        }
        2 if tall > wide && (tall >= 120 || quick && tall >= 60) => {
            if dy < 0 {
                REMOVE
            } else {
                EXIT
            }
        }
        _ => STAY,
    }
}

/// Position cards in units of one card width. Older cards stack to the
/// left, spreading apart as the focused card moves to the right.
pub fn deck_offset(distance: f32) -> f32 {
    if !distance.is_finite() {
        return 0.;
    }
    let d = distance.clamp(-12., 12.);
    if d <= 0. {
        -d * 1.055
    } else if d < 1. {
        -d * 0.81
    } else {
        -0.81 - (d - 1.) * 0.085
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn share_handoff_is_independent_of_pause_order() {
        assert_eq!(card(true, false, true, true), HIDE);
        // Pause won the race with the next regular frame.
        assert_eq!(card(true, false, true, false), REPAINT);
        // A fresh app-only frame is safe in either event order.
        assert_eq!(card(true, false, false, false), REUSE);
        assert_eq!(card(false, false, true, false), HIDE);
    }
    #[test]
    fn no_earlier_frame_can_bypass_current_window_protection() {
        for flags in 0..16 {
            let complete = flags & 1 != 0;
            let protected = flags & 2 != 0;
            let drawn = flags & 4 != 0;
            let open = flags & 8 != 0;
            let action = card(complete, protected, drawn, open);
            if !complete || protected || open {
                assert_eq!(action, HIDE);
            }
            if action == REUSE {
                assert!(!drawn);
            }
        }
    }
}
