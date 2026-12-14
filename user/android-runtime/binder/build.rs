//! Import only numeric AIDL codes, never Rust text, from the verified DEX
//! extraction. Cache identical SDK contracts even across temporary sessions.
use std::{collections::BTreeSet, env, fs, path::PathBuf};
fn main() {
    if env::var_os("CARGO_FEATURE_FRAMEWORK").is_none() {
        return;
    }
    println!("cargo:rerun-if-env-changed=BNDROID_FRAMEWORK_CODES");
    let path = PathBuf::from(
        env::var_os("BNDROID_FRAMEWORK_CODES").expect("build with user/android-runtime/build.sh"),
    );
    println!("cargo:rerun-if-changed={}", path.display());
    let mut keys = BTreeSet::new();
    let mut source = String::new();
    for line in fs::read_to_string(path).unwrap().lines() {
        if line.starts_with("//") || line.is_empty() {
            continue;
        }
        let (name, text) = line.split_once(' ').expect("invalid transaction record");
        assert!(
            name.starts_with(|c: char| c.is_ascii_uppercase())
                && name
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
        );
        assert!(keys.insert(name.to_owned()));
        let value = text.parse::<u32>().expect("invalid AIDL ordinal");
        assert!((1..=0x00ff_ffff).contains(&value));
        source.push_str(&format!("pub const {name}:u32={value};\n"));
    }
    assert!(keys.contains("ACTIVITY_ATTACH"));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("codes.rs"),
        source,
    )
    .unwrap();
}
