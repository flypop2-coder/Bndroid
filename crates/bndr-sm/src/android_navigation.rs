//! Navigation within one admitted Activity task. The parser first proves
//! the position of the flag word using a real Framework Parcel. This
//! module owns the accepted values and their semantics, without Binder.
#![forbid(unsafe_code)]

pub const SINGLE_TOP: i32 = 0x2000_0000;
pub const NEW_TASK: i32 = 0x1000_0000;
pub const CLEAR_TOP: i32 = 0x0400_0000;
pub const CLEAR_TASK: i32 = 0x0000_8000;
pub const REORDER_TO_FRONT: i32 = 0x0002_0000;
pub const NO_ANIMATION: i32 = 0x0001_0000;
pub const MASK: i32 = SINGLE_TOP | CLEAR_TOP | REORDER_TO_FRONT | NO_ANIMATION;

/// A singleTask destination must be the installed entry or share its
/// ordinary affinity. The live task and result checks happen at dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standard,
    SingleTop,
    SingleTask,
}

impl Mode {
    pub const fn read(mode: i32, task_eligible: bool) -> Option<Self> {
        match mode {
            0 => Some(Self::Standard),
            1 => Some(Self::SingleTop),
            2 if task_eligible => Some(Self::SingleTask),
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

/// A same-app entry may use an explicit action with no URI, MIME type
/// or identifier. It is never resolved as an implicit or system action.
pub fn explicit_action(input: &[u8]) -> bool {
    let mut cursor = crate::android_parcel::Cursor(input);
    let Some(n) = cursor
        .word()
        .filter(|&v| v == 1)
        .and_then(|_| cursor.word())
        .filter(|v| (1..=255).contains(v))
    else {
        return false;
    };
    let n = n as usize;
    let Some(action) = cursor.take(n) else {
        return false;
    };
    !action.starts_with(b"android.")
        && !action.starts_with(b"com.android.")
        && action
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.$".contains(b))
        && cursor
            .take(4 - n % 4)
            .is_some_and(|s| s.iter().all(|&v| v == 0))
        && cursor.word() == Some(0)
        && cursor.word() == Some(-1)
        && cursor.word() == Some(-1)
        && cursor.0.is_empty()
}

/// A standard start may create duplicates. SingleTop reuses the caller
/// only when it is already the visible target. Clear and Reorder search
/// the same task from the top and fall back to a push on a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Push,
    SingleTop,
    SingleTask,
    /// Replace the whole admitted task, even when the destination
    /// is the visible component or has multiple stopped instances.
    Reset,
    Clear {
        reuse: bool,
    },
    Reorder,
}
impl Launch {
    pub fn explicit(flags: i32, mode: Mode) -> Option<Self> {
        if flags & CLEAR_TASK != 0 {
            // The selector operates on one existing task. Do not turn an
            // unsupported combination into an ordinary clear-top or push.
            let allowed = CLEAR_TASK | NEW_TASK | SINGLE_TOP | CLEAR_TOP | NO_ANIMATION;
            return (flags & NEW_TASK != 0 && flags & !allowed == 0).then_some(Self::Reset);
        }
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
            Self::SingleTask | Self::Reset => !starting && root && !nested && request == -1,
            _ => !self.searches() || request == -1,
        }
    }
    /// A new singleTask destination must share the default affinity,
    /// carry no nested Intent and leave all result relationships intact.
    pub const fn forwards(self, ordinary: bool, same: bool, nested: bool, request: i32) -> bool {
        matches!(self, Self::SingleTask) && ordinary && !same && !nested && request == -1
    }
    pub const fn reuse(self) -> bool {
        matches!(
            self,
            Self::SingleTop | Self::SingleTask | Self::Reorder | Self::Clear { reuse: true }
        )
    }
    pub const fn searches(self) -> bool {
        matches!(
            self,
            Self::Reset | Self::SingleTask | Self::Reorder | Self::Clear { .. }
        )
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
            Self::Reset => 0,
            Self::SingleTask | Self::Clear { reuse: true } => target,
            _ => target.saturating_sub(1),
        }
    }
}

/// An explicit reset may stay in this one task only for the default
/// package affinity. A null affinity or document task requires the Android
/// multi-task resolver, which the guest does not implement.
pub fn ordinary_task(package: &str, affinity: Option<&str>, document_mode: i32) -> bool {
    !package.is_empty() && affinity == Some(package) && document_mode == 0
}

/// Locate the only differing 32-bit field in two serialized variants.
/// The first 20 bytes encode the typed marker, action, data, type and
/// identifier. They are immutable and may be substituted by another
/// validated prefix only after this check.
pub fn flag_slot(plain: &[u8], marked: &[u8]) -> Option<usize> {
    changed_word(plain, marked, 0, MASK).filter(|&at| at >= 20)
}

/// Identify one aligned, measured substitution in two Framework Parcels.
/// Never guess a position from an integer that also appears elsewhere.
pub fn changed_word(plain: &[u8], marked: &[u8], from: i32, to: i32) -> Option<usize> {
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
        if slot.is_some() || a != from.to_le_bytes() || b != to.to_le_bytes() {
            return None;
        }
        slot = Some(i * 4);
    }
    slot
}
/// Locate one complete aligned field in an object-free, measured template.
pub fn unique_slot(body: &[u8], field: &[u8]) -> Option<usize> {
    if field.len() < 4 || !field.len().is_multiple_of(4) || !body.len().is_multiple_of(4) {
        return None;
    }
    let mut matches = body
        .windows(field.len())
        .step_by(4)
        .enumerate()
        .filter_map(|(word, bytes)| (bytes == field).then_some(4 * word));
    let at = matches.next()?;
    matches.next().is_none().then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn component_slots_use_unique_aligned_fields_and_exact_flag_changes() {
        assert_eq!(unique_slot(b"AAAAclass-idBBBB", b"class-id"), Some(4));
        assert_eq!(unique_slot(b"AAAAclass-idclass-id", b"class-id"), None);
        assert_eq!(unique_slot(b"Aclass-idBBB", b"class-id"), None);
        assert_eq!(unique_slot(b"AAAA", b""), None);
        let a = [1, 0, 0, 0, 9, 0, 0, 0, 9, 0, 0, 0];
        let b = [1, 0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(changed_word(&a, &b, 9, 1), Some(8));
        assert_eq!(changed_word(&a, &a, 9, 1), None);
        assert_eq!(changed_word(&a, &b[..8], 9, 1), None);
        assert_eq!(changed_word(&a, &b, 1, 9), None);
    }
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
    fn only_an_eligible_target_may_use_single_task() {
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
    fn reset_clears_every_instance_only_for_paired_task_flags() {
        let required = NEW_TASK | CLEAR_TASK;
        for mode in [Mode::Standard, Mode::SingleTop, Mode::SingleTask] {
            assert_eq!(Launch::explicit(CLEAR_TASK, mode), None);
            for bit in 0..32 {
                let extra = 1i32 << bit;
                let allowed = extra & (required | NO_ANIMATION | SINGLE_TOP | CLEAR_TOP) != 0;
                assert_eq!(
                    Launch::explicit(required | extra, mode),
                    allowed.then_some(Launch::Reset)
                );
            }
            let op = Launch::explicit(required | SINGLE_TOP | CLEAR_TOP, mode).unwrap();
            assert!(op.searches() && !op.reuse());
            assert_eq!(op.delivered_flags(required), required);
            assert!(op.admitted(false, true, false, -1));
            assert!(!op.admitted(true, true, false, -1));
            assert!(!op.admitted(false, false, false, -1));
            assert!(!op.admitted(false, true, true, -1));
            assert!(!op.admitted(false, true, false, 11));
            for depth in 0..=4 {
                assert!(op.preserves_results(depth, [-1; 4].into_iter()));
                for result in 0..4 {
                    let mut links = [-1; 4];
                    links[result] = 0;
                    assert!(!op.preserves_results(depth, links.into_iter()));
                }
            }
        }
    }

    #[test]
    fn non_default_affinities_and_document_tasks_do_not_alias_the_root() {
        for affinity in [None, Some(""), Some("org.demo.secondary"), Some("org.demo")] {
            for mode in -1..4 {
                assert_eq!(
                    ordinary_task("org.demo", affinity, mode),
                    mode == 0 && affinity == Some("org.demo")
                );
            }
        }
        assert!(!ordinary_task("", Some(""), 0));
    }

    #[test]
    fn a_splash_can_only_forward_a_plain_start_to_an_ordinary_distinct_task_activity() {
        for bits in 0..16 {
            let (ordinary, same, nested) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let request = if bits & 8 != 0 { 0 } else { -1 };
            for op in [
                Launch::SingleTask,
                Launch::Push,
                Launch::Reorder,
                Launch::Reset,
            ] {
                assert_eq!(
                    op.forwards(ordinary, same, nested, request),
                    bits == 1 && op == Launch::SingleTask
                );
            }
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
