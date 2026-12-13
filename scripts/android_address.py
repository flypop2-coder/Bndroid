"""Disposable, opt-in Android contacts demo and checks for its standard ContentResolver operations."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

from android_flow import identity, validate
from android_inspect import inspect_apk

PACKAGE = "org.bndroid.address"
ENTRY = PACKAGE + ".CardActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
STEPS = (
    ("rename", "editor", "林夏"), ("add", "person", "林夏"),
    ("rename", "editor", "林小夏"), ("add", "person", "林小夏"),
    ("star", "status", "已收藏"), ("find", "status", "已读回名片"),
    ("remove", "status", "要删除这张名片吗？"), ("cancel", "status", "已保留名片"),
    ("remove", "status", "要删除这张名片吗？"), ("remove", "status", "已删除"),
)


DETAILS = (
    ("details", "saved_name", "林小夏"), ("copy_number", "feedback", "已复制电话"),
    ("copy_email", "feedback", "已复制邮箱"), ("back_to_card", "status", "已读回名片"),
)


def plan(digest, version=1, *, locale="zh-CN"):

    def expected(value):
        if locale == "zh-CN" or value in ("林夏", "林小夏"):
            return value
        labels = {
            "已收藏": ("Favorited", "お気に入りに追加", "즐겨찾기에 추가됨"),
            "已读回名片": ("Contact loaded", "読み込みました", "연락처 불러옴"),
            "要删除这张名片吗？": ("Delete this contact?", "削除しますか？", "삭제할까요?"),
            "已保留名片": ("Contact kept", "削除を中止しました", "연락처 유지됨"),
            "已删除": ("Deleted", "削除しました", "삭제됨"),
            "已复制电话": ("Phone copied", "電話番号をコピーしました", "전화번호 복사됨"),
            "已复制邮箱": ("Email copied", "メールをコピーしました", "이메일 복사됨"),
        }
        return labels[value][("en-US", "ja-JP", "ko-KR").index(locale)]

    if version not in (1, 2, 3, 4):
        raise ValueError("不支持的临时名片版本。")
    steps = STEPS if version == 1 else STEPS[:6] + DETAILS + STEPS[6:]
    data = dict(package=PACKAGE, component=ENTRY, install_sha256=digest,
                steps=[dict(tap=tap, expect=dict(id=field, sha256=hashlib.sha256(expected(value).encode()).hexdigest()))
                       for tap, field, value in steps])
    validate(data)
    return data


def proof(text, pid, version=1):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-address message=ADDRESS_"
    preview = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    flow = preview + "FLOW step="
    ready = preview + "CONTACTS_READY grants=7 initial=0"
    events = [prefix + "READY empty=1 rollback=1 permissions=1 accounts=0",
              prefix + "COMMIT event=insert", prefix + "COMMIT event=update", prefix + "COMMIT event=star",
              prefix + "SEARCH match=1 fields=3", prefix + "COMMIT event=delete"]
    notify = "APK_CONTENT_NOTIFY uris=1 delivered=1"
    lines = text.splitlines()
    transitions = [line for line in lines if line.startswith(("APK_TASK_", "APK_CONTENT_START "))]
    detail = []
    last = 10
    if version in (2, 3, 4):
        last += len(DETAILS)
        start = "APK_CONTENT_START result=0"
        opened = "APK_TASK_OPEN seq=1 visit=1"
        step = {i: f"APK_TASK_STEP seq=1 visit=1 step={i}" for i in range(2, 10)}
        if transitions != [start, opened, *step.values()]:
            return False
        view = prefix + "VIEW source=provider fields=3 starred=1"
        phone = prefix + "COPY field=phone readback=1"
        email = prefix + "COPY field=email readback=1"
        events[-1:-1] = [view, phone, email]
        detail = [start, opened, preview + "PARENT_PAUSED", step[2], preview + "PARENT_STOPPED", step[3],
                  view, preview + "CHILD_ATTACHED", preview + "CHILD_FRAME seq=", flow + "7 ",
                  phone, flow + "8 ", email, flow + "9 ", step[5], preview + "CHILD_PAUSED", step[6],
                  preview + "CHILD_STOPPED", step[7], preview + "CHILD_DESTROYED", step[8],
                  preview + "PARENT_RESTORED", preview + "PARENT_FRAME seq=", flow + "10 "]
        if not (0 <= text.find(view) < text.find(step[4]) < text.find(phone)
                and text.find(step[9]) < text.find(flow + "11 ")):
            return False
    elif version != 1 or transitions:
        return False
    queries = []
    expected = events
    if version in (3, 4):
        services = prefix + "SERVICES dialer=0 held=0 spelling=0 providers=0"
        expected = [services, *events]
        queries = ["APK_ROLE_QUERY held_query=0 result=0", "APK_ROLE_QUERY held_query=1 result=0",
                   "APK_SPELL_QUERY type=enabled result=0", "APK_SPELL_QUERY type=current result=0",
                   "APK_SPELL_QUERY type=list result=0", services]
        if any(marker in text for marker in ("APK_ROLE_UNSUPPORTED ", "APK_SPELL_UNSUPPORTED ",
                                              "No service published for: role", "No service published for: textservices")):
            return False
    if ([line for line in lines if "tag=bndroid-address message=ADDRESS_" in line] != expected
            or [line for line in lines if line.startswith("APK_CONTENT_NOTIFY ")] != [notify] * 4
            or "APK_CONTENT_UNSUPPORTED " in text):
        return False
    # Cursor observers may additionally register and close for each query.
    order = ["APK_BIND_SENT ", ready, "APK_BOUND ", "APK_ACTIVITY_SENT ", *queries, events[0],
             "APK_CONTENT_REGISTER descendants=1", "APK_FRAME seq=1 ", flow + "1 ", notify, events[1],
             flow + "2 ", flow + "3 ", notify, events[2], flow + "4 ", notify, events[3],
             flow + "5 ", events[4], flow + "6 ", *detail, flow + f"{last-1} ", notify, events[-1], flow + f"{last} ",
             "APK_ACTIVITY_PAUSED ", "APK_CONTENT_UNREGISTER removed=1", "APK_SCREEN_CLOSED "]
    at = -1
    for marker in order:
        at = text.find(marker, at + 1)
        if at < 0:
            return False
    return True


def demo_capture(row, summary):
    return (row["package"] == PACKAGE and row["component"] == ENTRY and row["version"] in (1, 2, 3, 4)
            and summary["package"].get("signer_sha256") == CERT and "flow" in row["checks"]
            and row.get("flow_sha256") == identity(plan(row["install_sha256"], row["version"],
                                                       locale=row.get("locale") or "zh-CN")))


def verify(row, summary, text):
    pids = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                      r"message=Calling main entry android\.app\.ActivityThread *$", text, re.M)
    if not demo_capture(row, summary) or len(pids) != 1 or not proof(text, pids[0], row["version"]):
        raise ValueError("缺少临时名片的签名、操作、读写或回滚记录。")
    if row["version"] in (3, 4):
        row["checks"].extend(["role-query", "spell-checkers"])
    if row["version"] in (2, 3, 4):
        shots = summary["screenshots"]
        if (len({shots[f"step_{n:02d}.png"] for n in (6, 7, 8, 9)}) != 4
                or shots["step_10.png"] != shots["step_06.png"]):
            raise ValueError("缺少名片详情、复制或返回的画面。")
        row["checks"].extend(["content-view", "copy-fields"])
    row["checks"].extend(["batch-rollback", "contacts-edit", "contacts-search", "contacts-delete"])


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-address-") as work:
        build = root / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--address"], check=True, timeout=120,
                       env=dict(env, BNDROID_ART_PROBE_DIR=work))
        source = Path(work) / "address.apk"
        env = dict(env, BNDROID_ANDROID_LOCALE=env.get("BNDROID_ANDROID_LOCALE", "zh-CN"), BNDROID_APK_TEMPORARY_CONTACTS="1")
        info = inspect_apk(source, env)
        if (info["package"] != PACKAGE or info["version"] != 4 or info["issues"]
                or info["default"] != ENTRY or info["signers"] != [CERT]):
            raise ValueError("临时名片安装包不符合要求。")
        env.update(BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"])
        if capture:
            env["BNDROID_APK_FLOW"] = json.dumps(plan(info["install_sha256"], info["version"],
                                                      locale=env["BNDROID_ANDROID_LOCALE"]), separators=(",", ":"))
        return run("address", env, capture, source, ENTRY)
