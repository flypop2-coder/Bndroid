"""Verify the host signer set and the two separate in-guest identities."""
import re

from linux_runtime_evidence import parse_marker
from android_aconfig import loaded_packages, verified as verified_flags


# Accepted kernel generations, including historical session receipts.
THREAD_CAPACITIES = (96, 224, 352, 480)
WORKER_CAPACITIES = (4, 7)
WORKER_GENERATIONS = 16


def split_proof(stage, package):
    from android_splits import MAX_SPLITS, check_graph, install_digest, valid_name
    modules = "split_apks" in package
    records = package.get("split_apks" if modules else "configuration_splits")
    isolated = package.get("isolated_splits")
    if modules:
        if (type(isolated) is not bool or stage.get("isolated") != str(int(isolated))
                or "configuration_splits" in package):
            return False
    elif "isolated_splits" in package or "isolated" in stage or "modules" in stage:
        return False
    if records is None:
        return not any(k in stage for k in ("install", "splits")) and not any(
            k in package for k in ("install_sha256", "split_count", "configuration_splits", "split_apks")) and not any(
                key.startswith("data/app/") and key.endswith(".apk") and not key.endswith("/base.apk")
                for key in package.get("inputs", {}))
    if (not isinstance(records, list) or not 1 <= len(records) <= MAX_SPLITS
            or type(package.get("split_count")) is not int or package["split_count"] != len(records)
            or stage.get("splits") != str(len(records))):
        return False
    last = ""
    expected = {f"data/app/{package['package']}/base.apk": package["sha256"]}
    keys = {"name", "sha256", "kind", "parent"} if modules else {"name", "sha256"}
    for i, item in enumerate(records):
        if (not isinstance(item, dict) or set(item) != keys
                or not valid_name(item["name"], item.get("kind", "config"), item.get("parent", ""))
                or item["name"] <= last or not isinstance(item["sha256"], str)
                or not re.fullmatch("[a-f0-9]{64}", item["sha256"])):
            return False
        last = item["name"]
        expected[f"data/app/{package['package']}/split_{i}.apk"] = item["sha256"]
    if modules:
        count = sum(item["kind"] != "config" for item in records)
        if not count or stage.get("modules") != str(count):
            return False
        try:
            check_graph(records)
        except ValueError:
            return False
    digest = install_digest(package["sha256"], records, isolated)
    return (digest == package.get("install_sha256") == stage.get("install")
            and expected == {k: v for k, v in package["inputs"].items()
                             if k.startswith("data/app/") and k.endswith(".apk")})


def observer_proof(text, pid):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
    empty = "APK_CONTENT_NOTIFY uris=1 delivered=0"
    release = "APK_CONTENT_UNREGISTER removed=1"
    observe = "APK_CONTENT_REGISTER descendants=1"
    widget = ["APK_RECEIVER_REGISTER tick=0", observe, prefix + "CLOCK_ATTACHED",
              "APK_RECEIVER_UNREGISTER removed=1", release, prefix + "CLOCK_DETACHED"]
    expected = [observe, empty, empty, empty, "APK_CONTENT_NOTIFY uris=2 delivered=1",
                release, empty, prefix + "OBSERVER_OK uris=2 siblings=0 self=0 isolated=1"] + widget * 2
    rows = [line for line in text.splitlines() if line.startswith(("APK_CONTENT_", "APK_RECEIVER_"))
            or "tag=bndroid-counter message=COUNTER_OBSERVER_" in line
            or "tag=bndroid-counter message=COUNTER_CLOCK_" in line]
    return rows == expected


def ndk_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_NDK_OK library=libandroid.so asset=1 eof=1 missing=1")
    return ([s for s in text.splitlines() if "tag=bndroid-counter message=COUNTER_NDK_" in s] == [marker]
            and 0 <= text.find("APK_BIND_SENT ") < text.find(marker) < text.find("message=COUNTER_JNI_OK "))


def shared_counter_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_MMAP_OK bytes=4 aliases=2 closed=1 value=42")
    rows = re.findall(r"^APK_PRIVATE_IO pid=(\d+) locks=\d+ shared_maps=(\d+)(?: private_maps=\d+)?$", text, re.MULTILINE)
    return (len(rows) == 1 and rows[0][0] == pid and int(rows[0][1]) >= 2
            and [s for s in text.splitlines() if "tag=bndroid-counter message=COUNTER_MMAP_" in s] == [marker]
            and 0 <= text.find("message=COUNTER_NDK_OK ") < text.find(marker) < text.find("message=COUNTER_JNI_OK "))


def private_mapping_proof(text, pid, native):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message="
    markers = [prefix + "COUNTER_PRIVATE_MAP_OK views=2 unaligned=1 isolated=1 force=1 unlinked=1"]
    if native:
        markers.append(prefix + "COUNTER_PRIVATE_FD_OK readonly=1 detached=1 discard=1 noexec=1")
    if [line for line in text.splitlines() if "tag=bndroid-counter message=COUNTER_PRIVATE_" in line] != markers:
        return False
    try:
        io = parse_marker(text, "APK_PRIVATE_IO")
        paging = parse_marker(text, "LINUX_PAGING_OK")
        required = 3 if native else 2
        if not io or not paging or io.get("pid") != pid or int(io.get("private_maps", 0)) < required:
            return False
        usercopy = int(paging.get("cow_usercopy", -1))
        if usercopy < 0 or int(paging.get("cow", 0)) - usercopy < required:
            return False
    except ValueError:
        return False
    return (0 <= text.find("APK_BIND_SENT ") < text.find(markers[0])
            and text.find(markers[-1]) < text.find(prefix + "COUNTER_APPLICATION_OK ")
            < text.find("APK_PRIVATE_IO ") < text.find("LINUX_PAGING_OK "))


def watch_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_WATCH_OK create=1 modify=1 close=1 move=2 delete=1")
    poll = parse_marker(text, "LINUX_POLL_OK")
    return (bool(poll) and int(poll.get("inotify", 0)) >= 1 and int(poll.get("watch_adds", 0)) >= 1
            and int(poll.get("watch_reads", 0)) >= 7 and poll.get("live") == poll.get("watches") == "0"
            and [s for s in text.splitlines() if "tag=bndroid-counter message=COUNTER_WATCH_" in s] == [marker]
            and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(marker) < text.find("APK_SCREEN_CLOSED "))


def component_query_proof(text):
    matches = [line for line in text.splitlines() if line.startswith("APK_RESOLVED_COMPONENT ")]
    expected = [f"APK_RESOLVED_COMPONENT kind={kind} single={single}"
                for kind, single in ((1, 1), (1, 0), (2, 0), (3, 0))]
    return (matches == expected and "APK_PM_UNSUPPORTED " not in text
            and 0 <= text.find("APK_BIND_SENT ") < text.find(expected[0]) < text.find(expected[-1])
            < text.find("message=COUNTER_APPLICATION_OK "))


def metadata_proof(text):
    rows = [line for line in text.splitlines()
            if line.startswith(("APK_APPLICATION_NIGHT ", "APK_PROVIDER_METADATA ", "APK_WIDGET_UNSUPPORTED ",
                                "APK_UI_MODE_UNSUPPORTED ")) or "message=COUNTER_WIDGETS_OK " in line]
    return (len(rows) == 4 and rows[:3] == ["APK_APPLICATION_NIGHT requested=1 night=0",
                                           "APK_PROVIDER_METADATA default=0 hosts=0",
                                           "APK_PROVIDER_METADATA default=1 hosts=0"]
            and "message=COUNTER_WIDGETS_OK " in rows[-1])


def configuration_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_CONFIG_OK users=1 managed=0 night=0 contrast=0")
    session = text.split("APK_SYNC_MASTER enabled=0\n", 1)
    if len(session) != 2 or "APK_COMPONENT_SET state=2" not in session[1]:
        return False
    rows = session[1].split("APK_COMPONENT_SET state=2", 1)[0].splitlines()
    records = [s for s in rows if s.startswith(("APK_USER_PROFILES ", "APK_UI_MODE ", "APK_RESTRICTIONS_APP "))
               or "tag=bndroid-counter message=COUNTER_CONFIG_" in s]
    return records == ["APK_USER_PROFILES count=1", "APK_RESTRICTIONS_APP managed=0",
                       "APK_UI_MODE normal=1 night=0", marker]


def profile_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_PROFILE_OK accounts=0 targets=0 sync=0 components=1")
    expected = ["APK_ACCOUNT_LIST authenticators=0 count=0", "APK_ACCOUNT_LIST authenticators=0 count=0",
                "APK_ACCOUNT_LIST authenticators=1 count=0", "APK_PROFILES_TARGETS count=0",
                "APK_SYNC_MASTER enabled=0", "APK_COMPONENT_SET state=2", "APK_COMPONENT_SET state=0",
                "APK_ACCOUNT_FEATURES accounts=0", marker]
    rows = [line for line in text.splitlines()
            if line.startswith(("APK_ACCOUNT_", "APK_PROFILES_", "APK_SYNC_", "APK_COMPONENT_"))
            or "tag=bndroid-counter message=COUNTER_PROFILE_" in line]
    return (rows == expected and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(expected[0])
            < text.find(marker) < text.find("APK_SCREEN_CLOSED "))


def reminder_proof(text, pid):
    source = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message="
    widgets = source + "COUNTER_WIDGETS_OK ids=0 providers=0 pin=0"
    reminder = source + "COUNTER_REMINDER_OK direct=1 alarm=1 identifiers=2 canceled=1"
    send = "APK_MANIFEST_RECEIVER scheduled=1"
    expected = [send, "APK_BROADCAST_SEND scoped=0 delivered=1",
                "APK_PENDING_CREATE once=1 replaced=0 live=1", "APK_PENDING_CREATE once=1 replaced=0 live=2",
                "APK_PENDING_SCHEDULE elapsed=0 scheduled=1", "APK_PENDING_CANCEL live=1 scheduled=0",
                "APK_PENDING_MISS", "APK_PENDING_REUSE updated=1", "APK_PENDING_SCHEDULE elapsed=1 scheduled=1",
                send, "APK_PENDING_SEND alarm=1 delivered=1 live=0", "APK_PENDING_MISS", reminder]
    ids = "APK_WIDGET_IDS count=0"
    rows = [line for line in text.splitlines() if line.startswith("APK_WIDGET_")
            or "tag=bndroid-counter message=COUNTER_WIDGETS_" in line]
    at = text.find(send)
    if at < 0 or "APK_MANIFEST_" in text[:at] or "message=COUNTER_REMINDER_" in text[:at]:
        return False
    events = [line for line in text[at:].splitlines()
              if line.startswith(("APK_MANIFEST_", "APK_BROADCAST_", "APK_PENDING_", "APK_SENDER_"))
              or "tag=bndroid-counter message=COUNTER_REMINDER_" in line]
    return (rows == [ids, widgets] and events == expected
            and 0 <= text.find(send) < text.find(reminder) < text.find("APK_SCREEN_CLOSED "))


def pending_proof(text, pid):
    sent = "APK_PENDING_SEND alarm=0 delivered=1 live=1"
    timer = "APK_PENDING_SCHEDULE elapsed=1 scheduled=1"
    canceled = "APK_PENDING_CANCELED"
    miss = "APK_PENDING_MISS"
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_PENDING_OK direct=1 delayed=1 updated=1 stale=3")
    expected = [miss, "APK_PENDING_CREATE once=0 replaced=0 live=1", "APK_PENDING_REUSE updated=0",
                "APK_PENDING_SCHEDULE elapsed=0 scheduled=1", "APK_PENDING_UNSCHEDULE scheduled=0",
                "APK_PENDING_CREATE once=0 replaced=1 live=1", canceled, sent, timer,
                "APK_PENDING_CANCEL live=0 scheduled=0", canceled, miss,
                "APK_PENDING_CREATE once=1 replaced=0 live=1", timer, timer, "APK_PENDING_REUSE updated=1",
                "APK_PENDING_SEND alarm=1 delivered=1 live=0", canceled, miss, marker]
    events = [s for s in text.splitlines() if s.startswith(("APK_PENDING_", "APK_SENDER_"))
              or "tag=bndroid-counter message=COUNTER_PENDING_" in s]
    return (events == expected and 0 <= text.find("message=COUNTER_BROADCAST_OK ") < text.find(miss)
            < text.rfind("APK_BROADCAST_UNREGISTER ") < text.find(marker) < text.find("APK_SCREEN_CLOSED "))


def broadcast_proof(text, pid, pending=False, peers=False, manifest=False):
    if manifest:
        if not pending or not reminder_proof(text, pid):
            return False
        at = text.index("APK_MANIFEST_RECEIVER scheduled=1")
        # The second sequence has its own verified sender and broadcast records.
        text = text[:at] + text[text.index("APK_SCREEN_CLOSED ", at):]
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_BROADCAST_OK receivers=2 callbacks=3 rejected=3 removed=2")
    sent = "APK_BROADCAST_SEND scoped={:d} delivered={:d}"
    removed = "APK_BROADCAST_UNREGISTER removed=1"
    expected = [f"APK_BROADCAST_REGISTER actions={size}" for size in (1, 2, 2, 1)]
    if peers:
        expected.extend(["APK_BROADCAST_ABSENT delivered=0"] * 2)
    expected.extend([sent.format(0, 0), sent.format(1, 2), removed, sent.format(0, 1),
                     removed, sent.format(1, 0), marker])
    if pending:
        expected.extend(["APK_BROADCAST_REGISTER actions=1", removed])
        if not pending_proof(text, pid):
            return False
    events = [s for s in text.splitlines() if s.startswith("APK_BROADCAST_")
              or "tag=bndroid-counter message=COUNTER_BROADCAST_" in s]
    return (events == expected and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(expected[0])
            < text.find(marker) < text.find("APK_SCREEN_CLOSED "))


def loopback_proof(text, stage, pid, package):
    rows = [line for line in text.splitlines() if line.startswith("LINUX_APK_LOOPBACK ")]
    enabled = stage.get("loopback")
    counter = package.get("counter_demo") and int(package["version"]) >= 26
    notes = package.get("notes_demo") and int(package["version"]) >= 7
    if "loopback_policy" not in package:
        return not rows and enabled is None and not counter and not notes
    app = str(int(pid) & 0xffffffff)
    marker = f"LINUX_APK_LOOPBACK pid={app} allowed={enabled}"
    if (package["loopback_policy"] != 1 or enabled not in ("0", "1") or rows != [marker]
            or not 0 <= text.find("ACTIVITY_THREAD_LOOPER_OK ") < text.find(marker) < text.find("APK_BIND_SENT ")):
        return False
    poll = parse_marker(text, "LINUX_POLL_OK")
    if not poll or not all(poll.get(key, "").isdigit() for key in ("tcp", "accepts", "connects")):
        return False
    if enabled == "0" and any(poll[key] != "0" for key in ("tcp", "connects", "accepts")):
        return False
    if counter and enabled != "1" or notes and enabled != "0":
        return False
    if package.get("screen") != "capture":
        return True
    if counter:
        success = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
                   "message=COUNTER_LOOPBACK_OK ipv4=1 ipv6=1 eof=2 reply=42 external=0")
        return (int(poll["tcp"]) >= 7 and int(poll["connects"]) >= 2 and int(poll["accepts"]) >= 2
                and [s for s in text.splitlines() if "tag=bndroid-counter message=COUNTER_LOOPBACK_" in s] == [success]
                and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(success) < text.find("APK_SCREEN_CLOSED "))
    if notes:
        denied = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message=NOTE_LOOPBACK_DENIED"
        return text.splitlines().count(denied) == 1
    return True


def pipe_proof(text, pid):
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_PIPE_OK bytes=6 eof=1 poll=1 error=1 duplex=1")
    record = parse_marker(text, "LINUX_POLL_OK")
    return (bool(record) and int(record.get("local", 0)) >= 8 and int(record["local"]) % 2 == 0
            and int(record.get("local_reads", 0)) >= 4 and int(record.get("local_writes", 0)) >= 4
            and record.get("live") == record.get("watches") == "0"
            and [s for s in text.splitlines() if "tag=bndroid-counter message=COUNTER_PIPE_" in s] == [marker]
            and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(marker) < text.find("APK_SCREEN_CLOSED "))


def device_proof(text, pid):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
    files = prefix + "STORAGE_OK dirs=4 aliases=3 quota=1 isolated=1"
    battery = prefix + "BATTERY_OK present=0 ac=1 sticky=1"
    volumes = ["APK_STORAGE_VOLUME primary=1 info=0", "APK_STORAGE_VOLUME primary=1 info=1"]
    sticky = "APK_BATTERY_STICKY present=0 plugged=1"
    events = [files, "APK_BATTERY_STATE present=0 charging=0", sticky, "APK_BATTERY_REGISTER tick=0",
              sticky, "APK_BATTERY_UNREGISTER removed=1", battery]
    rows = [line for line in text.splitlines()
            if line.startswith("APK_BATTERY_") or "tag=bndroid-counter message=COUNTER_BATTERY_" in line
            or "tag=bndroid-counter message=COUNTER_STORAGE_" in line]
    volume_rows = [line for line in text.splitlines() if line.startswith("APK_STORAGE_")]
    return (rows == events and set(volume_rows) == set(volumes)
            and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(files) < text.find(battery)
            < text.find("APK_SCREEN_CLOSED ") and all(text.find(event) < text.find(files) for event in volumes))


def service_proof(text, pid):
    # Interleaving between Binder endpoints varies. Check each instance,
    # including its own acknowledgements and the order of the root shutdown.
    names = ["", "$Session", "$Session", "$BoundOnly"]
    rows = [[] for _ in names]
    callbacks, bindings = [], []
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
    for line in text.splitlines():
        if line.startswith(("APK_SERVICE_", "APK_BINDING_")):
            match = re.fullmatch(r"APK_(SERVICE|BINDING)_(\w+) slot=([0-3])(.*)", line)
            if not match:
                return False
            group, action, slot, details = match.groups()
            rows[int(slot)].append(action + details if group == "SERVICE" else "CLIENT_" + action + details)
        elif "tag=bndroid-counter message=COUNTER_SERVICE_" in line:
            callbacks.append(line)
        elif "tag=bndroid-counter message=COUNTER_BINDING_" in line:
            bindings.append(line)
    create = "CREATE name=org.bndroid.counter.CountService"
    start = "START id=1"
    stop = "STOP id=-1"
    created = "DONE kind=0 id=0 result=0"
    started = "DONE kind=1 id=1 result=2"
    unbound = "DONE kind=4 id=0 result=0"
    destroyed = "DONE kind=2 id=0 result=0"
    # A synchronous stop or publication can reach the manager before an
    # earlier one-way completion. Validate the two streams separately.
    actions = [[v for v in row if not v.startswith("DONE ")] for row in rows]
    done = [[v for v in row if v.startswith("DONE ")] for row in rows]
    if actions != [
            [create, start, "START id=2", "STOP id=2"],
            [create + names[1], start, stop],
            [create + names[2], start, "CLIENT_BIND rebind=0", "CLIENT_PUBLISHED",
             "CLIENT_CONNECTED client=0 null=0", "CLIENT_CONNECTED client=1 null=0",
             "CLIENT_UNBIND", "CLIENT_FINISHED", "CLIENT_BIND rebind=1",
             "CLIENT_CONNECTED client=0 null=0", "CLIENT_UNBIND", stop],
            [create + names[3], "CLIENT_BIND rebind=0", "CLIENT_PUBLISHED",
             "CLIENT_CONNECTED client=0 null=1", "CLIENT_UNBIND", stop]]:
        return False
    if done != [[created, started, "DONE kind=1 id=2 result=2", destroyed],
                [created, started, destroyed],
                [created, started, "DONE kind=3 id=0 result=0", unbound, destroyed],
                [created, unbound, destroyed]]:
        return False
    return (callbacks == [
                prefix + f"SERVICE_STOPPED instance={instance} starts={starts} count=0"
                for instance, starts in ((2, 1), (1, 2), (3, 1))]
            and sorted(bindings) == [prefix + "BINDING_OK reads=3 shared=1", prefix + "BINDING_RELEASED null=1"]
            and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find("APK_SERVICE_CREATE ")
            < text.find(callbacks[0]) < text.find(callbacks[1]) < text.find("APK_ACTIVITY_FINISH ")
            < text.find("APK_SERVICE_STOP slot=2 ") < text.find(callbacks[2])
            < text.find("APK_SERVICE_DONE slot=2 kind=2 ") < text.find("APK_ACTIVITY_PAUSED ")
            and all(text.find(line) < text.find("APK_ACTIVITY_FINISH ") for line in bindings))


def channel_proof(text, pid):
    expected = ["APK_CHANNELS_SAVED count=2 total=2", "APK_NOTIFICATION_BLOCKED id=91",
                "APK_CHANNELS_REMOVED total=1", "APK_CHANNELS_REMOVED total=0",
                f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
                "message=COUNTER_CHANNELS_OK created=2 posted=0 removed=2"]
    rows = [line for line in text.splitlines() if line.startswith(("APK_CHANNELS_", "APK_NOTIFICATION_"))
            or "tag=bndroid-counter message=COUNTER_CHANNELS_" in line]
    return (rows == expected and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(expected[0])
            < text.find(expected[-1]) < text.find("APK_SCREEN_CLOSED "))


def background_proof(text, pid):
    events = ["APK_JOB_DECLINED id=73 enqueue=0", "APK_JOB_DECLINED id=73 enqueue=1",
              f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
              "message=COUNTER_BACKGROUND_OK jobs=0 shortcuts=0"]
    rows = [line for line in text.splitlines() if line.startswith(("APK_JOB_", "APK_SHORTCUT_"))
            or "tag=bndroid-counter message=COUNTER_BACKGROUND_" in line]
    return (rows == events and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(events[0])
            < text.find(events[-1]) < text.find("APK_SCREEN_CLOSED "))


def power_proof(text, pid):
    expected = ["APK_POWER_ACQUIRE level=1", "APK_POWER_RELEASE timeout=0",
                f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
                "message=COUNTER_POWER_OK partial=1 processes=1 notifications=0 thermal=0"]
    rows = [line for line in text.splitlines() if line.startswith("APK_POWER_")
            or "tag=bndroid-counter message=COUNTER_POWER_" in line]
    return (rows == expected and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(expected[0])
            < text.find(expected[-1]) < text.find("APK_SCREEN_CLOSED "))


def alarm_proof(text, pid):
    expected = ["APK_ALARM_SET elapsed=0 live=1", "APK_ALARM_CANCEL live=0",
                "APK_ALARM_SET elapsed=1 live=1", "APK_ALARM_SET elapsed=1 live=1",
                "APK_ALARM_FIRE elapsed=1",
                f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter "
                "message=COUNTER_ALARM_OK thread=main elapsed=1",
                "APK_ALARM_COMPLETE live=0"]
    rows = [line for line in text.splitlines() if line.startswith("APK_ALARM_")
            or "tag=bndroid-counter message=COUNTER_ALARM_" in line]
    return (rows == expected and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(expected[0])
            < text.find(expected[-1]) < text.find("APK_SCREEN_CLOSED "))


def assembly_proof(text, parser_pid):
    rows = [line for line in text.splitlines() if line.startswith("APK_PACKAGE_ASSEMBLED ")]
    if not rows:
        return True
    match = re.fullmatch(r"APK_PACKAGE_ASSEMBLED pid=(\d+) parts=([1-9]|[12]\d|3[0-2]) bytes=([1-9]\d{0,6})", rows[0])
    if not match or len(rows) != 1 or match[1] != parser_pid:
        return False
    length = int(match[3])
    return (length % 4 == 0 and length <= min(8 * 1024 * 1024, int(match[2]) * 512 * 1024)
            and 0 <= text.find(rows[0]) < text.find("APK_REGISTERED pid=" + parser_pid + " "))


def preview_heap_mib(package):
    installed = package.get("installed_bytes")
    if not isinstance(installed, int) or (installed < 128 * 1024 * 1024 and not package.get("webview")):
        return 40
    if installed < 384 * 1024 * 1024:
        return 128
    return 224 if package.get("webview") else 192


def heap_proof(text, pid, mib=40):
    rows = [line for line in text.splitlines() if "message=PREVIEW_HEAP " in line]
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview "
              f"message=PREVIEW_HEAP max_bytes={mib * 1024 * 1024}")
    return rows == [marker] and 0 <= text.find("APK_BIND_SENT ") < text.find(marker) < text.find("APK_BOUND ")


def contacts_proof(text, stage, pid, package):
    grants = stage.get("contact_grants", "0")
    rows = [line for line in text.splitlines() if "message=PREVIEW_CONTACTS_READY " in line]
    from android_vcard import GUEST, valid_facts
    facts = package.get("vcard")
    initial = 0
    imported = [line for line in text.splitlines() if "message=PREVIEW_IMPORTED " in line]
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message="
    if "contact_search" in package and (package["contact_search"] is not True or not package.get("contacts_demo")
                                        or not facts):
        return False
    if "vcard" in package:
        if (not valid_facts(facts)
                or package.get("inputs", {}).get(GUEST) != facts["sha256"]
                or stage.get("vcard") != facts["sha256"] or "temporary_contacts" not in package):
            return False
        initial = facts["count"]
        wanted = prefix + f"PREVIEW_IMPORTED count={initial} rows={facts['rows']} sha256={facts['sha256']}"
        if not (imported == [wanted] and 0 <= text.find("APK_BIND_SENT ") < text.find(wanted)
                < text.find(prefix + "PREVIEW_CONTACTS_READY ")):
            return False
    elif imported or GUEST in package.get("inputs", {}) or "vcard" in stage:
        return False
    if "temporary_contacts" not in package:
        return grants == "0" and not rows
    marker = prefix + f"PREVIEW_CONTACTS_READY grants={grants} initial={initial}"
    return (type(package["temporary_contacts"]) is int and package["temporary_contacts"] == 1
            and package.get("screen") in ("capture", "window") and grants in ("1", "3", "5", "7")
            and rows == [marker] and 0 <= text.find("APK_BIND_SENT ") < text.find(marker) < text.find("APK_BOUND "))


def network_catalog_proof(text, stage, package):
    if "network_api" not in package:
        return ("network_routes" not in stage
                and not re.search(r"^APK_(?:NETWORK_AVAILABLE|NETWORK_CONNECT|SOCKET_NETWORK) ", text, re.M))
    from android_tcp import check_policy, routes
    if (type(package["network_api"]) is not int or package["network_api"] != 1
            or not package.get("tcp") or stage.get("loopback") != "1"
            or stage.get("network_state") not in ("0", "1")):
        return False
    try:
        check_policy(package["tcp"])
    except (ValueError, TypeError):
        return False
    if stage["network_state"] == "0":
        return (stage.get("network_routes") == "0"
                and not re.search(r"^APK_NETWORK_(TRACK|AVAILABLE|RELEASE) ", text, re.M))
    addresses = {item["address"] for item in routes(package["tcp"])}
    return stage.get("network_routes") == str(len(addresses))


def worker_exits(text, package):
    """Match each private process to its exact launch, attachment and reap."""
    slots = package.get("workers")
    if type(slots) is not int or slots not in WORKER_CAPACITIES:
        return None
    first = 6 if package.get("webview") else 5
    active, seen, normal, retired = {}, set(), set(), set()
    requests = set()
    generations = [0] * slots
    owner_stopped = False
    for line in text.splitlines():
        if line.startswith("APK_PROCESS_END "):
            owner_stopped = True
        elif match := re.fullmatch(r"APK_WORKER_REQUEST slot=([0-6]) target=(\d+)", line):
            slot = int(match[1])
            if slot >= slots or slot in requests or owner_stopped or int(match[2]) >= 512:
                return None
            generations[slot] += 1
            if generations[slot] > WORKER_GENERATIONS:
                return None
            requests.add(slot)
        elif match := re.fullmatch(r"APK_WORKER_ATTACHED pid=([1-9]\d*) uid=10000 profile=(\d+) seq=([3-9])", line):
            slot = int(match[3]) - 3
            if (int(match[2]) != first + slot or slot not in requests or slot in active
                    or int(match[1]) in active.values()):
                return None
            requests.remove(slot)
            active[slot] = int(match[1])
        elif match := re.fullmatch(r"LINUX_PROCESS_EXIT pid=(\d+) code=0 native_handles=0", line):
            if (int(match[1]) & 0xffffffff) in active.values():
                normal.add(match[1])
        elif match := re.fullmatch(r"APK_WORKER_END pid=(\d+) uid=10000 profile=(\d+) reason=(\d+) code=(\d+)", line):
            pid, profile, reason, code = match.groups()
            slot = int(profile) - first
            if pid in seen or int(pid) >> 32 == 0 or active.pop(slot, None) != (int(pid) & 0xffffffff):
                return None
            if reason == "1" and code == "0" and pid in normal:
                retired.add(pid)
            elif not (reason == "3" and code == "137" and owner_stopped and pid not in normal):
                return None
            seen.add(pid)
        elif line.startswith(("APK_WORKER_REQUEST ", "APK_WORKER_ATTACHED ", "APK_WORKER_END ")):
            return None
    pools = re.findall(r"^APK_WORKER_POOL (.*)$", text, re.MULTILINE)
    if (requests or active or normal != retired
            or pools != [f"started={len(seen)} reaped={len(seen)}"]):
        return None
    return seen, retired


def application_entries(text, package):
    entries = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                         r"message=Calling main entry ([^ \n]+) *\n", text, re.MULTILINE)
    if package.get("workers"):
        retired = worker_exits(text, package)
        if retired is None:
            return []
        ids, _ = retired
        extra = [name for pid, name in entries if pid in ids]
        if len(extra) != len(ids) or any(name != "android.app.ActivityThread" for name in extra):
            return []
        entries = [row for row in entries if row[0] not in ids]
    if not package.get("webview"):
        return entries
    children = re.findall(r"^APK_RENDERER_ATTACHED pid=(\d+) uid=99000 profile=5 seq=2$", text, re.MULTILINE)
    if (len(children) > 16 or len(entries) != len(children) + 2
            or not children and "\nAPK_RENDERER_POOL started=0 reaped=0\n" not in text
            or len({pid for pid, _ in entries}) != len(entries)
            or entries[0][1] != "PackageStage"
            or any(name != "android.app.ActivityThread" for _, name in entries[1:])):
        return []
    slots = {int(pid) for pid in children}
    return [row for row in entries if int(row[0]) & 0xffffffff not in slots]


def catalog_proof(text, package, *, before_frame=False):
    signers = package.get("certificates")
    if (not isinstance(signers, list) or not 1 <= len(signers) <= 16
            or any(not isinstance(s, str) or not re.fullmatch("[a-f0-9]{64}", s) for s in signers)
            or len(set(signers)) != len(signers)
            or package.get("signer_sha256") != ",".join(sorted(signers))):
        return False
    features = "3" if package.get("screen") else "0"
    if "webview" in package:
        if (not package.get("screen") or package["webview"] != "com.google.android.webview"
                or package.get("tcp") and "network_api" not in package):
            return False
        features = "4"
    entries = application_entries(text, package)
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
            or stage.get("sha256") != package["sha256"] or not split_proof(stage, package)
            or not verified_flags(stage, package)
            or "aconfig" in package and not loaded_packages(text, entries[0][0], entries[1][0])
            or not assembly_proof(text, stage.get("pid"))
            or ("message=PREVIEW_HEAP " in text and not heap_proof(text, entries[1][0], preview_heap_mib(package)))
            or not contacts_proof(text, stage, entries[1][0], package)
            or not loopback_proof(text, stage, entries[1][0], package)):
        return False
    from android_document import proof as document_proof
    from android_album import proof as album_proof
    from android_picker import catalog as picker_catalog
    from android_notifications import catalog as notification_catalog
    from android_entry import profile as entry_proof
    if (not network_catalog_proof(text, stage, package)
            or not document_proof(package, stage, text, entries[1][0])
            or not album_proof(package, stage, text, entries[1][0])
            or not picker_catalog(package, stage, text, entries[1][0])
            or not notification_catalog(package, stage, text, entries[1][0])
            or not entry_proof(package, stage, text, entries[1][0], before_frame)):
        return False
    if any(stage.get(key) != package.get(key) for key in ("timezone", "locale")):
        return False
    if "timezone" in package and package.get("screen") and not before_frame:
        region = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-preview "
                  f"message=PREVIEW_REGION timezone={package['timezone']} locale={package['locale']}")
        if text.splitlines().count(region) != 1:
            return False
    services = package.get("offline_services")
    if services:
        if (stage.get("network_state") not in {"0", "1"}
                or "TrafficStats not initialized" in text
                or re.search(r"tag=SystemServiceRegistry message=No service published for: "
                             r"(?:appops|netstats|legacy_permission|connectivity|power|thermalservice) *$", text, re.MULTILINE)):
            return False
        if package.get("notes_demo") and package.get("screen") == "capture":
            denied = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-notes "
                      "message=NOTE_NETWORK_DENIED")
            if int(package["version"]) >= 5:
                if (stage.get("wake_lock") != "0" or "APK_POWER_ACQUIRE " in text
                        or text.splitlines().count(denied.replace("NETWORK", "POWER")) != 1):
                    return False
            if stage["network_state"] != "0" or text.splitlines().count(denied) != 1:
                return False
    if package.get("counter_demo") and int(package["version"]) >= 4:
        app = log(1, "bndroid-counter", "COUNTER_APPLICATION_OK")
        if int(package["version"]) >= 28 and not private_mapping_proof(text, entries[1][0], package.get("native_demo")):
            return False
        if int(package["version"]) >= 27:
            from android_task import action_queries
            if not action_queries(text, entries[1][0], package.get("activity")):
                return False
        if int(package["version"]) >= 25 and (app.get("components") != "1" or not component_query_proof(text)):
            return False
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
        if int(package["version"]) >= 23 and package.get("screen") == "capture" and not metadata_proof(text):
            return False
        if (int(package["version"]) >= 23 and package.get("native_demo")
                and not shared_counter_proof(text, entries[1][0])):
            return False
        if int(package["version"]) >= 22:
            if package.get("native_demo") and not ndk_proof(text, entries[1][0]):
                return False
            if package.get("screen") == "capture" and not watch_proof(text, entries[1][0]):
                return False
        if (int(package["version"]) >= 20 and package.get("screen") == "capture"
                and not configuration_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 19 and package.get("screen") == "capture"
                and (stage.get("sync_settings") != "1" or stage.get("sync_stats") != "1"
                     or not profile_proof(text, entries[1][0]))):
            return False
        if (int(package["version"]) >= 17 and package.get("screen") == "capture"
                and not broadcast_proof(text, entries[1][0], int(package["version"]) >= 18,
                                        int(package["version"]) >= 20, int(package["version"]) >= 21)):
            return False
        if (int(package["version"]) >= 16 and package.get("screen") == "capture"
                and not pipe_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 15 and package.get("screen") == "capture"
                and not device_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 14 and package.get("screen") == "capture"
                and not service_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 13 and package.get("screen") == "capture"
                and not channel_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 12 and package.get("screen") == "capture"
                and not background_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 10 and package.get("screen") == "capture"
                and (stage.get("wake_lock") != "1" or not power_proof(text, entries[1][0]))):
            return False
        if (int(package["version"]) >= 9 and package.get("screen") == "capture"
                and not alarm_proof(text, entries[1][0])):
            return False
        if (int(package["version"]) >= 8 and package.get("screen") == "capture"
                and not observer_proof(text, entries[1][0])):
            return False
        if package.get("screen"):
            callback = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-counter "
                        "message=COUNTER_PERMISSION_RESULT request=19 denied=1 async=1")
            lines = text.splitlines()
            if (lines.count(callback) != 1 or text.find("APK_ACTIVITY_SENT ") < 0
                    or not text.index("APK_ACTIVITY_SENT ") < text.index(callback) < text.find("APK_SCREEN_CLOSED ")):
                return False
    return True
