"""Verify a complete explicit Activity visit in the supervised Counter app."""
import re


def navigation_proof(text, pid, sequence, frames):
    lines = text.splitlines()
    base = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    app = base + "bndroid-counter message=COUNTER_"
    preview = base + "bndroid-preview message=PREVIEW_"
    task = f"seq={sequence} visit=1"
    steps = [f"APK_TASK_STEP {task} step={n}" for n in range(2, 10)]
    rejected = f"APK_TASK_REJECTED seq={sequence}"
    opening = "APK_TASK_OPEN " + task
    if ([s for s in lines if s.startswith("APK_TASK_STEP ")] != steps
            or [s for s in lines if s.startswith("APK_TASK_OPEN ")] != [opening]
            or lines.count(rejected) != 2 or "APK_TASK_SCHEDULE_FAILED" in text):
        return False
    sequence_numbers = []
    for stage in ("CHILD", "PARENT"):
        numbers = re.findall("^" + re.escape(preview + stage + "_FRAME seq=") + r"(\d+)$", text, re.MULTILINE)
        if len(numbers) != 1:
            return False
        sequence_numbers.append(int(numbers[0]))
    child, parent = sequence_numbers
    if not 1 < child < parent < frames:
        return False
    ordered = [
        app + "TARGETS_CHECKED", opening, preview + "PARENT_PAUSED", steps[0],
        preview + "PARENT_STOPPED", steps[1], app + "DETAILS_OPEN count=1",
        preview + "CHILD_ATTACHED", f"APK_FRAME seq={child} touches=2",
        preview + f"CHILD_FRAME seq={child}", f"APK_TASK_BACK {task}", steps[3],
        preview + "CHILD_PAUSED", steps[4], preview + "CHILD_STOPPED", steps[5],
        preview + "CHILD_DESTROYED", steps[6], app + "PARENT_RESUMED count=1",
        preview + "PARENT_RESTORED", f"APK_FRAME seq={parent} touches=2",
        preview + f"PARENT_FRAME seq={parent}", f"APK_ACTIVITY_BACK seq={sequence}",
    ]
    if any(lines.count(line) != 1 for line in ordered):
        return False
    # activityResumed is one-way. The client may already have restored
    # focus before the manager processes that Binder call. Both the
    # acknowledgement and the frame must precede Back for the same visit.
    for callback, step, back in (
        (app + "DETAILS_OPEN count=1", steps[2], f"APK_TASK_BACK {task}"),
        (app + "PARENT_RESUMED count=1", steps[7], f"APK_ACTIVITY_BACK seq={sequence}"),
    ):
        if not lines.index(callback) < lines.index(step) < lines.index(back):
            return False
    positions = [lines.index(line) for line in ordered]
    return positions == sorted(positions) and all(i < positions[0] for i, line in enumerate(lines) if line == rejected)
