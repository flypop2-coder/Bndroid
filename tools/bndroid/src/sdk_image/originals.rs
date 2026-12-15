//! Fixed, signed applications from the pinned SDK. Keep partition lookup,
//! EROFS file selection and digest binding together. No arbitrary path
//! supplied by an APK or a command-line argument can select a member.
use super::{Image, MIB};
use crate::{command, digest};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use std::{
    env,
    fs::File,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Application {
    Paint,
    Clock,
    Contacts,
}

pub struct Source {
    pub component: &'static str,
    pub expected: &'static str,
    pub(crate) partition: &'static str,
    pub(crate) member: &'static str,
    pub(crate) limit: u64,
}

pub fn dump() -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("dump.erofs"))
        .find(|file| file.is_file())
        .unwrap_or_else(|| "/opt/homebrew/opt/erofs-utils/bin/dump.erofs".into())
}

pub fn image() -> Result<Image> {
    let directory =
        if let Some(path) = env::var_os("BNDROID_ANDROID_IMAGE").filter(|s| !s.is_empty()) {
            PathBuf::from(path)
        } else {
            crate::runtime::sdk_root()?
                .join("system-images/android-36.1/google_apis_playstore/arm64-v8a")
        };
    let disk =
        File::open(directory.join("system.img")).context("missing local Android 16 SDK image")?;
    Image::parse(disk)
}

impl Application {
    pub const fn source(self) -> Source {
        match self {
            Self::Paint => Source {
                component: "com.android.egg.paint.PaintActivity",
                expected: "c1a8d15e2ccd10543333534294622aa074fbfe9f3c00df904a176fc2f2721155",
                partition: "system",
                member: "/system/app/EasterEgg/EasterEgg.apk",
                limit: 24 * MIB,
            },
            Self::Clock => Source {
                component: "com.android.deskclock.DeskClock",
                expected: "2aba6cf39d5184dc6d5668e8cb3a1cea091388d0359bdeeeed25fde818d3dcb5",
                partition: "product",
                member: "/app/PrebuiltDeskClockGoogle/PrebuiltDeskClockGoogle.apk",
                limit: 24 * MIB,
            },
            Self::Contacts => Source {
                component: "com.android.contacts.activities.PeopleActivity",
                expected: "2b0d72b6af32a99074bf09e0c331c6179619b5aeb0e9d790dfec8734f1ddba22",
                partition: "product",
                member: "/app/GoogleContacts/GoogleContacts.apk",
                limit: 32 * MIB,
            },
        }
    }
}

impl Source {
    pub fn file_name(&self) -> &str {
        self.member.rsplit('/').next().unwrap()
    }
    fn read(
        &self,
        spans: &super::Partitions,
        mut dump: impl FnMut(u64, &str, bool) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let [(at, len)] = spans
            .get(self.partition)
            .map(Vec::as_slice)
            .unwrap_or_default()
        else {
            anyhow::bail!(
                "expected a single contiguous SDK {} partition",
                self.partition
            )
        };
        let header = dump(*at, self.member, false)?;
        ensure!(header.len() <= 16384, "oversized EROFS metadata");
        let text = std::str::from_utf8(&header)?;
        let mut sizes = text.split_whitespace().skip_while(|item| *item != "Size:");
        let size = sizes
            .nth(1)
            .context("missing EROFS file size")?
            .parse::<u64>()?;
        ensure!(
            text.contains("regular file") && (1..=self.limit.min(*len)).contains(&size),
            "missing or oversized SDK member"
        );
        let payload = dump(*at, self.member, true)?;
        ensure!(
            payload.len() as u64 == size && digest(&payload) == self.expected,
            "member differs from the frozen Android 16 SDK"
        );
        Ok(payload)
    }

    /// dump.erofs inherits a duplicate of the selected disk as stdin.
    /// Keeping the descriptor pinned across the stat and data commands
    /// also avoids reopening a path after validating the partition map.
    pub fn extract(&self, image: &Image, tool: &Path, temporary: &Path) -> Result<Vec<u8>> {
        let body = self.read(image.partitions(), |offset, member, cat| {
            let mut cmd = Command::new(tool);
            cmd.arg(format!("--offset={offset}"))
                .arg(format!("--path={member}"));
            if cat {
                cmd.arg("--cat");
            }
            cmd.arg("/dev/fd/0");
            let output = command::run_bounded(
                cmd,
                temporary,
                image.disk.file.try_clone()?.into(),
                Duration::from_secs(30),
                if cat { self.limit } else { 16384 },
                || image.disk.unchanged(),
            )?
            .context("timed out reading SDK member")?;
            ensure!(
                output.status.success(),
                "cannot read {} with dump.erofs",
                self.member
            );
            Ok(output.stdout)
        })?;
        image.disk.unchanged()?;
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_own_contiguous_partition_and_pinned_bytes() {
        let app = Application::Clock.source();
        let mut spans: crate::sdk_image::Partitions = [
            ("system".into(), vec![(12, 80)]),
            ("product".into(), vec![(100, 40)]),
        ]
        .into();
        let mut count = 0;
        let mut read = |offset, member: &str, cat| {
            count += 1;
            assert_eq!(offset, 100);
            assert_eq!(
                member,
                "/app/PrebuiltDeskClockGoogle/PrebuiltDeskClockGoogle.apk"
            );
            Ok(if cat {
                b"apk".to_vec()
            } else {
                b"regular file Size: 3".to_vec()
            })
        };
        assert!(
            app.read(&spans, &mut read)
                .unwrap_err()
                .to_string()
                .contains("differs")
        );
        let fixture = Source {
            expected: "dd37c2d7274f7ea982cb83390c36918fee9ce8889073c44b68cdc00bdb8c3e04",
            ..app
        };
        assert_eq!(fixture.read(&spans, &mut read).unwrap(), b"apk");
        spans.get_mut("product").unwrap().push((180, 20));
        assert!(
            fixture
                .read(&spans, &mut read)
                .unwrap_err()
                .to_string()
                .contains("contiguous")
        );
        assert_eq!(count, 4);
    }
    #[test]
    fn no_payload_before_a_bounded_regular_file() {
        let spans = [("system".into(), vec![(4096, 40)])].into();
        for text in [
            "",
            "Size: 3 directory",
            "regular file Size: 0",
            "regular file Size: 41",
            "regular file Size: -1",
        ] {
            assert!(
                Application::Paint
                    .source()
                    .read(&spans, |_, _, cat| {
                        assert!(!cat);
                        Ok(text.as_bytes().to_vec())
                    })
                    .is_err()
            );
        }
    }
}
