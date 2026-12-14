#!/usr/bin/env python3
"""Package verified local ART inputs and an owned DEX program for Bndroid."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import tarfile
import zipfile

from android_properties import encode_properties, runtime_properties, session_locale, session_timezone
from android_apk_input import archive_capacity, include_apk
from android_aconfig import DESTINATIONS, install as install_flags, prepare as prepare_flags
import android_cacerts as trust
from android_framework_inputs import (activitythread_inputs_complete, apk_inputs_complete, APK_INPUTS, SERVICE_JARS,
                                     framework_inputs_complete, service_inputs_complete)


def public_libraries(inputs, bind_apk):
    # Keep the APK class loader's public NDK surface separate from the
    # Framework's private implementation dependencies and the probe profiles.
    names = ["libc.so", "libdl.so", "libm.so", "liblog.so", "libz.so"]
    if bind_apk:
        for name in ("libandroid.so", "libjnigraphics.so", "libstdc++.so", "libnativewindow.so", "libEGL.so",
                     "libGLESv1_CM.so", "libGLESv2.so", "libGLESv3.so"):
            if "system/lib64/" + name not in inputs:
                raise ValueError("Missing verified Android NDK library " + name)
            names.append(name)
    return ("\n".join(names) + "\n").encode("ascii")


def service_profiles(mode, package=None):
    manager = "u:object_r:service_manager_service:s0"
    runtime = "u:object_r:bndroid_runtime_service:s0"
    profiles = [dict(uid=1000, executable="servicemanager", args=[], binder_managers=1,
                     service_grants=[(3, manager), (4, "u:r:bndroid_profile_0:s0")],
                     property_grants=["servicemanager.ready"], control_grants=[])]
    if mode in ("framework-activitythread", "framework-apk"):
        activity = "u:object_r:activity_service:s0"
        control = "u:object_r:bndroid_application_service:s0"
        profiles += [dict(uid=1001, executable="bndroid-app-manager", args=["10000", "2", "1", "--exit-on-death"], binder_managers=0,
                          service_grants=[(2, manager), (3, activity), (3, control)], property_grants=["bndroid.application.ready"], control_grants=[]),
                     dict(uid=10000, executable="app_process64", args=[], binder_managers=0,
                          service_grants=[(2, manager), (2, activity)], property_grants=[], control_grants=[]),
                     dict(uid=1002, executable="activitythread-client", args=[], binder_managers=0,
                          service_grants=[(2, manager), (2, activity), (2, control)], property_grants=[], control_grants=[])]
        if mode == "framework-apk":
            if not package:
                raise ValueError("Missing APK admission receipt")
            pm = "u:object_r:package_service:s0"
            permission = "u:object_r:permissionmgr_service:s0"
            profiles[1]["args"] += [str(package[key]) for key in ("package", "launcher", "sha256", "target", "version")]
            user = "u:object_r:user_service:s0"
            profiles[1]["service_grants"] += [(3, pm), (3, permission), (3, user)]
            profiles[2]["service_grants"] += [(2, pm), (2, permission), (2, user)]
            for service in ("connectivity", "netstats", "appops", "legacy_permission", "clipboard",
                            "notification", "content", "alarm", "power", "thermal", "jobscheduler", "shortcut",
                            "mount", "batterystats", "batteryproperties", "account", "crossprofileapps",
                            "restrictions", "uimode", "appwidget", "role", "textservices", "uri_grants"):
                context = f"u:object_r:{service}_service:s0"
                profiles[1]["service_grants"].append((3, context))
                profiles[2]["service_grants"].append((2, context))
            profiles[2]["data_package"] = package["package"]
            profiles[3]["args"] = ["--bound"]
            if package.get("activity"):
                screen = package.get("screen")
                profiles[1]["args"].append("--screen" if screen else "--activity")
                profiles[3]["args"] = ["--" + screen if screen else "--activity"]
                if screen:
                    tasks = "u:object_r:activity_task_service:s0"
                    profiles[1]["service_grants"].append((3, tasks))
                    profiles[2]["service_grants"].append((2, tasks))
                    devices = "u:object_r:input_service:s0"
                    profiles[1]["service_grants"].append((3, devices))
                    profiles[2]["service_grants"].append((2, devices))
                    ime = "u:object_r:input_method_service:s0"
                    profiles[1]["service_grants"].append((3, ime))
                    profiles[2]["service_grants"].append((2, ime))
                    profiles[3]["device_grants"] = ["scanout", "pointer", "keyboard"]
                    profiles[3]["service_grants"].append((3, "u:object_r:bndroid_preview_service:s0"))
                    profiles[1]["service_grants"].append((2, "u:object_r:bndroid_preview_service:s0"))
                for service in ("window", "display"):
                    context = f"u:object_r:{service}_service:s0"
                    profiles[1]["service_grants"].append((3, context))
                    profiles[2]["service_grants"].append((2, context))
            profiles.append(dict(uid=1003, executable="app_process64", args=[], binder_managers=0,
                                 service_grants=[(2, manager), (2, control), (2, permission)],
                                 property_grants=[], control_grants=[]))
    elif mode in ("framework-bridge", "framework-client"):
        profiles += [dict(uid=1001, executable="bndroid-runtime-service", args=[], binder_managers=0,
                          service_grants=[(2, manager), (3, runtime)], property_grants=[], control_grants=[]),
                     dict(uid=10000, executable="service-bridge-client", args=["client"], binder_managers=0,
                          service_grants=[(2, manager), (2, runtime)], property_grants=["bndroid.runtime.client_ready"], control_grants=[]),
                     dict(uid=1002, executable="service-bridge-client", args=["controller"], binder_managers=0,
                          service_grants=[(2, manager), (2, runtime)], property_grants=[], control_grants=[runtime])]
        if mode == "framework-client":
            profiles[2].update(executable="app_process64", args=[])
            profiles[3]["args"] = ["framework-controller"]
    else:
        profiles.append(dict(uid=10000, executable="launch-probe", args=["lookup" if mode == "framework-services" else "app"],
                             binder_managers=0, service_grants=[(2, manager)], property_grants=[], control_grants=[]))
        if mode == "framework-identities":
            profiles[0].update(executable="launch-probe", args=["system"])
    for index, profile in enumerate(profiles):
        profile.update(index=index, gid=profile["uid"], executable="/system/bin/" + profile["executable"])
    return profiles


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", required=True, type=Path)
    parser.add_argument("--dex", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--mode", choices=("java", "managed", "memory", "memfd", "binder", "poll", "properties", "help", "framework", "framework-help", "framework-identities", "framework-services", "framework-bridge", "framework-client", "framework-activitythread", "framework-apk", "signals", "signal-bad-frame", "signal-bad-pc", "signal-bad-fp", "signal-default", "signal-guard"), default="java")
    args = parser.parse_args()
    provenance = json.loads((args.runtime / "art-provenance.json").read_text())
    framework = args.mode.startswith("framework")
    if framework and "framework" not in provenance:
        raise SystemExit("Framework mode requires inputs extracted with --include-framework")
    if framework and not framework_inputs_complete(provenance):
        raise SystemExit("Framework metadata/JNI inputs are incomplete; re-run extraction with --resume-framework --include-framework")
    bridge = args.mode in ("framework-bridge", "framework-client")
    bind_apk = args.mode == "framework-apk"
    activity_thread = args.mode == "framework-activitythread" or bind_apk
    service_mode = activity_thread or bridge or args.mode in ("framework-identities", "framework-services")
    if service_mode and not service_inputs_complete(provenance):
        raise SystemExit("Service mode requires verified inputs from extract-android-services.py")
    if activity_thread and not activitythread_inputs_complete(provenance):
        raise SystemExit("ActivityThread requires verified JNI inputs from extract-activitythread-inputs.py")
    mapped = bind_apk and bool(os.environ.get("BNDROID_APK_TCP"))
    if bind_apk and not apk_inputs_complete(provenance, mapped=mapped):
        raise SystemExit("Run extract-activitythread-inputs.py --include-apk first")
    package = None
    if activity_thread:
        contract = json.loads((args.dex.parent / "activitythread-contract.json").read_text())
        required = SERVICE_JARS
        if (contract["sha256"] != provenance["files"][required[0]]["sha256"]
                or contract.get("sources") != {path: provenance["files"][path]["sha256"] for path in required}):
            raise SystemExit("ActivityThread contract differs from frozen Framework")
    inputs = {}
    owned_inputs = {}
    for name, receipt in provenance["files"].items():
        path = PurePosixPath(name)
        if not name.startswith("/") or ".." in path.parts or str(path) != name:
            raise SystemExit(f"Noncanonical input path: {name}")
        if name.startswith(trust.PREFIX) and not mapped:
            continue
        data = (args.runtime / "root" / name.lstrip("/")).read_bytes()
        if len(data) != receipt["size"] or hashlib.sha256(data).hexdigest() != receipt["sha256"]:
            raise SystemExit(f"Runtime input changed since extraction: {name}")
        if bind_apk or name not in APK_INPUTS:
            destination = DESTINATIONS.get(name, name.lstrip("/"))
            if destination in inputs:
                raise SystemExit("Duplicate guest file " + destination)
            inputs[destination] = data
    for name, receipt in provenance["source"]["files"].items():
        data = (args.runtime / name).read_bytes()
        if len(data) != receipt["size"] or hashlib.sha256(data).hexdigest() != receipt["sha256"]:
            raise SystemExit(f"Bionic input changed since extraction: {name}")
    # Use the source linker's real namespace policy. Old extraction receipts
    # must be refreshed: an unverified config or global LD_LIBRARY_PATH would
    # silently change which copies of APEX/platform libraries get loaded.
    metadata = [("ld.config.txt", "linkerconfig/ld.config.txt"),
                ("ld.art.config.txt", "linkerconfig/com.android.art/ld.config.txt")]
    if framework:
        metadata.append(("apex-info-list.xml", "apex/apex-info-list.xml"))
    for name, destination in metadata:
        receipt = provenance.get("metadata_files", {}).get(name)
        if receipt is None or receipt["path"] != "/" + destination:
            raise SystemExit("Re-extract ART inputs with namespace metadata using --include-art")
        data = (args.runtime / name).read_bytes()
        if len(data) != receipt["size"] or hashlib.sha256(data).hexdigest() != receipt["sha256"]:
            raise SystemExit(f"Linker configuration changed since extraction: {name}")
        inputs[destination] = data
    # System search paths reach the exact same Bionic files as the runtime APEX.
    # Resolve aliases inside the guest catalog, retaining canonical inode/path.
    aliases = {"system/lib64/" + name: "/apex/com.android.runtime/lib64/bionic/" + name
               for name in ("libc.so", "libm.so", "libdl.so", "libdl_android.so")}
    for name, destination in aliases.items():
        if destination.lstrip("/") not in inputs:
            raise SystemExit(f"Missing Bionic alias target: {destination}")
        if name in inputs:
            if inputs.pop(name) != inputs[destination.lstrip("/")]:
                raise SystemExit(f"Bionic alias differs from canonical input: {name}")
    if not activity_thread:
        dex = args.dex
        if framework:
            dex = args.dex.parent / ("framework-service.dex" if args.mode == "framework-client" else "framework.dex")
        inputs["system/framework/bndroid-probe.dex"] = dex.read_bytes()
    if framework or args.mode == "properties":
        properties = runtime_properties(provenance["source"])
        if service_mode:
            properties.update({"ro.property_service.version": "2", "servicemanager.ready": ""})
        mutable = ["servicemanager.ready"] if service_mode else []
        if bridge:
            properties["bndroid.runtime.client_ready"] = ""
            mutable.append("bndroid.runtime.client_ready")
        if activity_thread:
            properties["bndroid.application.ready"] = ""
            mutable.append("bndroid.application.ready")
        if bind_apk:
            properties["sys.use_memfd"] = "true"
            mutable.append("sys.use_memfd")  # no process has a write grant
            properties["ro.sf.lcd_density"] = "320"
            properties["persist.sys.timezone"] = session_timezone(
                inputs["apex/com.android.tzdata/etc/tz/tzdata"], os.environ.get("BNDROID_ANDROID_TIMEZONE"))
            properties["persist.sys.locale"] = session_locale()
            mutable.extend(["persist.sys.timezone", "persist.sys.locale"])  # no write grants
            if os.environ.get("BNDROID_APK_ACTIVITY") == "1":
                # This software display uses Choreographer's timed fallback
                # before SurfaceFlinger and a VSync source are available.
                properties["debug.choreographer.vsync"] = "false"
                mutable.append("debug.choreographer.vsync")
            if os.environ.get("BNDROID_APK_SCREEN"):
                # AndroidRuntime appends its own -Xmx after the arguments from
                # app_process. Its default of 16m otherwise wins. Both VMs
                # share this read-only ceiling, and never run concurrently.
                properties["dalvik.vm.heapsize"] = "40m"
                mutable.append("dalvik.vm.heapsize")  # no write grant
        inputs["dev/__properties__"] = encode_properties(properties, mutable=mutable)
    if args.mode == "memfd":
        inputs["system/bin/memfd-probe"] = (args.dex.parent / "memfd-probe").read_bytes()
    if args.mode == "binder":
        inputs["system/bin/binder-probe"] = (args.dex.parent / "binder-probe").read_bytes()
    if args.mode == "poll":
        inputs["system/bin/poll-probe"] = (args.dex.parent / "poll-probe").read_bytes()
    if service_mode and not bridge and not activity_thread:
        inputs["system/bin/launch-probe"] = (args.dex.parent / "launch-probe").read_bytes()
    if bridge or activity_thread:
        for name in (("bndroid-app-manager", "activitythread-client") if activity_thread else ("bndroid-runtime-service", "service-bridge-client")):
            inputs["system/bin/" + name] = (args.dex.parent / name).read_bytes()
            owned_inputs["/system/bin/" + name] = hashlib.sha256(inputs["system/bin/" + name]).hexdigest()
        overlay = "product/etc/selinux/product_service_contexts"
        if overlay in inputs:
            raise SystemExit("Owned service-context overlay must not replace a verified source input")
        inputs[overlay] = (b"bndroid.application u:object_r:bndroid_application_service:s0\n" if activity_thread else b"bndroid.runtime u:object_r:bndroid_runtime_service:s0\n")
        if bind_apk and os.environ.get("BNDROID_APK_SCREEN"):
            inputs[overlay] += b"bndroid.preview u:object_r:bndroid_preview_service:s0\n"
        owned_inputs["/" + overlay] = hashlib.sha256(inputs[overlay]).hexdigest()
    if args.mode == "properties":
        inputs["system/bin/properties-probe"] = (args.dex.parent / "properties-probe").read_bytes()
    if args.mode == "managed":
        inputs["system/framework/bndroid-probe.dex"] = (args.dex.parent / "managed.dex").read_bytes()
        inputs["system/lib64/libbndroidjni.so"] = (args.dex.parent / "libbndroidjni.so").read_bytes()
        inputs["data/app/bndroid.runtime/base.apk"] = (args.dex.parent / "managed.apk").read_bytes()
    public = "system/etc/public.libraries.txt"
    if public in inputs:
        raise SystemExit("Refusing to replace a verified native library policy")
    inputs[public] = public_libraries(inputs, bind_apk)
    if bind_apk:
        owned_inputs["/" + public] = hashlib.sha256(inputs[public]).hexdigest()
    if args.mode == "memory":
        inputs["system/bin/art-memory-probe"] = (args.dex.parent / "memory-probe").read_bytes()
    if args.mode.startswith("signal"):
        inputs["system/bin/art-signals-probe"] = (args.dex.parent / "signals-probe").read_bytes()
    selected_dex = inputs.get("system/framework/bndroid-probe.dex")
    if not activity_thread and not selected_dex.startswith(b"dex\n"):
        raise SystemExit("Expected a standard DEX input")
    if args.mode == "managed":
        with zipfile.ZipFile(io.BytesIO(inputs["data/app/bndroid.runtime/base.apk"])) as apk:
            if apk.testzip() or len(apk.namelist()) != len(set(apk.namelist())):
                raise SystemExit("Corrupt or duplicate APK input")
            if apk.read("classes.dex") != selected_dex or apk.read("lib/arm64-v8a/libbndroidjni.so") != inputs["system/lib64/libbndroidjni.so"]:
                raise SystemExit("APK payload differs from the owned DEX/JNI build")
        # The runtime must actually load DEX from the APK. There is no loose
        # managed DEX or extracted application library on its positive path.
        del inputs["system/framework/bndroid-probe.dex"]
    directories = ["data", "data/dalvik-cache", "system/etc", "apex/com.android.tzdata"]
    if bind_apk:
        # The staging library is a private Rust boot input, outside the
        # app's native library policy. Only parser profiles can open it.
        stage_path = "system/lib64/libbndroid_stage.so"
        stage = (args.dex.parent / "libbndroid_stage.so").read_bytes()
        if (stage_path in inputs or not stage.startswith(b"\x7fELF\x02\x01")
                or stage[16:20] != b"\x03\x00\xb7\x00"):
            raise ValueError("Missing or invalid AArch64 package stage")
        inputs[stage_path] = stage
        owned_inputs["/" + stage_path] = hashlib.sha256(stage).hexdigest()
        factory = prepare_flags(inputs)
        package = include_apk(inputs, args.dex.parent, contract, properties["persist.sys.timezone"],
                              properties["persist.sys.locale"], defaults=factory.defaults)
        if os.environ.get("BNDROID_APK_PAIR"):
            from android_pair import install_peer
            install_peer(inputs, package, directories, args.dex.parent, contract, provenance, factory)
        install_flags(inputs, package, provenance, factory)
        if mapped:
            package["cacerts"] = trust.facts(provenance)
        trust.check_source(provenance, package)
        # The application gets a process-owned temporary volume. No writable
        # paths or private package directories are published in the archive.
        directories += ["data/user/0", "data/user_de/0", "data/data"]
        directories += ["data/app/" + package["package"] + "/lib/arm64"]
    file_count = len(inputs) + len(aliases) + len(directories)
    limit = 896 if mapped else 640 if bind_apk else 512 if framework else 128
    if file_count + (24 if framework else 11) > limit:
        raise SystemExit("Rootfs exceeds catalog capacity")
    if any(len(name.encode()) > 100 for name in (*inputs, *aliases, *directories)):
        raise SystemExit("Runtime input exceeds the supported USTAR path field")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(args.output, "w", format=tarfile.USTAR_FORMAT) as archive:
        for name, data in sorted(inputs.items()):
            entry = tarfile.TarInfo(name)
            entry.size = len(data)
            entry.mode = 0o444 if name.startswith(("metadata/aconfig/", trust.PREFIX[1:],
                                                  "storage/emulated/0/Pictures/Bndroid/", "system/etc/bndroid-pick-",
                                                  "system/etc/bndroid-obb-", "system/etc/bndroid-document.bin")) else 0o555
            archive.addfile(entry, io.BytesIO(data))
        for name, destination in sorted(aliases.items()):
            entry = tarfile.TarInfo(name)
            entry.type, entry.mode, entry.linkname = tarfile.SYMTYPE, 0o777, destination
            archive.addfile(entry)
        for name in directories:
            entry = tarfile.TarInfo(name)
            entry.type, entry.mode = tarfile.DIRTYPE, 0o555
            archive.addfile(entry)
    try:
        capacity = archive_capacity(args.output.stat().st_size, framework=framework, apk=bind_apk)
    except ValueError as error:
        raise SystemExit(str(error)) from error
    jars = ["/apex/com.android.art/javalib/" + name + ".jar" for name in
            ("core-oj", "core-libart", "okhttp", "bouncycastle", "apache-xml")]
    jars.append("/apex/com.android.i18n/javalib/core-icu4j.jar")
    arguments = ["/apex/com.android.runtime/bin/linker64", "/apex/com.android.art/bin/dalvikvm64"]
    arguments += ["-help"] if args.mode == "help" else ["-Xint", "-Xusejit:false", "-Xms4m", "-Xmx16m", "-Xnoimage-dex2oat", "-Xbootclasspath:" + ":".join(jars), "-cp", "/system/framework/bndroid-probe.dex", "Main"]
    if args.mode == "managed":
        arguments[-1] = "ManagedMain"
        arguments[-2] = "/data/app/bndroid.runtime/base.apk"
        arguments.insert(2, "-Djava.library.path=/data/app/bndroid.runtime/base.apk!/lib/arm64-v8a")
    if args.mode == "memory":
        arguments = [arguments[0], "/system/bin/art-memory-probe"]
    if args.mode == "memfd":
        arguments = [arguments[0], "/system/bin/memfd-probe"]
    if args.mode == "binder":
        arguments = [arguments[0], "/system/bin/binder-probe"]
    if args.mode == "poll":
        arguments = [arguments[0], "/system/bin/poll-probe"]
    if args.mode == "properties":
        arguments = [arguments[0], "/system/bin/properties-probe"]
    if args.mode.startswith("signal"):
        arguments = [arguments[0], "/system/bin/art-signals-probe", args.mode]
    environment = ["LANG=C", "ANDROID_ROOT=/system", "ANDROID_ART_ROOT=/apex/com.android.art",
                   "ANDROID_I18N_ROOT=/apex/com.android.i18n", "ANDROID_TZDATA_ROOT=/apex/com.android.tzdata",
                   "ANDROID_DATA=/data"]
    if framework:
        compiler_classpath = provenance["environment"]["DEX2OATBOOTCLASSPATH"]
        if any(path not in provenance["framework"]["bootclasspath"] for path in compiler_classpath.split(":")):
            raise SystemExit("Compiler boot classpath must use the verified source boot jars")
        arguments = [arguments[0], "/system/bin/app_process64"]
        arguments += ["-help"] if args.mode == "framework-help" else ["-Xint", "-Xusejit:false", "-Xms4m", "-Xmx16m", "-Xnoimage-dex2oat"]
        arguments += ["/system/bin", "--application", "--nice-name=bndroid.framework", "FrameworkMain"]
        if args.mode == "framework-client":
            arguments[-1] = "FrameworkServiceMain"
        elif activity_thread:
            arguments[-1] = "android.app.ActivityThread"
            arguments.append("seq=1")
        environment += ["BOOTCLASSPATH=" + ":".join(provenance["framework"]["bootclasspath"]),
                        "DEX2OATBOOTCLASSPATH=" + compiler_classpath]
        # ActivityThread is already a boot class. Putting framework.jar in the
        # application classpath makes ART extract its DEX a second time.
        if not activity_thread:
            environment.append("CLASSPATH=/system/framework/bndroid-probe.dex")
    reusable = bind_apk and os.environ.get("BNDROID_APK_STATIC_LAUNCH") != "1"
    launch = ["arg=" + s for s in arguments] + ["env=" + s for s in environment]
    if service_mode:
        launch = []
        profiles = service_profiles(args.mode, package)
        if args.mode == "framework-client" or activity_thread:
            profiles[2]["args"] = arguments[2:]
        if bind_apk:
            profiles[4]["args"] = arguments[2:-3] + ["PackageStage"]
            if package.get("screen"):
                # Keep process arguments consistent with the boot property.
                for index in (2, 4):
                    profiles[index]["args"] = [
                        "-Xmx" + properties["dalvik.vm.heapsize"] if arg == "-Xmx16m" else arg
                        for arg in profiles[index]["args"]]
            profiles[4]["classpath"] = "/system/p.dex"
        compiled = profiles
        if reusable:
            from android_boot import template
            compiled = template(profiles, package)
        for profile in compiled:
            launch += [f"profile={profile['index']}", f"uid={profile['uid']}", f"gid={profile['gid']}",
                       f"binder_managers={profile['binder_managers']}",
                       "arg=/apex/com.android.runtime/bin/linker64", "arg=" + profile["executable"]]
            launch += ["arg=" + arg for arg in profile["args"]]
            if profile.get("classpath"):
                launch.append("env=CLASSPATH=" + profile["classpath"])
            launch += [f"service_grant={rights} {target}" for rights, target in profile["service_grants"]]
            launch += ["property_grant=" + name for name in profile["property_grants"]]
            launch += ["control_grant=" + target for target in profile["control_grants"]]
            launch += ["device_grant=" + name for name in profile.get("device_grants", [])]
            if profile.get("data_package"):
                launch.append("data_package=" + profile["data_package"])
            launch += ["env=" + entry for entry in environment if profile["executable"] == "/system/bin/app_process64" or not entry.startswith(("CLASSPATH=", "BOOTCLASSPATH=", "DEX2OATBOOTCLASSPATH="))]
    manifest = ("\n".join(launch) + "\n").encode("utf-8")
    args.output.with_suffix(".launch").write_bytes(manifest)
    if reusable:
        from android_boot import digest, record
        identity = record(package)
        args.output.with_suffix(".identity").write_bytes(identity)
        package.update(boot_identity_sha256=digest(identity), launch_policy_sha256=digest(manifest))
        if "peer" in package:
            package["peer"]["boot_identity_sha256"] = digest(record(package["peer"]))
    with args.output.open("rb") as stream:
        rootfs_hash = hashlib.file_digest(stream, "sha256").hexdigest()
    receipt = {"source": provenance, "rootfs_sha256": rootfs_hash, "rootfs_capacity": capacity,
               "mode": args.mode,
               "files": file_count, "bytes": args.output.stat().st_size,
               "aliases": aliases, "namespace_mode": "verified source global and ART linker configuration"}
    if args.mode == "managed":
        receipt["apk_sha256"] = hashlib.sha256(inputs["data/app/bndroid.runtime/base.apk"]).hexdigest()
    if framework:
        receipt["entrypoint"] = "/system/bin/app_process64"
    if service_mode:
        receipt["entrypoint"] = profiles[0]["executable"]
        receipt["launch_profiles"] = profiles
    if selected_dex is not None:
        receipt["dex_sha256"] = hashlib.sha256(selected_dex).hexdigest()
    if owned_inputs:
        receipt["owned_inputs_sha256"] = owned_inputs
    if activity_thread:
        receipt["activitythread_contract"] = contract
        receipt["application_entry_class"] = "android.app.ActivityThread"
        receipt["apk_bound"] = False  # only guest completion can establish binding
        if bind_apk:
            receipt["package"] = package
            receipt["apk_sha256"] = package["sha256"]
    if framework or args.mode == "properties":
        receipt["boot_properties"] = properties
    args.output.with_suffix(".json").write_text(json.dumps(receipt, indent=2) + "\n")
    print(f"ART_ROOTFS_BUILD_OK files={receipt['files']} bytes={receipt['bytes']} path={args.output}")


if __name__ == "__main__":
    main()
