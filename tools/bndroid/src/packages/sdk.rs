//! The only calls to external SDK tools in the package pipeline. Every
//! command receives a private snapshot and never a source supplied by name.
use super::{Profile, signers};
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

pub(super) trait Inspector {
    fn signers(&self, apk: &Path, minimum: Option<u32>) -> Result<Vec<String>>;
    fn listing(&self, apk: &Path) -> Result<String>;
    fn xml(&self, apk: &Path) -> Result<String>;
}
pub(super) struct Tools<'a> {
    pub directory: &'a Path,
    pub work: &'a Path,
}
impl Tools<'_> {
    fn read(
        &self,
        name: &str,
        args: &[&str],
        path: &Path,
        seconds: u64,
        error: &'static str,
    ) -> Result<String> {
        let mut cmd = Command::new(self.directory.join(name));
        cmd.args(args).arg(path);
        let result = crate::command::run(
            cmd,
            self.work,
            Stdio::null(),
            Duration::from_secs(seconds),
            || Ok(()),
        )?
        .context("Android SDK tool timed out")?;
        ensure!(result.status.success(), error);
        Ok(String::from_utf8_lossy(&result.stdout).into_owned())
    }
}
impl Inspector for Tools<'_> {
    fn signers(&self, apk: &Path, minimum: Option<u32>) -> Result<Vec<String>> {
        let mut args = vec!["verify", "--verbose", "--print-certs"];
        let version;
        if let Some(value) = minimum {
            version = value.to_string();
            args.extend(["--min-sdk-version", &version])
        }
        signers::current(&self.read(
            "apksigner",
            &args,
            apk,
            180,
            "APK signature verification failed",
        )?)
    }
    fn listing(&self, apk: &Path) -> Result<String> {
        self.read(
            "aapt2",
            &["dump", "badging"],
            apk,
            60,
            "Invalid Android badging",
        )
    }
    fn xml(&self, apk: &Path) -> Result<String> {
        self.read(
            "aapt2",
            &["dump", "xmltree", "--file", "AndroidManifest.xml"],
            apk,
            60,
            "Invalid split manifest",
        )
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Identity {
    pub package: String,
    pub version: u64,
    pub minimum: u32,
    pub target: Option<u32>,
    pub launch: String,
}
const INVALID: &str = "Expected one package, numeric SDK and exported launcher in the APK";
const UNSUPPORTED: &str =
    "APK requires an unsupported package name, component, SDK, version or split";
fn quoted<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix)?
        .split_once('\'')
        .map(|(text, _)| text)
}
fn sdk_number(value: &str) -> Result<u32> {
    ensure!(
        !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
        INVALID
    );
    value.parse().context(INVALID)
}
impl Identity {
    pub fn parse(listing: &str, profile: Profile) -> Result<Self> {
        let mut identity = None;
        let mut minimum = None;
        let mut target = None;
        let mut launchers = Vec::new();
        for line in listing.lines() {
            if line.starts_with("package: ") {
                ensure!(
                    !line.contains(" split='"),
                    "Split APK requires the full application"
                );
                ensure!(identity.is_none(), INVALID);
                let (name, version) = line
                    .strip_prefix("package: name='")
                    .and_then(|v| v.split_once("' versionCode='"))
                    .context(INVALID)?;
                let version = version.split_once('\'').context(INVALID)?.0;
                ensure!(
                    super::valid_package(name)
                        && (1..=20).contains(&version.len())
                        && version.bytes().all(|b| b.is_ascii_digit()),
                    UNSUPPORTED
                );
                identity = Some((name, version.parse::<u64>().context(UNSUPPORTED)?));
            } else if let Some(s) =
                quoted(line, "sdkVersion:'").or_else(|| quoted(line, "minSdkVersion:'"))
            {
                ensure!(minimum.is_none(), INVALID);
                minimum = Some(sdk_number(s)?);
            } else if let Some(s) = quoted(line, "targetSdkVersion:'") {
                ensure!(target.is_none(), INVALID);
                target = Some(sdk_number(s)?);
            } else if let Some(s) = quoted(line, "launchable-activity: name='") {
                launchers.push(s)
            }
        }
        let (package, version) = identity.context(INVALID)?;
        if profile.is_guest() {
            ensure!(minimum.is_some() && target.is_some(), INVALID);
            ensure!(
                package.len() <= 64
                    && version < 1 << 63
                    && target.is_some_and(|n| bndr_sm::android_sdk::target(n.into())),
                UNSUPPORTED
            );
        }
        let minimum = minimum.unwrap_or(1);
        ensure!(bndr_sm::android_sdk::minimum(minimum.into()), UNSUPPORTED);
        let launch = if let [name] = launchers.as_slice() {
            if name.starts_with('.') {
                format!("{package}{name}")
            } else {
                (*name).to_owned()
            }
        } else {
            String::new()
        };
        Ok(Self {
            package: package.to_owned(),
            version,
            minimum,
            target,
            launch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_numeric_identity_and_unique_entry() {
        let valid = "package: name='org.trial.notes' versionCode='12' versionName='1.0'\n";
        let activity = "launchable-activity: name='.Activity$Page' label='Try'\n";
        let package = Identity::parse(&format!("{valid}{activity}"), Profile::Sdk).unwrap();
        assert_eq!(package.package, "org.trial.notes");
        assert_eq!(package.version, 12);
        assert_eq!(package.launch, "org.trial.notes.Activity$Page");
        assert_eq!(Identity::parse(valid, Profile::Sdk).unwrap().launch, "");
        assert_eq!(
            Identity::parse(&format!("{valid}{activity}{activity}"), Profile::Sdk)
                .unwrap()
                .launch,
            ""
        );
        for invalid in [
            valid.repeat(2),
            valid.replace("org.trial", "x' + '"),
            format!("{} split='config.en'", valid.trim()),
            valid.replace("org.trial", "../test"),
            valid.replace("org.", "app;"),
            "badging".to_owned(),
        ] {
            assert!(Identity::parse(&invalid, Profile::Sdk).is_err())
        }
    }
    #[test]
    fn each_profile_enforces_its_own_sdk_contract() {
        let package = "package: name='org.trial.notes' versionCode='12'\nsdkVersion:'26'\ntargetSdkVersion:'36'";
        for profile in [Profile::Sdk, Profile::Guest] {
            Identity::parse(package, profile).unwrap();
            assert!(Identity::parse(&package.replace("26", "37"), profile).is_err());
        }
        let higher_target = package.replace("36", "37");
        Identity::parse(&higher_target, Profile::Sdk).unwrap();
        assert_eq!(
            Identity::parse(&higher_target, Profile::Guest)
                .unwrap()
                .target,
            Some(37)
        );
        for invalid in ["0", "38", "2147483648", "preview"] {
            assert!(Identity::parse(&package.replace("36", invalid), Profile::Guest).is_err());
        }
    }
}
