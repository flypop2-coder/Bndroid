"""Admission of local Android packages for the temporary Framework rootfs."""
import hashlib
import io
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

# The archive capacity check imports this file as scripts.android_apk_input.
if __package__:
    from . import android_expansion as expansion
    from . import android_package_set as packager
    from .android_splits import Split, split_metadata
else:
    import android_expansion as expansion
    import android_package_set as packager
    from android_splits import Split, split_metadata


def split_permissions(xml, defaults=None):
    """Parcel typed-list body for IPermissionManager.getSplitPermissions."""
    def string(value):
        if not re.fullmatch(r"[A-Za-z0-9_.]{1,255}", value):
            raise ValueError("Invalid platform permission name")
        data = value.encode("utf-16-le") + b"\0\0"
        return struct.pack("<i", len(value)) + data + b"\0" * (-len(data) % 4)

    entries = []
    for rule in ET.fromstring(xml).findall("split-permission"):
        # Preserve XML order for chained splits. Unknown flags cannot
        # opt the application into a new permission, even when inverted.
        flag = rule.get("featureFlag")
        if flag is not None:
            inverted = flag.startswith("!")
            key = flag[1:] if inverted else flag
            enabled = defaults.get(key) if defaults and key else None
            if enabled is None or enabled == inverted:
                continue
        children = [string(child.attrib["name"]) for child in rule.findall("new-permission")]
        threshold = int(rule.get("targetSdk", "10001"))
        if not children or not 0 < threshold <= 10001:
            raise ValueError("Malformed platform split permission")
        entries.append(struct.pack("<i", 1) + string(rule.attrib["name"]) +
                       struct.pack("<i", len(children)) + b"".join(children) + struct.pack("<i", threshold))
    data = struct.pack("<i", len(entries)) + b"".join(entries)
    if not entries or len(data) >= 65536:
        raise ValueError("Missing or oversized platform split permissions")
    return data


MIB = 1024 * 1024
MAX_APK_BYTES = 128 * MIB
MAX_UNPACKED = 384 * MIB
# Count both copies of libraries when the APK contains an uncompressed ELF.
MAX_INSTALLED = 160 * MIB
STANDARD_ROOTFS = 320 * MIB
LARGE_ROOTFS = 352 * MIB
EXPANDED_ROOTFS = 640 * MIB
COMPONENT = r"[A-Za-z_$][A-Za-z0-9_$]*(?:\.[A-Za-z_$][A-Za-z0-9_$]*)+"


def component_name(name):
    return len(name) <= 255 and bool(re.fullmatch(COMPONENT, name))


def package_metadata(badging):
    def match(pattern):
        found = re.findall(pattern, badging, re.MULTILINE)
        if len(found) != 1:
            raise ValueError("Expected one package, numeric SDK and exported launcher in the APK")
        return found[0]

    name, version = match(r"^package: name='([\w.]+)' versionCode='(\d+)'")
    target = int(match(r"^targetSdkVersion:'(\d+)'"))
    minimum = int(match(r"^(?:minSdkVersion|sdkVersion):'(\d+)'"))
    if (not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z][A-Za-z0-9_]*)+", name)
            or len(name) > 64
            or not 0 < minimum <= 36 or not 0 < target <= 36
            or int(version) >= 2**63 or re.search(r"^package: .* split='", badging, re.MULTILINE)):
        raise ValueError("APK requires an unsupported package name, component, SDK, version or split")
    return dict(package=name, target=target, minimum=minimum, version=int(version), uid=10000)


def manifest(badging, component=None):
    info = package_metadata(badging)
    # The guest always rechecks the actual binary manifest and exported MAIN
    # filter, including when the host selected an explicit component.
    launchers = re.findall(r"^launchable-activity: name='([^']+)'", badging, re.MULTILINE)
    launcher = component if component is not None else (launchers[0] if len(launchers) == 1 else "")
    if not component_name(launcher):
        raise ValueError("Expected a single launcher or an explicit MAIN component")
    info["launcher"] = launcher
    if component is not None:
        info["explicit_main"] = True
    return info


def archive_capacity(size, *, framework, apk):
    if apk and not framework:
        raise ValueError("APK requires the Framework runtime")
    if size < 0:
        raise ValueError("Invalid runtime archive size")
    limit = STANDARD_ROOTFS if framework else 96 * MIB
    if apk and size > limit:
        limit = LARGE_ROOTFS if size <= LARGE_ROOTFS else EXPANDED_ROOTFS
    if size > limit:
        raise ValueError("Rootfs exceeds the selected runtime profile's capacity")
    return limit


def installation_sizes(data, libraries, splits):
    """Account from the verified snapshots, never reopen caller paths."""
    blobs = [data] + [s.data for s in splits]
    packed = sum(map(len, blobs))
    native = sum(map(len, libraries.values()))
    unpacked = 0
    for blob in blobs:
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            unpacked += sum(entry.file_size for entry in archive.infolist())
    if packed > MAX_APK_BYTES:
        raise ValueError("APK exceeds the temporary rootfs budget")
    if unpacked > MAX_UNPACKED:
        raise ValueError("Uncompressed APK exceeds the session budget")
    if packed + native > MAX_INSTALLED:
        raise ValueError("APK and extracted libraries exceed the session budget")
    return dict(size=packed, native_bytes=native, unpacked_bytes=unpacked, installed_bytes=packed + native)


def verified_package(source, tools, *, locale="en-US", selection_info=None, expansion_data=None):
    """Adapt the verified Rust installation receipt to the in-memory guest image."""
    with tempfile.TemporaryDirectory(prefix="bndroid-apk-") as temporary:
        receipt = packager.stage(source, temporary, tools, locale, "guest", MAX_APK_BYTES, selection_info is not None)
        base = packager.read(receipt["base"])
        native = {name: packager.read(item) for name, item in receipt["libraries"].items()}
        listing = Path(receipt["listing"]).read_text()
        xml = Path(receipt["manifest"]).read_text()
        splits = [Split(item["name"], packager.read(item), item["kind"], item["parent"],
                        Path(item["manifest"]).read_text()) for item in receipt["parts"]]
        selected = receipt["selection"]
        if selection_info is not None:
            if selected:
                selection_info["device_set"] = dict(variant=selected["variant"], locale=locale,
                                                    selected=len(selected["paths"]), skipped=selected["skipped"])
            if receipt["expansions"]:
                selection_info["expansions"] = [{k: v for k, v in item.items() if k != "path"}
                                                 for item in receipt["expansions"]]
                if expansion_data is not None:
                    expansion_data.update({item["name"]: packager.read(item) for item in receipt["expansions"]})
        return base, native, receipt["signers"], listing, xml, splits


def include_apk(inputs, work, contract, timezone="UTC", locale="en-US", *, defaults=None, environ=None, uid=10000):
    env = os.environ if environ is None else environ
    sdk = Path(env.get("ANDROID_SDK_ROOT") or env.get("ANDROID_HOME")
               or Path.home() / "Library/Android/sdk")
    tools = sdk / "build-tools/36.1.0"
    local = env.get("BNDROID_APK")
    notes = env.get("BNDROID_APK_NOTES") == "1"
    if notes and (local or env.get("BNDROID_APK_NATIVE") == "1"):
        raise ValueError("Select one local APK, Notes or Counter")
    source = Path(local).expanduser() if local else work / ("notes.apk" if notes else "counter.apk")
    selection, blobs = {}, {}
    data, libraries, certificates, badging, xml, splits = verified_package(
        source, tools, locale=locale, selection_info=selection, expansion_data=blobs)
    records = selection.get("expansions")
    if blobs and (uid != 10000 or "BNDROID_APK_PROFILE" in env or "BNDROID_APK_PAIR" in env):
        raise ValueError("OBB 需要单应用临时会话。")
    if env.get("BNDROID_APK_OBB_SHA256") != (expansion.pin(records) if blobs else None):
        raise ValueError("OBB changed after inspection")
    checksum = hashlib.sha256(data).hexdigest()
    expected = env.get("BNDROID_APK_SHA256")
    if expected is not None and checksum != expected:
        raise ValueError("APK changed after inspection")
    info = manifest(badging, env.get("BNDROID_APK_COMPONENT"))
    info["uid"] = uid
    if "BNDROID_APK_PAIR" in env or uid == 10001:
        from android_pair import display_label
        info["pair_title"] = display_label(badging, locale, info["package"])
    metadata = split_metadata(checksum, xml, splits)
    members = metadata.get("split_apks") or metadata.get("configuration_splits", [])
    install = metadata.get("install_sha256", checksum)
    if env.get("BNDROID_APK_SET_SHA256", install) != install:
        raise ValueError("APK set changed after inspection")
    info["signer_sha256"] = ",".join(sorted(certificates))
    info.update(sha256=checksum, native=str(bool(libraries)).lower(), timezone=timezone, locale=locale,
                bind=contract["transactions"]["APPLICATION_BIND"])
    if env.get("BNDROID_APK_ACTIVITY") == "1":
        info.update(activity=True, transaction=contract["transactions"]["APPLICATION_TRANSACTION"])
        screen = env.get("BNDROID_APK_SCREEN")
        if screen:
            if screen not in ("--window", "--capture"):
                raise ValueError("Unknown APK preview mode")
            info.update(screen=screen[2:], input_devices=True, window_metrics=True)
    # Standalone input scripts can still exercise the original full display.
    # Every phone session uses the same status and navigation band geometry.
    if info.get("screen") and (info["screen"] == "window" or uid == 10001 or any(
            "BNDROID_APK_" + field in env for field in ("GESTURES", "PAIR", "HOME_CHECK",
                    "DOCUMENTS", "PICKER", "NOTIFICATIONS", "ALBUM"))):
        info["system_bars"] = 1
    if env.get("BNDROID_APK_TEMPORARY_CONTACTS") == "1":
        if not local or not info.get("screen"):
            raise ValueError("Temporary contacts require a local APK with a screen")
        if not re.search(r"^uses-permission: name='android\.permission\.READ_CONTACTS'", badging, re.M):
            raise ValueError("Temporary contacts require a declared READ_CONTACTS permission")
        info["temporary_contacts"] = 1
    if env.get("BNDROID_APK_SDK_CONTACTS") == "1":
        from android_contacts import eligible
        if not local or members or not eligible(info) or "BNDROID_APK_FLOW" in env:
            raise ValueError("Automatic navigation requires the frozen SDK Contacts Activity")
        info["contacts_demo"] = True
    if env.get("BNDROID_APK_SDK_CLOCK") == "1":
        from android_clock import eligible
        if not local or members or not eligible(info):
            raise ValueError("Automatic tab navigation requires the frozen SDK Clock Activity")
        info["clock_demo"] = True
    if env.get("BNDROID_APK_SDK_PAINT") == "1":
        from android_paint import COMPONENT, EXPECTED
        if (not local or members or info.get("screen") != "capture" or info["launcher"] != COMPONENT
                or info["sha256"] != EXPECTED or not info.get("explicit_main")):
            raise ValueError("Automatic tablet stroke requires the frozen SDK Paint Activity")
        info["paint_demo"] = True
    app = "data/app/" + info["package"]
    if "BNDROID_APK_ENTRY" in env:
        from android_entry import receipt, select
        from android_inspect import components
        if (not local and not notes) or not info.get("screen") or any(
                info.get(name + "_demo") for name in ("clock", "paint", "contacts")):
            raise ValueError("此运行模式不支持自定义启动请求。")
        wire = env["BNDROID_APK_ENTRY"]
        filters = {}
        _, issues = components(xml, info["package"], splits, filters=filters)
        if issues or select(filters, wire, info["launcher"]) != info["launcher"]:
            raise ValueError("安装时未确认所选启动入口。")
        info.pop("explicit_main", None)
        intent = receipt(wire)
    else:
        intent = None
    props = "".join(f"{k}={v}\n" for k, v in info.items())
    if intent:
        info["entry_intent"] = intent
        props += f"entry_wire={wire}\nentry_sha256={intent['sha256']}\n"
    if "BNDROID_APK_TCP" in env:
        from android_tcp import pinned, routes
        if (not local or not info.get("screen") or info.get("temporary_contacts") or
                not re.search(r"^uses-permission: name='android\.permission\.INTERNET'", badging, re.M)):
            raise ValueError("TCP 转发仅供声明 INTERNET 的本地窗口应用使用，不能同时导入通讯录。")
        info["tcp"] = pinned(env["BNDROID_APK_TCP"])
        info["network_api"] = 1
        # Only virtual addresses belong in the Android installation catalog.
        addresses = dict.fromkeys(r["address"] for r in routes(info["tcp"]))
        props += "tcp_addresses=" + ",".join(addresses) + "\n"
    document = note_digest = None
    if "BNDROID_APK_DOCUMENT" in env:
        from android_document import GUEST as DOCUMENT_PATH, note_text, snapshot
        if not intent or info.get("tcp"):
            raise ValueError("只读文件需要独立的本地启动请求，不能同时开启 TCP 转发。")
        document, details, properties = snapshot(env)
        if notes:
            note_digest = hashlib.sha256(note_text(document, details).encode()).hexdigest()
        info["document"] = details
        props += properties
    if "BNDROID_APK_READER_DEMO" in env:
        from android_reader import ACTIVITY, verify
        if not local or not info.get("screen") or not intent or info["launcher"] != ACTIVITY or members:
            raise ValueError("Invalid reader launch")
        verify(info["package"], install, certificates, info.get("document"))
        if info["screen"] == "capture":
            info["reader_demo"] = True
    if "BNDROID_APK_TEMPORARY_MEDIA" in env:
        from android_document import media_grants
        album = "BNDROID_APK_ALBUM" in env
        if not local or (document is None) != album:
            raise ValueError("临时媒体库需要本地 APK 和文件。")
        permissions = re.findall(r"^uses-permission: name='([A-Za-z0-9_.]{1,255})'", badging, re.M)
        if album:
            from android_album import permissions_for_album
            grants = permissions_for_album(permissions, info["target"])
        else:
            grants = media_grants(permissions, info["target"], details["mime"])
        if str(grants) != env["BNDROID_APK_TEMPORARY_MEDIA"]:
            raise ValueError("应用的媒体权限发生变化。")
        props += f"media_grants={grants}\n"
        info["media_grants"] = grants
    contact_data = None
    if "BNDROID_APK_VCARD" in env:
        from android_vcard import load, GUEST
        if not info.get("temporary_contacts"):
            raise ValueError("vCard import requires temporary contacts")
        contact_data, facts = load(Path(env["BNDROID_APK_VCARD"]))
        if facts["sha256"] != env.get("BNDROID_APK_VCARD_SHA256"):
            raise ValueError("名片内容已变化，已取消本次导入。")
        info["vcard"] = facts
        props += "vcard_sha256=" + facts["sha256"] + "\n"
        if env.get("BNDROID_APK_CONTACT_SEARCH") == "1":
            from android_contacts import EXAMPLE
            if not info.get("contacts_demo") or facts != EXAMPLE:
                raise ValueError("Automatic Contacts search requires the example cards")
            info.update(contact_search=True, contact_detail=True)
            props += "contact_search=1\n"
    if intent and contact_data:
        from android_contacts import card_capture
        if (card_capture(info) and not members and not info.get("contact_search")
                and "BNDROID_APK_FLOW" not in env):
            props += "contact_search=1\n"
    if members:
        info.update(metadata)
        props += f"split_count={len(members)}\ninstall_sha256={install}\n"
    if env.get("BNDROID_APK_NOTIFICATIONS") == "1":
        if (not (local or notes) or not info.get("screen") or not re.search(
                r"^uses-permission: name='android\.permission\.POST_NOTIFICATIONS'", badging, re.M)):
            raise ValueError("请确认应用在清单中声明了 POST_NOTIFICATIONS 权限。")
        props += "notifications=1\n"
        info["notifications"] = True
        if notes and info["screen"] == "capture":
            info["notification_demo"] = True
    if notes and env.get("BNDROID_APK_GESTURES") == "1" and info.get("screen") == "capture":
        info.update(gestures=True, home_check="draft")
    if env.get("BNDROID_APK_HOME_CHECK") == "1":
        if (not local or info.get("screen") != "capture" or any("BNDROID_APK_" + key in env for key in
                ("PROFILE", "TCP", "TEMPORARY_CONTACTS", "VCARD", "FLOW", "GESTURES", "SHARE_OUT",
                 "SDK_CONTACTS", "SDK_CLOCK", "SDK_PAINT"))):
            raise ValueError("Invalid Home capture request")
        info["home_check"] = "apk"
    editing = "BNDROID_APK_EDIT_COPY" in env
    if editing and (env["BNDROID_APK_EDIT_COPY"] != "1" or "BNDROID_APK_DOCUMENTS" not in env
                    or "BNDROID_APK_PICKER" not in env):
        raise ValueError("Invalid temporary document source")
    if "BNDROID_APK_DOCUMENTS" in env:
        save_to = env.get("BNDROID_APK_SAVE_TO") == "1"
        if (not local or not info.get("screen") or intent or save_to != ("BNDROID_APK_SHARE_OUT" in env)
                or any("BNDROID_APK_" + k in env for k in ("PROFILE", "FLOW", "TCP", "GESTURES", "HOME_CHECK",
                         "PAIR", "SHARE_ACTION", "TEMPORARY_CONTACTS", "TEMPORARY_MEDIA", "VCARD"))):
            raise ValueError("Invalid temporary document session")
        info["create_document"] = True
        props += "create_document=1\n"
        if editing:
            props += "edit_copy=1\n"
            info["edit_copy"] = True
        if save_to:
            props += "save_to=1\n"
            info["save_to"] = True
        if "BNDROID_APK_TEXTPAD" in env:
            from android_documents import verify
            verify(info["package"], checksum, certificates)
            if members or ("BNDROID_APK_PICKER" in env and not editing):
                raise ValueError("TextPad workflow expects one APK and an optional editable copy")
            info["textpad_demo"] = True
            if info["screen"] == "capture":
                props += "verify_writes=1\n"
        if save_to and info["screen"] == "capture" and not info.get("textpad_demo"):
            raise ValueError("Invalid automated document export")
        if "BNDROID_APK_PICKER" not in env:
            info["picker"] = []
            props += "picker_count=0\n"
    elif "BNDROID_APK_SHARE_OUT" in env:
        from android_share import validate_action
        if (not (local or notes) or info.get("screen") not in ("capture", "window")
                or any("BNDROID_APK_" + key in env for key in
                       ("PROFILE", "TCP", "TEMPORARY_CONTACTS", "VCARD", "FLOW", "GESTURES"))):
            raise ValueError("Invalid share session")
        if info["screen"] == "capture":
            info["share_action"] = validate_action(env.get("BNDROID_APK_SHARE_ACTION", ""))
        info["share_out"] = True
        props += "share_out=1\n"
    if (notes and intent and info["screen"] == "capture" and not env.get("BNDROID_APK_PROFILE")
            and not info.get("share_out")):
        from android_entry import notes_plan
        from android_flow import encoded
        plan = notes_plan(info, wire, note_digest, locale=locale)
        props += "flow=" + encoded(plan, info) + "\n"
        info["flow"] = plan
    elif "BNDROID_APK_FLOW" in env:
        import json
        from android_flow import encoded, unique
        if not local:
            raise ValueError("操作脚本需要本地 APK。")
        plan = json.loads(env["BNDROID_APK_FLOW"], object_pairs_hook=unique)
        props += "flow=" + encoded(plan, info) + "\n"
        info["flow"] = plan
    if "split_apks" in metadata:
        props += f"isolated_splits={int(metadata['isolated_splits'])}\n"
    for index, record in enumerate(members):
        if "kind" in record:
            props += f"split.{index}.kind={record['kind']}\nsplit.{index}.parent={record['parent']}\n"
        props += f"split.{index}.name={record['name']}\nsplit.{index}.sha256={record['sha256']}\n"
    files = {
        app + "/base.apk": data,
        "system/p.dex": (work / "stage/dex/classes.dex").read_bytes(),
        "system/etc/bndroid-package.properties": props.encode("ascii"),
        "system/etc/bndroid-splits.bin": split_permissions(inputs["system/etc/permissions/platform.xml"], defaults),
    }
    if blobs:
        files.update(expansion.encode(records, blobs))
    if "BNDROID_APK_ALBUM" in env:
        from android_album import photos, verify
        if (not info.get("screen") or not local or intent or not (info.get("media_grants", 0) & 1)
                or any("BNDROID_APK_" + k in env for k in ("PAIR", "PICKER", "DOCUMENTS", "DOCUMENT", "SHARE_OUT",
                    "TCP", "PROFILE", "TEMPORARY_CONTACTS", "VCARD"))):
            raise ValueError("Invalid temporary album")
        info["album"], extra = photos(env["BNDROID_APK_ALBUM"], files)
        files["system/etc/bndroid-package.properties"] += extra.encode("ascii")
        if "BNDROID_APK_ALBUM_DEMO" in env:
            verify(info["package"], checksum, certificates)
            info["album_demo"] = True
            if info["screen"] == "capture":
                info["album_tour"] = 2
    if "BNDROID_APK_PICKER" in env:
        from android_picker import stage
        if (not (local or notes) or not info.get("screen") or intent or info.get("share_out") or
                any("BNDROID_APK_" + k in env for k in ("FLOW", "TCP", "PROFILE", "GESTURES",
                    "HOME_CHECK", "PAIR", "TEMPORARY_CONTACTS", "TEMPORARY_MEDIA", "VCARD"))):
            raise ValueError("Invalid picker session")
        info["picker"], picker_props = stage(env["BNDROID_APK_PICKER"], files)
        if editing:
            from android_documents import verify_seed
            from android_share import MAX_BYTES
            if len(info["picker"]) != 1 or info["picker"][0]["size"] > MAX_BYTES:
                raise ValueError("Only one editable copy of at most 6 MiB is supported")
            if info.get("textpad_demo") and info["screen"] == "capture":
                verify_seed(info["picker"])
        if info.get("create_document") and len(info["picker"]) >= 8:
            raise ValueError("No slot for new documents")
        files["system/etc/bndroid-package.properties"] += picker_props.encode("ascii")
        if "BNDROID_APK_PICKER_DEMO" in env:
            if not notes:
                raise ValueError("Only Notes supports the automatic picker check")
            info["picker_demo"] = True
    if document is not None:
        files[DOCUMENT_PATH] = document
    if contact_data is not None:
        files[GUEST] = contact_data
    if local and info.get("screen") == "capture" and not info.get("paint_demo"):
        from android_preview import settle_seconds
        info["settle_seconds"] = settle_seconds(env.get("BNDROID_APK_SETTLE_SECONDS", 5))
    for i, member in enumerate(splits):
        files[f"{app}/split_{i}.apk"] = member.data
    if info.get("screen"):
        if info["package"] == "org.bndroid.preview":
            raise ValueError("APK name collides with the preview adapter")
        build = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--preview", info["package"]], check=True,
                       env={**env, "BNDROID_ART_PROBE_DIR": str(work)}, timeout=120)
        files["system/preview.apk"] = (work / "preview.apk").read_bytes()
        # Android's instrumentation shares the target's code namespace. Load
        # only the owned APK's exact companion, never a same-named app library.
        if info.get("system_bars"):
            soname = "libbndrdesk.so"
            if soname in libraries:
                raise ValueError("Native library conflicts with the display adapter")
            with zipfile.ZipFile(io.BytesIO(files["system/preview.apk"])) as preview:
                files[app + "/lib/arm64/" + soname] = preview.read("lib/arm64-v8a/" + soname)
    files.update({app + "/lib/arm64/" + name: elf for name, elf in libraries.items()})
    if files.keys() & inputs.keys() or not files["system/p.dex"].startswith(b"dex\n"):
        raise ValueError("Invalid staging DEX or existing rootfs package entry")
    inputs.update(files)
    if notes and (info["package"] != "org.bndroid.notes" or info["launcher"] != "org.bndroid.notes.NoteActivity"):
        raise ValueError("Unexpected notebook entry point")
    info.update(installation_sizes(data, libraries, splits))
    info.update(selection)
    notebook = notes and not any(k in info for k in ("notifications", "picker", "share_out", "gestures", "entry_intent"))
    info.update(certificates=certificates, offline_services=True, loopback_policy=1,
                counter_demo=not local and not notes, notes_demo=notebook and not env.get("BNDROID_APK_PROFILE"),
                native_demo=not local and not notes and bool(libraries),
                inputs={name: hashlib.sha256(data).hexdigest() for name, data in files.items()})
    return info
