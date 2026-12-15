//! Host-side tooling. Does not depend on the kernel or JNI.
#![forbid(unsafe_code)]
pub mod app_files;
pub mod apps;
#[cfg(test)]
mod architecture;
pub mod avd;
pub mod boot;
mod command;
pub mod contract;
pub mod device;
pub mod exercise;
pub mod finder;
pub mod packages;
pub mod pair;
pub mod phone;
pub mod rootfs;
pub mod runtime;
pub mod sdk_image;
pub mod stopwatch;
pub mod windows;

/// Locale negotiation for the launcher, SDK device, package splits and
/// the AndroidBox bootstrap. The order is also the interactive menu order.
pub const LOCALES: [&str; 4] = ["en-US", "zh-CN", "ja-JP", "ko-KR"];
pub fn valid_locale(tag: &str) -> bool {
    LOCALES.contains(&tag)
}

pub fn digest(bytes: &[u8]) -> String {
    hex_digest(bndr_sm::verified_manifest::sha256(bytes))
}

fn hex_digest(hash: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in hash {
        write!(out, "{byte:02x}").unwrap()
    }
    out
}
