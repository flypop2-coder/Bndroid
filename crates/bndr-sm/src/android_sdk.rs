//! APK installation metadata for the fixed AndroidBox Framework.
//! A newer target is preserved throughout launch. The app must still
//! guard uses of APIs absent from the installed platform.
#![forbid(unsafe_code)]

pub const PLATFORM: u64 = 36;
pub const MAX_TARGET: u64 = 37;

pub const fn minimum(api: u64) -> bool {
    api > 0 && api <= PLATFORM
}
pub const fn target(api: u64) -> bool {
    api > 0 && api <= MAX_TARGET
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_target_does_not_change_the_runtime_requirement() {
        for n in 1..=36 {
            assert!(minimum(n) && target(n));
        }
        assert!(target(37) && !minimum(37));
        for n in [0, 38, 10_000, u64::MAX] {
            assert!(!minimum(n) && !target(n));
        }
    }
}
