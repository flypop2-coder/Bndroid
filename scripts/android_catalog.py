"""Verify the host signer set and the two separate in-guest identities."""
import re

from linux_runtime_evidence import parse_marker


def catalog_proof(text, package):
    signers = package.get("certificates")
    if (not isinstance(signers, list) or not 1 <= len(signers) <= 16
            or any(not isinstance(s, str) or not re.fullmatch("[a-f0-9]{64}", s) for s in signers)
            or len(set(signers)) != len(signers)
            or package.get("signer_sha256") != ",".join(sorted(signers))):
        return False
    features = "3" if package.get("screen") else "0"
    entries = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                         r"message=Calling main entry ([^ \n]+) *\n", text, re.MULTILINE)
    if (len(entries) != 2 or entries[0][1] != "PackageStage" or entries[1][1] != "android.app.ActivityThread"
            or entries[0][0] == entries[1][0]):
        return False

    def log(index, tag, marker):
        found = re.findall(rf"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag={tag} "
                           rf"message=({marker} .*)\n", text, re.MULTILINE)
        if len(found) != 1 or found[0][0] != entries[index][0]:
            return {}
        try:
            row = parse_marker(found[0][1] + "\n", marker)
        except ValueError:
            return {}
        if (not row or row.get("package") != package["package"] or row.get("features") != features
                or row.get("pid") != str(int(found[0][0]) & 0xffffffff)):
            return {}
        return row

    stage = log(0, "bndroid-package", "PACKAGE_STAGE_OK")
    if (stage.get("signers") != package["signer_sha256"] or stage.get("uid") != "1003"
            or stage.get("sha256") != package["sha256"]):
        return False
    services = package.get("offline_services")
    if services:
        if (stage.get("network_state") not in {"0", "1"}
                or "TrafficStats not initialized" in text
                or re.search(r"tag=SystemServiceRegistry message=No service published for: "
                             r"(?:appops|netstats|legacy_permission|connectivity) *$", text, re.MULTILINE)):
            return False
        if package.get("notes_demo") and package.get("screen") == "capture":
            denied = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-notes "
                      "message=NOTE_NETWORK_DENIED")
            if stage["network_state"] != "0" or text.splitlines().count(denied) != 1:
                return False
    if package.get("counter_demo") and int(package["version"]) >= 4:
        app = log(1, "bndroid-counter", "COUNTER_APPLICATION_OK")
        if (app.get("uid") != str(package["uid"])
                or any(app.get(k) != "1" for k in ("identity", "signatures", "resolver", "camera_denied"))):
            return False
        if int(package["version"]) >= 5:
            if re.search(r"^APK_(?:APP_OPS|NETSTATS|LEGACY_PERMISSION|CONNECTIVITY)_UNSUPPORTED ", text, re.MULTILINE):
                return False
            if (not services or stage.get("network_state") != "1" or app.get("callbacks") != "2"
                    or any(app.get(k) != "1" for k in ("ops", "traffic", "network_state", "offline"))):
                return False
            expected = [f"APK_NETWORK_{event} id={i} uid={package['uid']}"
                        for i in (1, 2) for event in ("TRACK", "RELEASE")]
            if ([line for line in text.splitlines() if line.startswith("APK_NETWORK_")] != expected
                    or text.find("APK_BIND_SENT ") < 0
                    or not text.index("APK_BIND_SENT ") < text.index(expected[0])
                    or text.index(expected[-1]) > text.index("message=COUNTER_APPLICATION_OK ")):
                return False
        if package.get("screen"):
            callback = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-counter "
                        "message=COUNTER_PERMISSION_RESULT request=19 denied=1 async=1")
            lines = text.splitlines()
            if (lines.count(callback) != 1 or text.find("APK_ACTIVITY_SENT ") < 0
                    or not text.index("APK_ACTIVITY_SENT ") < text.index(callback) < text.find("APK_SCREEN_CLOSED ")):
                return False
    return True
