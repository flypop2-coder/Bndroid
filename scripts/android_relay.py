"""Run a signed Android HttpURLConnection client against a disposable loopback HTTP server."""
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import threading

from android_apk_report import inspect
from android_flow import identity
from android_inspect import inspect_apk

PACKAGE = "org.bndroid.relay"
ENTRY = PACKAGE + ".MessageActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
EXAMPLE = "你好，Bndroid"


class Board(HTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.message = "还没有留言"
        self.token = secrets.token_hex(4)
        self.next_token = secrets.token_hex(4)
        self.events = []  # Retain at most three verbs to detect unexpected requests.


class Handler(BaseHTTPRequestHandler):
    timeout = 4
    server_version = "Bndroid"
    sys_version = ""

    def log_message(self, *args):
        pass

    def respond(self, post):
        length = self.headers.get("Content-Length", None if post else "0")
        if (len(self.headers.get_all("Content-Length", [])) > 1 or self.path != "/message"
                or self.headers.get("Host") != "10.0.2.2:8080"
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
            self.server.events.append(self.command)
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


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-board-") as work, Board() as server:
        subprocess.run(["bash", root / "fixtures/art-runtime/build-app.sh", "--relay"],
                       env=dict(env, BNDROID_ART_PROBE_DIR=work), check=True, timeout=120)
        apk = Path(work) / "relay.apk"
        info = inspect_apk(apk, env)
        if (info["package"] != PACKAGE or info["version"] != 1 or info["default"] != ENTRY
                or info["issues"] or info["signers"] != [CERT]
                or "android.permission.INTERNET" not in info["permissions"]):
            raise ValueError("留言板安装包未通过核对。")
        env = dict(env, BNDROID_ANDROID_LOCALE="zh-CN", BNDROID_APK_SHA256=info["apk_sha256"],
                   BNDROID_APK_SET_SHA256=info["install_sha256"],
                   BNDROID_APK_TCP=f"10.0.2.2:8080=127.0.0.1:{server.server_port}")
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        flow = plan(info["install_sha256"], server.next_token)
        if capture:
            env["BNDROID_APK_FLOW"] = json.dumps(flow, separators=(",", ":"))
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            print("仅为本次演示启动本机临时 HTTP 服务。请使用示例数据。", flush=True)
            folder = run("relay", env, capture, apk, ENTRY)
        finally:
            server.shutdown()
            thread.join()
        if capture:
            row = inspect(folder)
            tcp = row["tcp"]
            if (server.events != ["POST", "GET"] or server.message != EXAMPLE
                    or row["flow_sha256"] != identity(flow) or "TCP exchange" not in row["checks"]
                    or tcp["guest"] != tcp["host"] or tcp["host"]["connected"] != 2
                    or tcp["host"]["failed"] or tcp["host"]["attempts"] != 2):
                raise ValueError("未验证留言发送和读回。")
            print("已确认两次独立 TCP 连接、HTTP 写入、读取和屏幕文字。")
        return folder
