//! Bounded APK identity input. Process roles are pre-authorized at
//! boot. The guest parser verifies the actual signed APK.
use crate::linux_launch::{Credentials, Profile, valid_package};

pub const LIMIT: usize = 512;
const SLOT: &[u8] = b"@bndroid-apk-v1";
const MANAGER: usize = 1;
const APPLICATION: usize = 2;
const PREFIX: [&[u8]; 6] = [
    b"/apex/com.android.runtime/bin/linker64",
    b"/system/bin/bndroid-app-manager",
    b"10000",
    b"2",
    b"1",
    b"--exit-on-death",
];

/// Private activation request from the verified application manager. Only
/// a live application description table can receive the one-shot decision.
pub use bndr_abi::android::SET_APP_LOOPBACK;

/// Manager-only snapshot of this boot's application stream counters.
pub use bndr_abi::android::{GET_APP_STORAGE, GET_APP_TRAFFIC, GET_PROCESS_MEMORY};

pub fn is_manager(caller: (usize, Credentials)) -> bool {
    let (index, credentials) = caller;
    (index == MANAGER || (cfg!(feature = "apk-pair") && index == 6))
        && credentials
            == Credentials {
                uid: 1001,
                gid: 1001,
            }
}

pub const WORKER_FIRST: usize = bndr_sm::workers::first(cfg!(feature = "apk-webview"));
pub const WORKER_COUNT: usize = if cfg!(feature = "apk-workers") {
    bndr_sm::workers::SLOTS
} else {
    0
};

pub fn worker_profile(profile: usize) -> bool {
    (WORKER_FIRST..WORKER_FIRST + WORKER_COUNT).contains(&profile)
}

/// A single coalescing request from the manager to init. There are no
/// caller-supplied images, handles, UIDs or arguments in this handoff.
/// The low bit denotes one pending startup. The upper bits count starts.
#[cfg(any(feature = "apk-webview", feature = "apk-workers"))]
#[derive(Default)]
pub struct LaunchRequests(core::sync::atomic::AtomicU64);

#[cfg(any(feature = "apk-webview", feature = "apk-workers"))]
impl LaunchRequests {
    pub const fn new() -> Self {
        Self(core::sync::atomic::AtomicU64::new(0))
    }

    pub fn request(&self, peer: (usize, Credentials)) -> Result<u64, i64> {
        use core::sync::atomic::Ordering;
        if !is_manager(peer) || peer.0 != MANAGER {
            return Err(1);
        }
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state / 2 < bndr_sm::workers::MAX_GENERATIONS).then_some(state | 1)
            })
            .map(|_| 0)
            .map_err(|_| 11)
    }

    /// Only init consumes requests, after reaping the previous generation.
    pub fn take(&self, profile: u64) -> Option<u64> {
        use core::sync::atomic::Ordering;
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state & 1 != 0).then_some(state + 1)
            })
            .ok()
            .map(|_| profile)
    }

    pub fn started(&self) -> u64 {
        self.0.load(core::sync::atomic::Ordering::Acquire) / 2
    }
}

#[cfg(feature = "apk-pair")]
pub fn manager_lane(caller: (usize, Credentials)) -> Result<usize, i64> {
    if !is_manager(caller) {
        return Err(1);
    }
    Ok(usize::from(caller.0 == 6))
}

pub fn authorize_loopback(
    manager: (usize, Credentials),
    target: (usize, Credentials),
    decision: &mut Option<bool>,
    value: u64,
) -> Result<(), i64> {
    if !owns_app(manager, target) {
        return Err(1);
    }
    if value > 1 {
        return Err(22);
    }
    if decision.is_some() {
        return Err(114);
    }
    *decision = Some(value == 1);
    Ok(())
}

/// Every application manager can inspect and configure only its own
/// application. Match the preauthorized profile and the credentials.
pub fn owns_app(manager: (usize, Credentials), target: (usize, Credentials)) -> bool {
    let expected = if cfg!(feature = "apk-pair") && manager.0 == 6 {
        (
            7,
            Credentials {
                uid: 10001,
                gid: 10001,
            },
        )
    } else {
        (APPLICATION, Credentials::APPLICATION)
    };
    is_manager(manager) && target == expected
}

pub fn requires_record(profiles: &[Profile]) -> bool {
    profiles
        .get(MANAGER)
        .is_some_and(|p| p.arguments.get(PREFIX.len()) == Some(&SLOT))
}

pub struct Binding<'a> {
    name: &'a str,
    args: [&'a [u8]; 12],
    count: usize,
}

fn decimal(value: &str) -> Option<u64> {
    if value.is_empty()
        || (value.starts_with('0') && value.len() > 1)
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

fn component(value: &str) -> bool {
    value.len() <= 255
        && value.contains('.')
        && value.split('.').all(|part| {
            let mut bytes = part.bytes();
            let initial = |b: u8| b.is_ascii_alphabetic() || matches!(b, b'_' | b'$');
            bytes.next().is_some_and(initial) && bytes.all(|b| initial(b) || b.is_ascii_digit())
        })
}

impl<'a> Binding<'a> {
    pub fn parse(profiles: &[Profile], input: &'a [u8]) -> Result<Self, &'static str> {
        let has_renderer = cfg!(feature = "apk-webview");
        if profiles.len() != WORKER_FIRST + WORKER_COUNT || !requires_record(profiles) {
            return Err("unexpected APK boot record");
        }
        if has_renderer {
            let web = &profiles[bndr_sm::webview::PROFILE as usize];
            let app = &profiles[APPLICATION];
            let uid = bndr_sm::webview::ISOLATED_UID;
            if web.credentials != (Credentials { uid, gid: uid })
                || web.manager_domains != 0
                || web.device_grants != 0
                || web.data_package.is_some()
                || !web.property_grants.is_empty()
                || !web.control_grants.is_empty()
                || web.environment != app.environment
                || web.arguments.len() != app.arguments.len()
                || !web.arguments.ends_with(&[
                    b"--nice-name=bndroid.webview",
                    b"android.app.ActivityThread",
                    b"seq=2",
                ])
                || web.arguments[..web.arguments.len() - 3]
                    .iter()
                    .copied()
                    .ne(app.arguments[..app.arguments.len() - 3]
                        .iter()
                        .map(|arg| bndr_sm::webview::renderer_arg(arg)))
                || web.service_grants.iter().any(|grant| {
                    grant.rights != bndr_sm::service_authority::FIND
                        || !matches!(
                            grant.target,
                            "u:object_r:service_manager_service:s0"
                                | "u:object_r:activity_service:s0"
                                | "u:object_r:package_service:s0"
                                | "u:object_r:permissionmgr_service:s0"
                                | "u:object_r:webviewupdate_service:s0"
                        )
                })
            {
                return Err("invalid WebView launch");
            }
        }
        let manager = &profiles[MANAGER];
        let app = &profiles[APPLICATION];
        for (slot, worker) in profiles[WORKER_FIRST..].iter().enumerate() {
            let Some(n) = app.arguments.len().checked_sub(3) else {
                return Err("missing worker parent arguments");
            };
            // A worker can only run this app's ActivityThread. No path,
            // startup environment, privilege or identity comes from the APK.
            if worker.credentials != Credentials::APPLICATION
                || worker.manager_domains != 0
                || worker.device_grants != 0
                || worker.data_package.is_some()
                || !worker.property_grants.is_empty()
                || !worker.control_grants.is_empty()
                || worker.environment != app.environment
                || worker.arguments.len() != app.arguments.len()
                || worker.arguments[..n] != app.arguments[..n]
                || worker.arguments[n..]
                    != [
                        bndr_sm::workers::NICE.as_bytes(),
                        b"android.app.ActivityThread",
                        bndr_sm::workers::SEQUENCES[slot].as_bytes(),
                    ]
                || worker.service_grants != app.service_grants
                || worker
                    .service_grants
                    .iter()
                    .any(|g| g.rights != bndr_sm::service_authority::FIND)
            {
                return Err("invalid app worker launch");
            }
        }
        let manager_id = Credentials {
            uid: 1001,
            gid: 1001,
        };
        let suffix = &manager.arguments[7..];
        if manager.credentials != manager_id
            || manager.manager_domains != 0
            || manager.device_grants != 0
            || !manager.arguments.starts_with(&PREFIX)
            || suffix.len() > 1
            || suffix
                .first()
                .is_some_and(|arg| *arg != b"--activity" && *arg != b"--screen")
            || profiles.iter().any(|p| p.data_package.is_some())
            || app.credentials != Credentials::APPLICATION
            || app.manager_domains != 0
            || app.device_grants != 0
            || !app
                .arguments
                .starts_with(&[PREFIX[0], b"/system/bin/app_process64"])
            || !app
                .arguments
                .ends_with(&[b"android.app.ActivityThread", b"seq=1"])
        {
            return Err("invalid APK launch template");
        }
        if input.len() > LIMIT || !input.is_ascii() {
            return Err("invalid APK boot record");
        }
        let mut fields = core::str::from_utf8(input)
            .map_err(|_| "invalid APK boot encoding")?
            .split('\n');
        let [
            Some("BNDROID-APK-1"),
            Some(name),
            Some(launcher),
            Some(digest),
            Some(target),
            Some(version),
            Some(""),
            None,
        ] = core::array::from_fn::<_, 8, _>(|_| fields.next())
        else {
            return Err("invalid APK boot fields");
        };
        if !valid_package(name)
            || !component(launcher)
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !decimal(target).is_some_and(bndr_sm::android_sdk::target)
            || decimal(version).is_none_or(|v| v > i64::MAX as u64)
        {
            return Err("invalid APK identity");
        }
        let mut args: [&[u8]; 12] = [&[]; 12];
        args[..6].copy_from_slice(&PREFIX);
        args[6..11].copy_from_slice(&[
            name.as_bytes(),
            launcher.as_bytes(),
            digest.as_bytes(),
            target.as_bytes(),
            version.as_bytes(),
        ]);
        let count = manager.arguments.len() + 4;
        args[11..count].copy_from_slice(&manager.arguments[7..]);
        // Apply the same conservative stack bound as the compiled profiles.
        let size = (1 + count + 1 + manager.environment.len() + 1 + 18 * 2) * 8
            + args[..count]
                .iter()
                .chain(manager.environment)
                .map(|s| s.len() + 1)
                .sum::<usize>()
            + 31;
        if size > crate::linux_abi::STACK_PAGE_BYTES {
            return Err("APK manager stack budget exceeded");
        }
        Ok(Self { name, args, count })
    }

    #[cfg(feature = "apk-pair")]
    pub fn assign_second_uid(&mut self) {
        self.args[2] = b"10001";
    }

    pub fn digest(&self) -> &str {
        core::str::from_utf8(self.args[8]).expect("validated lowercase hex")
    }

    pub fn package(&self) -> &'a str {
        self.name
    }

    pub fn version(&self) -> u64 {
        let value = core::str::from_utf8(self.args[10]).expect("validated version");
        decimal(value).expect("validated decimal")
    }
}

impl Binding<'static> {
    pub fn apply(&'static self, index: usize, mut profile: Profile) -> Profile {
        match index {
            MANAGER => profile.arguments = &self.args[..self.count],
            APPLICATION => {
                profile.data_package = Some(self.name);
                #[cfg(feature = "apk-pair")]
                if self.args[2] == b"10001" {
                    profile.credentials = Credentials {
                        uid: 10001,
                        gid: 10001,
                    };
                }
            }
            _ => {}
        }
        profile
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fs::{Archive, Kind, Node};
    use alloc::{boxed::Box, format};

    const RECORD: &[u8] = b"BNDROID-APK-1\norg.demo\norg.example.Main$A\n0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n35\n7\n";
    const MANAGER_ARGS: &[&[u8]] = &[
        PREFIX[0],
        PREFIX[1],
        PREFIX[2],
        PREFIX[3],
        PREFIX[4],
        PREFIX[5],
        SLOT,
        b"--screen",
    ];
    const APP_ARGS: &[&[u8]] = &[
        PREFIX[0],
        b"/system/bin/app_process64",
        b"-Xint",
        b"--nice-name=bndroid.framework",
        b"android.app.ActivityThread",
        b"seq=1",
    ];

    #[test]
    #[cfg(feature = "apk-webview")]
    fn renderer_demand_is_authenticated_coalesced_and_bounded() {
        use bndr_abi::android::installer::webview;
        let requests = LaunchRequests::new();
        let profile = u64::from(webview::PROFILE);
        let manager = (
            1,
            Credentials {
                uid: 1001,
                gid: 1001,
            },
        );
        assert_eq!(requests.request((2, manager.1)), Err(1));
        assert_eq!(requests.request((1, Credentials::APPLICATION)), Err(1));
        assert_eq!(requests.take(profile), None);
        for generation in 1..=webview::MAX_GENERATIONS {
            assert_eq!(requests.request(manager), Ok(0));
            assert_eq!(requests.request(manager), Ok(0));
            assert_eq!(requests.take(profile), Some(u64::from(webview::PROFILE)));
            assert_eq!(requests.take(profile), None);
            assert_eq!(requests.started(), generation);
        }
        assert_eq!(requests.request(manager), Err(11));
        assert_eq!(requests.take(profile), None);
    }

    const COUNT: usize = WORKER_FIRST + WORKER_COUNT;
    fn fill_workers(profiles: &mut [Profile; COUNT]) {
        for slot in 0..WORKER_COUNT {
            let mut args = profiles[2].arguments.to_vec();
            let last = args.len() - 3;
            args[last] = bndr_sm::workers::NICE.as_bytes();
            args[last + 2] = bndr_sm::workers::SEQUENCES[slot].as_bytes();
            profiles[WORKER_FIRST + slot].arguments = Box::leak(args.into_boxed_slice());
        }
    }

    #[cfg(feature = "apk-workers")]
    #[test]
    fn workers_cannot_inject_privileges_or_another_entrypoint() {
        let plan = profiles();
        assert!(Binding::parse(&plan, RECORD).is_ok());
        for i in WORKER_FIRST..COUNT {
            assert!(worker_profile(i));
            for change in 0..6 {
                let mut bad = plan;
                match change {
                    0 => bad[i].device_grants = 1,
                    1 => bad[i].data_package = Some("org.foreign"),
                    2 => bad[i].arguments = APP_ARGS,
                    3 => bad[i].credentials.uid = 1001,
                    4 => bad[i].environment = &[b"CLASSPATH=unknown"],
                    _ => bad[i].property_grants = &["persist.sys.locale"],
                }
                assert!(Binding::parse(&bad, RECORD).is_err());
            }
        }
        assert!(!worker_profile(2));
        assert!(!worker_profile(COUNT));
    }
    fn profiles() -> [Profile; COUNT] {
        let mut p = [Profile {
            arguments: &[],
            environment: &[b"LANG=C"],
            manager_domains: 0,
            device_grants: 0,
            credentials: Credentials::APPLICATION,
            service_grants: &[],
            property_grants: &[],
            control_grants: &[],
            data_package: None,
        }; COUNT];
        p[1].credentials = Credentials {
            uid: 1001,
            gid: 1001,
        };
        p[1].arguments = MANAGER_ARGS;
        p[2].arguments = APP_ARGS;
        #[cfg(feature = "apk-webview")]
        {
            let uid = bndr_sm::webview::ISOLATED_UID;
            p[5].credentials = Credentials { uid, gid: uid };
            const RENDERER_ARGS: &[&[u8]] = &[
                APP_ARGS[0],
                APP_ARGS[1],
                APP_ARGS[2],
                b"--nice-name=bndroid.webview",
                b"android.app.ActivityThread",
                b"seq=2",
            ];
            p[5].arguments = RENDERER_ARGS;
        }
        fill_workers(&mut p);
        p
    }

    #[cfg(feature = "apk-webview")]
    #[test]
    fn isolated_renderer_uses_only_the_derived_heap_argument() {
        let mut plan = profiles();
        let mut app = [b"".as_slice(); 6];
        app.copy_from_slice(APP_ARGS);
        app[2] = b"-Xmx224m";
        let mut web = [b"".as_slice(); 6];
        web.copy_from_slice(plan[5].arguments);
        web[2] = b"-Xmx128m";
        let app = Box::leak(Box::new(app));
        plan[2].arguments = app;
        fill_workers(&mut plan);
        plan[5].arguments = Box::leak(Box::new(web));
        assert!(Binding::parse(&plan, RECORD).is_ok());
        for invalid in [b"-Xmx224m".as_slice(), b"-Xmx512m", b"-Xms128m"] {
            web[2] = invalid;
            plan[5].arguments = Box::leak(Box::new(web));
            assert!(Binding::parse(&plan, RECORD).is_err());
        }
    }

    #[test]
    fn manager_may_decide_once_only_for_the_authenticated_app() {
        let manager = (MANAGER, profiles()[MANAGER].credentials);
        let app = (APPLICATION, Credentials::APPLICATION);
        let mut decision = None;
        assert!(is_manager(manager));
        assert!(owns_app(manager, app));
        assert!(!owns_app(app, manager));
        assert!(!owns_app(manager, (7, app.1)));
        for caller in [app, (MANAGER, app.1), (4, manager.1)] {
            assert!(!is_manager(caller));
            assert_eq!(authorize_loopback(caller, app, &mut decision, 1), Err(1));
        }
        for target in [manager, (APPLICATION, manager.1), (4, app.1)] {
            assert_eq!(
                authorize_loopback(manager, target, &mut decision, 1),
                Err(1)
            );
        }
        assert_eq!(authorize_loopback(manager, app, &mut decision, 2), Err(22));
        assert_eq!(decision, None);
        assert_eq!(authorize_loopback(manager, app, &mut decision, 0), Ok(()));
        assert_eq!(authorize_loopback(manager, app, &mut decision, 1), Err(114));
        assert_eq!(decision, Some(false));
        let mut another = None;
        assert_eq!(authorize_loopback(manager, app, &mut another, 1), Ok(()));
        assert_eq!(another, Some(true));
    }

    #[cfg(feature = "apk-pair")]
    #[test]
    fn manager_and_uid_pairs_are_not_interchangeable() {
        let profiles = profiles();
        let first = (1, profiles[1].credentials);
        let second = (6, first.1);
        let mut peer = Binding::parse(&profiles, RECORD).unwrap();
        peer.assign_second_uid();
        let peer = Box::leak(Box::new(peer));
        let app = (2, profiles[2].credentials);
        let other = (7, peer.apply(2, profiles[2]).credentials);
        assert_eq!(peer.apply(1, profiles[1]).arguments[2], b"10001");
        assert_eq!(other.1.uid, 10001);
        assert!(!is_manager((11, first.1)));
        assert_eq!(manager_lane(first), Ok(0));
        assert_eq!(manager_lane(second), Ok(1));
        for caller in [
            app,
            other,
            (6, app.1),
            (1, other.1),
            (3, first.1),
            (11, first.1),
        ] {
            assert_eq!(manager_lane(caller), Err(1));
        }
        for (manager, target) in [
            (first, other),
            (second, app),
            (second, (7, app.1)),
            (first, (2, other.1)),
        ] {
            let mut decision = None;
            assert_eq!(
                authorize_loopback(manager, target, &mut decision, 1),
                Err(1)
            );
            assert_eq!(decision, None);
        }
        assert_eq!(authorize_loopback(second, other, &mut None, 0), Ok(()));
    }

    #[cfg(feature = "apk-webview")]
    #[test]
    fn only_the_isolated_renderer_can_use_the_extra_slot() {
        let p = profiles();
        assert!(Binding::parse(&p[..5], RECORD).is_err());
        for case in 0..7 {
            let mut changed = p;
            let web = &mut changed[5];
            match case {
                0 => web.credentials = Credentials::APPLICATION,
                1 => web.arguments = APP_ARGS,
                2 => web.device_grants = 1,
                3 => web.property_grants = &["sys.user"],
                4 => web.data_package = Some("org.demo"),
                5 => web.environment = &[b"LANG=en_US"],
                _ => {
                    web.service_grants = &[bndr_sm::service_authority::Grant {
                        target: "u:object_r:activity_service:s0",
                        rights: bndr_sm::service_authority::ADD,
                    }]
                }
            }
            assert!(Binding::parse(&changed, RECORD).is_err());
        }
    }

    #[test]
    fn boot_identity_populates_only_the_manager_arguments_and_application_directory() {
        let profiles = profiles();
        let bound = Box::leak(Box::new(Binding::parse(&profiles, RECORD).unwrap()));
        let manager = bound.apply(1, profiles[1]);
        assert_eq!(manager.arguments.len(), 12);
        assert_eq!(&manager.arguments[..6], PREFIX);
        assert_eq!(manager.arguments[6], b"org.demo");
        assert_eq!(manager.arguments[7], b"org.example.Main$A");
        assert_eq!(manager.arguments[8], bound.digest().as_bytes());
        assert_eq!(manager.arguments[9], b"35");
        assert_eq!(manager.arguments[10], b"7");
        assert_eq!(manager.arguments[11], b"--screen");
        for (index, p) in profiles.iter().enumerate() {
            let actual = bound.apply(index, *p);
            assert_eq!(actual.credentials, p.credentials);
            assert_eq!(actual.environment, p.environment);
            assert_eq!(actual.data_package, (index == 2).then_some("org.demo"));
            if index != 1 {
                assert_eq!(actual.arguments, p.arguments);
            }
        }
        let mut other = profiles;
        other[1].arguments = &MANAGER_ARGS[..7];
        assert_eq!(Binding::parse(&other, RECORD).unwrap().count, 11);
    }

    #[test]
    fn record_rejects_path_traversal_extra_keys_noncanonical_numbers_and_overflow() {
        let good = core::str::from_utf8(RECORD).unwrap();
        let newer = good.replace("35", "37");
        assert!(Binding::parse(&profiles(), newer.as_bytes()).is_ok());
        for (old, replacement) in [
            ("org.demo", ".."),
            ("org.demo", "org.demo/../data"),
            ("org.demo", "org.demo\0"),
            ("org.demo", "org.demo\nuid=0"),
            ("Main$A", "Main\r"),
            ("Main$A", "Bad-Class"),
            ("0123", "ABCD"),
            ("0123", "123"),
            ("35", "0"),
            ("35", "38"),
            ("35", "035"),
            ("\n7\n", "\n+7\n"),
            ("\n7\n", "\n7"),
            ("\n7\n", "\n9223372036854775808\n"),
            ("\n7\n", "\n7\n\n"),
            ("APK-1", "APK-2"),
        ] {
            let changed = good.replace(old, replacement);
            assert!(
                Binding::parse(&profiles(), changed.as_bytes()).is_err(),
                "{changed}"
            );
        }
        assert!(Binding::parse(&profiles(), &[b'x'; LIMIT + 1]).is_err());
        let longest = good
            .replace("org.demo", &format!("o.{}", "a".repeat(62)))
            .replace("org.example.Main$A", &format!("x.{}", "Z".repeat(253)));
        assert!(Binding::parse(&profiles(), longest.as_bytes()).is_ok());
        assert!(Binding::parse(&profiles(), longest.replace("x.", "xx.").as_bytes()).is_err());
    }

    #[test]
    fn dynamic_record_cannot_override_a_static_or_privileged_profile() {
        let mut p = profiles();
        assert!(Binding::parse(&p[..4], RECORD).is_err());
        p[1].arguments = &MANAGER_ARGS[..6];
        assert!(!requires_record(&p));
        assert!(Binding::parse(&p, RECORD).is_err());
        for case in 0..8 {
            let mut p = profiles();
            match case {
                0 => p[1].credentials.uid = 0,
                1 => p[2].credentials.gid = 0,
                2 => p[2].device_grants = 1,
                3 => p[2].manager_domains = 1,
                4 => p[3].data_package = Some("other.app"),
                5 => p[2].arguments = &APP_ARGS[..4],
                6 => p[1].environment = &[&[b'a'; 3900]],
                _ => {
                    p[1].arguments = &[
                        PREFIX[0], PREFIX[1], PREFIX[2], PREFIX[3], PREFIX[4], PREFIX[5], SLOT,
                        b"--root",
                    ]
                }
            }
            assert!(Binding::parse(&p, RECORD).is_err());
        }
    }

    #[test]
    fn data_package_requires_a_regular_base_apk_in_the_exact_archive_directory() {
        let mut archive = Archive::empty();
        let node = Node {
            path: "data/app/org.demo/base.apk",
            kind: Kind::File,
            data: b"apk",
            mode: 0o555,
            inode: 101,
        };
        archive.insert(node).unwrap();
        assert!(archive.has_base_apk("org.demo"));
        assert!(!archive.has_base_apk("org.de"));
        for bad in [
            Node {
                kind: Kind::Symlink,
                ..node
            },
            Node { data: &[], ..node },
            Node {
                path: "data/app/org.demo/split_0.apk",
                ..node
            },
        ] {
            let mut archive = Archive::empty();
            archive.insert(bad).unwrap();
            assert!(!archive.has_base_apk("org.demo"));
        }
    }
}
