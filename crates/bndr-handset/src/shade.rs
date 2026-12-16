//! Shared pull-down and notification gesture policy. Input is in dp.
//! No Android objects, notification keys or notification text cross JNI.
pub const NONE: i32 = 0;
pub const NOTIFICATIONS: i32 = 1;
pub const CONTROL_CENTER: i32 = 2;
pub const OPEN: i32 = 1;
pub const DISMISS: i32 = 2;
pub const KEEP: i32 = 0;

/// Leave the OS status/navigation insets alone. Only the first 52 dp
/// below the status bar belong to Home, and not during rearrangement.
pub fn panel(x: i32, y: i32, width: i32, editing: bool) -> i32 {
    if editing || !(0..width).contains(&x) || !(0..52).contains(&y) {
        NONE
    } else if i64::from(x) * 100 >= i64::from(width) * 62 {
        CONTROL_CENTER
    } else {
        NOTIFICATIONS
    }
}

/// Screen-space distance for dismissing either pull-down. Measure only
/// the finger, even when the sheet has moved a full viewport. Return
/// negative for an undecided gesture, otherwise 0..=1 for the open fraction.
pub fn slide(dx: i32, up: i32, height: i32, tracking: bool) -> f32 {
    if height < 100 || (!tracking && (up <= 15 || i64::from(up) * 100 <= i64::from(dx).abs() * 135))
    {
        return -1.;
    }
    (1. - up as f32 / (height as f32 * 0.62)).clamp(0., 1.)
}
/// A slow return to the starting position keeps the panel visible.
/// A quick, short flick is also enough when the axis has been locked.
pub fn closes(up: i32, millis: i64, cancelled: bool) -> bool {
    !cancelled && millis >= 0 && (up >= 68 || (up >= 38 && millis <= 195))
}

/// Finger travel is relative to the card, not to screen position.
/// Short accidental drags cannot open an app, and a leftward swipe
/// dismisses only a clearable notification. A cancelled gesture never
/// opens the PendingIntent or clears anything.
pub fn release(
    dx: i32,
    dy: i32,
    width: i32,
    elapsed: i64,
    clearable: bool,
    cancelled: bool,
) -> i32 {
    if cancelled || elapsed < 0 || !(64..=4096).contains(&width) {
        return KEEP;
    }
    let (x, y) = (i64::from(dx).abs(), i64::from(dy).abs());
    if x <= 9 && y <= 9 && elapsed < 600 {
        return OPEN;
    }
    let threshold = (i64::from(width) * 35 / 100).clamp(48, 180);
    if clearable && dx < 0 && x > y * 2 && (x >= threshold || (x >= 42 && elapsed <= 200)) {
        DISMISS
    } else {
        KEEP
    }
}

// The 720x1600 guest also offers compact shortcuts from the centre.
// Lock the choice on DOWN, before the pointer can cross another zone.
pub const GUEST_SHORTCUTS: i32 = 0;
pub const GUEST_CONTROLS: i32 = 13;
pub const GUEST_NOTICES: i32 = 14;
pub fn guest_panel(start_x: i32) -> i32 {
    match start_x {
        0..=307 => GUEST_NOTICES,
        508..=719 => GUEST_CONTROLS,
        _ => GUEST_SHORTCUTS,
    }
}

// Reveal the full sheet by half a screen of pull. Preserve a one-to-one
// relationship during dismissal, with a gentle stop near the top.
pub fn guest_reveal(down: i32, up: i32, height: i32) -> f32 {
    if height <= 0 {
        return 0.;
    }
    if down >= 0 {
        let t = (down as f32 / (height as f32 * 0.52)).clamp(0., 1.);
        t * (2. - t)
    } else {
        (1. - up as f32 / height as f32).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_panels_have_distinct_origins_and_bounded_motion() {
        assert_eq!(guest_panel(85), GUEST_NOTICES);
        assert_eq!(guest_panel(360), GUEST_SHORTCUTS);
        assert_eq!(guest_panel(608), GUEST_CONTROLS);
        for height in [986, 1514, 1600] {
            let mut prior = 0.;
            for y in 0..=1600 {
                let reveal = guest_reveal(y, 0, height);
                assert!((prior..=1.).contains(&reveal));
                prior = reveal;
            }
            assert_eq!(prior, 1.);
            assert_eq!(guest_reveal(-1, 0, height), 1.);
            assert_eq!(guest_reveal(-1, height, height), 0.);
        }
        assert_eq!(guest_reveal(i32::MAX, 0, 0), 0.);
    }
    #[test]
    fn top_respects_insets_bounds_and_editor() {
        for x in 0..360 {
            for y in [0, 1, 39, 51] {
                assert_eq!(
                    panel(x, y, 360, false),
                    if x >= 224 {
                        CONTROL_CENTER
                    } else {
                        NOTIFICATIONS
                    }
                );
                assert_eq!(panel(x, y, 360, true), NONE);
            }
        }
        for (x, y, w) in [
            (15, -1, 360),
            (18, 52, 360),
            (360, 21, 360),
            (-1, 10, 720),
            (0, 36, 0),
        ] {
            assert_eq!(panel(x, y, w, false), NONE);
        }
    }
    #[test]
    fn moving_sheet_uses_one_screen_coordinate_space() {
        assert!(slide(0, 14, 800, false) < 0.);
        assert!(slide(60, 60, 800, false) < 0.);
        let mut last = 1.;
        for up in 16..=800 {
            let visible = slide(1, up, 800, up > 16);
            assert!((0. ..=last).contains(&visible));
            last = visible;
        }
        assert_eq!(last, 0.);
        assert_eq!(slide(20, -18, 800, true), 1.);
        assert!(!closes(67, 400, false));
        assert!(closes(68, 400, false));
        assert!(closes(39, 155, false));
        assert!(!closes(37, 110, false));
        assert!(!closes(295, 357, true));
        assert!(closes(288, 357, false));
        assert!(slide(i32::MIN, 16, 800, false) < 0.);
    }
    #[test]
    fn only_an_intentional_clear_can_remove_a_notice() {
        for (dx, dy, time, expected) in [
            (0, 0, 100, OPEN),
            (-7, 4, 124, OPEN),
            (2, 2, 920, KEEP),
            (-116, 10, 333, DISMISS),
            (-55, 9, 120, DISMISS),
            (-64, 0, 344, KEEP),
            (-140, 82, 120, KEEP),
            (133, -11, 211, KEEP),
            (10, 3, 112, KEEP),
            (-43, 0, -100, KEEP),
        ] {
            assert_eq!(release(dx, dy, 320, time, true, false), expected);
            assert_eq!(release(dx, dy, 320, time, true, true), KEEP);
            assert_eq!(
                release(dx, dy, 320, time, false, false),
                if expected == DISMISS { KEEP } else { expected }
            );
        }
        assert_eq!(
            release(i32::MIN, i32::MIN, i32::MAX, i64::MAX, true, false),
            KEEP
        );
    }
}
