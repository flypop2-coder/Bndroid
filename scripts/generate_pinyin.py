"""Refresh the checked-in preview dictionary with ICU 78.3 uconv on PATH.

Normal builds use the generated Java source and require no host input service.
GB2312 puts the more common characters first. Keep a short, explicit ordering
for frequent and alternative readings. Each phrase gives its own boundaries.
"""
import re
import subprocess
import unicodedata
from collections import defaultdict
from pathlib import Path

OUTPUT = Path(__file__).resolve().parents[1] / "user/app-manager/preview/PinyinData.java"

FIRST = """
a啊阿 ai爱哎矮 an安按案暗 ang昂 ao奥熬傲 ba吧八把爸巴 bai白百败摆 ban办半班版板
bang帮棒邦 bao包报宝保抱饱暴爆 bei北被备倍背杯 ben本奔笨 bi比必笔毕币闭逼避 bian边变便编遍
biao表标 bie别憋 bin宾滨 bing并病冰兵饼 bo波播博伯薄泊 bu不部步补布
cai才菜彩财材 can参餐残惨 cao草操 ce测册侧策 cha查差茶插叉察 chang长常场厂唱尝偿
chen陈沉晨尘 cheng成程城称承乘诚 chi吃持池迟尺赤齿 chu出初处除楚触
ci次此词辞刺 cong从丛聪 cuo错措 da大打达答 dai代带待戴袋 dan但单担蛋淡
dang当党档挡 dao到道倒导刀岛 de的得地德 deng等灯登 di地第低底弟滴帝迪 dian点电店典垫
ding定顶订丁 dong动东懂冬董 dou都斗读豆 du读度独都毒堵 dui对队堆
duo多朵夺躲 e额饿恶俄鹅 er二而儿耳 fa发法罚 fan反饭翻番范烦 fang方放房防访
fei非飞费废肥 fen分份粉纷 feng风峰封丰凤锋 fu服复福付父副府夫负富附
gai该改盖 gan感干敢赶甘 gang刚港钢岗 gao高搞告稿 ge个各歌哥格革 gei给 gen跟根 geng更耕
gong工公共功供宫攻 gou够购狗沟构 gu故古股顾鼓固谷 guan关管观官馆惯
guang广光逛 guo国过果锅 ha哈蛤 hai还海孩害 han汉含韩喊寒汗 hang行航杭
hao好号浩豪毫耗郝皓 he和合何河喝核盒呵贺 hen很恨狠 hong红宏洪轰哄
hou后候厚侯 hu户护互呼湖胡虎乎 hua话花化华画滑 huan欢还换环缓患
huang黄皇荒晃 hui会回汇灰惠恢挥辉 huo或活火货获伙
ji机几及记级集计即己技基极急鸡 jia家加价假架甲佳嘉 jian见件间建键简检减健剪坚
jiang将讲江奖降强 jiao交叫教较角脚焦校 jie接节解界姐结借街介
jin今进近金仅紧尽禁 jing经景京静精竟警境镜 jiu就九久旧酒救
ju局句具举据居聚剧 jue觉决绝角掘 jun军君均俊
kai开凯 kan看刊砍堪 kao考靠烤 ke可课客科克刻颗 kong空控孔恐 kou口扣
ku苦库酷哭裤 kuai快块筷 kun困昆坤 lai来赖莱 lan蓝兰栏览懒 lao老劳牢捞
le了乐 lei类累泪雷垒 li里理力立李利离历丽例礼 lian连联脸练恋链
liang两量良亮凉辆 lin林临邻琳 ling零领令灵另龄 liu六流留刘柳 long龙隆
lu路录陆露鲁炉鹿 lv绿旅率律吕驴滤屡 lve略掠
ma吗妈马嘛码麻骂 mai买卖麦埋 man慢满蛮漫 mang忙芒盲
mei没每美妹梅媒 men们门闷 meng梦蒙萌盟 mi米密迷秘蜜 mian面免棉眠
ming明名命鸣 mo没摸模末魔默莫 mu目母木幕姆
na那拿哪纳娜 nai奶耐乃 nan南难男楠 nao脑闹恼 ne呢 neng能
ni你泥拟尼逆妮倪匿腻 nian年念粘 ning宁凝柠拧 nin您
niu牛扭纽 nong弄农浓 nv女钕 nve虐疟
o哦噢 ou欧偶呕 pa怕爬啪 pai拍排派牌 pao跑泡炮抛 pei配陪佩培
peng朋碰鹏棚 pi批皮匹屁疲 pian片篇偏骗 pin拼品频贫聘 ping平评屏瓶苹凭
qi起其期气七器企齐骑奇启 qian前钱千签迁欠牵潜 qiang强枪墙抢
qiao桥巧敲乔 qie且切窃 qin亲勤琴秦 qing请情清轻青庆晴倾 qu去取区曲趣驱 quan全权圈泉券 que确却缺雀
ran然染燃 rang让嚷 ren人任认忍仁 ri日 rong容荣融绒
ru如入乳 ruan软阮 ruo若弱
san三散伞 sao扫骚 se色涩 sen森 shan山闪善删 shang上商尚伤赏
she设社舍射 shei谁 shen什深身神申甚沈审 sheng生声省升胜剩
shi是时事十试实使市世式始示识师石视室史失食施适势 shou手收首受守售
shu书数输树术属熟述鼠束 shui水谁睡税 shuo说硕 shuang双爽
si四思死司私斯似 suan算酸蒜 sui随虽岁碎 suo所锁索缩
ta他她它塔踏 tai太台态抬泰 tan谈探弹坦 tang堂唐汤糖躺
te特 ti提题体替踢梯 tian天填田添甜 tiao条调跳挑 ting听停挺庭厅 tong同通统痛桶
tu图土突途徒吐 tui退推腿 tuan团
wan完万晚玩湾碗弯 wang王网往望忘亡 wei为未位微味伟维围尾卫
wen文问温闻稳纹 wo我握窝卧 wu无五物务午武误屋舞吴
xi西系希喜息习细戏洗析惜夕 xia下夏霞吓峡 xian现先线县显限鲜险仙闲
xiang想向相象像响项香详享乡箱 xiao小笑消校效晓销肖 xie写些谢协鞋解斜
xin新心信辛欣芯 xing行性星型形兴醒姓 xiong兄雄熊 xiu修秀休 xu需续许序须徐虚 xuan选宣旋玄 xue学雪血穴
ya呀压亚牙鸭 yan言眼颜严验研演烟沿延 yang样阳杨养洋央羊 yao要药摇邀遥咬
ye也业页夜叶野爷 yi一已以意易亿衣医义议移依忆译益疑 yin因音引印银阴饮
ying应英影迎营映赢硬 yong用永拥勇泳 you有又友由优右油游邮 yu于与语育雨鱼域余预玉遇
yuan原元员圆院远源愿园 yue月越约乐阅 yun云运允
zai在再载仔灾 zao早造糟遭 zou走奏 zu组足族租阻 zuo做作左坐昨座
ze则责择泽 zen怎 zeng增曾赠 zhan站展占战 zhang张章长掌账涨
zhao找照招赵着朝召 zhe这着者折哲 zhen真针阵镇珍 zheng正整证政争征郑
zhi之只知至指值制直志质支治止纸置识职致 zhong中种重众终钟忠 zhou周州洲轴 zhu主住注助祝著竹珠猪朱逐
zhuan转专传赚 zhun准 zi子字自资紫仔 zong总宗综纵 zui最嘴醉罪
"""

PHRASES = """
ni'hao你好 ni'men你们 ni'hao'ma你好吗 da'jia大家 da'jia'hao大家好 nin'hao您好
wo'men我们 ta'men他们 ta'men她们 wo'ai'ni我爱你 wo'de我的 ni'de你的 wo'yao我要
zhong'guo中国 zhong'wen中文 zhong'guo'ren中国人 shi'jie世界 han'zi汉字 pin'yin拼音
shu'ru输入 shu'ru'fa输入法 ying'wen英文 yu'yan语言 jian'pan键盘 jian'ti简体
an'zhuo安卓 ying'yong应用 cheng'xu程序 xi'tong系统 yun'xing运行 kai'fa开发 ce'shi测试
shou'ji手机 dian'nao电脑 ping'mu屏幕 chu'mo触摸 dian'ji点击 jia'zai加载 qi'dong启动
shi'jian时间 shi'zhong时钟 miao'biao秒表 nao'zhong闹钟 hua'ban画板 zhao'pian照片
sui'shou'ji随手记 bi'ji笔记 ji'shi'ben记事本 ji'lu记录 nei'rong内容 wen'zi文字
wen'jian文件 shu'ju数据 bao'cun保存 fu'zhi复制 zhan'tie粘贴 zhan'tie黏贴
shan'chu删除 qing'kong清空 che'xiao撤销 da'kai打开 guan'bi关闭 she'zhi设置
kai'shi开始 jie'shu结束 fan'hui返回 qu'xiao取消 que'ding确定 cha'kan查看 sou'suo搜索
deng'lu登录 zhu'ce注册 mi'ma密码 zhang'hao账号 xiao'xi消息 xin'xi信息 wang'luo网络
cheng'gong成功 shi'bai失败 cuo'wu错误 wen'ti问题 bang'zhu帮助 yan'shi演示 ban'ben版本
jin'tian今天 ming'tian明天 zuo'tian昨天 zao'shang早上 shang'wu上午 xia'wu下午 wan'shang晚上
zhong'wu中午 xing'qi星期 xian'zai现在 yi'hou以后 deng'yi'xia等一下 yi'hui'er一会儿
tian'qi天气 sheng'huo生活 gong'zuo工作 xue'xi学习 xue'sheng学生 lao'shi老师 peng'you朋友
gong'si公司 hui'yi会议 ji'hua计划 an'pai安排 di'zhi地址 dian'hua电话 tu'pian图片
bei'jing北京 shang'hai上海 guang'zhou广州 shen'zhen深圳 xi'an西安 chong'qing重庆
cheng'du成都 nan'jing南京 hang'zhou杭州 xiang'gang香港 tai'wan台湾 zhong'hua中华
shen'me什么 zen'me怎么 wei'shen'me为什么 zhe'ge这个 na'ge那个 na'li哪里 zhe'li这里
ke'yi可以 mei'you没有 bu'shi不是 jiu'shi就是 yi'ge一个 yi'qi一起 yi'jing已经 zhi'dao知道
zhen'de真的 hao'de好的 mei'shi没事 mei'guan'xi没关系 dui'bu'qi对不起 xie'xie谢谢
bu'ke'qi不客气 qing'wen请问 zai'jian再见 zao'an早安 wan'an晚安 kuai'le快乐
sheng'ri生日 xin'nian新年 huan'ying欢迎 ai'qing爱情 xi'huan喜欢 kai'xin开心 jia'you加油
"""


def readings():
    chars = "".join(bytes([high, low]).decode("gb2312", errors="ignore")
                    for high in range(0xb0, 0xf8) for low in range(0xa1, 0xff))
    result = subprocess.run(["uconv", "-f", "UTF-8", "-t", "UTF-8", "-x", "Han-Latin"],
                            input="\n".join(chars), stdout=subprocess.PIPE, encoding="utf-8", check=True)
    rows = result.stdout.splitlines()
    if len(chars) != 6763 or len(rows) != len(chars):
        raise ValueError("Unexpected ICU or GB2312 result")
    return {ch: re.sub("[\u0300-\u036f]", "", unicodedata.normalize("NFD", word).replace("u\u0308", "v"))
            for ch, word in zip(chars, rows)}


def build():
    chars = readings()
    table = defaultdict(list)
    for token in FIRST.split():
        key, value = re.fullmatch("([a-z]+)(.+)", token).groups()
        table[key].extend(value)
    for token in PHRASES.split():
        key, phrase = re.fullmatch("([a-z']+)(.+)", token).groups()
        if len(key.split("'")) != len(phrase) or phrase in table[key]:
            raise ValueError(token)
        table[key].append(phrase)
    for ch, key in chars.items():
        if not re.fullmatch("[a-z]{1,6}", key):
            raise ValueError((ch, key))
        table[key].append(ch)
    for token in "chong重 de地 dei得 shui说 bao薄".split():
        table[token[:-1]].append(token[-1])
    lines = ["// Generated by scripts/generate_pinyin.py with ICU 78.3 Han-Latin.",
             "// Copyright © 2016-2025 Unicode, Inc. See LICENSES/Unicode-3.0.txt.",
             "package org.bndroid.preview;", "", "final class PinyinData {",
             "    static final String[] ROWS = {"]
    for k, values in sorted(table.items()):
        ordered = dict.fromkeys(values)
        data = ("/" if "'" in k else "").join(ordered)
        lines.append(f'        "{k} {data}",')
    lines.extend(["    };", "}", ""])
    OUTPUT.write_text("\n".join(lines), encoding="utf-8")


if __name__ == "__main__":
    build()
