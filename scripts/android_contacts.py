"""Foreground navigation of the signed Contacts APK from the local SDK."""
import re
import time

from mobile_ui_qmp import tap

PACKAGE = "com.google.android.contacts"
COMPONENT = "com.android.contacts.activities.PeopleActivity"
EXPECTED = "2b0d72b6af32a99074bf09e0c331c6179619b5aeb0e9d790dfec8734f1ddba22"
SIGNER = "609c2be652b16855743e427399d3b05ff57a82b09709bbb1dc3a9890a6dad478"
TABS = (("organize", 528), ("contacts", 190))
Y = 1514


def eligible(package):
    return (package.get("package") == PACKAGE and package.get("launcher") == COMPONENT
            and package.get("sha256") == EXPECTED and package.get("signer_sha256") == SIGNER
            and package.get("explicit_main") is True and package.get("locale") == "zh-CN"
            and package.get("screen") == "capture" and package.get("temporary_contacts") == 1
            and not any(package.get(k) for k in ("split_apks", "configuration_splits", "split_count", "flow")))


def proof(package, text, pid, closed):
    if not eligible(package) or closed.get("touches") != str(len(TABS)):
        return False
    ready = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview "
             "message=PREVIEW_CONTACTS_READY grants=7 initial=0")
    if text.splitlines().count(ready) != 1:
        return False
    last = count = phase = 0
    visible = False
    for row in text.splitlines():
        if row.startswith("APK_POINTER "):
            if count >= len(TABS) or (not phase and not visible):
                return False
            if row != f"APK_POINTER action={phase} x={TABS[count][1]} y={Y}":
                return False
            if phase:
                count += 1
                visible = False
            phase ^= 1
        elif row.startswith("APK_FRAME "):
            frame = re.fullmatch(rf"APK_FRAME seq=([1-9]\d*) touches={count}", row)
            if not frame or int(frame[1]) <= last:
                return False
            last = int(frame[1])
            visible = True
    return count == len(TABS) and visible and str(last) == closed.get("frames")


def selected(pixels, center):
    # Sample the two wings of the Material selection pill, away from the
    # icon. A loading screen cannot satisfy both the pill and body checks.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Invalid Contacts capture")
    for x in (center - 39, center + 39):
        offsets = [(row * 720 + x) * 3 for row in range(Y - 10, Y + 11)]
        if sum(pixels[i + 2] - pixels[i] >= 21 for i in offsets) < 17:
            return False
    return True


def matches(pixels, center):
    other = TABS[1][1] if center == TABS[0][1] else TABS[0][1]
    return (selected(pixels, center) and not selected(pixels, other)
            and sum(b < 148 for b in pixels[120*2160:1350*2160:12]) > 500)


def body_difference(a, b):
    return sum(abs(x - y) > 25 for x, y in zip(a[120*2160:1350*2160:12], b[120*2160:1350*2160:12]))


def navigate(qmp, read, grab, first, deadline, package):
    if not eligible(package) or not matches(first, TABS[1][1]):
        raise RuntimeError("Missing Contacts list or wrong SDK application")
    for count, (name, x) in enumerate(TABS, 1):
        start = len(read())
        tap(qmp, x, Y)
        until = min(deadline, time.monotonic() + 32)
        while time.monotonic() < until:
            events = read()[start:]
            if any(m in events for m in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "kernel panic:", "APK_SESSION_FAILED")):
                raise RuntimeError("Contacts failed while opening " + name)
            if re.search(rf"^APK_FRAME seq=\d+ touches={count}$", events, re.M):
                pixels = grab(name)
                if matches(pixels, x):
                    changed = body_difference(first, pixels)
                    if (count == 1 and changed > 1200) or (count == 2 and changed < 400):
                        time.sleep(1)
                        final = grab(name)
                        if matches(final, x) and body_difference(final, pixels) < 400:
                            break
            time.sleep(0.6)
        else:
            raise TimeoutError("Missing Contacts tab or visible content for " + name)
