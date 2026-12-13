"""Bounded local tap and TextView assertions for the Android software display."""
import hashlib
import json
import re
import time
from pathlib import Path

from mobile_ui_qmp import tap

LIMIT = 16
ID = r"[A-Za-z_][A-Za-z0-9_]{0,79}"
CLASS = r"[a-zA-Z_$][a-zA-Z0-9_$]*(?:\.[a-zA-Z_$][a-zA-Z0-9_$]*)+"
HASH = r"[0-9a-f]{64}"


def unique(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("操作脚本中有重复的字段。")
    return obj


def load_flow(path):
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
    for step in plan["steps"]:
        if not isinstance(step, dict) or "expect" not in step:
            continue
        assertion = step["expect"]
        if (not isinstance(assertion, dict) or assertion.keys() != {"id", "text"}
                or not isinstance(assertion["text"], str) or len(assertion["text"]) > 256):
            raise ValueError("请填写要核对的控件 ID 和不超过 256 字的预期文字。")
        assertion["sha256"] = hashlib.sha256(assertion.pop("text").encode("utf-8")).hexdigest()
    validate(plan)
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
        if (not isinstance(step, dict) or step.keys() not in ({"tap"}, {"tap", "expect"})
                or not matches(step["tap"], ID)):
            raise ValueError("每一步需要一个可点击的 Android 控件 ID。")
        if "expect" in step:
            check = step["expect"]
            if (not isinstance(check, dict) or check.keys() != {"id", "sha256"}
                    or not matches(check["id"], ID) or not matches(check["sha256"], HASH)):
                raise ValueError("控件文字比对配置无效。")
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
    return ",".join(step["tap"] + (":" + step["expect"]["id"] + ":" + step["expect"]["sha256"]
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


def play(qmp, read, grab, deadline, package):
    plan = package["flow"]
    wire = encoded(plan, package)
    owners = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                        r"message=Calling main entry android\.app\.ActivityThread *$", read(), re.MULTILINE)
    if len(owners) != 1:
        raise RuntimeError("无法确认操作脚本的应用进程。")
    pid, shots = owners[0], names(plan)
    if read().splitlines().count(plan_record(pid, wire)) != 1:
        raise RuntimeError("本次运行没有确认脚本摘要。")
    for step in range(len(shots) + 1):
        until = min(deadline, time.monotonic() + 12)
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
                    if step < len(shots) and 0 <= x < 720 and 0 <= y < 1600:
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
    """Correlate each matched View, broker down/up pair and post-input frame."""
    plan = package["flow"]
    try:
        wire = encoded(plan, package)
        receipt = plan_record(pid, wire)
        if (text.splitlines().count(receipt) != 1 or "APK_FRAME seq=1 touches=0" not in text
                or text.index(receipt) > text.index("APK_FRAME seq=1 touches=0")):
            return False
        count = len(plan["steps"])
        if closed.get("touches") != str(count):
            return False
        observations = iter(signals(text, pid))
        step = phase = last = match_frame = 0
        presented = False
        point = None
        done = False
        for line in text.splitlines():
            if line.startswith("APK_FRAME "):
                frame = re.fullmatch(rf"APK_FRAME seq=(\d{{1,10}}) touches={step}", line)
                if not frame or int(frame[1]) <= last:
                    return False
                last = int(frame[1])
                presented = True
            elif line.startswith(prefix(pid)):
                at, seq, x, y = next(observations)
                if (not presented or phase or at != step or (seq != last and not (step == 0 and seq > last >= 3))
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
                elif 0 <= x < 720 and 0 <= y < 1600:
                    point = (x, y)
                else:
                    return False
            elif line.startswith("APK_POINTER "):
                if not point or done or line != f"APK_POINTER action={phase} x={point[0]} y={point[1]}":
                    return False
                if phase:
                    point = None
                    presented = False
                    step += 1
                phase ^= 1
        return done and phase == 0 and step == count and match_frame <= last == int(closed["frames"])
    except (AttributeError, KeyError, ValueError, TypeError, StopIteration):
        return False
