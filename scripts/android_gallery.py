"""Offline gallery of verified, local QEMU captures. No JavaScript or network resources."""
from html import escape

SCENES = {
    "paint": ("原版画板", "Android 16 SDK", "用虚拟触控笔画出连续线条",
              (("activity", "打开画板"), ("stroke", "画出笔迹"))),
    "notes": ("随手记", "Android SQLite", "保存、清空、读回，再切换两个版本",
              (("activity", "空白编辑器"), ("first", "保存第一版"), ("typed", "输入第二行"),
               ("saved", "再次保存"), ("cleared", "清空编辑区"), ("restored", "读回内容"),
               ("previous", "上一版"), ("latest", "最新版本"))),
    "counter": ("计数器", "ARM64 JNI", "打开详情，取消一次，再把新计数传回主页",
                (("activity", "打开主页"), ("increment", "加一"), ("details", "查看详情"),
                 ("returned", "取消并返回"), ("updated", "加一并返回"), ("reset", "清零"))),
}
CLOCK = ("原版时钟", "Android 16 SDK", "查看本地时间，开始、暂停和重置秒表，再切换定时器",
         (("activity", "本地时间"), ("stopwatch", "秒表"), ("running", "开始计时"), ("elapsed", "持续走时"),
          ("paused", "暂停"), ("zero", "重置"), ("timer", "定时器"), ("clock", "回到时钟")))
OPENCALC = ("OpenCalc", "原版 APK 3.2.1", "输入 6 × 7，核对预览值，按等号后确认结果为 42",
            (("activity", "打开计算器"), ("step_01", "输入 6"), ("step_02", "选择乘号"),
             ("step_03", "预览结果"), ("step_04", "确认 42")))
BILL = ("一起算", "独立模块", "将 100 元分给 3 人，再多加两分，每人正好 33.34 元",
        (("activity", "打开账单"), ("step_01", "输入 1"), ("step_02", "输入 10"), ("step_03", "两人平分"),
         ("step_04", "三人分摊"), ("step_05", "输入小数点"), ("step_06", "输入角"), ("step_07", "三人平分")))
ADDRESS = ("临时名片", "Android 通讯录", "新建名片、修改姓名、收藏、查询，再取消和确认删除",
           (("activity", "空白名片"), ("step_01", "填入示例"), ("step_02", "批量保存"),
            ("step_03", "修改姓名"), ("step_04", "更新名片"), ("step_05", "收藏"),
            ("step_06", "查询读回"), ("step_07", "请求删除"), ("step_08", "取消删除"),
            ("step_09", "再次确认"), ("step_10", "删除完成")))
CONTACTS = ("原版通讯录", "Android 16 SDK", "在空白临时通讯录中打开「整理」，再返回联系人列表",
            (("activity", "空白通讯录"), ("organize", "切到整理"), ("contacts", "返回通讯录")))
FEATURED = {"contacts": "organize", "address": "step_05", "bill": "step_04", "opencalc": "step_04",
            "paint": "stroke", "notes": "latest", "counter": "updated", "clock": "clock"}


def kernel_note(captures):
    kernels = {row.get("kernel_sha256") for row, _ in captures.values()}
    if None in kernels:
        return "部分历史记录未保留内核摘要。"
    if len(kernels) == 1:
        return "同一内核镜像 · SHA-256 " + next(iter(kernels))[:12]
    return f"这些运行记录使用了 {len(kernels)} 份不同的内核镜像。"


def flag_note(captures):
    rows = [row for row, _ in captures.values()]
    flags = [row.get("aconfig") for row in rows if "Aconfig" in row["checks"] and row.get("aconfig")]
    if not flags:
        return ""
    if len(flags) != len(rows) or any(f != flags[0] for f in flags):
        return "各次启动使用的系统开关配置不同，或部分旧记录缺少配置核对结果。"
    return (f"同一套 Android 系统开关 · {flags[0]['flags']:,} 项出厂值"
            f" · 每次启动抽查 {flags[0]['samples']} 项 · SHA-256 {flags[0]['files_sha256'][:12]}")


def gallery(captures):
    cards = []
    cases = dict(SCENES)
    if "clock" in captures:
        cases["clock"] = CLOCK
    if "opencalc" in captures:
        cases["opencalc"] = OPENCALC
    if "bill" in captures:
        cases["bill"] = BILL
        if "draft-restore" in captures["bill"][0]["checks"]:
            cases["bill"] = (BILL[0], BILL[1], "分摊余数，暂存账单，清空金额、修改人数后再取回",
                             BILL[3] + (("step_08", "暂存账单"), ("step_09", "清空金额"),
                                        ("step_10", "改成两人"), ("step_11", "取回金额和人数")))
    if "address" in captures:
        cases["address"] = ADDRESS
        if "content-view" in captures["address"][0]["checks"]:
            captions = [caption for _, caption in ADDRESS[3]]
            captions[3] = "修改姓名和电话"
            captions[7:7] = ["打开详情", "复制电话", "复制邮箱", "返回名片"]
            steps = tuple((f"step_{i:02d}" if i else "activity", caption) for i, caption in enumerate(captions))
            cases["address"] = (*ADDRESS[:2], "编辑联系人，打开已保存的详情，复制电话和邮箱，再返回删除", steps)
    if "contacts" in captures:
        cases["contacts"] = CONTACTS
        if "vcard-import" in captures["contacts"][0]["checks"]:
            steps = (("activity", "已导入名片"),) + CONTACTS[3][1:]
            summary = "导入临时名片，切换到「整理」再返回"
            if "contact-search" in captures["contacts"][0]["checks"]:
                steps += (("search", "开始搜索"), ("filtered", "搜索 ada"), ("cleared", "清空搜索"))
                summary = "导入三张示例名片，切换页面，再搜索联系人和清空搜索"
            if "contact-detail" in captures["contacts"][0]["checks"]:
                steps += (("list", "关闭搜索"), ("detail", "查看 Ada Chen"), ("returned", "返回联系人列表"))
                summary = "导入三张示例名片，搜索 ada，查看 Ada Chen 的详情并返回"
            cases["contacts"] = (*CONTACTS[:2], summary, steps)
    for name, (title, tech, subtitle, scenes) in cases.items():
        row, hashes = captures[name]
        if name == "notes" and "clipboard" in row["checks"]:
            subtitle = "复制、剪切、粘贴，撤销和重做，再读回两版笔记"
            scenes = (scenes[:3] + (("cut", "剪切全文"), ("pasted", "粘贴"), ("undone", "撤销粘贴"),
                                    ("saved", "重做并保存")) + scenes[4:])
            if "toast" in row["checks"]:
                scenes = scenes[:6] + (("toast", "保存提示"),) + scenes[6:]
            if "pinyin" in row["checks"]:
                subtitle = "输入拼音并选词，剪切和粘贴中英文，再读回两版笔记"
                scenes = scenes[:2] + (("pinyin", "拼音选词"), ("typed", "输入「你好」")) + scenes[3:]
            if "touch-keyboard" in row["checks"]:
                subtitle = "用实体键盘编辑两版笔记，再用触摸键盘输入字母、数字和中文"
                scenes += (("keyboard", "打开触摸键盘"), ("symbols", "输入数字"),
                           ("candidates", "触摸选词"), ("mixed", "收起键盘"))
            if "hangul" in row["checks"]:
                scenes = scenes[:-1] + (("kana", "罗马字转日文"), ("korean", "切换韩语两套式键盘"),
                                        ("mixed", "收起键盘，核对四种语言"))
            if "appsearch" in row["checks"]:
                subtitle = "用键盘与拼音保存两版笔记，查找历史，再读回第一版"
                scenes += (("versions", "查找版本"), ("matches", "找到两版"), ("found", "读回第一版"))
        if name == "counter" and "stack" in row["checks"]:
            subtitle = "从详情页选择增量，取消第二次选择，再把计数传回主页"
            scenes = scenes[:4] + (("steps", "选择增量"), ("chosen", "选中加 5"), ("kept", "取消后保留"),
                                   ("updated", "加 5 并返回"), ("reset", "清零"))
            if "singleTop" in row["checks"]:
                scenes = scenes[:5] + (("large", "切换到大增量"), ("small", "切回小增量")) + scenes[5:]
            if "panel" in row["checks"]:
                scenes = scenes[:-1] + (("confirm", "清零确认"), ("retained", "返回保留计数"), ("reset", "确认清零"))
        if set(hashes) != {key + ".png" for key, _ in scenes}:
            raise ValueError(f"{title} 截图集合不完整")
        run = escape(row["run"], quote=True)
        manager = row.get("manager_sha256")
        build = "管理器 " + escape(manager[:12]) if manager else "管理器版本未复核"
        steps = []
        featured = "activity" if name == "contacts" and "vcard-import" in row["checks"] else FEATURED[name]
        if name == "address" and "content-view" in row["checks"]:
            featured = "step_07"
        if name == "contacts" and "contact-detail" in row["checks"]:
            featured = "detail"
        if name == "notes" and "appsearch" in row["checks"]:
            featured = "matches"
        for index, (key, caption) in enumerate(scenes, 1):
            file = key + ".png"
            url = f"../{run}/{file}"
            ident = name + "-" + key
            checked = "checked" if key == featured else ""
            steps.append(f"""
            <input type="radio" id="{ident}" name="{name}" {checked}>
            <label for="{ident}"><span>{index:02}</span>{caption}</label>
            <figure>
              <a href="{url}" target="_blank" rel="noopener"><img src="{url}" alt="{title} · {caption}"
                 width="720" height="1600"></a>
              <figcaption>{caption} · SHA-256 {escape(hashes[file][:12])}</figcaption>
            </figure>""")
        cards.append(f"""
        <article>
          <header><small>{tech} · API {int(row['target'])}</small><h2>{title}</h2>
          <p>{subtitle}</p></header>
          <fieldset><legend>{title}的操作步骤</legend>{''.join(steps)}</fieldset>
          <footer>{build}<br>{run} · <a href="../{run}/summary.json">运行记录 ↗</a></footer>
        </article>""")
    flags = flag_note(captures)
    details = "<p>" + escape(flags) + "</p>" if flags else ""
    managers = {row.get("manager_sha256") for row, _ in captures.values()}
    if len(managers) > 1:
        details += "<p>此页汇总不同版本的运行记录。每张卡片底部列出可核对的应用管理器版本。</p>"
    columns = 4 if len(cards) == 8 else (3 if len(cards) >= 6 else len(cards))
    return """<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' file:; style-src 'unsafe-inline'">
<title>Bndroid · Android 应用运行记录</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#f1f5f4;color:#102f2c;font:15px/1.6 -apple-system,
BlinkMacSystemFont,"PingFang SC","Microsoft YaHei",sans-serif}main{width:min(""" + ("1520" if columns == 5 else "1220") + """px,94%);margin:34px auto}
nav,.head{display:flex;align-items:center;justify-content:space-between;gap:14px;flex-wrap:wrap}
nav{border-bottom:1px solid #cad9d6;padding:0 0 18px}nav b{font-size:22px;letter-spacing:-.8px}
nav a{margin-left:18px}a{color:#086956;text-underline-offset:4px}a:hover{color:#094435}
h1,h2,p{margin:0}.head{margin:28px 0 8px}h1{font-size:clamp(26px,4vw,38px);line-height:1.2}
h2{font-size:25px;margin:4px 0}small,footer,figcaption{font:12px/1.5 ui-monospace,monospace;color:#48635f}
.status{color:#065844;font-weight:650;background:#d4eee3;padding:6px 14px;border-radius:30px}
p{color:#43605c;font-size:14px}.cards{display:grid;grid-template-columns:repeat(""" + str(columns) + """,minmax(0,1fr));
gap:16px;margin:24px 0}article{display:flex;flex-direction:column;background:white;padding:22px;
border:1px solid #d5e2df;border-radius:20px}header{min-height:112px}fieldset{display:flex;position:relative;
flex-wrap:wrap;align-content:flex-start;gap:7px;border:0;padding:0;margin:0;min-inline-size:0}
input,legend{position:absolute;width:1px;height:1px;clip-path:inset(50%);overflow:hidden}
label{border-radius:8px;cursor:pointer;background:#f2f6f5;color:#254340;
font-size:13px;padding:7px 10px}label:hover{background:#dfede9}input:focus-visible+label{outline:3px solid #319b87}
input:checked+label{background:#126959;color:white}label span{font:11px ui-monospace,monospace;opacity:.75;margin-right:5px}
figure{display:none;order:-1;width:100%;margin:0 0 12px;text-align:center}
input:checked+label+figure{display:block}figure a{display:block;width:fit-content;margin:0 auto}
img{display:block;width:min(238px,68vw);max-width:100%;height:auto;border:5px solid #173634;border-radius:22px;box-shadow:0 8px 20px #152f2a12}
figcaption{margin:14px 0 0}footer{margin-top:auto;padding-top:20px}footer a{color:inherit}
@media(max-width:1350px){.cards.five{grid-template-columns:repeat(3,minmax(0,1fr))}}
@media(max-width:1040px){.cards,.cards.five{grid-template-columns:repeat(2,minmax(0,1fr))}}
@media(max-width:680px){main{margin:18px auto;width:92%}.cards,.cards.five{grid-template-columns:1fr}header{min-height:0;margin-bottom:20px}}
</style></head>
<body><main><nav><b>Bndroid</b><div><a href="report.md">兼容性报告</a><a href="report.json">JSON</a></div></nav>
<div class="head"><h1>Android 应用运行记录</h1><span class="status">✓ """ + str(len(cards)) + """ 项通过</span></div>
<p>每个应用都在独立的临时磁盘里运行。选择步骤切换截图，点击图片查看原图。</p>
<p>""" + escape(kernel_note(captures)) + """</p>""" + details + """
<section class="cards""" + (" five" if columns == 5 else "") + """">""" + "".join(cards) + """</section>
<p>这些结果只覆盖上面的应用和操作。运行记录可能含有本地路径和应用日志，请保留在本机。</p>
</main></body></html>
"""
