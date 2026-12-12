"""Verify explicit Activity visits in the supervised Counter app."""
import re


def navigation_proof(text, pid, sequence, frames, version=2):
    lines = text.splitlines()
    base = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    app = base + "bndroid-counter message=COUNTER_"
    preview = base + "bndroid-preview message=PREVIEW_"
    results = version >= 3
    rejected = f"APK_TASK_REJECTED seq={sequence}"
    checked = app + "TARGETS_CHECKED"
    back = f"APK_ACTIVITY_BACK seq={sequence}"
    if (lines.count(checked) != 1 or lines.count(back) != 1 or "APK_TASK_SCHEDULE_FAILED" in text
            or lines.count(rejected) != (4 if results else 2)
            or any(i > lines.index(checked) for i, line in enumerate(lines) if line == rejected)):
        return False

    end = lines.index(back)
    visits = 2 if results else 1
    starts = [i for i, line in enumerate(lines) if line.startswith("APK_TASK_OPEN ")]
    if len(starts) != visits or lines.index(checked) >= starts[0] or starts[-1] >= end:
        return False
    previous = 1
    expected_tasks = [rejected] * (4 if results else 2)
    for visit, (start, stop) in enumerate(zip(starts, starts[1:] + [end]), 1):
        task = f"seq={sequence} visit={visit}"
        steps = [f"APK_TASK_STEP {task} step={n}" for n in range(2, 10)]
        opening = "APK_TASK_OPEN " + task
        block = lines[start:stop]
        numbers = []
        for stage in ("CHILD", "PARENT"):
            pattern = re.escape(preview + stage + "_FRAME seq=") + r"(\d+)"
            values = [int(m[1]) for line in block if (m := re.fullmatch(pattern, line))]
            if len(values) != 1:
                return False
            numbers.append(values[0])
        child, parent = numbers
        if not previous < child < parent < frames:
            return False
        previous = parent
        task_back = [f"APK_TASK_BACK {task}"] if visit == 1 else []
        delivery = [f"APK_TASK_RESULT {task}"] if results else []
        callback = [app + f"RESULT request={41+visit} result={1-visit} count={visit}"] if results else []
        expected_tasks += [opening, *steps[:3], *task_back, *steps[3:7], *delivery, steps[7]]
        ordered = [
            opening, preview + "PARENT_PAUSED", steps[0], preview + "PARENT_STOPPED", steps[1],
            app + "DETAILS_OPEN count=1", preview + "CHILD_ATTACHED",
            f"APK_FRAME seq={child} touches={visit+1}", preview + f"CHILD_FRAME seq={child}",
            *task_back, steps[3], preview + "CHILD_PAUSED", steps[4], preview + "CHILD_STOPPED",
            steps[5], preview + "CHILD_DESTROYED", steps[6], *delivery, *callback,
            app + f"PARENT_RESUMED count={visit}", preview + "PARENT_RESTORED",
            f"APK_FRAME seq={parent} touches={visit*2}", preview + f"PARENT_FRAME seq={parent}",
        ]
        if any(block.count(line) != 1 for line in ordered + [steps[2], steps[7]]):
            return False
        # activityResumed is one-way. An acknowledgement may arrive after
        # focus restoration but must precede Back or the next task start.
        if (not block.index(app + "DETAILS_OPEN count=1") < block.index(steps[2])
                < block.index(task_back[0] if task_back else steps[3])
                or block.index(app + f"PARENT_RESUMED count={visit}") >= block.index(steps[7])):
            return False
        positions = [block.index(line) for line in ordered]
        if positions != sorted(positions):
            return False
    return ([line for line in lines if line.startswith("APK_TASK_")] == expected_tasks
            and sum(line.startswith(app + "RESULT ") for line in lines) == (2 if results else 0))
