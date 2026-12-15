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
