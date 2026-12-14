"""Exercise an unmodified Android media player with locally synthesized footage."""
from pathlib import Path
import re
import shutil
import subprocess
import time

from android_avd import clean_environment
from android_device_apps import ROOT
from android_device_ui import current, screen, screenshot_rgb

APK = ROOT / ".bndroid/demos/com.brouken.player_2174.apk"
PACKAGE = "com.brouken.player"
DIGEST = "89e459ee69f2350f5006fb514d7a7e7f2f9b4e590c3b03b1f4e66c0ffc16d1a2"
SIGNER = "0dd37a735ff75f06d09aa661baf79a8d12864f41aeb0311d817dbc85f1ded7f8"


def verify_player(app):
    if app.name != PACKAGE or app.install_sha256 != DIGEST or list(app.signers) != [SIGNER]:
        raise ValueError("视频演示需要 F-Droid 签名的 Just Player 0.217（2174）。")


def generate(root: Path):
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise ValueError("视频演示需要支持 drawtext 和 libx264 的 ffmpeg。自选视频可直接用 --open-file。")
    # Render from mathematical gradients, not from any photo or host media.
    clip = root / "Afterglow.mp4"
    source = ("gradients=size=640x360:rate=24:duration=60:type=spiral:nb_colors=6:"
              "c0=0x100e3e:c1=0x394bdc:c2=0x45c3e9:c3=0xffbe94:c4=0xf04475:c5=0x230c52:"
              "x0=411:y0=97:x1=580:y1=270:speed=0.047:seed=516")
    text = "drawtext=fontfile=/System/Library/Fonts/Supplemental/Arial Bold.ttf:fontcolor=white"
    artwork = ("[0:v]gblur=sigma=11,scale=1280:720,format=yuv420p,"
               "drawbox=x=0:y=0:w=iw:h=ih:color=0x0e0532@0.16:t=fill,"
               + text + ":text='B N D R O I D':fontsize=24:x=84:y=78,"
               + text + ":text='Afterglow':fontsize=104:x=78:y=405,"
               "drawtext=fontfile=/System/Library/Fonts/Menlo.ttc:fontcolor=white:"
               "text='01  /  01      24 FPS      FRAME  %{n}':fontsize=24:x=85:y=532,"
               "drawbox=x=84:y=622:w=1112:h=4:color=white@0.32:t=fill,"
               "format=yuv420p[bg];color=white:s=44x4:r=24:d=60[line];"
               "[bg][line]overlay=x='84+1068*t/60':y=622[v];"
               "[1:a]volume=0.01,afade=t=in:d=1,afade=t=out:st=57:d=3[a]")
    args = [ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-n", "-f", "lavfi", "-i", source,
            "-f", "lavfi", "-i", "sine=frequency=392:duration=60:sample_rate=48000", "-filter_complex", artwork,
            "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-threads", "4", "-preset", "veryfast",
            "-crf", "19", "-c:a", "aac", "-movflags", "+faststart", str(clip)]
    try:
        subprocess.run(args, stdin=subprocess.DEVNULL, timeout=120, check=True, env=clean_environment())
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as exc:
        raise ValueError("无法生成短片，请确认 ffmpeg 支持 gradients、drawtext、AAC 和 libx264。") from exc
    return clip


def state(dump):
    """Only inspect the active player's record, not other sessions or log history."""
    matches = []
    player = False
    for raw in dump.splitlines():
        line = raw.strip()
        if line.startswith("package="):
            player = line == "package=" + PACKAGE
        if player and line.startswith("state="):
            match = re.fullmatch(r"state=PlaybackState \{state=(PLAYING\(3\)|PAUSED\(2\)), position=(\d+), "
                                 r".*error=null\}", line)
            if match:
                matches.append((match[1].split("(")[0], int(match[2])))
            player = False
    return matches[0] if len(matches) == 1 else (None, None)


def tutorial(frame):
    """Recognize the pinned player's first-use green spotlight, outside the action buttons."""
    if len(frame) != 1600*720*3:
        return False
    for x, y in ((600, 360), (780, 264), (1060, 410), (1260, 391), (913, 600), (808, 352)):
        k = 3*(y*1600+x)
        if max(abs(a-b) for a, b in zip(frame[k:k+3], (61, 214, 132))) > 22:
            return False
    return True


def frame_changed(first, last):
    # Ignore system bars, clocks and transport controls. Require a large
    # moving area inside the video, not merely a position label change.
    pixels = [screenshot_rgb(path.read_bytes()) for path in (first, last)]
    if any(len(frame) != 1600*720*3 or tutorial(frame) for frame in pixels):
        return False
    count = 0
    for y in range(112, 360, 8):
        for x in range(260, 1340, 8):
            k = 3*(y*1600+x)
            if max(abs(a-b) for a, b in zip(pixels[0][k:k+3], pixels[1][k:k+3])) >= 14:
                count += 1
    return count >= 500


def playback(device, folder, report):
    def focus():
        if current(device) != (PACKAGE, report["component"]):
            raise ValueError("播放器不在前台，取消媒体操作。")

    def status(expected):
        for _ in range(20):
            focus()
            mode, position = state(device.shell("dumpsys", "media_session"))
            if mode == expected and 0 <= position < 60000:
                return position
            time.sleep(.3)
        raise ValueError("Android 播放状态与预期不符。")

    def key(command):
        focus()
        device.shell("input", "keyevent", "KEYCODE_MEDIA_" + command)

    status("PLAYING")
    key("PAUSE")
    paused = status("PAUSED")
    time.sleep(.8)
    if status("PAUSED") != paused:
        raise ValueError("暂停后进度发生变化。")
    screen(device, folder, report, "paused", PACKAGE)
    if tutorial(screenshot_rgb((folder / "paused.png").read_bytes())):
        if report["component"] != "com.brouken.player.PlayerActivity":
            raise ValueError("播放器的全屏界面与预期不符。")
        focus()
        device.shell("input", "tap", 391, 529)
        time.sleep(.7)
        if status("PAUSED") != paused:
            raise ValueError("播放器的提示面板已变化。")
        screen(device, folder, report, "controls", PACKAGE)
        if tutorial(screenshot_rgb((folder / "controls.png").read_bytes())):
            raise ValueError("无法关闭播放器提示。")
    report["checks"].append("media-paused")
    key("PLAY")
    status("PLAYING")
    time.sleep(2.5)
    screen(device, folder, report, "playing", PACKAGE)
    # PlaybackState.position may refer to the moment the state last changed.
    # Pause again to collect a fresh, stable media timestamp.
    key("PAUSE")
    later = status("PAUSED")
    if not paused + 1000 < later < paused + 18000:
        raise ValueError("继续播放后未读到有效的时间跨度。")
    report["media"] = dict(first_ms=paused, second_ms=later)
    report["checks"].append("media-progress")
    key("PLAY")
    status("PLAYING")
    time.sleep(5.5)
    screen(device, folder, report, "resumed", PACKAGE)
    if not frame_changed(folder / "playing.png", folder / "resumed.png"):
        raise ValueError("播放时画面未出现预期变化。")
    report["checks"].append("video-frames")
