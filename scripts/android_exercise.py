"""QEMU transport adapter. Action selection and evidence checks live in Rust."""
import json
import re
import subprocess
import time

from android_rust import tool
from mobile_ui_qmp import key_press, tap


def plan_for(package, sha, entry, *, folder=None, log=None, grid=None):
    args = [tool("check-app"), package, sha, entry]
    if grid is not None:
        args.extend(["--grid", grid])
    elif folder is not None:
        args.append(folder)
    result = subprocess.run(args, input=log or "", capture_output=True, text=True, timeout=40)
    if result.returncode:
        raise ValueError(result.stderr.strip() or "应用操作验证失败。")
    return json.loads(result.stdout)


def plan(package, **evidence):
    if (package.get("screen") != "capture" or package.get("locale") != "en-US"
            or bool(package.get("notifications")) != (package.get("exercise") == "Stopwatch")
            or bool(package.get("system_bars")) != bool(package.get("notifications"))
            or package.get("split_count")
            or package.get("configuration_splits") or package.get("expansions")
            or package.get("install_sha256", package["sha256"]) != package["sha256"]):
        raise ValueError("Invalid exercise session")
    result = plan_for(package["package"], package["sha256"], package["launcher"], **evidence)
    if result is None and "grid" in evidence:
        return None
    if result["app"] != package.get("exercise") or result["sdk"]:
        raise ValueError("Wrong exercise")
    return result


def review(folder, log, package):
    result = plan(package, folder=folder, log=log)
    return {"activity.png", *(step["name"] + ".png" for step in result["steps"])}


def play(qmp, read, grab, deadline, package, artifacts):
    def wait_for(pattern):
        limit = min(deadline, time.monotonic() + 16)
        while time.monotonic() < limit:
            text = read()
            if re.search(r"^(?:APK_SESSION_FAILED|APK_SCREEN_CLOSED|kernel panic:)", text, re.M):
                raise RuntimeError("应用在操作中退出。")
            if re.search(pattern, text, re.M):
                return
            time.sleep(.06)
        raise TimeoutError("操作后没有收到新的界面。")

    touches = keys = 0
    actions = plan(package)["steps"]
    for step in actions:
        action = step["action"]
        print("应用操作  " + step["name"], flush=True)
        if action != "wait" and "tap" in action:
            tap(qmp, *action["tap"])
            touches += 1
            wait_for(rf"^APK_FRAME seq=\d+ touches={touches}$")
        elif action != "wait" and "type" in action:
            for key in action["type"]:
                key_press(qmp, "spc" if key == " " else key)
                keys += 1
                wait_for(rf"^APK_KEY_FRAME seq=\d+ events={keys}$")
        elif action != "wait":
            raise ValueError("Invalid exercise step")
        delay = step["settle_ms"] / 1000
        if time.monotonic() + delay >= deadline:
            raise TimeoutError("应用操作超时。")
        time.sleep(delay)
        grab(step["name"])
        if step["name"] in ("easy-board", "easy"):
            limit = min(deadline, time.monotonic() + 90)
            while True:
                resolved = plan(package, grid=artifacts / (step["name"] + ".png"))
                if resolved:
                    actions.extend(resolved["steps"][len(actions):])
                    break
                if time.monotonic() > limit:
                    raise TimeoutError("超时，未检测到完整的数独棋盘。")
                time.sleep(1)
                grab(step["name"])
