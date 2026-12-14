//! Navigation within one admitted Activity task. The parser first proves
//! the position of the flag word using a real Framework Parcel. This
//! module owns the accepted values and their semantics, without Binder.
#![forbid(unsafe_code)]

pub const SINGLE_TOP: i32 = 0x2000_0000;
pub const CLEAR_TOP: i32 = 0x0400_0000;
pub const REORDER_TO_FRONT: i32 = 0x0002_0000;
pub const NO_ANIMATION: i32 = 0x0001_0000;
pub const MASK: i32 = SINGLE_TOP | CLEAR_TOP | REORDER_TO_FRONT | NO_ANIMATION;

/// A standard start may create duplicates. SingleTop reuses the caller
/// only when it is already the visible target. Clear and Reorder search
/// the same task from the top and fall back to a push on a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Push,
    SingleTop,
    Clear { reuse: bool },
    Reorder,
}
impl Launch {
    pub fn explicit(flags: i32, single_top: bool) -> Option<Self> {
        if flags & !MASK != 0 {
            return None;
        }
        let reuse = single_top || flags & SINGLE_TOP != 0;
        Some(if flags & CLEAR_TOP != 0 {
            Self::Clear { reuse }
        } else if flags & REORDER_TO_FRONT != 0 {
            Self::Reorder
        } else if reuse {
            Self::SingleTop
        } else {
            Self::Push
        })
    }
    pub const fn reuse(self) -> bool {
        matches!(
            self,
            Self::SingleTop | Self::Reorder | Self::Clear { reuse: true }
        )
    }
    pub const fn searches(self) -> bool {
        matches!(self, Self::Reorder | Self::Clear { .. })
    }
    /// First visit whose existing result relationship would be affected.
    /// A move changes both its old parent and the parent of its successor.
    pub fn preserves_results(self, target: usize, requests: impl Iterator<Item = i32>) -> bool {
        requests
            .skip(self.affected_from(target))
            .all(|code| code < 0)
    }
    const fn affected_from(self, target: usize) -> usize {
        match self {
            Self::Clear { reuse: true } => target,
            _ => target.saturating_sub(1),
        }
    }
}

/// Locate the only differing 32-bit field in two serialized variants.
/// The first 20 bytes encode the typed marker, action, data, type and
/// identifier. They are immutable and may be substituted by another
/// validated prefix only after this check.
pub fn flag_slot(plain: &[u8], marked: &[u8]) -> Option<usize> {
    if plain.len() != marked.len() || !plain.len().is_multiple_of(4) {
        return None;
    }
    let mut slot = None;
    for (i, (a, b)) in plain
        .chunks_exact(4)
        .zip(marked.chunks_exact(4))
        .enumerate()
    {
        if a == b {
            continue;
        }
        if i < 5 || slot.is_some() || a != [0; 4] || b != MASK.to_le_bytes() {
            return None;
        }
        slot = Some(i * 4);
    }
    slot
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clear_beats_reorder_and_single_top_keeps_the_selected_instance() {
        for decoration in [0, NO_ANIMATION] {
            for manifest in [true, false] {
                for flag in [0, SINGLE_TOP] {
                    let reuse = manifest || flag != 0;
                    let choose =
                        |extra| Launch::explicit(flag | decoration | extra, manifest).unwrap();
                    assert_eq!(
                        choose(0),
                        if reuse {
                            Launch::SingleTop
                        } else {
                            Launch::Push
                        }
                    );
                    assert_eq!(choose(REORDER_TO_FRONT), Launch::Reorder);
                    for clear in [CLEAR_TOP, CLEAR_TOP | REORDER_TO_FRONT] {
                        assert_eq!(choose(clear), Launch::Clear { reuse });
                        assert_eq!(choose(clear).affected_from(2), if reuse { 2 } else { 1 });
                        assert_eq!(choose(clear).affected_from(0), 0);
                    }
                }
            }
        }
        for shift in 0..32 {
            let bit = 1i32 << shift;
            assert_eq!(Launch::explicit(bit, false).is_some(), MASK & bit != 0);
        }
        assert_eq!(Launch::explicit(-1, true), None);
    }
    #[test]
    fn changing_parents_never_discards_a_request_or_changes_its_owner() {
        // Visits B, C, D are children at depths 1, 2, 3.
        for target in 0usize..=3 {
            for (op, start) in [
                (Launch::Reorder, target.saturating_sub(1usize)),
                (Launch::Clear { reuse: false }, target.saturating_sub(1)),
                (Launch::Clear { reuse: true }, target),
            ] {
                assert!(op.preserves_results(target, [-1; 3].into_iter()));
                for pending in 0..3 {
                    let mut requests = [-1; 3];
                    requests[pending] = 0;
                    assert_eq!(
                        op.preserves_results(target, requests.into_iter()),
                        pending < start
                    );
                }
            }
        }
    }
    #[test]
    fn only_one_measured_plain_zero_word_can_change() {
        let mut plain = [0u8; 48];
        let mut marked = plain;
        assert_eq!(flag_slot(&plain, &marked), None);
        marked[20..24].copy_from_slice(&MASK.to_le_bytes());
        assert_eq!(flag_slot(&plain, &marked), Some(20));
        for i in 0..48 {
            plain[i] = 1;
            assert_eq!(flag_slot(&plain, &marked), None);
            plain[i] = 0;
        }
        marked[24..28].copy_from_slice(&MASK.to_le_bytes());
        assert_eq!(flag_slot(&plain, &marked), None);
        assert_eq!(flag_slot(&plain[..44], &marked), None);
        marked = [0u8; 48];
        marked[16..20].copy_from_slice(&MASK.to_le_bytes());
        assert_eq!(flag_slot(&plain, &marked), None);
    }
}
