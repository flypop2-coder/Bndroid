//! Device-independent scanout ownership and peer placement.
#[derive(Default)]
pub(super) struct Focus {
    #[cfg(target_os = "android")]
    pub(super) paired: bool,
    pub(super) foreground: bool,
    pub(super) initial_park: bool,
    pub(super) peer_ready: bool,
    pub(super) stopping: bool,
    #[cfg(target_os = "android")]
    pub(super) preferences: i32,
}
impl Focus {
    pub(super) fn change(&mut self, state: i32, started: bool) -> Option<i32> {
        self.stopping |= state & 4 != 0;
        let active = state & 2 != 0;
        let ready = state & 8 != 0;
        let action = if active && !self.foreground {
            Some(-3)
        } else if !active && self.initial_park && started {
            Some(-4)
        } else if ready != self.peer_ready {
            self.peer_ready = ready;
            Some(if ready { -5 } else { -6 })
        } else {
            None
        };
        self.foreground = active;
        if active || action == Some(-4) {
            self.initial_park = false
        }
        action
    }
}
pub(super) fn placement_valid(n: i32) -> bool {
    n == 0 || bndr_abi::android::display::overview::placement(n as u64).is_some()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_must_fit_scanout() {
        for n in [0, 1, 503, 156 * 1024 + 503] {
            assert!(placement_valid(n))
        }
        for n in [-1, 504, 1024, 157 * 1024 + 1] {
            assert!(!placement_valid(n))
        }
    }
    #[test]
    fn focus_changes_are_delivered_once_and_in_order() {
        let mut f = Focus {
            initial_park: true,
            ..Focus::default()
        };
        assert_eq!(f.change(0, false), None);
        assert_eq!(f.change(8, true), Some(-4));
        assert_eq!(f.change(8, true), Some(-5));
        assert_eq!(f.change(8, true), None);
        assert_eq!(f.change(2, true), Some(-3));
        assert_eq!(f.change(2, true), Some(-6));
        assert_eq!(f.change(2, true), None);
        f.change(6, true);
        assert!(f.stopping)
    }
}
