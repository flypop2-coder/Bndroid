//! Typed Android boot inputs. Only the final file adapter knows about
//! Python, tar archives, or the location of the disposable guest.
pub mod flags;
pub mod permissions;
pub mod profiles;
pub mod properties;
mod work;
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::collections::BTreeSet;
pub(crate) use work::Work;

#[derive(Deserialize, Copy, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Identities,
    Services,
    Bridge,
    Client,
    Activitythread,
    Apk,
}

/// Narrow subset of the admitted package used for the boot record.
/// Do not accept stringified numbers, whitespace or arbitrary process args.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    package: String,
    launcher: String,
    sha256: String,
    target: u8,
    version: u64,
    #[serde(default)]
    activity: bool,
    screen: Option<String>,
}
impl Identity {
    pub fn fields(&self) -> Result<[String; 5]> {
        let target = &self.launcher;
        let class = target.len() <= 255
            && target.contains('.')
            && target.split('.').all(|s| {
                !s.is_empty()
                    && s.bytes().enumerate().all(|(i, v)| {
                        v.is_ascii_alphabetic()
                            || matches!(v, b'_' | b'$')
                            || i != 0 && v.is_ascii_digit()
                    })
            });
        ensure!(
            crate::packages::valid_package(&self.package)
                && self.package.len() <= 64
                && class
                && self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
                && bndr_sm::android_sdk::target(self.target.into())
                && self.version <= i64::MAX as u64,
            "invalid APK boot identity"
        );
        ensure!(
            self.screen
                .as_ref()
                .is_none_or(|s| self.activity && matches!(s.as_str(), "capture" | "window")),
            "invalid Activity display mode"
        );
        Ok([
            self.package.clone(),
            self.launcher.clone(),
            self.sha256.clone(),
            self.target.to_string(),
            self.version.to_string(),
        ])
    }
    pub fn record(&self) -> Result<String> {
        let record = format!("BNDROID-APK-1\n{}\n", self.fields()?.join("\n"));
        ensure!(record.len() <= 512, "APK boot identity exceeds 512 bytes");
        Ok(record)
    }
}

pub fn public_libraries(available: &BTreeSet<String>, apk: bool) -> Result<String> {
    let mut names = vec!["libc.so", "libdl.so", "libm.so", "liblog.so", "libz.so"];
    if apk {
        for lib in [
            "libandroid.so",
            "libjnigraphics.so",
            "libstdc++.so",
            "libnativewindow.so",
            "libsync.so",
            "libbinder_ndk.so",
            "libEGL.so",
            "libGLESv1_CM.so",
            "libGLESv2.so",
            "libGLESv3.so",
            "libcamera2ndk.so",
            "libaaudio.so",
            "libOpenSLES.so",
            "libOpenMAXAL.so",
            "libmediandk.so",
            "libvulkan.so",
        ] {
            ensure!(
                available.contains(&format!("system/lib64/{lib}")),
                "missing public Android NDK library {lib}"
            );
            names.push(lib)
        }
    }
    Ok(names.join("\n") + "\n")
}
#[cfg(test)]
pub(super) fn fixture() -> Identity {
    Identity {
        package: "org.example.demo".into(),
        launcher: "org.example.demo.Main$Entry".into(),
        sha256: "a".repeat(64),
        target: 36,
        version: 4,
        activity: true,
        screen: Some("capture".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_contains_only_canonical_fields() {
        let target = fixture();
        let data = target.record().unwrap();
        assert_eq!(
            data,
            format!(
                "BNDROID-APK-1\norg.example.demo\norg.example.demo.Main$Entry\n{}\n36\n4\n",
                "a".repeat(64)
            )
        );
        for invalid in [
            "",
            "Main",
            "org.bad/Other",
            "org.2nd",
            "a.\nb",
            "org.日",
            "org..Entry",
        ] {
            let mut bad = target.clone();
            bad.launcher = invalid.into();
            assert!(bad.record().is_err())
        }
        let mut newer = target.clone();
        newer.target = 37;
        assert_eq!(newer.record().unwrap(), data.replace("\n36\n", "\n37\n"));
        newer.target = 38;
        assert!(newer.record().is_err());
        let mut bad = target;
        bad.version = u64::MAX;
        assert!(bad.record().is_err());
    }
    #[test]
    fn only_verified_library_names_cross_the_public_boundary() {
        let paths = BTreeSet::from([
            "data/app/lib/libandroid.so".into(),
            "system/lib64/libandroid_runtime.so".into(),
        ]);
        assert!(public_libraries(&paths, true).is_err());
        assert_eq!(
            public_libraries(&paths, false).unwrap(),
            "libc.so\nlibdl.so\nlibm.so\nliblog.so\nlibz.so\n"
        )
    }
}
