use super::*;
use serde_json::json;
fn parse(args: &[&str]) -> Result<Plan> {
    let values = std::iter::once("Bndroid.command")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    Options::try_parse_from(arguments(values))?.plan(false)
}
fn valid(args: &[&str], route: Route) -> Plan {
    let plan = parse(args).unwrap_or_else(|err| panic!("{args:?}: {err}"));
    assert_eq!(plan.route, route);
    if route == Route::Android {
        serde_json::from_value::<bndroid_tools::phone::Options>(serde_json::Value::Object(
            plan.args.clone(),
        ))
        .unwrap();
    }
    plan
}
fn invalid(args: &[&str]) {
    assert!(parse(args).is_err(), "{args:?}")
}
#[test]
fn qemu_window_only_accepts_desktop_or_one_local_apk() {
    let plan = |args: &[&str]| {
        QemuWindow::try_parse_from(args)
            .unwrap()
            .options()
            .plan(false)
            .unwrap()
    };
    let desktop = plan(&["qemu"]);
    assert_eq!(desktop.route, Route::Guest);
    assert_eq!(desktop.args["name"], "desktop");
    assert_eq!(desktop.args["locale"], "zh-CN");
    let app = plan(&["qemu", "下载/外部应用.apk", "--locale", "ja-JP"]);
    assert_eq!(app.route, Route::Guest);
    assert_eq!(app.args["name"], "apk");
    assert_eq!(app.args["locale"], "ja-JP");
    assert_eq!(app.args["apk"], "下载/外部应用.apk");
    assert!(QemuWindow::try_parse_from(["qemu", "--android"]).is_err());
    assert!(QemuWindow::try_parse_from(["qemu", "one.apk", "two.apk"]).is_err());
}

#[test]
fn shortcut_forwards_one_or_more_paths_in_order() {
    let shortcut = "--bndroid-sdk-shortcut";
    assert_eq!(valid(&[shortcut], Route::Android).args["phone"], true);
    let plan = valid(
        &[
            shortcut,
            "/tmp/one two.apk",
            "b.apks",
            "c.apkm",
            "--locale",
            "ko-KR",
            "--capture",
        ],
        Route::Android,
    );
    assert_eq!(plan.args["apk"], "/tmp/one two.apk");
    assert_eq!(plan.args["installs"], json!(["b.apks", "c.apkm"]));
    assert_eq!(plan.args["locale"], "ko-KR");
    assert_eq!(plan.args["keyboard"], true);
    assert!(plan.args.get("online").is_none());
    valid(&[shortcut, "--demo", "camera", "--capture"], Route::Android);
    valid(&[shortcut, "--demo", "reader"], Route::Android);
    valid(&[shortcut, "--demo", "postcards"], Route::Android);
    valid(&["--demo", "postcards"], Route::Postcards);
}
#[test]
fn modes_are_disjoint() {
    valid(&[], Route::Menu);
    valid(&["--android"], Route::Android);
    valid(&["--demo", "android"], Route::Android);
    valid(
        &["--android", "--apk", "x.apk", "--capture", "--settle", "0"],
        Route::Android,
    );
    valid(&["--demo", "notes"], Route::Guest);
    valid(&["--android", "--landscape", "--capture"], Route::Android);
    for args in [
        &["--install", "a"] as &[_],
        &["--online"],
        &["--android", "--check-home"],
        &["--android", "--demo", "pair"],
        &["--android", "--profile", "work"],
        &["--android", "--flow", "automatic.json"],
        &["--android", "--component", "pkg.Main"],
        &["--android", "--temporary-contacts"],
        &["--android", "--notifications"],
        &["--android", "--photo", "a", "--picker-file", "b"],
        &["--android", "--settle", "0"],
        &["--android", "--capture", "--settle", "NaN"],
        &["--android", "--capture", "--settle", "61"],
        &["--android", "--review", "one", "two", "three"],
        &["--landscape"],
        &["--android", "--check-home", "--capture", "--landscape"],
        &["--android", "--demo", "phone", "--landscape"],
        &["--inspect", "a", "--demo", "counter"],
        &["--guide", "--install", "x"],
        &["--check", "--capture"],
        &["--history", "--with-clock"],
    ] {
        invalid(args)
    }
}
#[test]
fn one_target_per_request() {
    valid(&["--android", "--open-file", "a.txt"], Route::Android);
    valid(
        &[
            "--android",
            "--share-text",
            "こんにちは",
            "--share-out",
            "folder",
        ],
        Route::Android,
    );
    valid(
        &["--android", "--apk", "x.apk", "--search", "Bndroid"],
        Route::Android,
    );
    for args in [
        &["--android", "--view", "https://example.test"] as &[_],
        &["--android", "--search", "search"],
        &["--android", "--mime-type", "image/png"],
        &["--android", "--share-text", "text", "--open-file", "file"],
        &[
            "--android",
            "--check-home",
            "--capture",
            "--share-text",
            "text",
        ],
        &["--android", "--share-out", "export", "--capture"],
        &[
            "--android",
            "--share-text",
            "hi",
            "--apk",
            "file.apk",
            "--flow",
            "f.json",
            "--capture",
        ],
        &[
            "--apk",
            "file.apk",
            "--share-text",
            "hi",
            "--open-file",
            "a",
        ],
        &["--apk", "a", "--pair-with", "b", "--pair-notes"],
    ] {
        invalid(args)
    }
}
#[test]
fn fixed_demos_disallow_external_inputs() {
    for demo in ["phone", "camera", "video", "reader"] {
        valid(
            &[
                "--android",
                "--demo",
                demo,
                "--locale",
                "ja-JP",
                "--capture",
            ],
            Route::Android,
        );
        for forbidden in [
            &["--online"] as &[_],
            &["--install", "x.apk"],
            &["--landscape"],
            &["--component", "x.y"],
            &["--open-file", "x"],
            &["--settle", "0"],
            &["--photo", "x"],
            &["--profile", "x"],
        ] {
            invalid(&[&["--android", "--demo", demo, "--capture"], forbidden].concat())
        }
    }
    valid(
        &["--demo", "phone", "--capture", "--check-home"],
        Route::Android,
    );
    invalid(&["--demo", "phone", "--check-home"]);
    invalid(&["--android", "--demo", "reader", "--check-home", "--capture"]);
    valid(
        &[
            "--demo",
            "camera",
            "--share-out",
            "/chosen",
            "--camera-poster",
            "/poster.jpg",
        ],
        Route::Android,
    );
    invalid(&["--demo", "camera", "--share-out", "/target", "--capture"]);
    invalid(&["--demo", "video", "--camera"]);
}
#[test]
fn guest_arguments_are_preserved() {
    let plan = valid(
        &[
            "--apk",
            "local.apk",
            "--tcp",
            "site.test:80",
            "--tcp",
            "site.test:443",
            "--photo",
            "x",
            "--photo",
            "y",
        ],
        Route::Guest,
    );
    assert_eq!(plan.args["tcp"], json!(["site.test:80", "site.test:443"]));
    assert_eq!(plan.args["photos"], json!(["x", "y"]));
    assert_eq!(plan.args["name"], "apk");
    assert!(plan.args.get("interactive").is_none());
    valid(
        &[
            "--suite",
            "--with-clock",
            "--with-bill",
            "--with-address",
            "--with-opencalc",
            "--with-contacts",
        ],
        Route::Guest,
    );
    valid(&["--review", "a", "b", "c"], Route::Review);
    valid(
        &["--demo", "edit", "--save-to", "dir", "--capture"],
        Route::Guest,
    );
    valid(
        &[
            "--apk",
            "one",
            "--pair-notes",
            "--send-to-notes",
            "share",
            "--open-file",
            "image.jpg",
            "--capture",
        ],
        Route::Guest,
    );
    invalid(&["--demo", "notes", "--pair-notes"]);
    invalid(&["--demo", "notes", "--settle", "0", "--capture"]);
    invalid(&["--demo", "notes", "--locale", "en"]);
    invalid(&["--suite", "--tcp", "site.test:80"]);
    invalid(&["--review", "a", "b"]);
}

#[test]
fn one_or_many_attachments_are_a_single_android_action() {
    let plan = valid(
        &[
            "--android",
            "--share-file",
            "one.txt",
            "--share-file",
            "my file.webp",
            "--capture",
        ],
        Route::Android,
    );
    assert_eq!(plan.args["share_file"], json!(["one.txt", "my file.webp"]));
    for args in [
        &["--share-file", "x"] as &[_],
        &["--android", "--share-file", "x", "--share-text", "a"],
        &["--android", "--share-file", "x", "--open-file", "a"],
        &[
            "--android",
            "--share-file",
            "x",
            "--mime-type",
            "text/plain",
        ],
        &[
            "--android",
            "--share-file",
            "x",
            "--capture",
            "--check-home",
        ],
        &["--android", "--share-file", "x", "--demo", "phone"],
        &[
            "--android",
            "--share-file",
            "x",
            "--view",
            "https://example.org",
            "--apk",
            "a.apk",
        ],
    ] {
        invalid(args)
    }
    let mut over = vec!["--android"];
    for _ in 0..9 {
        over.extend(["--share-file", "x"])
    }
    invalid(&over);
}

#[test]
fn usb_inventory_build_and_simulator_are_distinct_modes() {
    valid(&["--device-check"], Route::DeviceCheck);
    valid(&["--device-kit"], Route::DeviceKit);
    for flag in ["--device-check", "--device-kit"] {
        invalid(&[flag, "--android"]);
        invalid(&[flag, "--apk", "clock.apk"]);
        invalid(&[flag, "--capture"]);
        invalid(&[flag, "--locale", "en-US"]);
    }
    invalid(&["--device-check", "--device-kit"]);
    let sim = valid(
        &["--demo", "hardware", "--locale", "ko-KR", "--capture"],
        Route::Android,
    );
    assert_eq!(sim.args["hardware"], true);
    assert_eq!(sim.args["capture"], true);
    for mode in ["--online", "--camera", "--check-home"] {
        invalid(&["--demo", "hardware", mode]);
    }
    invalid(&["--demo", "hardware", "--install", "other.apk"]);
}

#[test]
fn pinned_app_interactions_require_isolated_portrait_capture() {
    for sdk in [false, true] {
        let mut args = vec!["--exercise", "--apk", "input.apk", "--capture"];
        if sdk {
            args.push("--android")
        }
        let plan = valid(&args, if sdk { Route::Android } else { Route::Guest });
        assert_eq!(plan.args["locale"], "en-US");
        assert_eq!(plan.args["exercise"], true);
        let clock = valid(
            &[args.clone(), vec!["--notifications"]].concat(),
            if sdk { Route::Android } else { Route::Guest },
        );
        assert_eq!(clock.args["notifications"], true);
        for other in [
            vec!["--online"],
            vec!["--flow", "other.json"],
            vec!["--locale", "ko-KR"],
            vec!["--landscape"],
            vec!["--share-text", "hello"],
            vec!["--install", "a.apk"],
        ] {
            invalid(&[args.clone(), other].concat());
        }
    }
    invalid(&["--exercise", "--apk", "input.apk"]);
    invalid(&["--exercise", "--capture"]);
}
