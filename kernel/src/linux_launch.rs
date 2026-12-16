//! Init selects immutable, build-time Linux launch profiles. Guest arguments
//! cannot choose credentials or change the executable of another process.
use alloc::vec::Vec;

pub const MAX_PROFILES: usize = if cfg!(feature = "apk-workers") {
    6 + bndr_sm::workers::SLOTS
} else {
    8
};

/// Each paired runtime uses the same five immutable role definitions.
pub const fn role(index: usize) -> usize {
    if cfg!(feature = "apk-pair") {
        index % 5
    } else {
        index
    }
}

use bndr_sm::MAX_SERVICE_GRANTS;
pub const SCANOUT: u8 = 1;
pub const POINTER: u8 = 2;
pub const KEYBOARD: u8 = 4;
pub const SECURITY_CONTEXTS: [&str; MAX_PROFILES] = [
    "u:r:bndroid_profile_0:s0",
    "u:r:bndroid_profile_1:s0",
    "u:r:bndroid_profile_2:s0",
    "u:r:bndroid_profile_3:s0",
    "u:r:bndroid_profile_4:s0",
    "u:r:bndroid_profile_5:s0",
    "u:r:bndroid_profile_6:s0",
    "u:r:bndroid_profile_7:s0",
    #[cfg(feature = "apk-workers")]
    "u:r:bndroid_profile_8:s0",
    #[cfg(feature = "apk-workers")]
    "u:r:bndroid_profile_9:s0",
    #[cfg(feature = "apk-workers")]
    "u:r:bndroid_profile_10:s0",
    #[cfg(feature = "apk-workers")]
    "u:r:bndroid_profile_11:s0",
    #[cfg(feature = "apk-workers")]
    "u:r:bndroid_profile_12:s0",
];
pub use bndr_abi::PROCESS_SPAWN_LINUX_PROFILE_SHIFT as PROFILE_SHIFT;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Credentials {
    pub uid: u32,
    pub gid: u32,
}
impl Credentials {
    pub const APPLICATION: Self = Self {
        uid: 10000,
        gid: 10000,
    };
}

#[derive(Clone, Copy)]
pub struct Profile {
    pub arguments: &'static [&'static [u8]],
    pub environment: &'static [&'static [u8]],
    pub credentials: Credentials,
    pub manager_domains: u8,
    pub device_grants: u8,
    pub data_package: Option<&'static str>,
    pub service_grants: &'static [bndr_sm::service_authority::Grant<'static>],
    pub property_grants: &'static [&'static str],
    pub control_grants: &'static [&'static str],
}

pub fn profile_index(flags: u64, linux: bool, count: usize) -> Option<usize> {
    let index = (flags >> PROFILE_SHIFT) as usize;
    (flags as u32 == 0 && index < count && (linux || index == 0)).then_some(index)
}

pub struct Parsed<'a> {
    pub arguments: Vec<&'a str>,
    pub environment: Vec<&'a str>,
    pub credentials: Credentials,
    pub manager_domains: u8,
    pub device_grants: u8,
    pub data_package: Option<&'a str>,
    pub service_grants: Vec<bndr_sm::service_authority::Grant<'a>>,
    pub property_grants: Vec<&'a str>,
    pub control_grants: Vec<&'a str>,
}
impl Default for Parsed<'_> {
    fn default() -> Self {
        Self {
            arguments: Vec::new(),
            environment: Vec::new(),
            credentials: Credentials::APPLICATION,
            manager_domains: 7,
            device_grants: 0,
            data_package: None,
            service_grants: Vec::new(),
            property_grants: Vec::new(),
            control_grants: Vec::new(),
        }
    }
}

pub fn valid_package(value: &str) -> bool {
    value.len() <= 64
        && value.contains('.')
        && value.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// Parse the manifest used by the kernel build, including the legacy single
/// profile format. No guest-writable file is consulted at process creation.
pub fn parse(input: &str) -> Result<Vec<Parsed<'_>>, &'static str> {
    let mut profiles = Vec::new();
    let mut current = Parsed::default();
    let (mut uid_seen, mut gid_seen, mut domains_seen, mut section_seen) =
        (false, false, false, false);
    for line in input
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if line.contains('\0') || line.contains('\r') {
            return Err("NUL or carriage return in Linux launch configuration");
        }
        let (key, value) = line.split_once('=').ok_or("expected key=value")?;
        match key {
            "profile" => {
                let index = value
                    .parse::<usize>()
                    .map_err(|_| "invalid profile index")?;
                if section_seen
                    || !current.arguments.is_empty()
                    || !current.environment.is_empty()
                    || uid_seen
                    || gid_seen
                    || domains_seen
                    || current.device_grants != 0
                    || current.data_package.is_some()
                    || !current.service_grants.is_empty()
                    || !current.property_grants.is_empty()
                    || !current.control_grants.is_empty()
                {
                    validate(&current)?;
                    profiles.push(current);
                    current = Parsed::default();
                }
                if index != profiles.len() || index >= MAX_PROFILES {
                    return Err("profiles must be consecutive from zero and bounded");
                }
                section_seen = true;
                uid_seen = false;
                gid_seen = false;
                domains_seen = false;
            }
            "arg" => current.arguments.push(value),
            "data_package" => {
                if current.data_package.is_some() || !valid_package(value) {
                    return Err("invalid or duplicate private data package");
                }
                current.data_package = Some(value);
            }
            "device_grant" => {
                let right = match value {
                    "scanout" => SCANOUT,
                    "pointer" => POINTER,
                    "keyboard" => KEYBOARD,
                    _ => return Err("unknown device grant"),
                };
                if current.device_grants & right != 0 {
                    return Err("duplicate device grant");
                }
                current.device_grants |= right;
            }
            "control_grant" => {
                if value.len() > 160
                    || !value.starts_with("u:object_r:")
                    || !value.ends_with(":s0")
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_:".contains(&b))
                    || current.control_grants.len() >= 16
                    || current.control_grants.contains(&value)
                {
                    return Err("invalid or duplicate service control grant");
                }
                current.control_grants.push(value);
            }
            "service_grant" => {
                let (rights, target) = value
                    .split_once(' ')
                    .ok_or("service grant needs mask and context")?;
                let rights = rights
                    .parse::<u32>()
                    .map_err(|_| "invalid service rights")?;
                if rights == 0
                    || rights & !bndr_sm::service_authority::ALL != 0
                    || target.len() > 160
                    || !target.starts_with("u:")
                    || !target
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_:,.".contains(&b))
                    || current.service_grants.len() >= MAX_SERVICE_GRANTS
                    || current.service_grants.iter().any(|g| g.target == target)
                {
                    return Err("invalid or duplicate service grant");
                }
                current
                    .service_grants
                    .push(bndr_sm::service_authority::Grant { target, rights });
            }
            "property_grant" => {
                if !bndr_sm::service_authority::property_name(value)
                    || value.starts_with("ro.")
                    || current.property_grants.len() >= 16
                    || current.property_grants.contains(&value)
                {
                    return Err("invalid or duplicate property grant");
                }
                current.property_grants.push(value);
            }
            "env" => {
                let (name, _) = value
                    .split_once('=')
                    .ok_or("environment needs NAME=value")?;
                if name.is_empty()
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    || current
                        .environment
                        .iter()
                        .any(|old| old.split_once('=').unwrap().0 == name)
                {
                    return Err("invalid or duplicate environment name");
                }
                current.environment.push(value);
            }
            "binder_managers" => {
                let mask = value
                    .parse::<u8>()
                    .map_err(|_| "invalid Binder domain mask")?;
                if domains_seen || mask & !7 != 0 {
                    return Err("duplicate or invalid Binder domain mask");
                }
                domains_seen = true;
                current.manager_domains = mask;
            }
            "uid" | "gid" => {
                let number = value.parse::<u32>().map_err(|_| "invalid credential")?;
                let seen = if key == "uid" {
                    &mut uid_seen
                } else {
                    &mut gid_seen
                };
                if *seen || number == u32::MAX {
                    return Err("duplicate or invalid credential");
                }
                *seen = true;
                if key == "uid" {
                    current.credentials.uid = number;
                } else {
                    current.credentials.gid = number;
                }
            }
            _ => return Err("unknown launch configuration field"),
        }
        if current.arguments.len() > 32 || current.environment.len() > 32 {
            return Err("too many Linux launch entries");
        }
    }
    validate(&current)?;
    profiles.push(current);
    Ok(profiles)
}

fn validate(profile: &Parsed<'_>) -> Result<(), &'static str> {
    if profile.arguments.first().copied() != Some("/apex/com.android.runtime/bin/linker64") {
        return Err("first argument must select the embedded interpreter");
    }
    let executable = profile.arguments.get(1).ok_or("missing executable")?;
    if !executable.starts_with('/')
        || executable
            .split('/')
            .skip(1)
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err("second argument must be a canonical absolute executable path");
    }
    if profile.data_package.is_some()
        && (profile.credentials != Credentials::APPLICATION
            || profile.manager_domains != 0
            || profile.device_grants != 0
            || *executable != "/system/bin/app_process64"
            || !profile.arguments.contains(&"android.app.ActivityThread"))
    {
        return Err("private data requires an unprivileged application launch");
    }
    let bytes = (1 + profile.arguments.len() + 1 + profile.environment.len() + 1 + 18 * 2) * 8
        + profile
            .arguments
            .iter()
            .chain(&profile.environment)
            .map(|s| s.len() + 1)
            .sum::<usize>()
        + 31;
    if bytes > 4096 {
        return Err("Linux launch configuration exceeds one stack page");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    const BASE: &str =
        "arg=/apex/com.android.runtime/bin/linker64\narg=/system/bin/service\nenv=LANG=C\n";
    #[test]
    fn profiles_keep_arguments_credentials_and_authority_separate() {
        let text = format!(
            "profile=0\nuid=1000\ngid=1000\nbinder_managers=1\n{BASE}profile=1\nbinder_managers=0\n{BASE}arg=client\n"
        );
        let p = parse(&text).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0].credentials,
            Credentials {
                uid: 1000,
                gid: 1000
            }
        );
        assert_eq!(p[1].credentials, Credentials::APPLICATION);
        assert_eq!((p[0].manager_domains, p[1].manager_domains), (1, 0));
        assert_eq!(p[0].arguments.len(), 2);
        assert_eq!(p[1].arguments[2], "client");
        assert_eq!(
            parse(BASE).unwrap()[0].credentials,
            Credentials::APPLICATION
        );
        assert_eq!(profile_index(1 << PROFILE_SHIFT, true, 2), Some(1));
        for (flags, linux, count) in [
            (1, true, 2),
            (1 << PROFILE_SHIFT, false, 2),
            (2 << PROFILE_SHIFT, true, 2),
        ] {
            assert_eq!(profile_index(flags, linux, count), None);
        }
    }
    #[test]
    fn invalid_profiles_fail_before_publication() {
        for tail in [
            "uid=1\nuid=2\n",
            "gid=4294967295\n",
            "binder_managers=8\n",
            "env=LANG=D\n",
            "env==empty\n",
            "profile=2\n",
            "arg=bad\0value\n",
        ] {
            assert!(parse(&format!("{BASE}{tail}")).is_err());
        }
        assert!(
            parse("arg=/apex/com.android.runtime/bin/linker64\narg=/system/../secret\n").is_err()
        );
        assert!(parse(&format!("{BASE}arg={}\n", "x".repeat(4096))).is_err());
        let mut text = alloc::string::String::new();
        for index in 0..=MAX_PROFILES {
            text += &format!("profile={index}\n{BASE}");
        }
        assert!(parse(&text).is_err());
    }
    #[test]
    fn grants_are_bounded_explicit_and_never_implied_by_uid() {
        let text = format!(
            "{BASE}uid=1000\nservice_grant=2 u:object_r:service_manager_service:s0\nproperty_grant=servicemanager.ready\n"
        );
        let p = parse(&text).unwrap();
        assert_eq!(p[0].service_grants[0].rights, 2);
        assert_eq!(p[0].property_grants, ["servicemanager.ready"]);
        assert!(
            parse(&format!("{BASE}uid=0\n")).unwrap()[0]
                .service_grants
                .is_empty()
        );
        for field in [
            "service_grant=8 u:r:invalid:s0\n",
            "service_grant=1 invalid\n",
            "property_grant=ro.secret\n",
            "property_grant=a..b\n",
            "property_grant=servicemanager.ready\n",
        ] {
            assert!(parse(&format!("{text}{field}")).is_err());
        }
    }
    #[test]
    fn service_grants_are_bounded_per_profile() {
        let mut text = format!("{BASE}uid=1001\n");
        for i in 0..MAX_SERVICE_GRANTS {
            text.push_str(&format!("service_grant=2 u:object_r:service_{i}:s0\n"));
        }
        assert_eq!(
            parse(&text).unwrap()[0].service_grants.len(),
            MAX_SERVICE_GRANTS
        );
        text.push_str("service_grant=2 u:object_r:overflow:s0\n");
        assert_eq!(
            parse(&text).err(),
            Some("invalid or duplicate service grant")
        );
    }

    #[test]
    fn data_grant_requires_a_canonical_application_identity() {
        let text = "arg=/apex/com.android.runtime/bin/linker64\narg=/system/bin/app_process64\narg=android.app.ActivityThread\nbinder_managers=0\ndata_package=org.example\n";
        assert_eq!(parse(text).unwrap()[0].data_package, Some("org.example"));
        for bad in [
            "org",
            "org..bad",
            "../outside",
            "org.1demo",
            "org.demo/child",
            "org.demo-",
        ] {
            assert!(parse(&text.replace("org.example", bad)).is_err());
        }
        for extra in [
            "uid=1001",
            "gid=1000",
            "device_grant=scanout",
            "data_package=org.two",
        ] {
            assert!(parse(&format!("{text}{extra}")).is_err());
        }
        assert!(parse(&text.replace("android.app.ActivityThread", "PackageStage")).is_err());
    }

    #[test]
    fn device_grants_are_explicit_and_profile_local() {
        let text = format!(
            "profile=0\n{BASE}device_grant=scanout\ndevice_grant=pointer\nprofile=1\n{BASE}"
        );
        let profiles = parse(&text).unwrap();
        assert_eq!(profiles[0].device_grants, SCANOUT | POINTER);
        assert_eq!(profiles[1].device_grants, 0);
        for bad in ["scanout\ndevice_grant=scanout", "camera", "all"] {
            assert!(parse(&format!("{BASE}device_grant={bad}\n")).is_err());
        }
    }

    #[test]
    fn maintenance_grants_are_explicit_bounded_and_profile_local() {
        let target = "u:object_r:bndroid_runtime_service:s0";
        let text = format!(
            "profile=0\n{BASE}uid=0\nservice_grant=7 {target}\nprofile=1\n{BASE}control_grant={target}\n"
        );
        let p = parse(&text).unwrap();
        assert!(p[0].control_grants.is_empty());
        assert_eq!(p[1].control_grants, [target]);
        assert!(p[1].service_grants.is_empty());
        for field in [
            format!("control_grant={target}\n"),
            "control_grant=u:r:bndroid_profile_1:s0\n".into(),
            "control_grant=u:object_r:runtime:*\n".into(),
            "control_grant=u:object_r:runtime:s0 extra\n".into(),
        ] {
            assert!(parse(&format!("{text}{field}")).is_err());
        }
        let mut bounded = alloc::string::String::from(BASE);
        for i in 0..16 {
            bounded += &format!("control_grant=u:object_r:service_{i}:s0\n");
        }
        assert!(parse(&bounded).is_ok());
        bounded += &format!("control_grant={target}\n");
        assert!(parse(&bounded).is_err());
    }
}
