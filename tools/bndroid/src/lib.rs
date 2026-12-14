//! Host-side tooling. Does not depend on the kernel or JNI.
#![forbid(unsafe_code)]
#[cfg(test)]
mod architecture;
pub mod contract;
pub mod windows;

pub fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in bndr_sm::verified_manifest::sha256(bytes) {
        write!(out, "{byte:02x}").unwrap()
    }
    out
}
