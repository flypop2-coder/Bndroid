"""Bounded local tap and TextView assertions for the Android software display."""
import hashlib
import json
import re
import time
from pathlib import Path

from mobile_ui_qmp import key_press, tap

LIMIT = 16
ID = r"[A-Za-z_][A-Za-z0-9_]{0,79}"
CLASS = r"[a-zA-Z_$][a-zA-Z0-9_$]*(?:\.[a-zA-Z_$][a-zA-Z0-9_$]*)+"
HASH = r"[0-9a-f]{64}"


def unique(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("操作脚本中有重复的字段。")
    return obj


def keyboard_events(value):
    """Expand a spelling into a closed set of physical keys. No host text injection."""
    if isinstance(value, str) and re.fullmatch(r"[a-zA-Z0-9 ]{1,48}", value):
        return ["spc" if char == " " else char for char in value]
    if isinstance(value, dict) and isinstance(value.get("text"), str):
        mode, spelling = value.get("ime"), value["text"]
        if mode == "hangul" and set(value) == {"ime", "text"} and re.fullmatch("[a-zA-Z]{1,46}", spelling):
            return ["f5", *spelling, "f5"]
        if (mode in ("pinyin", "kana") and set(value) == {"ime", "text", "candidate"}
                and type(value["candidate"]) is int and 1 <= value["candidate"] <= 5
                and re.fullmatch(r"[a-z]{1,24}" if mode == "pinyin" else r"[a-z-]{1,40}", spelling)):
            toggle = "f2" if mode == "pinyin" else "f4"
            return [toggle, *("minus" if c == "-" else c for c in spelling), str(value["candidate"]), toggle]
    raise ValueError("输入需要英文字符，或指定拼音、日语罗马字及候选编号，或韩语两套式键位。")


def keyboard_digest(value):
    # Preserve existing ASCII receipts. The new form binds mode and selection as well.
    data = value if isinstance(value, str) else json.dumps(value, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(data.encode("ascii")).hexdigest()


def load_flow(path, *, keyboard=None):
    path = Path(path)
    if not path.is_file():
        raise ValueError("请选择可读的 JSON 操作脚本。")
    with path.open("rb") as source:
        raw = source.read(16385)
    if len(raw) > 16384:
        raise ValueError("操作脚本超过 16 KiB。")
    try:
        plan = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    except (UnicodeError, json.JSONDecodeError, RecursionError) as exc:
        raise ValueError("操作脚本必须是 UTF-8 JSON 文件。") from exc
    if not isinstance(plan, dict) or not isinstance(plan.get("steps"), list):
        raise ValueError("操作脚本缺少步骤。")
    typed = []
    for step in plan["steps"]:
        if isinstance(step, dict) and "type" in step:
            value = step.pop("text", None)
            if "ime" in step:
                value = dict(text=value, ime=step.pop("ime"))
                if "candidate" in step:
                    value["candidate"] = step.pop("candidate")
            elif not isinstance(value, str):
                raise ValueError("键盘输入内容必须是字符串。")
            if keyboard is None or set(step) != {"type", "expect"}:
                raise ValueError("输入步骤需要编辑框 ID 和预期文字。")
            events = keyboard_events(value)
            typed.append(value)
            step.update(length=len(events), digest=keyboard_digest(value))
        if not isinstance(step, dict) or "expect" not in step:
            continue
        assertion = step["expect"]
        if (not isinstance(assertion, dict) or assertion.keys() != {"id", "text"}
                or not isinstance(assertion["text"], str) or len(assertion["text"]) > 256):
            raise ValueError("请填写要核对的控件 ID 和不超过 256 字的预期文字。")
        assertion["sha256"] = hashlib.sha256(assertion.pop("text").encode("utf-8")).hexdigest()
    validate(plan)
    if typed:
        keyboard.extend(typed)
    return plan


def validate(plan):
    def matches(value, pattern):
        return isinstance(value, str) and re.fullmatch(pattern, value)

    if (not isinstance(plan, dict) or plan.keys() != {"package", "component", "install_sha256", "steps"}
            or not matches(plan["install_sha256"], HASH)
            or any(not matches(plan[k], CLASS) or len(plan[k]) > 255 for k in ("package", "component"))
            or not isinstance(plan["steps"], list) or not 1 <= len(plan["steps"]) <= LIMIT):
        raise ValueError("脚本需要包名、MAIN 入口、安装摘要和 1 到 16 步操作。")
    for step in plan["steps"]:
        if not isinstance(step, dict):
            raise ValueError("操作步骤无效。")
        if "type" in step:
            if (step.keys() != {"type", "length", "digest", "expect"} or not matches(step["type"], ID)
                    or type(step["length"]) is not int or not 1 <= step["length"] <= 48
                    or not matches(step["digest"], HASH)):
                raise ValueError("键盘输入步骤无效。")
        elif step.keys() not in ({"tap"}, {"tap", "expect"}) or not matches(step["tap"], ID):
            raise ValueError("每一步需要一个可点击的 Android 控件 ID。")
        if "expect" in step:
            check = step["expect"]
            if (not isinstance(check, dict) or check.keys() != {"id", "sha256"}
                    or not matches(check["id"], ID) or not matches(check["sha256"], HASH)):
                raise ValueError("控件文字比对配置无效。")
    if sum(s.get("length", 0) for s in plan["steps"]) > 96:
        raise ValueError("单个脚本最多发送 96 次按键。")
    if "expect" not in plan["steps"][-1]:
        raise ValueError("最后一步必须核对显示文字。")


def check_identity(plan, package, component, digest):
    validate(plan)
    if (plan["package"], plan["component"], plan["install_sha256"]) != (package, component, digest):
        raise ValueError("操作脚本的包名、入口或安装摘要与本次 APK 不一致。")


def encoded(plan, package):
    check_identity(plan, package["package"], package["launcher"],
                   package.get("install_sha256", package["sha256"]))
    if package.get("screen") != "capture" or any(package.get(k + "_demo") for k in ("paint", "clock", "counter", "notes")):
        raise ValueError("操作脚本只能用于本地 APK 截图模式。")

    def action(step):
        if "type" in step:
            return f"@{step['type']}.{step['length']}.{step['digest']}"
        return step["tap"]

    return ",".join(action(step) + (":" + step["expect"]["id"] + ":" + step["expect"]["sha256"]
                                    if "expect" in step else "") for step in plan["steps"])


def identity(plan):
    if plan is None:
        return None
    validate(plan)
    return hashlib.sha256(json.dumps(plan, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def names(plan):
    return [f"step_{i:02d}" for i in range(1, len(plan["steps"]) + 1)]


def prefix(pid):
    return f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_FLOW "


def signals(text, pid):
    # Only the adapter running inside the attached ActivityThread reports
    # a match. The click coordinates come from a presented, visible View.
    pattern = re.compile(r"step=(\d{1,2}) seq=(\d{1,10}) x=(-?\d{1,4}) y=(-?\d{1,4})")
    start = prefix(pid)
    for line in text.splitlines():
        if line.startswith(start):
            match = pattern.fullmatch(line[len(start):])
            if not match:
                raise ValueError("无效的操作步骤记录。")
            yield tuple(map(int, match.groups()))


def plan_record(pid, wire):
    digest = hashlib.sha256(wire.encode("ascii")).hexdigest()
    return f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PLAN sha256={digest}"


def keyboard_inputs(plan, raw):
    values = json.loads(raw)
    steps = [step for step in plan["steps"] if "type" in step]
    if (not isinstance(values, list) or len(steps) != len(values)
            or any(len(keyboard_events(value)) != step["length"]
                   or keyboard_digest(value) != step["digest"]
                   for value, step in zip(values, steps))):
        raise ValueError("键盘输入与操作脚本不匹配。")
    return iter(values)


def play(qmp, read, grab, deadline, package):
    import os
    plan = package["flow"]
    wire = encoded(plan, package)
    owners = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                        r"message=Calling main entry android\.app\.ActivityThread *$", read(), re.MULTILINE)
    if len(owners) != 1:
        raise RuntimeError("无法确认操作脚本的应用进程。")
    pid, shots = owners[0], names(plan)
    values = keyboard_inputs(plan, os.environ.get("BNDROID_APK_KEYS", "[]"))
    sent = 0
    if read().splitlines().count(plan_record(pid, wire)) != 1:
        raise RuntimeError("本次运行没有确认脚本摘要。")
    for step in range(len(shots) + 1):
        # The first HTTPS request can initialize Conscrypt and a redirect
        # can require another handshake. Keep the overall guest deadline.
        until = min(deadline, time.monotonic() + (30 if package.get("tcp") else 12))
        stable, since = None, 0
        while time.monotonic() < until:
            text = read().rpartition("\n")[0]
            if any(s in text for s in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "kernel panic:",
                                       "APK_SESSION_FAILED", "APK_SCREEN_CLOSED ", "APK_ACTIVITY_FINISH ")):
                raise RuntimeError(f"应用在第 {step} 步已停止。")
            last = list(signals(text, pid))
            if last and last[-1][0] == step:
                _, seq, x, y = last[-1]
                if last[-1] != stable:
                    stable, since = last[-1], time.monotonic()
                elif time.monotonic() - since >= 0.45 and seq > 0:
                    if step == len(shots) and (x, y) == (-1, -1):
                        grab(shots[-1])
                        return
                    if step < len(shots) and (x, y) == (-3, -3) and "type" in plan["steps"][step]:
                        if step:
                            grab(shots[step - 1])
                        print(f"操作 {step + 1}/{len(shots)}  输入文字", flush=True)
                        for key in keyboard_events(next(values)):
                            sent += 1
                            key_press(qmp, key)
                            limit = min(deadline, time.monotonic() + 8)
                            while not re.search(rf"^APK_KEY_FRAME seq=\d+ events={sent}$", read(), re.M):
                                if time.monotonic() >= limit:
                                    raise TimeoutError("没有收到输入后的画面。")
                                time.sleep(0.06)
                        break
                    if step < len(shots) and 0 <= x < 720 and 0 <= y < 1600 and "tap" in plan["steps"][step]:
                        if step:
                            grab(shots[step - 1])
                        print(f"操作 {step + 1}/{len(shots)}  {plan['steps'][step]['tap']}", flush=True)
                        tap(qmp, x, y)
                        break
            time.sleep(0.08)
        else:
            grab(f"waiting_{step:02d}")
            detail = "未找到首个可点击控件" if not step else f"第 {step} 步后未确认预期内容或下一控件"
            raise TimeoutError(detail)


def proof(package, text, pid, closed):
    """Correlate visible controls, keyboard and pointer input, and post-input frames."""
    plan = package["flow"]
    try:
        wire = encoded(plan, package)
        receipt = plan_record(pid, wire)
        if (text.splitlines().count(receipt) != 1 or "APK_FRAME seq=1 touches=0" not in text
                or text.index(receipt) > text.index("APK_FRAME seq=1 touches=0")):
            return False
        count = len(plan["steps"])
        taps = sum("tap" in action for action in plan["steps"])
        if closed.get("touches") != str(taps):
            return False
        observations = iter(signals(text, pid))
        step = phase = last = match_frame = 0
        touches = sent = remaining = 0
        presented = key_frame = False
        point = None
        done = False
        for line in text.splitlines():
            if line.startswith("APK_FRAME "):
                frame = re.fullmatch(rf"APK_FRAME seq=(\d{{1,10}}) touches={touches}", line)
                if not frame or int(frame[1]) <= last:
                    return False
                last = int(frame[1])
                presented = key_frame = True
            elif line.startswith("APK_KEY_FRAME "):
                sent += 1
                if not remaining or not key_frame or line != f"APK_KEY_FRAME seq={last} events={sent}":
                    return False
                remaining -= 1
                if not remaining:
                    step += 1
                key_frame = False
            elif line.startswith(prefix(pid)):
                at, seq, x, y = next(observations)
                if (not presented or remaining or phase or at != step
                        or (seq != last and not (touches == 0 and seq > last >= 3))
                        or seq <= match_frame):
                    return False
                match_frame = seq
                done = False
                if (x, y) == (-2, -2):
                    point = None
                elif step == count:
                    if (x, y) != (-1, -1):
                        return False
                    done = True
                elif (x, y) == (-3, -3) and "type" in plan["steps"][step]:
                    remaining = plan["steps"][step]["length"]
                    point = None
                    presented = key_frame = False
                elif "tap" in plan["steps"][step] and 0 <= x < 720 and 0 <= y < 1600:
                    point = (x, y)
                else:
                    return False
            elif line.startswith("APK_POINTER "):
                if not point or done or line != f"APK_POINTER action={phase} x={point[0]} y={point[1]}":
                    return False
                if phase:
                    point = None
                    presented = False
                    touches += 1
                    step += 1
                phase ^= 1
        return (done and phase == remaining == 0 and touches == taps and step == count
                and max(match_frame, last) <= int(closed["frames"])
                and (not taps or last == int(closed["frames"])))
    except (AttributeError, IndexError, KeyError, ValueError, TypeError, StopIteration):
        return False
