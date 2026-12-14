//! Offline launcher results. A candidate has a rank from the platform's
//! Unicode matcher. The desktop owns stable tie-breaking and row geometry.
//! Empty results can never activate the previously highlighted shortcut.

const COLUMNS: i32 = 4;
const FIRST_ROW: i32 = 273;
const ROW: i32 = 205;
pub const LIMIT: i32 = 12;
pub const NO_HIT: i32 = -1;
pub const DISMISS: i32 = -2;
pub const CLEAR: i32 = -3;
pub const TYPE: i32 = -4;
pub const EMPTY: i32 = -5;

/// Up to 12 unsigned match ranks packed into four-bit fields, with 0 for
/// "no match" and 1..=3 for exact, prefix and substring respectively.
/// Result nibbles are 1-based candidate numbers. An empty slot is zero.
pub fn order(scores: u64) -> u64 {
    let mut sorted = 0;
    let mut slot = 0;
    for rank in 1..=3 {
        for index in 0..LIMIT {
            if scores >> (index * 4) & 15 == rank {
                sorted |= ((index + 1) as u64) << (slot * 4);
                slot += 1
            }
        }
    }
    sorted
}

/// Resolve the drawn slot against this query. A missing row or a
/// dismissed peer is a no-op, including on hardware Return.
pub fn select(sorted: u64, slot: i32, count: i32) -> i32 {
    if !(0..LIMIT).contains(&slot) || !(1..=LIMIT).contains(&count) {
        return NO_HIT;
    }
    let index = ((sorted >> (slot * 4)) & 15) as i32 - 1;
    if (0..count).contains(&index) {
        index
    } else {
        NO_HIT
    }
}

pub fn hit(x: i32, y: i32, keyboard: bool, typed: bool) -> i32 {
    if !(0..720).contains(&x) || !(0..1600).contains(&y) {
        return NO_HIT;
    }
    let bottom = if keyboard { 919 } else { 1384 };
    if (bottom - 40..bottom + 65).contains(&y) && (32..688).contains(&x) {
        return if x >= 582 && typed { CLEAR } else { TYPE };
    }
    if (81..=198).contains(&y) && x >= 537 {
        return DISMISS;
    }
    if typed {
        if (211..851).contains(&y) && (30..690).contains(&x) {
            return (y - 211) / 128;
        }
    } else if (FIRST_ROW..FIRST_ROW + 3 * ROW).contains(&y) && (28..692).contains(&x) {
        return (y - FIRST_ROW) / ROW * COLUMNS + (x - 28) / 166;
    }
    if y >= bottom + 65 || (y >= 860 && y < bottom - 48) {
        return EMPTY;
    }
    NO_HIT
}
pub fn center(index: i32, typed: bool) -> Option<(i32, i32)> {
    if typed {
        (0..5).contains(&index).then(|| (360, 275 + 128 * index))
    } else {
        (0..LIMIT).contains(&index).then(|| {
            (
                111 + 166 * (index % COLUMNS),
                FIRST_ROW + 75 + ROW * (index / COLUMNS),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_then_prefix_then_alias_with_stable_order() {
        assert_eq!(order(0), 0);
        assert_eq!(order(0x01f2_3013), 0x0004_1572);
        assert_eq!(order(0x3333_3333_3333), 0xcba9_8765_4321);
        assert_eq!(order(u64::MAX), 0)
    }
    #[test]
    fn missing_or_expired_results_do_not_launch() {
        let sorted = order(0x210);
        assert_eq!(select(sorted, 0, 3), 1);
        assert_eq!(select(sorted, 1, 3), 2);
        for (slot, count) in [(1, 2), (0, 1), (2, 3), (0, 13), (-1, 3), (i32::MAX, 3)] {
            assert_eq!(select(sorted, slot, count), NO_HIT)
        }
        assert_eq!(select(0, 0, 12), NO_HIT);
        assert_eq!(select(u64::MAX, 0, 12), NO_HIT)
    }
    #[test]
    fn touch_and_draw_use_the_same_geometry() {
        for typed in [false, true] {
            for active in [true, false] {
                for i in -1..=LIMIT {
                    let Some((x, y)) = center(i, typed) else {
                        continue;
                    };
                    assert_eq!(hit(x, y, active, typed), i);
                }
            }
        }
        assert_eq!(hit(640, 931, true, true), CLEAR);
        assert_eq!(hit(100, 935, true, true), TYPE);
        assert_eq!(hit(620, 114, true, true), DISMISS);
        assert_eq!(hit(639, 1417, false, true), CLEAR);
        assert_eq!(hit(207, 1108, false, true), EMPTY);
        assert_eq!(hit(205, 1020, true, true), EMPTY);
        assert_eq!(hit(33, 210, false, true), NO_HIT)
    }
}
