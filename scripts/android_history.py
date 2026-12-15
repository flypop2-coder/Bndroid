"""Local APK compatibility index reconstructed from prior guest evidence."""
from collections import Counter
from datetime import datetime, timezone
from html import escape
import json
from pathlib import Path
import re
import tempfile

from android_apk_report import inspect, progress_text
from art_runtime_evidence import completion_status

PASS = "framework-apk-passed"
RUN_NAME = re.compile(r"check\.[a-zA-Z0-9]+")
MODES = {"application": "应用初始化", "activity": "页面启动", "window": "交互窗口", "capture": "截图验收"}
ERRORS = (OSError, ValueError, TypeError, KeyError, AttributeError, IndexError, OverflowError)


def collect(directory):
    """Never trust an old pass flag without replaying the current evidence checks."""
    rows, skipped = [], []
    for path in directory.glob("check.*"):
        if not RUN_NAME.fullmatch(path.name) or path.is_symlink() or not path.is_dir():
            continue
        summary = path / "summary.json"
        try:
            if not summary.is_file() or summary.is_symlink():
                continue
            receipt = json.loads(summary.read_text())
            if receipt.get("mode") != "framework-apk":
                continue
            # Only read regular artifacts in this single recorded run.
            if any(p.is_symlink() or (p.suffix in {".png", ".json", ".log"} and not p.is_file())
                   for p in path.iterdir()):
                raise ValueError("invalid artifact")
            log = (path / "serial.log").read_text(errors="replace")
            if "COUNTER_NATIVE_STOP_ARMED" in log.splitlines() and receipt["package"].get("native_demo"):
                skipped.append(dict(run=path.name, reason="probe"))
                continue
            row = inspect(path)
            if not row:
                raise ValueError("missing APK receipt")
            if row["status"] in (PASS, "apk-closed-before-frame", "apk-closed-after-permission"):
                replay = completion_status(log, "framework-apk", receipt["package"])
                missing_capture = row["status"] == PASS and receipt.get("capture_error")
                if replay != row["status"] or missing_capture or receipt.get("full_android_apps") is not False:
                    raise ValueError("incomplete guest run")
            if row["status"] == PASS and "flow" in row["checks"]:
                import android_address
                if android_address.demo_capture(row, receipt):
                    android_address.verify(row, receipt, log)
                import android_relay
                if android_relay.capture(row, receipt):
                    android_relay.verify(row, receipt, json.loads((path / "relay.json").read_text()), log)
            stamp = datetime.fromtimestamp(summary.stat().st_mtime, timezone.utc)
            row["recorded"] = stamp.isoformat(timespec="microseconds")
            row["shots"] = sorted(receipt["screenshots"]) if row["mode"] == "capture" and row["status"] == PASS else []
            if not all(re.fullmatch(r"[a-z0-9_-]+\.png", s) for s in row["shots"]):
                raise ValueError("invalid image name")
            if not re.fullmatch("[0-9a-f]{64}", row["install_sha256"]):
                raise ValueError("invalid install digest")
            if any(not isinstance(row[key], str) and row[key] is not None for key in
                   ("build", "locale", "timezone", "acceleration")) or not isinstance(row["build"], str):
                raise ValueError("invalid build metadata")
            rows.append(row)
        except ERRORS:
            skipped.append(dict(run=path.name, reason="incomplete"))
    rows.sort(key=lambda row: (row["recorded"], row["run"]), reverse=True)
    return rows, sorted(skipped, key=lambda row: row["run"])


def passed(row):
    return (row["status"] == PASS and not row.get("blocker")
            and (not row.get("document") or "document-open" in row["checks"]))


def index(rows, skipped):
    """Compare the same installation, entry point, mode, region and Framework only."""
    latest, issues, groups, api = [], {}, set(), {}
    for row in rows:
        identity = tuple(row[k] for k in ("package", "component", "install_sha256", "mode",
                                          "framework_sha256", "build", "locale", "timezone")) + (
            row.get("flow_sha256"), (row.get("aconfig") or {}).get("files_sha256"),
            (row.get("app_files") or {}).get("slot"),
            json.dumps(row.get("tcp_policy"), sort_keys=True), row.get("network_api"),
            json.dumps(row.get("entry_intent"), sort_keys=True), json.dumps(row.get("document"), sort_keys=True),
            json.dumps(row.get("album"), sort_keys=True), json.dumps(row.get("picker"), sort_keys=True),
            json.dumps(row.get("expansions"), sort_keys=True),
            row.get("reader_demo"), row.get("notifications"), row.get("create_document"), row.get("save_to"), row.get("edit_copy"),
            row.get("media_grants"), row.get("gestures"), row.get("home_check"), row.get("share_out"), row.get("share_action"),
            (row.get("cacerts") or {}).get("files_sha256"),
            row.get("temporary_contacts"), row.get("contacts_demo"),
            (row.get("vcard") or {}).get("sha256"), row.get("contact_search"), row.get("contact_detail"))
        if identity in groups:
            continue
        groups.add(identity)
        latest.append(row["run"])
        counts = api.setdefault(row["target"], dict(verified=0, failed=0, diagnostics=0))
        verified = passed(row)
        counts["verified" if verified else "failed"] += 1
        if row["gaps"]:
            counts["diagnostics"] += 1
        for gap in row["gaps"]:
            issues.setdefault(gap, dict(verified=[], failed=[]))["verified" if verified else "failed"].append(row["run"])
    return dict(schema=1, runs=rows, skipped=skipped, latest=latest,
                targets={str(key): value for key, value in sorted(api.items())},
                diagnostics=dict(sorted(issues.items())))


def label(row):
    checks = set(row["checks"])
    if row.get("blocker"):
        return "依赖受阻"
    if row["status"] == "missing-gesture-proof":
        return "手势或后台恢复未通过"
    if row["status"] == "missing-flow-proof":
        return "操作未完成"
    if row["status"] == "apk-closed-after-permission":
        return "收到权限结果后退出"
    if row["status"] == "apk-closed-before-frame":
        return "首屏前退出"
    if row["status"] != PASS:
        return "未通过"
    if {"content-view", "copy-fields", "contacts-edit", "contacts-delete"} <= checks:
        return "名片详情与复制"
    if {"home-return", "calculator-paste"} <= checks:
        return "桌面计算与草稿粘贴"
    if {"home-return", "task-resume"} <= checks:
        return "回到桌面与恢复应用"
    if {"shade", "edge-back", "task-resume", "draft-restored"} <= checks:
        return "手势与草稿恢复"
    if "entry-send" in checks:
        return "分享文字与读回" if "flow" in checks and row.get("package") == "org.bndroid.notes" else "接收分享文字"
    if "contact-card" in checks:
        return "原版通讯录直达详情"
    if {"document-open", "pdf-pages"} <= checks:
        return "PDF 原生渲染、翻页与返回"
    if "document-open" in checks:
        return "从文件读入并保存笔记" if "flow" in checks and row.get("package") == "org.bndroid.notes" else "打开只读文件"
    if "document-ready" in checks:
        return "已提供文件，应用未打开"
    if "entry-view" in checks:
        return "打开链接"
    if "entry-search" in checks:
        return "应用内搜索"
    if "Network.openConnection" in checks:
        return "系统网络回调与 HTTPS 跳转"
    if "HTTPS redirect" in checks:
        return "跨域 HTTPS 与流量核对"
    if "HTTPS" in checks:
        return "HTTPS 留言与读回"
    if "TCP exchange" in checks:
        return "TCP 双向传输"
    if "typed-input" in checks:
        return "键盘输入与文字核对"
    if "flow" in checks:
        return "点击与文字核对"
    if {"contact-detail", "contact-search", "vcard-import"} <= checks:
        return "原版通讯录搜索与详情"
    if "album-viewer" in checks:
        return "相册、大图与侧滑返回"
    if "album-navigation" in checks:
        return "图片列表"
    if {"contact-search", "vcard-import", "temporary-contacts"} <= checks:
        return "名片导入与搜索"
    if {"tabs", "organize", "temporary-contacts"} <= checks:
        return "通讯录与整理"
    if {"tabs", "stopwatch"} <= checks:
        return "秒表与切页"
    if "stroke" in checks:
        return "触控绘画"
    if {"appsearch", "SQLite", "keyboard"} <= checks:
        return "编辑与版本搜索"
    if {"SQLite", "keyboard"} <= checks:
        return "编辑与存档"
    if {"navigation", "results", "singleTop"} <= checks:
        return "页面复用与结果回传"
    if {"navigation", "results", "taps"} <= checks:
        return "点击与回传"
    return {"application": "应用初始化", "activity": "页面启动",
            "window": "窗口与退出", "capture": "首屏与退出"}[row["mode"]]


def element(row, latest):
    run = row["run"]
    name, mode = escape(row["package"]), MODES[row["mode"]]
    checked = passed(row)
    status = escape(label(row))
    color = "ok" if checked else "fail"
    brief = " · ".join([row["abi"], mode, f'版本 {row["version"]}'])
    details = " · ".join([row["locale"] or "默认语言", row["timezone"] or "默认时区"])
    if row.get("gestures"):
        details += " · 手势与后台恢复"
    if row.get("album"):
        details += f" · {len(row['album'])} 张图片"
    if row.get("media_grants"):
        details += " · 临时媒体库"
    if document := row.get("document"):
        details += f" · {document['mime']} · {document['size']:,} 字节 · {document['sha256'][:12]}"
    if entry := row.get("entry_intent"):
        details += " · " + entry["kind"].upper() + " " + entry["sha256"][:12]
    if tcp := row.get("tcp"):
        for service in tcp.get("routes", [tcp]):
            policy = service["policy"]
            details += (f" · TCP {policy.get('name', policy['address'])}:{policy['port']} → {policy['target']}"
                        f" · 已连接 {service['guest']['connected']} 次 · 发送 {service['host']['sent']} B"
                        f" · 接收 {service['guest']['received']} B")
            if service["host"].get("failed"):
                details += f" · 失败 {service['host']['failed']} 次"
        if net := tcp.get("network"):
            details += f" · 默认网络回调 {net['callbacks']} 次 · 指定网络连接 {net['bound']} 次"
        if row.get("tls"):
            details += " · " + " / ".join(row["tls"])
        if resolver := tcp.get("resolver"):
            details += f" · 域名命中 {resolver['mapped']} 次 · 拒绝 {resolver['rejected']} 次"
        if roots := row.get("cacerts"):
            details += f" · 系统证书 {roots['count']} 张"
    if row.get("share_out"):
        details += f" · 分享 {row['share']['bytes']} 字节" if row.get("share") else " · 未导出文件"
    elif state := row.get("app_files"):
        details += f" · 本地存档 {state['slot'][:8]} · 已保存 {state['output']['generation']} 次"
    if row.get("temporary_contacts"):
        details += " · 临时通讯录"
        if row.get("vcard") and "vcard-import" in row["checks"]:
            details += f"（导入 {int(row['vcard']['count'])} 张）"
    if row.get("aconfig"):
        flags = row["aconfig"]
        details += " · 系统开关 " + flags["files_sha256"][:12]
        if "Aconfig" in row["checks"]:
            details += f"（核对 {int(flags['samples'])} 项）"
    if row.get("flow_sha256"):
        details += " · 操作脚本 " + row["flow_sha256"][:12]
    notes = "".join(f"<li>{escape(g)}</li>" for g in row["gaps"])
    if row.get("blocker"):
        notes = f"<li>已核对截图，应用要求 {escape(row['blocker'])} 才能继续。</li>" + notes
    kernel = f'<p>内核 SHA-256　{escape(row["kernel_sha256"])}</p>' if row.get("kernel_sha256") else ""
    result = escape(row["status"])
    time = datetime.fromisoformat(row["recorded"]).astimezone().strftime("%Y-%m-%d %H:%M:%S")
    images = "".join(f'<a href="../{run}/{escape(shot)}">{escape(shot[:-4])}</a>' for shot in row["shots"])
    evidence = " · ".join(escape(c) for c in row["checks"])
    progress = escape(progress_text(row))
    sizes = row.get("storage")
    storage = ""
    if sizes:
        values = [sizes[k] / 1048576 for k in ("size", "unpacked_bytes", "native_bytes", "installed_bytes",
                                               "rootfs_bytes", "rootfs_capacity")]
        storage = ("<p>安装包 {:.2f} MiB · 解压后 {:.2f} MiB · 提取库 {:.2f} MiB · 安装占用 {:.2f} MiB"
                   " · 只读镜像 {:.2f} / {:.0f} MiB</p>").format(*values)
    first = f'<a href="../{run}/activity.png">首屏 ↗</a>' if "activity.png" in row["shots"] else ""
    return f"""<article data-latest="{int(latest)}" data-ok="{int(checked)}" data-blocked="{int(bool(row.get('blocker')))}" data-gap="{int(bool(notes))}"
                       data-api="{row['target']}" data-mode="{row['mode']}">
        <div class="headline"><strong>{name}</strong><span class="{color}">{status}</span></div>
        <p>API {row['minimum']} → {row['target']} · {escape(brief)} · {escape(details)}</p>
        {f'<p>{progress}</p>' if progress else ''}
        <div class="meta">{time} · {escape(run)} · {row['install_sha256'][:12]} {first}</div>
        {f'<ul>{notes}</ul>' if notes else ''}
        <details><summary>运行详情</summary><p>{escape(row['component'])}</p>
        <p>{result} · {escape(row['build'])}</p><p>安装包 SHA-256　{row['install_sha256']}</p>
        {kernel}{storage}<p>{evidence}</p><div class="shots">{images}</div></details></article>"""


def page(data):
    latest = set(data["latest"])
    rows = data["runs"]
    total = len(latest)
    verified = sum(r["run"] in latest and passed(r) for r in rows)
    packages = len({r["package"] for r in rows})
    api = "".join(f'<option value="{t}">API {t}</option>' for t in data["targets"])
    modes = "".join(f'<option value="{k}">{v}</option>' for k, v in MODES.items())
    items = "".join(element(row, row["run"] in latest) for row in rows)
    excluded = Counter(r["reason"] for r in data["skipped"])
    issues = "".join(f'<tr><td>{escape(gap)}</td><td>{len(r["failed"])}</td><td>{len(r["verified"])}</td></tr>'
                     for gap, r in data["diagnostics"].items())
    return """<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'">
<title>Bndroid · 本机兼容性记录</title>
<style>
*{box-sizing:border-box}body{max-width:1050px;margin:auto;padding:4vw 5vw;background:#f5f6f4;color:#172e2a;
font:16px/1.6 system-ui,sans-serif}h1{letter-spacing:-.04em;font-size:clamp(30px,5vw,48px);margin:12px 0}
header,.headline,nav,.filters,.shots{display:flex;align-items:center;gap:10px;flex-wrap:wrap}header,.headline{justify-content:space-between}
header b{letter-spacing:.18em}a,summary{color:#176653;cursor:pointer}a{text-underline-offset:4px}
article,section{padding:20px 24px;background:#fff;border:1px solid #dce3df;border-radius:14px;margin:12px 0;overflow-wrap:anywhere}
input,select{padding:10px 12px;font:inherit;border-radius:9px;border:1px solid #adbeb6;background:white;color:inherit;min-width:0}
input{flex:1;min-width:min(210px,100%)}select{max-width:100%}p{margin:.4em 0}form{margin-top:32px}
.meta,ul,details,p,output{font-size:14px;color:#52655e}strong{font-size:18px}summary{margin-top:10px}
.ok,.fail{font-size:14px;font-weight:600;padding:3px 12px;border-radius:24px}
.ok{background:#ddf3e9;color:#116348}.fail{background:#fceddf;color:#964615}
ul{padding-left:20px;margin:8px 0}table{width:100%;border-collapse:collapse}td,th{text-align:left;border-bottom:1px solid #dde5e0;padding:8px 4px}
[hidden]{display:none!important}output{display:block;margin:14px 0}nav{gap:20px}
</style><header><b>BNDROID</b><nav><a href="history.json">JSON</a><a href="report.md">明细表</a></nav></header>""" + f"""
<h1>本机兼容性记录</h1><p>{packages} 个应用 · {len(rows)} 份记录 · 最近的 {total} 组中有 {verified} 组通过对应检查</p>
<p>每组按安装包、入口、框架、地区、临时通讯录权限、运行方式和操作流程区分，以本机记录修改时间排序。结果仅覆盖实际执行的步骤。</p>
<p>未计入 {excluded['probe']} 次故障探针和 {excluded['incomplete']} 份无法复核的记录。</p>
<section><details><summary>最近各组记录中的接口诊断 · {len(data['diagnostics'])} 项</summary>
<p>同一条诊断也可能出现在成功的运行中。出现次数无法直接说明故障原因。</p>
<table><thead><tr><th>诊断</th><th>未通过</th><th>已通过</th></tr></thead><tbody>{issues}</tbody></table></details></section>
<form class="filters" onsubmit="return false">
<input type="search" placeholder="搜索包名、入口、接口或运行编号" aria-label="搜索记录">
<select id="scope" aria-label="时间范围"><option value="1">每组最近一次</option><option value="">所有记录</option></select>
<select id="api" aria-label="目标 API"><option value="">目标 API</option>{api}</select>
<select id="mode" aria-label="运行方式"><option value="">运行方式</option>{modes}</select>
<select id="state" aria-label="筛选结果"><option value="">全部结果</option><option value="1">已通过</option>
<option value="0">未通过</option><option value="blocked">依赖受阻</option><option value="gap">有诊断</option></select></form>
<output aria-live="polite"></output><main>{items}</main>
""" + """<script>
const find = s => document.querySelector(s), cards = Array.from(document.querySelectorAll('article'));
function filter() {
  const term = find('input').value.trim().toLowerCase();
  const state = find('#state').value;
  let count = 0;
  for (const card of cards) {
    const d = card.dataset;
    card.hidden = (find('#scope').value && d.latest !== '1') ||
      (find('#api').value && d.api !== find('#api').value) ||
      (find('#mode').value && d.mode !== find('#mode').value) ||
      (state && (state === 'gap' ? d.gap !== '1' : state === 'blocked' ? d.blocked !== '1' : d.ok !== state)) ||
      !card.textContent.toLowerCase().includes(term);
    if (!card.hidden) count++;
  }
  find('output').textContent = count ? '显示 ' + count + ' 份记录' : '没有匹配的记录，请调整筛选条件。';
}
find('form').addEventListener('input', filter);
find('form').addEventListener('change', filter);
filter();
</script></html>"""


def report(directory: Path):
    from android_apk_report import markdown
    rows, skipped = collect(directory)
    if not rows:
        raise ValueError("还没有可复核的 APK 运行记录。请先运行一次应用。")
    data = index(rows, skipped)
    out = Path(tempfile.mkdtemp(prefix="history.", dir=directory))
    (out / "history.json").write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n")
    (out / "report.md").write_text("\n".join(markdown(rows)) + "\n")
    preview = out / "index.html"
    preview.write_text(page(data), encoding="utf-8")
    print(f"已复核 {len(rows)} 份 APK 运行记录，共 {len(data['latest'])} 组。\n{preview.as_uri()}")
    return preview
