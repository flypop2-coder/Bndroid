# 小米 Civi 4 Pro · Bndroid 手机预览

## 现在可以使用什么

国行 `24053PY09C` 在原厂系统上可以安装两个独立签名的 Android 应用。
Bndroid 桌面从应用图标打开。随身工具有相机、电话、录音和定位四个入口。
从系统桌面也可以直接点 Bndroid 的相机图标。

2026 年 12 月 15 日，连接的 Civi 4 Pro 上两个应用都获得了前台窗口焦点。
已安装包的 SHA-256 与本地构建一致，默认桌面仍是 HyperOS。验证仅打开了两个首页，
未授予相机、录音、定位或电话权限，未在真机上采集媒体、位置或拨打电话。
真机硬件功能还需要操作验证。预览没有刷写启动分区。

| 能力 | Bndroid 实现 | 已核实的范围 |
| --- | --- | --- |
| 桌面 | 四语、壁纸、图标、搜索、工具、下拉面板、侧滑返回 | 真机启动，壁纸留在应用窗口内。手机系统继续处理状态栏、任务切换与输入法 |
| 拍照 | Camera2 实时取景、自动对焦与测光、变焦、前后镜头、补光、JPEG 和回看 | 模拟前后镜头分别拍摄、检查图片尺寸和摘要、重新打开及释放。设备能力决定可用控制 |
| 电话 | 自有拨号盘、退格、确认及 Telecom 拨号。紧急号码交给系统拨号器 | 模拟器输入与删除号码、虚拟来电、接通与挂断。未验证外呼、基带、IMS 或双卡 |
| 录音 | 前台单声道 AAC、回放、删除及用户指定导出位置 | 模拟音频输入、有效音轨及播放器运行状态。未验证真机拾音质量 |
| 定位 | 前台单次定位，可拒绝或只授权大致位置。过期、无精度或越界的读数会被丢弃 | 模拟器注入测试点，并核对页面经纬度。未验证实际 GNSS 精度 |

## 构建与验证

使用项目的 [Android SDK 开发环境](ANDROID_SDK.md)，JDK 提供的 `keytool` 和 OpenSSL。
在仓库根目录执行。三个入口相互独立。

~~~sh
./Bndroid.command --device-check
./Bndroid.command --device-kit
./Bndroid.command --demo hardware --locale zh-CN --capture
~~~

- `--device-check` 通过本机 Android SDK 的 `adb -d` 读取一部已授权 USB 设备。
  只查询固定的系统属性、硬件声明、服务名称和显示参数。检查机型、主板、SoC 与 ABI，
  不请求序列号、账号、照片、应用清单或位置。输出是本地 JSON，功能实测和刷机准备度分开报告。
- `--device-kit` 在本地生成 `.bndroid/device/chenfeng/kit-…/`。只分发该目录下的
  `Bndroid-Home.apk`、`Bndroid-Device.apk`、`SHA256SUMS` 和 `certificate.sha256`。
  在该目录可用 `shasum -a 256 -c SHA256SUMS` 检查。工具会用 `apksigner` 确认两个签名
  都属于本机。构建不需要连接手机。要在手机上体验，可在设备上打开生成的 APK 安装。
  在系统应用管理中可以分别卸载，卸载随身工具会清除私有录音。保留录音请先导出。
- 首次构建时会生成专用 APK 签名身份。`.bndroid/device/chenfeng/.signing` 含密钥和本地凭据，
  仅限当前用户访问，整个目录必须保密。请单独安全备份，清空 `.bndroid` 会一并删除它。
  保留同一身份才能覆盖更新。不要把上级目录打包发布。仓库里公开的夹具证书不允许用于此构建。
- `--demo hardware` 使用一次性、无外网的 Android 16 SDK 模拟器。省略 `--capture` 可手动体验。
  自动验收仅向本次构建的工具 APK 授予虚拟相机、录音和定位权限。模拟通话期间仅启用
  虚拟调制解调器，Wi-Fi 和移动数据关闭，QEMU 使用 `-net none`。不会访问 Mac 相机或麦克风。
  `en-US`、`zh-CN`、`ja-JP`、`ko-KR` 均可选。运行记录在 `.bndroid/android-sdk/run.*/`。

随身工具不使用小米相机应用。镜头枚举、会话、JPEG 回看由
[Android 应用](../../../user/android-device/CameraSession.java)完成，
[分辨率选择、几何、坐标和录音结果校验](../../../crates/bndr-handset/src/hardware.rs)
由 Rust 处理。[Camera2](https://developer.android.com/media/camera/camera2/capture-sessions-requests)
仍需要手机的 [Camera HAL 与底层驱动](https://source.android.com/docs/core/camera)。
录音和定位都只在前台按用户操作申请权限。相片通过系统媒体库写入 `DCIM/Bndroid`，
可能受用户已有的相册同步设置影响。音频写入私有目录，除非用户选择导出。
应用没有互联网权限。定位页面离开后清除读数，录像和后台定位不在当前范围内。

## 开机与硬件适配

设备实测与小米公开的 Android U 分支需要分别核对。机型相同也可能有不同面板或传感器。
下表是移植输入，不能作为授权或分区写入依据。

| 项目 | 公开资料或只读结果 |
| --- | --- |
| 机型 | `chenfeng`，国行 `24053PY09C`，SM8635，arm64-v8a |
| 系统 | Android 15 / API 35，初始和厂商 API 34，Linux 6.1，4 KiB 分页 |
| 板级匹配 | 官方设备树使用 `qcom,cliffs`，启动属性 `ro.board.platform` 为 `pineapple`。不能把后者直接作为设备树选择器 |
| 设备树覆盖 | `qcom,msm-id` 支持 614 或 632，版本 `0x10000`，`qcom,board-id` 为 8/0，`xiaomi,miboard-id` 为 9/0 |
| 中断与存储 | Cliffs 公开树为 GICv3，UFS 主控 `1d84000.ufshc`。当前真机启动属性也指向该主控 |
| 屏幕 | 实测 1236 × 2750，480 dpi。官方 N9 树列出多个面板修订，具体时序需继续与实物核对 |
| 摄像头 | 公开树有五个传感器节点。Camera2 逻辑镜头和公开的物理传感器节点不保证一一对应 |
| 启动 | 连接设备报告 AVB 锁定、动态分区、Virtual A/B。项目内核仍以 QEMU `virt` 为目标 |

已核对的源码版本包括小米 [内核](https://github.com/MiCode/Xiaomi_Kernel_OpenSource/tree/fd5559fa462de3e84fada46730b9665909ffe409)、
[板级选择器](https://github.com/MiCode/kernel_devicetree/blob/a88c5713a49dff7f443570b76544c17b54eb30fb/qcom/chenfeng-sm8635-overlay.dts)、
[Cliffs 总线](https://github.com/MiCode/kernel_devicetree/blob/a88c5713a49dff7f443570b76544c17b54eb30fb/qcom/cliffs.dtsi)、
[相机设备树](https://github.com/MiCode/vendor_qcom_proprietary_camera-devicetree/blob/14353809ff81b861aaf7a8aa6bc06cd6a7b75ced/chenfeng-sm8635-camera-sensor.dtsi)
和[显示设备树](https://github.com/MiCode/vendor_qcom_proprietary_display-devicetree/blob/e65ed7e04fca0e7f9a94acea2c3e227a1a24aed8/display/chenfeng-sde-display.dtsi)。

### 验证 GICv3 中断路径

```bash
BNDROID_GIC_VERSION=3 ./Bndroid.command --demo counter --locale zh-CN --capture
```

启动器默认继续用 GICv2。选择 3 时自动使用 QEMU TCG，因为此开发机的 HVF 没有向 EL1
开放所需的系统寄存器。两种模式由同一份 Rust 内核解析设备树选择驱动。
可以在当次记录的 `serial.log` 中检查 `irq: GICv3`、`timer: physical PPI 30`、
`VIRTIO_IRQ_OK controller=gicv3`、`BLOCK_IRQ_OK`、`VIRTIO_INPUT_OK` 以及
`APK_SCREEN_CLOSED`。演示覆盖单核定时、存储、键盘和触摸输入，磁盘会在结束后释放。

[QEMU virt](https://www.qemu.org/docs/master/system/arm/virt.html) 的分发器和重分发器
位于 `0x08000000` 和 `0x080a0000`。Cliffs 的对应地址为 `0x17100000` 和 `0x17180000`，
重分发器步长为 `0x40000`。内核的地址检查只放行当前平台的范围。主机单元测试覆盖
Cliffs 的八个带间隔的 CPU 帧，实机还需要独立的平台入口、总线映射、安全世界配置和多核启动。
目前仅处理有线中断，未启用 MSI、LPI 和 ITS。

**尚无可供这部手机刷写的 Bndroid 镜像。** 仍缺少经验证的设备启动链、厂商分区和固件配套，
以及显示、触摸、存储、电源管理、调制解调器、音频、相机和 GNSS 的实际驱动与适配。
不能把 `virt` 的内核、模拟器镜像或 APK 写入手机分区。即使 Bootloader 已解锁，
`--device-check` 也会如实报告这些缺口。
[小米国行官方解锁说明](https://www.miui.com/unlock/download.html)要求账号与设备绑定。
[官方风险说明](https://www.mi.com/global/support/faq/details/KA-07238/)
说明成功解锁会清空新款机型的用户数据。预览和只读检查不需要解锁。
