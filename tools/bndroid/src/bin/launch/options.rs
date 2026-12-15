//! One public command grammar for both desktop shortcuts, CLI and menu.
use clap::Parser;
use serde::Serialize;

#[derive(Parser, Debug, Serialize, Default)]
#[command(
    name = "Bndroid.command",
    about = "Bndroid  ·  Android 应用和临时设备",
    after_help = "直接运行打开四语菜单。--guide 查看详细指南。"
)]
pub(super) struct Options {
    /// 查看中文操作说明，不启动虚拟机
    #[arg(long, group = "mode")]
    pub guide: bool,
    /// 离线读取 DTB、DTBO 或 vendor_boot.img 的硬件布局，不连接手机
    #[arg(long, group = "mode", value_name = "FILE")]
    pub device_tree: Option<String>,
    /// 仅查询 USB 连接的小米 Civi 4 Pro 的硬件和启动状态
    #[arg(long, group = "mode")]
    pub device_check: bool,
    /// 离线生成本地签名的手机体验包，不连接设备
    #[arg(long, group = "mode")]
    pub device_kit: bool,
    /// 运行演示，maps 首次运行会下载并校验应用和离线世界地图
    #[arg(long, group="mode", value_parser=["paint","notes","counter","clock","opencalc","bill","address","contacts","directory","relay","contact-card","desktop","gestures","pair","picker","notifications","textpad","album","android","phone","edit","reader","camera","hardware","video","postcards","maps"])]
    pub demo: Option<String>,
    /// 运行 APK、分包目录、APKS 或单版本 XAPK / APKM
    #[arg(long, group = "mode")]
    pub apk: Option<String>,
    /// 将指定文件复制到应用临时外部 files 目录，可重复指定，合计最多 96 MiB
    #[arg(long, value_name = "RELATIVE=PATH")]
    pub app_file: Option<Vec<String>>,
    /// 查看本地 APK 签名和入口，不启动虚拟机
    #[arg(long, group = "mode", value_name = "APK")]
    pub inspect: Option<String>,
    /// 检查运行环境
    #[arg(long, group = "mode")]
    pub check: bool,
    /// 顺序验收画板、随手记、计数器，可加入时钟、计算器、分账、临时名片和原版通讯录
    #[arg(long, group = "mode")]
    pub suite: bool,
    /// 从已有记录生成本机兼容性报告，不启动虚拟机
    #[arg(long, group = "mode")]
    pub history: bool,
    /// 复核三至八份现有记录，不启动虚拟机
    #[arg(long, num_args=1.., group="mode", value_name="RUN")]
    pub review: Option<Vec<String>>,
    /// 使用单独的本机 Android 16 SDK 模拟器和临时磁盘
    #[arg(long)]
    pub android: bool,
    /// 在 --android 临时系统中另装应用，可重复
    #[arg(long, value_name = "APK")]
    pub install: Option<Vec<String>>,
    /// 使用 SDK 虚拟后置场景与模拟前置镜头
    #[arg(long)]
    pub camera: bool,
    /// 将 PNG 或 JPEG 放到 SDK 虚拟相机的墙上
    #[arg(long, value_name = "IMAGE")]
    pub camera_poster: Option<String>,
    /// 在 --android 上让支持旋转的应用优先使用横屏
    #[arg(long)]
    pub landscape: bool,
    /// 在 --android 临时设备启用 Bndroid 四语输入法
    #[arg(long)]
    pub bndroid_keyboard: bool,
    /// 允许 --android 临时系统联网
    #[arg(long)]
    pub online: bool,
    /// 统一验收时加入原版 OpenCalc 3.2.1
    #[arg(long)]
    pub with_opencalc: bool,
    /// 统一验收时加入 SDK 原版通讯录
    #[arg(long)]
    pub with_contacts: bool,
    /// 统一验收时加入临时名片
    #[arg(long)]
    pub with_address: bool,
    /// 统一验收时加入分包分账应用
    #[arg(long)]
    pub with_bill: bool,
    /// 统一验收时加入原版时钟
    #[arg(long)]
    pub with_clock: bool,
    /// 为本地 APK 添加一个指定 TCP 服务，可重复使用，最多 16 个
    #[arg(long, value_name = "HOST:PORT[=IP:PORT]")]
    pub tcp: Option<Vec<String>>,
    /// 允许可信应用通过分享面板导出一个文件到已有目录
    #[arg(long, value_name = "DIR")]
    pub share_out: Option<String>,
    /// 截图时自动点击指定分享控件并确认导出
    #[arg(long, value_name = "ID")]
    pub share_action: Option<String>,
    /// 正常退出时保存应用文件，下次用同名存档继续
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,
    /// 后台运行并截图
    #[arg(long)]
    pub capture: bool,
    /// 配合 --apk 在同一台临时虚拟机中启动第二个 APK
    #[arg(long, group = "peer")]
    pub pair_with: Option<String>,
    /// 在本地 APK 旁启动随手记，接收图片和文本
    #[arg(long, group = "peer")]
    pub pair_notes: bool,
    /// 截图时点指定分享控件，将 --open-file 图片发送给随手记
    #[arg(long, value_name = "ID")]
    pub send_to_notes: Option<String>,
    /// 使用 --apk --capture 核对应用恢复，或用 --android --capture 核对系统手势
    #[arg(long)]
    pub check_home: bool,
    /// 用 JSON 脚本输入文字、点击控件、核对结果并逐步截图
    #[arg(long)]
    pub flow: Option<String>,
    /// 在临时设备中操作指定版本的第三方应用，逐步截图并核对
    #[arg(long)]
    pub exercise: bool,
    /// 本地 APK 首帧后等待再截图，默认 5 秒，最多 60 秒
    #[arg(long, allow_negative_numbers = true, value_name = "SECONDS")]
    pub settle: Option<f64>,
    /// 选择桌面、Android 应用和分包语言
    #[arg(long, value_parser=bndroid_tools::LOCALES)]
    pub locale: Option<String>,
    /// 指定 APK 中匹配启动请求的公开 Activity 全名
    #[arg(long)]
    pub component: Option<String>,
    /// 打开一个只读文件，自研内核最多 8 MiB，SDK 第三方应用最多 1 GiB
    #[arg(long, group = "entry", value_name = "PATH")]
    pub open_file: Option<String>,
    /// 将链接传给声明 VIEW 的页面
    #[arg(long, group = "entry", value_name = "URI")]
    pub view: Option<String>,
    /// 向应用或随手记分享纯文本
    #[arg(long, group = "entry", value_name = "TEXT")]
    pub share_text: Option<String>,
    /// 将只读文件分享给指定的 Android 应用或随手记，可重复最多八次
    #[arg(long, group = "entry", value_name = "PATH")]
    pub share_file: Option<Vec<String>>,
    /// 通过系统 SEARCH 操作传入搜索词
    #[arg(long, group = "entry", value_name = "QUERY")]
    pub search: Option<String>,
    /// 允许 APK 在临时磁盘中新建并编辑文档
    #[arg(long)]
    pub documents: bool,
    /// 退出时将新建或编辑的一个文档导出到已有目录
    #[arg(long, value_name = "DIR")]
    pub save_to: Option<String>,
    /// 打开一个可编辑副本，最多 6 MiB，保留原件
    #[arg(long, value_name = "PATH")]
    pub edit_copy: Option<String>,
    /// 允许在客机通知中心显示当前应用的通知
    #[arg(long)]
    pub notifications: bool,
    /// 将照片加入独立的 Android 只读相册，最多 8 张，合计 16 MiB
    #[arg(long, value_name = "PATH")]
    pub photo: Option<Vec<String>>,
    /// 为应用内文件选择器添加一个只读文件，最多 8 个，合计 16 MiB
    #[arg(long, value_name = "PATH")]
    pub picker_file: Option<Vec<String>>,
    /// 为 --view 或 --open-file 指定 MIME 类型
    #[arg(long, value_name = "TYPE")]
    pub mime_type: Option<String>,
    /// 向本次原版通讯录或受信 APK 导入临时名片
    #[arg(long, value_name = "FILE.vcf")]
    pub vcard: Option<String>,
    /// 让本地 APK 查询仅含本次图片或视频的临时媒体库
    #[arg(long)]
    pub temporary_media: bool,
    /// 为本地 APK 启用一次性空白通讯录和空账户列表
    #[arg(long)]
    pub temporary_contacts: bool,
}
