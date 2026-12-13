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
from android_relay_tls import NAME, READER, context
from android_tcp import routes

PACKAGE = "org.bndroid.relay"
ENTRY = PACKAGE + ".MessageActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
EXAMPLE = "你好，Bndroid"


class Messages:
    def __init__(self):
        self.latest = (secrets.token_hex(4), "还没有留言")
        self.next_token = secrets.token_hex(4)
        self.events = []


class Board(HTTPServer):
    def __init__(self, work, name, messages):
        self.name, self.messages = name, messages
        self.context = context(work, name, last=name == READER)
        super().__init__(("127.0.0.1", 0), Handler)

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
        messages = self.server.messages
        token, message = messages.latest
        reader = self.server.name == READER
        path = f"/messages/{token}" if reader else "/message"
        if (len(self.headers.get_all("Content-Length", [])) > 1 or self.path != path
                or self.headers.get_all("Host") != [self.server.name] or (reader and post)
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
            token, messages.next_token = messages.next_token, secrets.token_hex(4)
            messages.latest = (token, text)
        redirect = not reader and not post
        if len(messages.events) < 4:
            messages.events.append([self.server.name, self.command, 302 if redirect else 200, self.connection.version()])
        if redirect:
            self.send_response(302)
            self.send_header("Location", f"https://{READER}/messages/{token}")
            self.send_header("Content-Length", "0")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            return
        data = (token + "\n" + ("" if post else message)).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        self.respond(True)

    def do_GET(self):
        self.respond(False)


def plan(digest, token, *, locale="zh-CN"):
    prefix = {"zh-CN": "回执", "en-US": "Receipt", "ja-JP": "受領番号", "ko-KR": "수신 확인"}[locale]

    def step(button, field, text):
        return dict(tap=button, expect=dict(id=field, sha256=hashlib.sha256(text.encode()).hexdigest()))
    return dict(package=PACKAGE, component=ENTRY, install_sha256=digest, steps=[
        step("send", "receipt", prefix + "  " + token), step("fetch", "latest", EXAMPLE)])


def capture(row, summary):
    package = summary["package"]
    return (row.get("package") == PACKAGE and row.get("version") in (2, 3, 4, 5)
            and row.get("component") == ENTRY and package.get("signer_sha256") == CERT
            and routes(package.get("tcp") or {})[0].get("name") == NAME and "flow" in row["checks"])


def verify(row, summary, evidence, log):
    if not capture(row, summary):
        raise ValueError("未确认留言板签名和启动方式。")
    token = evidence["receipt"]
    tcp = row["tcp"]
    policy = routes(tcp["policy"])[0]
    expected = plan(row["install_sha256"], token, locale=row.get("locale") or "zh-CN")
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
            or not tcp["resolver"]["rejected"] or tcp["host"]["failed"]):
        raise ValueError("未能核对域名、系统证书、TLS 会话和留言回执。")
    if row["version"] == 2:
        if (len(routes(tcp["policy"])) != 1 or tcp["guest"]["connected"] != 2 or tcp["host"]["attempts"] != 2
                or tcp["guest"]["sent"] != tcp["host"]["sent"]
                or len(events) != 2 or [event[0] for event in events] != ["POST", "GET"]
                or any(ver not in ("TLSv1.2", "TLSv1.3") for _, ver in events)
                or len(records) != 4 or records[1::2] != [f"ANDROID_CA_STORE count={count}"] * 2
                or not all(re.fullmatch(rf"HTTPS_OK method={method} cipher=TLS_[A-Z0-9_]+", cipher)
                           for (method, _), cipher in zip(events, records[::2]))):
            raise ValueError("旧版留言板的 HTTPS 记录不完整。")
        row["tls"] = [event[1] for event in events]
    else:
        verify_redirect(tcp, records, events, count)
        row["tls"] = [event[3] for event in events]
        if row["version"] in (4, 5):
            verify_network(tcp, log, pid)
            row["checks"].append("Network.openConnection")
        row["checks"].extend(["HTTPS redirect", "TrafficStats"])
    row["checks"].append("HTTPS")


def verify_network(tcp, log, pid):
    sample = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-network "
              "message=AVAILABLE network=100 interface=bntcp0 hosts=2 default=1 legacy=1 callbacks=4 validated=0")
    lines = log.splitlines()
    lifecycle = ("APK_NETWORK_TRACK ", "APK_NETWORK_AVAILABLE ", "APK_NETWORK_RELEASE ")
    observed = [s for s in lines if "tag=bndroid-network " in s or s.startswith(lifecycle)]
    expected = []
    for key in (1, 2):
        expected.extend([f"APK_NETWORK_TRACK id={key} uid=10000",
                         f"APK_NETWORK_AVAILABLE id={key} network=100 uid=10000",
                         f"APK_NETWORK_RELEASE id={key} uid=10000", sample])
    post, get = "message=HTTPS_OK method=POST", "message=HTTPS_OK method=GET"
    if (tcp.get("network") != dict(callbacks=2, released=2, bound=2)
            or observed != expected or "APK_CONNECTIVITY_UNSUPPORTED" in log
            or not log.index(sample) < log.index(post) < log.rindex(sample)
            < log.index("APK_NETWORK_CONNECT ") < log.rindex("APK_NETWORK_CONNECT ") < log.index(get)):
        raise ValueError("未确认 Android 默认网络回调或指定网络的 HTTPS 请求。")


def verify_redirect(tcp, records, events, count):
    def require(condition):
        if not condition:
            raise ValueError("跨域跳转、服务端记录或 TrafficStats 字节数不一致。")

    table = tcp["routes"]
    require(len(table) == 2 and tcp["guest"]["connected"] == tcp["host"]["attempts"] == 3
            and tcp["resolver"]["mapped"] >= 2 and len(records) == 6)
    require([event[:3] for event in events] ==
            [[NAME, "POST", 200], [NAME, "GET", 302], [READER, "GET", 200]])
    require(all(len(event) == 4 and event[3] in ("TLSv1.2", "TLSv1.3") for event in events))
    require(len({r["policy"]["target"] for r in table}) == 2)
    for r, name, n in zip(table, (NAME, READER), (2, 1)):
        policy = r["policy"]
        require(policy["name"] == name and policy["port"] == 443 and policy["target"].startswith("127.0.0.1:")
                and r["guest"]["connected"] == r["host"]["attempts"] == n
                and r["guest"]["sent"] == r["host"]["sent"] > 0
                and r["guest"]["received"] == r["host"]["received"] > 0)
    previous = (0, 0)
    for i, (method, name) in enumerate((("POST", NAME), ("GET", READER))):
        result, roots, stats = records[i*3:i*3+3]
        require(re.fullmatch(rf"HTTPS_OK method={method} host={re.escape(name)} cipher=TLS_[A-Z0-9_]+", result)
                and roots == f"ANDROID_CA_STORE count={count}")
        match = re.fullmatch(r"TRAFFIC uid=(\d+) rx=(\d+) tx=(\d+) total_rx=(\d+) total_tx=(\d+)", stats)
        require(match and match[1] == "10000")
        rx, tx, total_rx, total_tx = map(int, match.groups()[1:])
        # This guest has a single app. Each sample follows disconnect().
        # Only the board has seen traffic when the POST completes.
        require(previous[0] < rx == total_rx and previous[1] < tx == total_tx)
        if i == 0:
            require(rx < table[0]["guest"]["received"] and tx < table[0]["guest"]["sent"])
        previous = (rx, tx)
    require(previous == (tcp["guest"]["received"], tcp["guest"]["sent"]))


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-board-") as work:
        subprocess.run(["bash", root / "fixtures/art-runtime/build-app.sh", "--relay"],
                       env=dict(env, BNDROID_ART_PROBE_DIR=work), check=True, timeout=120)
        apk = Path(work) / "relay.apk"
        info = inspect_apk(apk, env)
        if (info["package"] != PACKAGE or info["version"] != 5 or info["default"] != ENTRY
                or info["issues"] or info["signers"] != [CERT]
                or not {"android.permission.INTERNET", "android.permission.ACCESS_NETWORK_STATE"}
                <= set(info["permissions"])):
            raise ValueError("留言板安装包未通过核对。")
        messages = Messages()
        with Board(Path(work), NAME, messages) as server, Board(Path(work), READER, messages) as reader:
            env = dict(env, BNDROID_ANDROID_LOCALE=env.get("BNDROID_ANDROID_LOCALE", "zh-CN"), BNDROID_APK_SHA256=info["apk_sha256"],
                       BNDROID_APK_SET_SHA256=info["install_sha256"],
                       BNDROID_APK_TCP=f"{NAME}:443=127.0.0.1:{server.server_port},"
                                        f"{READER}:443=127.0.0.1:{reader.server_port}")
            env.pop("BNDROID_APK_STATIC_LAUNCH", None)
            if capture:
                flow = plan(info["install_sha256"], messages.next_token, locale=env["BNDROID_ANDROID_LOCALE"])
                env["BNDROID_APK_FLOW"] = json.dumps(flow, separators=(",", ":"))
            threads = [threading.Thread(target=s.serve_forever, daemon=True) for s in (server, reader)]
            for thread in threads:
                thread.start()
            try:
                print("本次演示使用本机两个临时 HTTPS 服务和独立证书。请使用示例数据。", flush=True)
                folder = run("relay", env, capture, apk, ENTRY)
            finally:
                server.shutdown()
                reader.shutdown()
                for thread in threads:
                    thread.join()
            if capture:
                token, message = messages.latest
                if message != EXAMPLE:
                    raise ValueError("临时服务未收到示例留言。")
                row = inspect(folder)
                evidence = dict(receipt=token, events=messages.events)
                summary = json.loads((folder / "summary.json").read_text())
                verify(row, summary, evidence, (folder / "serial.log").read_text(errors="replace"))
                (folder / "relay.json").write_text(json.dumps(evidence) + "\n")
                print(f"已核对域名解析、{row['cacerts']['count']} 张系统证书、"
                      f"默认网络回调、指定网络连接、跨域跳转、流量和留言回执。三次 HTTPS 连接使用 {'、'.join(row['tls'])}。")
            return folder
