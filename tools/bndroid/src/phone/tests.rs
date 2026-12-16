//! Device boundary tests with no emulator. Replies are finite and every
//! submitted command consumes one entry, including failed invocations.
use super::{
    content::{Budget, Input},
    device,
    device::Device,
    export::Destination,
    install,
    report::Report,
    ui,
};
use crate::{
    digest,
    packages::{Expansion, Identity, Package, Snapshot},
};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    fs,
    os::unix::process::ExitStatusExt,
    path::PathBuf,
    process::{ExitStatus, Output},
};

#[derive(Default)]
pub(super) struct Script {
    pub commands: Vec<Vec<String>>,
    replies: VecDeque<Output>,
    pub payloads: Vec<Vec<u8>>,
}
impl Script {
    pub fn ok(&mut self, text: impl AsRef<[u8]>) {
        self.reply(text, 0)
    }
    pub fn reject(&mut self, text: &str) {
        self.reply(text, 1)
    }
    fn reply(&mut self, text: impl AsRef<[u8]>, status: i32) {
        self.replies.push_back(Output {
            status: ExitStatus::from_raw(status << 8),
            stdout: text.as_ref().to_owned(),
            stderr: vec![],
        })
    }
    fn receipt(&mut self, s: &str) {
        self.ok(format!("Result: Bundle[{{receipt={s}}}]"))
    }
}
impl Device for Script {
    fn call(
        &mut self,
        args: Vec<String>,
        _: u64,
        input: &[u8],
        source: Option<PathBuf>,
    ) -> Result<Output> {
        self.commands.push(args);
        if let Some(path) = source {
            assert!(input.is_empty());
            self.payloads.push(fs::read(path)?);
        }
        if !input.is_empty() {
            self.payloads.push(input.to_vec());
        }
        self.replies
            .pop_front()
            .context("unexpected device operation")
    }
}
pub(super) fn package(name: &str) -> Package {
    Package {
        identity: Identity {
            package: name.into(),
            version: 8,
            minimum: 28,
            target: Some(36),
            launch: format!("{name}.Main"),
        },
        signers: vec!["b".repeat(64)],
        install_sha256: "a".repeat(64),
        base: Snapshot {
            path: "/stage/base.apk".into(),
            size: 4,
            sha256: "a".repeat(64),
        },
        listing: "listing".into(),
        manifest: "manifest".into(),
        isolated: false,
        private_services: false,
        uses_webview: false,
        parts: vec![],
        expansions: vec![],
        libraries: Default::default(),
        selection: None,
        unpacked: 0,
        installed: 0,
    }
}
#[test]
fn package_batch_checks_all_names_and_preserves_partial_success() {
    let mut catalog = install::Catalog::default();
    let mut d = Script::default();
    let apps = [package("org.a"), package("org.b")];
    d.ok("package:android\npackage:org.b");
    assert!(catalog.add(&mut d, &[], &apps).is_err());
    assert_eq!(d.commands.len(), 1);
    d.ok("package:android");
    d.ok("Success");
    d.ok("package:/data/app/test/base.apk");
    d.reject("Failure [INSTALL_FAILED_INVALID_APK: x]");
    assert!(
        catalog
            .add(&mut d, &[], &apps)
            .unwrap_err()
            .to_string()
            .contains("INSTALL_FAILED_INVALID_APK")
    );
    assert_eq!(catalog.apps.len(), 1);
    assert_eq!(catalog.apps[0].name, "org.a");
}
#[test]
fn obb_must_be_verified_after_the_package_is_installed() {
    let mut d = Script::default();
    let mut app = package("org.example");
    let file = Snapshot {
        path: "/stage/obb".into(),
        size: 3,
        sha256: digest(b"one"),
    };
    app.expansions.push(Expansion {
        name: "main.4.org.example.obb".into(),
        file,
    });
    let record = install::receipt(&app);
    assert_eq!(record["parts"], 1);
    assert_eq!(record["expansions"][0]["sha256"], digest(b"one"));
    assert!(!record.to_string().contains("/stage"));
    for good in [false, true] {
        let mut catalog = install::Catalog::default();
        d.ok("package:android");
        d.ok("Success");
        d.ok("package:/data/app/test/base.apk");
        d.ok("");
        d.ok("");
        d.ok("");
        let dest = "/sdcard/Android/obb/org.example/main.4.org.example.obb";
        d.ok(format!(
            "{}  {dest}",
            digest(if good { b"one" } else { b"bad" })
        ));
        assert_eq!(
            catalog.add(&mut d, &[], std::slice::from_ref(&app)).is_ok(),
            good
        );
        assert_eq!(catalog.apps[0].name, "org.example");
        assert_eq!(
            d.commands[d.commands.len() - 2],
            ["push", "/stage/obb", dest]
        );
    }
}
#[test]
fn third_party_permission_and_unrelated_windows_are_never_tapped() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Report::new(dir.path(), true, "en-US", false, vec![], vec![]).unwrap();
    let mut d = Script::default();
    d.ok("mCurrentFocus=Window{fff u0 unrelated.app/.Main}");
    r.failure(&mut d);
    assert_eq!(d.commands.len(), 1);
    assert!(r.data["screens"].as_object().unwrap().is_empty());
    d.ok("mCurrentFocus=Window{fa u0 com.android.permissioncontroller/.GrantPermissionsActivity}");
    d.ok("mCurrentFocus=Window{fff u0 unrelated.app/.Main}");
    r.failure(&mut d);
    assert_eq!(r.data["failure"]["kind"], "permission-dialog");
    assert!(
        d.commands
            .iter()
            .all(|cmd| cmd[1] == "dumpsys window displays")
    );
}
#[test]
fn export_needs_a_clean_outbox_and_acknowledgement_is_at_most_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut out = Destination::open(dir.path()).unwrap();
    let mut d = Script::default();
    d.receipt("enabled");
    d.receipt("busy");
    assert!(out.enable(&mut d).is_err());
    d.receipt("enabled");
    d.receipt("empty");
    out.enable(&mut d).unwrap();
    d.receipt("empty");
    assert!(!out.poll(&mut d).unwrap());
    let receipt = format!("text-3-{}", digest(b"one"));
    d.receipt(&receipt);
    d.ok("two");
    assert!(out.poll(&mut d).is_err());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    d.receipt(&receipt);
    d.ok("one");
    d.reject("lost ack");
    assert!(out.poll(&mut d).unwrap());
    let count = d.commands.len();
    assert!(out.poll(&mut d).unwrap());
    assert_eq!(d.commands.len(), count);
    let files = dir.path().read_dir().unwrap().collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(files[0].as_ref().unwrap().path()).unwrap(), b"one");
}
#[test]
fn untrusted_content_does_not_enter_command_arguments() {
    let folder = tempfile::tempdir().unwrap();
    let mut d = Script::default();
    let mut budget = Budget::default();
    let text = "notes private text";
    let req = budget
        .prepare(
            device::NOTES,
            None,
            Input::Text(text.into()),
            None,
            folder.path(),
        )
        .unwrap();
    d.reject("unavailable");
    assert!(budget.dispatch(&mut d, req).is_err());
    assert_eq!(d.payloads.len(), 1);
    assert!(String::from_utf8_lossy(&d.payloads[0]).contains(text));
    assert!(!format!("{:?}", d.commands).contains(text))
}
#[test]
fn stale_accessibility_dump_cannot_be_consumed_as_a_fresh_one() {
    let mut d = Script::default();
    d.reject("timeout");
    d.ok("");
    d.ok("wrote old .xml");
    d.ok("");
    d.reject("offline");
    d.ok("");
    assert!(ui::tree(&mut d).is_err());
    assert_eq!(d.commands.len(), 6);
    assert!(d.commands.iter().all(|c| c[0] == "shell"));
    for attempt in d.commands.chunks(2) {
        let file = attempt[0][1].split_whitespace().last().unwrap();
        assert!(attempt[1][1].ends_with(file));
    }
    assert_ne!(d.commands[0][1], d.commands[2][1]);
    assert_ne!(d.commands[2][1], d.commands[4][1]);
}
