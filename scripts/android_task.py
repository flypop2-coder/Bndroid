"""Verify ordered Activity transitions, callbacks and actual presented frames."""
import re


def entry_proof(text, pid, sequence):
    app = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_ENTRY_"
    records = [line for line in text.splitlines()
               if line.startswith("APK_ENTRY_") or "tag=bndroid-counter message=COUNTER_ENTRY_" in line]
    return (records == [
        f"APK_ENTRY_QUEUED seq={sequence} nested=1 result=0",
        f"APK_ENTRY_FINISH seq={sequence}",
        f"APK_ENTRY_SKIPPED_RESUME seq={sequence}",
        f"APK_ENTRY_DESTROY_REQUEST seq={sequence}",
        app + "DESTROYED",
        f"APK_ENTRY_DESTROYED seq={sequence}",
        f"APK_ENTRY_REPLACED seq={sequence} component=org.bndroid.counter.CounterActivity",
        app + "READY original=1 root=1",
    ] and 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(records[0])
        < text.find(records[-1]) < text.find("message=COUNTER_ACTIVITY_OK ")
        < text.find("APK_ACTIVITY_RESUMED ") < text.find("APK_ACTIVITY_STARTED "))


def action_queries(text, pid, activity):
    """Two PackageManager lookups, with the app's own negative checks and a live override."""
    app = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
    single = "APK_ACTION_QUERY single=1 disabled=0"
    expected = [single, "APK_ACTION_QUERY single=0 disabled=0", app + "ROUTE_QUERY matched=1 rejected=8"]
    if activity:
        expected += ["APK_COMPONENT_SET state=2", "APK_ACTION_QUERY single=1 disabled=1",
                     "APK_COMPONENT_SET state=0", single]
    rows = [line for line in text.splitlines() if line.startswith(("APK_ACTION_QUERY ", "APK_COMPONENT_SET "))
            or "message=COUNTER_ROUTE_QUERY " in line]
    return (rows == expected and 0 <= text.find("APK_BIND_SENT ") < text.find(single)
            < text.find(expected[2]) < text.find(app + "APPLICATION_OK ")
            and (not activity or text.find(app + "APPLICATION_OK ") < text.find(expected[3])
                 < text.rfind(single) < text.find(app + "PROFILE_OK ")))


def action_visits(text, pid, sequence):
    """Only the first of the two visits to StepActivity resolves by action."""
    app = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
    task = f"APK_TASK_OPEN seq={sequence} visit="
    step = app + "STEP_OPEN count=1 caller=details"
    records = [line for line in text.splitlines() if line.startswith(("APK_ACTION_START ", "APK_TASK_OPEN "))
               or "message=COUNTER_ROUTE_DELIVERED " in line or "message=COUNTER_STEP_OPEN " in line]
    return records == [task + "1", task + "2", "APK_ACTION_START result=1", task + "3",
                       app + "ROUTE_DELIVERED action=1", step, task + "4",
                       app + "ROUTE_DELIVERED action=0", step]


def counter_taps(version):
    return 10 if version >= 11 else 8 if version >= 7 else 5 if version >= 3 else 3


def panel_proof(text, pid, frames):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-"
    app, host = prefix + "counter message=COUNTER_RESET_", prefix + "preview message=PREVIEW_"
    events = [row for row in text.splitlines()
              if "tag=bndroid-counter message=COUNTER_RESET_" in row
              or re.search("tag=bndroid-preview message=PREVIEW_(?:PANEL|UNCOVERED)", row)]
    if len(events) != 10:
        return False
    previous = 0
    position = text.find("message=COUNTER_PARENT_RESUMED count=6")
    if position < 0:
        return False
    for visit in range(2):
        prompt, geometry, shown, dismiss, hidden = events[visit*5:visit*5+5]
        bounds = re.fullmatch(re.escape(host) + r"PANEL type=1000 x=(\d+) y=(\d+) width=(\d+) height=(\d+) focus=1",
                              geometry)
        if (prompt != app + "PROMPT count=6" or dismiss != app + "DISMISSED count=6" or not bounds):
            return False
        x, y, w, h = map(int, bounds.groups())
        if min(w, h) <= 0 or abs(x*2+w-720) > 1 or abs(y*2+h-1600) > 1:
            return False
        for line, preceding, stage, taps in ((shown, (prompt, geometry), "PANEL", 8 + visit),
                                             (hidden, (dismiss,), "UNCOVERED", 8 + visit*2)):
            marker = re.fullmatch(re.escape(host + stage) + r"_FRAME seq=(\d+)", line)
            if not marker or not previous < int(marker[1]) <= frames:
                return False
            previous = int(marker[1])
            receipt = f"APK_FRAME seq={previous} touches={taps}"
            if text.splitlines().count(receipt) != 1:
                return False
            for item in (*preceding, receipt, line):
                position = text.find(item + "\n", position + 1)
                if position < 0:
                    return False
    return position < text.find("APK_ACTIVITY_BACK ")


def navigation_proof(text, pid, sequence, frames, version=2):
    if version >= 11 and not panel_proof(text, pid, frames):
        return False
    lines = text.splitlines()
    base = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    app = base + "bndroid-counter message=COUNTER_"
    preview = base + "bndroid-preview message=PREVIEW_"
    results, nested = version >= 3, version >= 7
    rejected = f"APK_TASK_REJECTED seq={sequence}"
    checked = app + "TARGETS_CHECKED"
    back = f"APK_ACTIVITY_BACK seq={sequence}"
    count = 10 if version >= 27 else 4 if results else 2
    if version >= 27 and not action_visits(text, pid, sequence):
        return False
    if (lines.count(checked) != 1 or lines.count(back) != 1 or lines.count(rejected) != count
            or any(i > lines.index(checked) for i, line in enumerate(lines) if line == rejected)):
        return False

    # Each entry identifies the visit, whether it opens, and the number
    # of tablet taps when the visible Activity changes. Back adds no tap.
    transitions = [(1, True, 2), (1, False, 2)]
    if results:
        transitions.append((2, True, 3))
        if nested:
            transitions += [(3, True, 4), (3, False, 5), (4, True, 6), (4, False, 6)]
        transitions.append((2, False, 7 if nested else 4))
    expected_tasks = [rejected] * count
    expected_app = []
    rows = [i for i, line in enumerate(lines) if line.startswith("APK_TASK_OPEN ")
            or (line.startswith("APK_TASK_STEP ") and line.endswith(" step=5"))]
    if len(rows) != len(transitions) or not lines.index(checked) < rows[0] < rows[-1] < lines.index(back):
        return False

    previous = 1
    for index, (visit, opening, touches) in enumerate(transitions):
        task = f"seq={sequence} visit={visit}"
        step = {n: f"APK_TASK_STEP {task} step={n}" for n in range(2, 10)}
        end = rows[index + 1] if index + 1 < len(rows) else lines.index(back)
        block = lines[rows[index]:end]
        stage = "CHILD" if opening else "PARENT"
        mark = preview + stage + "_FRAME seq="
        shown = [int(m[1]) for line in block if (m := re.fullmatch(re.escape(mark) + r"(\d+)", line))]
        if len(shown) != 1 or not previous < shown[0] < frames:
            return False
        previous = shown[0]
        frame = [f"APK_FRAME seq={previous} touches={touches}", mark + str(previous)]
        if opening:
            start = "APK_TASK_OPEN " + task
            opened = app + ("STEP_OPEN count=1 caller=details" if visit >= 3 else "DETAILS_OPEN count=1")
            end_back = [f"APK_TASK_BACK {task}"] if visit in (1, 4) else []
            expected_tasks += [start, step[2], step[3], step[4], *end_back]
            expected_app.append(opened)
            ordered = [start, preview + "PARENT_PAUSED", step[2], preview + "PARENT_STOPPED", step[3],
                       opened, preview + "CHILD_ATTACHED", *frame, *end_back]
            resumed, ack = opened, step[4]
        else:
            delivery = [f"APK_TASK_RESULT {task}"] if results else []
            if visit >= 3:
                callback = [app + f"STEP_RESULT request=71 result={visit-4} step=5"]
                resumed = app + "DETAILS_RESUMED step=5"
            else:
                value = 6 if nested and visit == 2 else visit
                callback = [app + f"RESULT request={41+visit} result={1-visit} count={value}"] if results else []
                resumed = app + f"PARENT_RESUMED count={value}"
            expected_tasks += [step[5], step[6], step[7], step[8], *delivery, step[9]]
            expected_app += [*callback, resumed]
            ordered = [step[5], preview + "CHILD_PAUSED", step[6], preview + "CHILD_STOPPED", step[7],
                       preview + "CHILD_DESTROYED", step[8], *delivery, *callback, resumed,
                       preview + "PARENT_RESTORED", *frame]
            ack = step[9]
        # activityResumed is one-way. It may race with drawing, but must
        # follow the app callback and precede the next transition.
        if ([line for line in block if line in ordered] != ordered
                or block.count(ack) != 1 or block.index(resumed) >= block.index(ack)):
            return False
    actions = tuple(app + key for key in ("RESULT ", "STEP_", "DETAILS_", "PARENT_RESUMED "))
    return ([line for line in lines if line.startswith("APK_TASK_")] == expected_tasks
            and [line for line in lines if line.startswith(actions)] == expected_app)
