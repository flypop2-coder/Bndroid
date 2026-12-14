//! Home paging and drag policy. Inputs are density-independent pixels and
//! monotonic milliseconds. The view owns Android components and capture.
//! No app, time source, or view survives a decision.
#![forbid(unsafe_code)]

pub const COLUMNS: i32 = 4;
const FIRST: i32 = COLUMNS;
const MORE: i32 = 4 * COLUMNS;

pub fn page(index: i32) -> i32 {
    if index < FIRST {
        0
    } else {
        1 + (index - FIRST) / MORE
    }
}

pub fn start(position: i32, count: i32) -> i32 {
    if position <= 0 {
        return 0;
    }
    FIRST
        .saturating_add((position - 1).saturating_mul(MORE))
        .min(count.max(0))
}

/// Return the final rank, after removal. Blank space following the last
/// tile is a valid destination. A drop above the row or in the dock is not.
pub fn destination(count: i32, position: i32, width: i32, row_height: i32, x: i32, y: i32) -> i32 {
    if width < COLUMNS
        || row_height <= 0
        || count <= 0
        || position < 0
        || position > page(count - 1)
        || !(0..width).contains(&x)
        || y < 0
    {
        return -1;
    }
    let row = y / row_height;
    let column = (i64::from(x) * i64::from(COLUMNS) / i64::from(width)) as i32;
    let slot = row.saturating_mul(COLUMNS).saturating_add(column);
    if slot >= if position == 0 { FIRST } else { MORE } {
        return -1;
    }
    start(position, count).saturating_add(slot).min(count - 1)
}

/// The rank to render while previewing a move. No mutation is necessary
/// before a drop, even if the old and new tile live on different pages.
pub fn source(index: i32, from: i32, to: i32) -> i32 {
    if index < 0 || from < 0 || to < 0 {
        return index;
    }
    if index == to {
        from
    } else if from <= index && index < to {
        index + 1
    } else if to < index && index <= from {
        index - 1
    } else {
        index
    }
}

pub fn edge(x: i32, width: i32, page: i32, last: i32) -> i32 {
    if width < 100 || !(0..width).contains(&x) || !(0..=last).contains(&page) {
        return 0;
    }
    if x < 24 && page > 0 {
        -1
    } else if x >= width - 24 && page < last {
        1
    } else {
        0
    }
}

pub const IDLE: i32 = 0;
pub const HORIZONTAL: i32 = 1;
pub const VERTICAL: i32 = 2;
pub const CONTROL: i32 = 3;
pub const PREVIOUS: i32 = -1;
pub const NEXT: i32 = 1;
pub const SEARCH: i32 = 2;
pub const LIBRARY: i32 = 3;
pub const CONTROLS: i32 = 4;

/// Lock to one axis after slop. The caller passes a precomputed hot
/// corner so that system insets stay on the platform side.
pub fn axis(dx: i32, dy: i32, corner: bool) -> i32 {
    let (x, y) = (i64::from(dx).abs(), i64::from(dy).abs());
    if corner && dy > 10 && y * 4 > x * 5 {
        CONTROL
    } else if x > 14 && x * 20 > y * 29 {
        HORIZONTAL
    } else if y > 22 && y * 20 > x * 33 {
        VERTICAL
    } else {
        IDLE
    }
}
/// The last horizontal page opens the library. Short flicks are allowed
/// only if the initial axis still matches the direction on release.
pub fn release(track: i32, dx: i32, dy: i32, width: i32, millis: i64, last: bool) -> i32 {
    if width <= 0 || millis < 0 {
        return IDLE;
    }
    let (x, y) = (i64::from(dx).abs(), i64::from(dy).abs());
    match track {
        CONTROL if dy > 64 && y > x => CONTROLS,
        HORIZONTAL
            if x * 100 > y * 122
                && (if millis < 325 {
                    x > 35
                } else {
                    x * 100 > i64::from(width) * 26
                }) =>
        {
            if dx > 0 {
                PREVIOUS
            } else if last {
                LIBRARY
            } else {
                NEXT
            }
        }
        VERTICAL if y > 60 && y * 2 > x * 3 => {
            if dy > 0 {
                SEARCH
            } else {
                LIBRARY
            }
        }
        _ => IDLE,
    }
}

/// Rubber-band resistance at an outer edge. Saturates smoothly and
/// remains independent of the number of pages.
pub fn offset(delta: f32, width: f32, outer: bool) -> f32 {
    if !delta.is_finite() || !width.is_finite() || width <= 0.0 {
        return 0.0;
    }
    let d = delta.clamp(-width, width);
    if outer {
        d * 0.37 / (1.0 + 3.4 * (d / width).abs())
    } else {
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_cover_each_icon_once_even_with_interrupted_refresh() {
        for n in 0..=128 {
            let last = page(n - 1);
            assert_eq!(start(last + 1, n), n);
            for i in 0..n {
                let p = page(i);
                let base = start(p, n);
                assert!(base <= i && i < start(p + 1, n));
                let slot = i - base;
                assert_eq!(
                    destination(n, p, 360, 96, slot % 4 * 90 + 45, slot / 4 * 96 + 48),
                    i
                );
            }
        }
        assert_eq!(page(3), 0);
        assert_eq!(page(4), 1);
        assert_eq!(page(19), 1);
        assert_eq!(page(20), 2);
        assert_eq!(start(i32::MAX, 1), 1);
        assert_eq!(start(-1, -1), 0);
    }
    #[test]
    fn preview_is_a_reversible_permutation() {
        for from in 0..=30 {
            for to in 0..=30 {
                for i in 0..=30 {
                    let original = source(i, from, to);
                    assert_eq!(source(original, to, from), i);
                    assert_eq!(original == from, i == to);
                }
            }
        }
        assert_eq!(source(7, 8, -1), 7);
        assert_eq!(source(7, -1, 3), 7);
    }
    #[test]
    fn no_drop_in_the_dock_or_outside_the_current_page() {
        for (p, x, y) in [
            (0, -1, 0),
            (0, 360, 0),
            (0, 0, -1),
            (0, 0, 96),
            (1, 0, 384),
            (-1, 0, 0),
            (2, 0, 0),
        ] {
            assert_eq!(destination(8, p, 360, 96, x, y), -1)
        }
        assert_eq!(destination(0, 0, 360, 95, 100, 20), -1);
        assert_eq!(destination(5, 1, 360, 96, 359, 383), 4);
        assert_eq!(destination(2, 0, 360, 96, 359, 95), 1);
        assert_eq!(edge(359, 360, 0, 1), 1);
        assert_eq!(edge(0, 360, 0, 1), 0);
        assert_eq!(edge(0, 360, 1, 1), -1);
        assert_eq!(edge(359, 360, 1, 1), 0);
        assert_eq!(edge(80, 360, 1, 1), 0);
    }
    #[test]
    fn corner_horizontal_and_vertical_pulls_are_exclusive() {
        for (dx, dy, corner, axis_id, answer) in [
            (0, 100, true, CONTROL, CONTROLS),
            (0, 100, false, VERTICAL, SEARCH),
            (0, -100, true, VERTICAL, LIBRARY),
            (93, 4, false, HORIZONTAL, IDLE),
            (94, 4, false, HORIZONTAL, PREVIOUS),
            (-110, 1, true, HORIZONTAL, LIBRARY),
            (24, 22, false, IDLE, IDLE),
            (14, 9, false, IDLE, IDLE),
            (20, 39, false, VERTICAL, IDLE),
        ] {
            assert_eq!(axis(dx, dy, corner), axis_id);
            assert_eq!(release(axis_id, dx, dy, 360, 440, true), answer)
        }
        assert_eq!(release(HORIZONTAL, -65, 0, 360, 324, false), NEXT);
        assert_eq!(release(HORIZONTAL, -65, 0, 360, 325, false), IDLE);
        assert_eq!(release(HORIZONTAL, -110, 109, 360, 170, false), IDLE);
        assert_eq!(release(VERTICAL, 180, -62, 360, 140, false), IDLE);
        assert_eq!(release(VERTICAL, i32::MIN, i32::MAX, 360, 1, false), IDLE);
    }
    #[test]
    fn pull_at_an_edge_slows_continuously() {
        let mut prev = 0.0;
        for i in 1..=360 {
            let now = offset(i as f32, 360., true);
            assert!(now > prev && now <= 31.);
            assert_eq!(offset(-(i as f32), 360., true), -now);
            assert_eq!(offset(i as f32, 360., false), i as f32);
            prev = now
        }
        assert_eq!(offset(720., 360., false), 360.);
        assert_eq!(offset(f32::NAN, 360., true), 0.);
    }
}
