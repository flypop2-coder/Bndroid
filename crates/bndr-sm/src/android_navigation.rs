//! Navigation within one admitted Activity task. The parser first proves
//! the position of the flag word using a real Framework Parcel. This
//! module owns the accepted values and their semantics, without Binder.
#![forbid(unsafe_code)]

pub const SINGLE_TOP: i32 = 0x2000_0000;
pub const NEW_TASK: i32 = 0x1000_0000;
pub const CLEAR_TOP: i32 = 0x0400_0000;
pub const REORDER_TO_FRONT: i32 = 0x0002_0000;
pub const NO_ANIMATION: i32 = 0x0001_0000;
pub const MASK: i32 = SINGLE_TOP | CLEAR_TOP | REORDER_TO_FRONT | NO_ANIMATION;

/// Only an installed entry component can be a singleTask destination.
/// It must still occupy the live root at dispatch time. A child request
/// cannot allocate a new task, move to another app, or replace the root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standard,
    SingleTop,
    SingleTask,
}

impl Mode {
    pub const fn read(mode: i32, launcher: bool) -> Option<Self> {
        match mode {
            0 => Some(Self::Standard),
            1 => Some(Self::SingleTop),
            2 if launcher => Some(Self::SingleTask),
            _ => None,
        }
    }

    pub const fn implicit(self) -> Launch {
        match self {
            Self::Standard => Launch::Push,
            Self::SingleTop => Launch::SingleTop,
            Self::SingleTask => Launch::SingleTask,
        }
    }
}

/// A standard start may create duplicates. SingleTop reuses the caller
/// only when it is already the visible target. Clear and Reorder search
/// the same task from the top and fall back to a push on a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Push,
    SingleTop,
    SingleTask,
    Clear { reuse: bool },
    Reorder,
}
impl Launch {
    pub fn explicit(flags: i32, mode: Mode) -> Option<Self> {
        if mode == Mode::SingleTask {
            // REORDER_TO_FRONT requests a different operation from the
            // singleTask contract. Only admit paths covered by the owner.
            return (flags & !(SINGLE_TOP | NEW_TASK | CLEAR_TOP | NO_ANIMATION) == 0)
                .then_some(Self::SingleTask);
        }
        if flags & !MASK != 0 {
            return None;
        }
        let reuse = mode == Mode::SingleTop || flags & SINGLE_TOP != 0;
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
    /// Android adds NEW_TASK for singleTask even when an Activity caller
    /// did not set it. Never apply it to the Parcel used to match a caller.
    pub const fn delivered_flags(self, flags: i32) -> i32 {
        match self {
            Self::SingleTask => flags | NEW_TASK,
            _ => flags,
        }
    }

    pub const fn admitted(self, starting: bool, root: bool, nested: bool, request: i32) -> bool {
        match self {
            Self::SingleTask => !starting && root && !nested && request == -1,
            _ => !self.searches() || request == -1,
        }
    }
    pub const fn reuse(self) -> bool {
        matches!(
            self,
            Self::SingleTop | Self::SingleTask | Self::Reorder | Self::Clear { reuse: true }
        )
    }
    pub const fn searches(self) -> bool {
        matches!(self, Self::SingleTask | Self::Reorder | Self::Clear { .. })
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
            Self::SingleTask | Self::Clear { reuse: true } => target,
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
            for manifest in [Mode::SingleTop, Mode::Standard] {
                for flag in [0, SINGLE_TOP] {
                    let reuse = manifest == Mode::SingleTop || flag != 0;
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
            assert_eq!(
                Launch::explicit(bit, Mode::Standard).is_some(),
                MASK & bit != 0
            );
        }
        assert_eq!(Launch::explicit(-1, Mode::SingleTop), None);
    }
    #[test]
    fn only_the_installed_entry_may_use_single_task() {
        for mode in -3..=6 {
            for entry in [false, true] {
                let parsed = Mode::read(mode, entry);
                assert_eq!(
                    parsed.is_some(),
                    matches!(mode, 0 | 1) || (mode == 2 && entry)
                );
                if let Some(m) = parsed {
                    assert_eq!(Launch::explicit(0, m), Some(m.implicit()));
                }
            }
        }
        for flags in [
            0,
            NEW_TASK,
            CLEAR_TOP,
            SINGLE_TOP,
            NEW_TASK | SINGLE_TOP | CLEAR_TOP | NO_ANIMATION,
        ] {
            let op = Launch::explicit(flags, Mode::SingleTask).unwrap();
            assert!(op.reuse() && op.searches());
            assert_eq!(op.delivered_flags(flags), flags | NEW_TASK);
        }
        for bit in 0..32 {
            let flags = 1i32 << bit;
            assert_eq!(
                Launch::explicit(flags, Mode::SingleTask).is_some(),
                flags & (NEW_TASK | SINGLE_TOP | CLEAR_TOP | NO_ANIMATION) != 0
            );
        }
        for m in [Mode::Standard, Mode::SingleTop] {
            assert_eq!(Launch::explicit(NEW_TASK, m), None);
        }
    }

    #[test]
    fn require_an_existing_live_root_without_dropping_a_result() {
        let op = Launch::SingleTask;
        for starting in [false, true] {
            for root in [false, true] {
                for nested in [false, true] {
                    for request in [-1, 0, 17] {
                        assert_eq!(
                            op.admitted(starting, root, nested, request),
                            !starting && root && !nested && request == -1
                        );
                    }
                }
            }
        }
        assert!(op.preserves_results(0, [-1, -1].into_iter()));
        assert!(!op.preserves_results(0, [0, -1].into_iter()));
        assert!(!op.preserves_results(0, [-1, 7].into_iter()));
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
