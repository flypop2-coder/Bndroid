"""Exercise HttpsURLConnection, AndroidCAStore and virtual DNS in a real Android app."""
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import threading

from android_apk_report import inspect
from android_flow import identity
from android_inspect import inspect_apk
from android_relay_tls import NAME, context

PACKAGE = "org.bndroid.relay"
ENTRY = PACKAGE + ".MessageActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
EXAMPLE = "你好，Bndroid"


class Board(HTTPServer):
    def __init__(self, work):
        self.context = context(work)
        super().__init__(("127.0.0.1", 0), Handler)
        self.message = "还没有留言"
        self.token = secrets.token_hex(4)
        self.next_token = secrets.token_hex(4)
        self.events = []

    def get_request(self):
        peer, client = super().get_request()
        try:
            peer.settimeout(8)
            return self.context.wrap_socket(peer, server_side=True), client
        except Exception:
            peer.close()
            raise


class Handler(BaseHTTPRequestHandler):
    timeout = 4
    server_version = "Bndroid"
    sys_version = ""

    def log_message(self, *args):
        pass

    def respond(self, post):
        length = self.headers.get("Content-Length", None if post else "0")
        if (len(self.headers.get_all("Content-Length", [])) > 1 or self.path != "/message"
                or self.headers.get("Host") != NAME
                or self.headers.get("Origin") or not length or not length.isascii()
                or len(length) > 3 or not length.isdecimal() or int(length) > 480
                or bool(int(length)) != post or self.headers.get("Transfer-Encoding")):
            self.send_error(400)
            return
        if post:
            data = self.rfile.read(int(length))
            try:
                text = data.decode("utf-8")
            except UnicodeError:
                text = ""
            if len(data) != int(length) or not text.strip() or len(text) > 120:
                self.send_error(400)
                return
            self.server.message = text
            self.server.token, self.server.next_token = self.server.next_token, secrets.token_hex(4)
        if len(self.server.events) < 3:
            self.server.events.append([self.command, self.connection.version()])
        data = (self.server.token + "\n" + ("" if post else self.server.message)).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        self.respond(True)

    def do_GET(self):
        self.respond(False)


def plan(digest, token):
    def step(button, field, text):
        return dict(tap=button, expect=dict(id=field, sha256=hashlib.sha256(text.encode()).hexdigest()))
    return dict(package=PACKAGE, component=ENTRY, install_sha256=digest, steps=[
        step("send", "receipt", "回执  " + token), step("fetch", "latest", EXAMPLE)])


def capture(row, summary):
    package = summary["package"]
    return (row.get("package") == PACKAGE and row.get("version") == 2
            and row.get("component") == ENTRY and package.get("signer_sha256") == CERT
            and (package.get("tcp") or {}).get("name") == NAME and "flow" in row["checks"])


def verify(row, summary, evidence, log):
    if not capture(row, summary):
        raise ValueError("未确认留言板签名和启动方式。")
    token = evidence["receipt"]
    tcp = row["tcp"]
    policy = tcp["policy"]
    expected = plan(row["install_sha256"], token)
    pid, = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                      r"message=Calling main entry android\.app\.ActivityThread *$", log, re.M)
    records = re.findall(rf"^ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-relay message=(.*)$", log, re.M)
    count = row["cacerts"]["count"]
    events = evidence["events"]
    shots = summary["screenshots"]
    if (len({shots[name] for name in ("activity.png", "step_01.png", "step_02.png")}) != 3
            or not re.fullmatch("[0-9a-f]{8}", token) or identity(expected) != row["flow_sha256"]
            or "TCP exchange" not in row["checks"] or "hostname" not in row["checks"]
            or policy.get("name") != NAME or policy["port"] != 443 or not policy["target"].startswith("127.0.0.1:")
            or not tcp["resolver"]["rejected"] or tcp["host"]["failed"] or tcp["guest"]["connected"] != 2
            or tcp["host"]["attempts"] != 2 or tcp["guest"]["sent"] != tcp["host"]["sent"]
            or len(events) != 2 or [event[0] for event in events] != ["POST", "GET"]
            or any(ver not in ("TLSv1.2", "TLSv1.3") for _, ver in events)
            or len(records) != 4 or records[1::2] != [f"ANDROID_CA_STORE count={count}"] * 2
            or not all(re.fullmatch(rf"HTTPS_OK method={method} cipher=TLS_[A-Z0-9_]+", cipher)
                       for (method, _), cipher in zip(events, records[::2]))):
        raise ValueError("未能核对域名、系统证书、TLS 会话和留言回执。")
    row["checks"].append("HTTPS")
    row["tls"] = [event[1] for event in events]


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-board-") as work:
        subprocess.run(["bash", root / "fixtures/art-runtime/build-app.sh", "--relay"],
                       env=dict(env, BNDROID_ART_PROBE_DIR=work), check=True, timeout=120)
        apk = Path(work) / "relay.apk"
        info = inspect_apk(apk, env)
        if (info["package"] != PACKAGE or info["version"] != 2 or info["default"] != ENTRY
                or info["issues"] or info["signers"] != [CERT]
                or "android.permission.INTERNET" not in info["permissions"]):
            raise ValueError("留言板安装包未通过核对。")
        with Board(Path(work)) as server:
            env = dict(env, BNDROID_ANDROID_LOCALE="zh-CN", BNDROID_APK_SHA256=info["apk_sha256"],
                       BNDROID_APK_SET_SHA256=info["install_sha256"],
                       BNDROID_APK_TCP=f"{NAME}:443=127.0.0.1:{server.server_port}")
            env.pop("BNDROID_APK_STATIC_LAUNCH", None)
            if capture:
                flow = plan(info["install_sha256"], server.next_token)
                env["BNDROID_APK_FLOW"] = json.dumps(flow, separators=(",", ":"))
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                print("本次演示使用本机临时 HTTPS 服务和独立证书。请使用示例数据。", flush=True)
                folder = run("relay", env, capture, apk, ENTRY)
            finally:
                server.shutdown()
                thread.join()
            if capture:
                if server.message != EXAMPLE:
                    raise ValueError("临时服务未收到示例留言。")
                row = inspect(folder)
                evidence = dict(receipt=server.token, events=server.events)
                summary = json.loads((folder / "summary.json").read_text())
                verify(row, summary, evidence, (folder / "serial.log").read_text(errors="replace"))
                (folder / "relay.json").write_text(json.dumps(evidence) + "\n")
                print(f"已核对域名解析、{row['cacerts']['count']} 张系统证书、"
                      f"两次 HTTPS 请求（{'、'.join(row['tls'])}）和留言回执。")
            return folder
