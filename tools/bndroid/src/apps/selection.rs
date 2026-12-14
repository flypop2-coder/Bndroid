//! Translate the existing guest build environment once. All build functions
//! consume typed values. They never infer feature flags from unrelated paths.
use std::{env, ffi::OsString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixture {
    External,
    Notes(Notes),
    Counter(Counter),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counter {
    Java,
    Native,
    Split,
    CrashProbe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notes {
    capture: bool,
    persistent: bool,
    inbox: bool,
    picker: bool,
    picker_check: bool,
    notices: bool,
    sdk: bool,
}
impl Notes {
    pub const SDK: Self = Self {
        capture: false,
        persistent: false,
        inbox: false,
        picker: true,
        picker_check: false,
        notices: false,
        sdk: true,
    };
    pub fn source(self) -> String {
        let Self {
            capture,
            persistent,
            inbox,
            picker,
            picker_check,
            notices,
            sdk,
        } = self;
        format!(
            "package org.bndroid.notes; final class BuildConfig {{ static final boolean CAPTURE = {capture}, PERSISTENT = {persistent}, INBOX_CHECK = {inbox}, PICKER = {picker}, PICKER_CHECK = {picker_check}, NOTICES = {notices}, SDK_DEVICE = {sdk}; }}\n"
        )
    }
}
impl Fixture {
    pub fn selected() -> Self {
        Self::choose(|key| env::var_os(key).unwrap_or_default())
    }
    fn choose(get: impl Fn(&str) -> OsString) -> Self {
        let value = |name: &str| get(&format!("BNDROID_APK_{name}"));
        let on = |name: &str| value(name) == "1";
        let has = |name: &str| !value(name).is_empty();
        if on("NOTES") {
            let recording = value("SCREEN") == "--capture";
            let persistent = has("PROFILE");
            let check = get("BNDROID_INBOX_CHECK");
            let picker = has("PICKER");
            let capture = recording
                && !persistent
                && check.is_empty()
                && !["NOTIFICATIONS", "PICKER", "ENTRY", "GESTURES", "PAIR"]
                    .iter()
                    .any(|k| has(k));
            return Self::Notes(Notes {
                capture,
                persistent,
                picker,
                notices: on("NOTIFICATIONS"),
                inbox: recording && (value("PAIR") == "demo" || check == "1"),
                picker_check: recording && on("PICKER_DEMO"),
                sdk: false,
            });
        }
        if !get("BNDROID_APK").is_empty() {
            return Self::External;
        }
        Self::Counter(if !on("NATIVE") {
            Counter::Java
        } else if on("CRASH_PROBE") {
            Counter::CrashProbe
        } else {
            Counter::Native
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn choose(flags: &[(&str, &str)]) -> Fixture {
        Fixture::choose(|key| {
            flags
                .iter()
                .find(|(name, _)| format!("BNDROID_{name}") == key)
                .map(|(_, v)| OsString::from(v))
                .unwrap_or_default()
        })
    }
    #[test]
    fn sdk_and_guest_editor_configurations_are_separate() {
        let baseline = [("APK_NOTES", "1"), ("APK_SCREEN", "--capture")];
        let Fixture::Notes(demo) = choose(&baseline) else {
            panic!()
        };
        assert!(demo.capture && !demo.sdk && !demo.picker);
        let config = Notes::SDK.source();
        for declaration in ["SDK_DEVICE = true", "PICKER = true", "CAPTURE = false"] {
            assert!(config.contains(declaration));
        }
        for field in [
            "APK_PROFILE",
            "APK_GESTURES",
            "APK_PICKER",
            "APK_PAIR",
            "APK_NOTIFICATIONS",
            "APK_ENTRY",
            "INBOX_CHECK",
        ] {
            let Fixture::Notes(opts) = choose(&[baseline[0], baseline[1], (field, "1")]) else {
                panic!()
            };
            assert!(!opts.capture && !opts.sdk);
            assert_eq!(opts.picker, field == "APK_PICKER");
            assert_eq!(opts.inbox, field == "INBOX_CHECK");
            assert_eq!(opts.notices, field == "APK_NOTIFICATIONS");
            assert_eq!(opts.persistent, field == "APK_PROFILE");
        }
    }
    #[test]
    fn external_inputs_do_not_build_a_replacement_package() {
        assert_eq!(
            choose(&[("APK", "foreign.apk"), ("APK_NATIVE", "1")]),
            Fixture::External
        );
        assert_eq!(
            choose(&[("APK_CRASH_PROBE", "1")]),
            Fixture::Counter(Counter::Java)
        );
        assert_eq!(
            choose(&[("APK_NATIVE", "1")]),
            Fixture::Counter(Counter::Native)
        );
        assert_eq!(
            choose(&[("APK_NATIVE", "1"), ("APK_CRASH_PROBE", "1")]),
            Fixture::Counter(Counter::CrashProbe)
        );
    }
}
