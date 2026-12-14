//! Host-side tooling. Does not depend on the kernel or JNI.
#![forbid(unsafe_code)]
pub mod apps;
#[cfg(test)]
mod architecture;
pub mod avd;
pub mod boot;
mod command;
pub mod contract;
pub mod finder;
pub mod packages;
pub mod phone;
pub mod runtime;
pub mod stopwatch;
pub mod windows;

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
