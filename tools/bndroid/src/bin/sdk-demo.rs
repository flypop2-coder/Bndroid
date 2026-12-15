//! Launch a signed APK from the local Android 16 SDK on the Rust kernel.
//! The temporary directory and the install request have the same lifetime.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use bndroid_tools::{
    digest, runtime,
    sdk_image::{Image, originals::Application},
};
use clap::Parser;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Write},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const CARD: &str = "com.google.android.apps.contacts.quickcontact.QuickContactActivity";
const CARD_URI: &[u8] =
    b"view\0vnd.android.cursor.item/contact\0content://com.android.contacts/contacts/1";
const SAMPLE: &str = "c01728d4913f9b9ca6f5a9dad832b70f604637d4baf4a80515cf02127965de0c";
const PAYLOAD: &str = "0375d77b83c362d4ffa7f195768e9cbd4609da9b0f4c82d0a86ef924884876a0";

#[derive(Parser)]
struct Options {
    #[arg(long, value_enum, default_value = "paint")]
    app: Application,
    #[arg(long, group = "entry")]
    contact_card: bool,
    #[arg(long, group = "entry")]
    contact_query: bool,
    #[arg(long, group = "mode")]
    capture: bool,
    #[arg(long, group = "mode")]
    window: bool,
    /// Verify and report the original APK without booting a guest.
    #[arg(long, group = "mode")]
    inspect: bool,
}

type Variables = BTreeMap<OsString, OsString>;
struct Plan {
    component: &'static str,
    values: Variables,
    screen: &'static str,
}

fn search(wire: &str) -> bool {
    if wire.len() > 11000 {
        return false;
    }
    let Ok(raw) = STANDARD.decode(wire) else {
        return false;
    };
    if raw.len() > 8192 {
        return false;
    }
    raw.strip_prefix(b"search\0\0")
        .and_then(|s| std::str::from_utf8(s).ok())
        .is_some_and(|s| !s.contains('\0') && !s.trim().is_empty())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn sample() -> Result<PathBuf> {
    let file = root()
        .join("fixtures/art-runtime/contacts.vcf")
        .canonicalize()?;
    ensure!(
        file.metadata()?.len() == 371 && digest(&fs::read(&file)?) == SAMPLE,
        "the example contacts have changed"
    );
    Ok(file)
}

fn plan(options: &Options, env: Variables) -> Result<Plan> {
    let contacts = options.app == Application::Contacts;
    ensure!(
        contacts || (!options.contact_query && !options.contact_card),
        "contact requests require --app contacts"
    );
    let mut values: Variables = env
        .iter()
        .filter(|(key, _)| !key.as_encoded_bytes().starts_with(b"BNDROID_APK"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let get = |key: &str| env.get(std::ffi::OsStr::new(key));
    let mut copy = |key: &str| {
        if let Some(value) = get(key) {
            values.insert(key.into(), value.clone());
        }
    };
    if get("BNDROID_APK_STATIC_LAUNCH").is_some_and(|v| v == "1") {
        copy("BNDROID_APK_STATIC_LAUNCH");
    }
    copy("BNDROID_APK_PROFILE");
    if contacts && !options.contact_card && get("BNDROID_APK_VCARD").is_some() {
        copy("BNDROID_APK_VCARD");
        copy("BNDROID_APK_VCARD_SHA256");
        if !options.contact_query {
            copy("BNDROID_APK_CONTACT_SEARCH");
        }
    }
    let app = options.app.source();
    let component = if options.contact_card {
        CARD
    } else {
        app.component
    };
    values.insert("BNDROID_APK_SHA256".into(), app.expected.into());
    if matches!(options.app, Application::Contacts | Application::Clock) {
        values
            .entry("BNDROID_ANDROID_LOCALE".into())
            .or_insert_with(|| "zh-CN".into());
    }
    if contacts {
        values.insert("BNDROID_APK_TEMPORARY_CONTACTS".into(), "1".into());
        if options.contact_card {
            values.insert("BNDROID_APK_ENTRY".into(), STANDARD.encode(CARD_URI).into());
            values.insert("BNDROID_APK_VCARD".into(), sample()?.into_os_string());
            values.insert("BNDROID_APK_VCARD_SHA256".into(), PAYLOAD.into());
        } else if options.contact_query {
            let query = get("BNDROID_APK_ENTRY")
                .and_then(|v| v.to_str())
                .filter(|s| search(s))
                .context("missing or invalid contact query")?;
            values.insert("BNDROID_APK_ENTRY".into(), query.into());
        }
    }
    if options.capture {
        let mut set = |key: &str, value: &str| {
            values.insert(key.into(), value.into());
        };
        match options.app {
            Application::Paint => set("BNDROID_APK_SDK_PAINT", "1"),
            Application::Contacts => {
                set("BNDROID_APK_SETTLE_SECONDS", "24");
                if !options.contact_query && !options.contact_card {
                    set("BNDROID_APK_SDK_CONTACTS", "1");
                }
            }
            Application::Clock => {
                set("BNDROID_APK_SETTLE_SECONDS", "12");
                set("BNDROID_APK_SDK_CLOCK", "1");
            }
        }
    }
    Ok(Plan {
        component,
        values,
        screen: if options.capture {
            "--capture"
        } else {
            "--window"
        },
    })
}

fn dump() -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("dump.erofs"))
        .find(|file| file.is_file())
        .unwrap_or_else(|| "/opt/homebrew/opt/erofs-utils/bin/dump.erofs".into())
}

fn main() -> Result<ExitCode> {
    let options = Options::parse();
    let request = plan(&options, env::vars_os().collect())?;
    let directory =
        if let Some(path) = env::var_os("BNDROID_ANDROID_IMAGE").filter(|s| !s.is_empty()) {
            PathBuf::from(path)
        } else {
            runtime::sdk_root()?.join("system-images/android-36.1/google_apis_playstore/arm64-v8a")
        };
    let source = options.app.source();
    let dir = tempfile::Builder::new()
        .prefix("bndroid-android-sdk-demo-")
        .tempdir()?;
    let disk =
        File::open(directory.join("system.img")).context("missing local Android 16 SDK image")?;
    let bytes = source.extract(&Image::parse(disk)?, &dump(), dir.path())?;
    println!(
        "Local SDK demo {} SHA-256 {}",
        request.component, source.expected
    );
    io::stdout().flush()?;
    if options.inspect {
        return Ok(ExitCode::SUCCESS);
    }
    let apk = dir.path().join(source.file_name());
    File::create_new(&apk)?.write_all(&bytes)?;
    let root = root().canonicalize()?;
    let status = Command::new(root.join("scripts/run-android-apk.sh"))
        .env_clear()
        .envs(request.values)
        .current_dir(&root)
        .args([request.screen, "--component", request.component])
        .arg(apk)
        .status()?;
    Ok(ExitCode::from(
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)) as u8,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    fn build(args: &[&str]) -> Result<Plan> {
        let opts =
            Options::try_parse_from(std::iter::once("sdk-demo").chain(args.iter().copied()))?;
        plan(
            &opts,
            [
                ("BNDROID_APK_ENTRY", STANDARD.encode("search\0\0ada")),
                ("BNDROID_APK_SDK_PAINT", "1".into()),
                ("BNDROID_APK_SDK_CLOCK", "1".into()),
                ("BNDROID_APK_SDK_CONTACTS", "1".into()),
                ("BNDROID_APK_FLOW", "stale".into()),
                ("BNDROID_APK_VCARD", "file.vcf".into()),
                ("BNDROID_APK_CONTACT_SEARCH", "1".into()),
                ("BNDROID_APK_PROFILE", "sample".into()),
                ("BNDROID_APK_NATIVE", "1".into()),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        )
    }
    impl Plan {
        fn get(&self, key: &str) -> Option<&str> {
            self.values.get(OsStr::new(key)).and_then(|v| v.to_str())
        }
    }
    #[test]
    fn requests_are_scoped_to_the_selected_application() {
        for (app, feature) in [
            ("clock", "CLOCK"),
            ("paint", "PAINT"),
            ("contacts", "CONTACTS"),
        ] {
            for flag in ["--capture", "--window"] {
                let plan = build(&["--app", app, flag]).unwrap();
                assert_eq!(plan.screen, flag);
                assert_eq!(plan.get("BNDROID_APK_PROFILE"), Some("sample"));
                for key in ["NATIVE", "ENTRY", "FLOW"] {
                    assert!(plan.get(&format!("BNDROID_APK_{key}")).is_none());
                }
                for key in ["CLOCK", "PAINT", "CONTACTS"] {
                    assert_eq!(
                        plan.get(&format!("BNDROID_APK_SDK_{key}")).is_some(),
                        flag == "--capture" && feature == key
                    );
                }
                assert_eq!(
                    plan.get("BNDROID_APK_TEMPORARY_CONTACTS").is_some(),
                    app == "contacts"
                );
                assert_eq!(plan.get("BNDROID_APK_VCARD").is_some(), app == "contacts");
                assert_eq!(plan.get("BNDROID_ANDROID_LOCALE").is_some(), app != "paint");
                if app == "clock" {
                    assert_eq!(
                        plan.get("BNDROID_APK_SHA256"),
                        Some(Application::Clock.source().expected)
                    );
                }
            }
        }
    }

    #[test]
    fn contact_entry_does_not_trigger_generic_tab_navigation() {
        let query = build(&["--app", "contacts", "--contact-query", "--capture"]).unwrap();
        let card = build(&["--app", "contacts", "--contact-card", "--capture"]).unwrap();
        for plan in [&card, &query] {
            assert!(plan.get("BNDROID_APK_SDK_CONTACTS").is_none());
            assert!(plan.get("BNDROID_APK_CONTACT_SEARCH").is_none());
            assert_eq!(plan.get("BNDROID_APK_SETTLE_SECONDS"), Some("24"));
        }
        assert_eq!(query.component, Application::Contacts.source().component);
        assert_eq!(query.get("BNDROID_APK_VCARD"), Some("file.vcf"));
        assert!(search(query.get("BNDROID_APK_ENTRY").unwrap()));
        assert_eq!(card.component, CARD);
        assert_eq!(card.get("BNDROID_APK_VCARD_SHA256"), Some(PAYLOAD));
        assert_eq!(
            STANDARD
                .decode(card.get("BNDROID_APK_ENTRY").unwrap())
                .unwrap(),
            CARD_URI
        );
    }
    #[test]
    fn malformed_input_is_declined_before_the_image_is_opened() {
        for data in [
            "send\0\0name",
            "search\0text/plain\0name",
            "search\0\0 \n",
            "search\0\0a\0b",
            "search",
        ] {
            assert!(!search(&STANDARD.encode(data)));
        }
        assert!(!search("?/"));
        assert!(!search(&STANDARD.encode("x".repeat(8193))));
        assert!(search(&STANDARD.encode("search\0\0池田")));
        for args in ["--contact-card", "--contact-query"] {
            assert!(build(&["--app", "clock", args]).is_err());
        }
        assert!(build(&["--app", "contacts", "--contact-card", "--contact-query"]).is_err());
        assert!(build(&["--capture", "--window"]).is_err());
    }
}
