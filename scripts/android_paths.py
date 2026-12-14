"""Finder path selection shared by the launcher and the running SDK device."""
import os
from pathlib import Path
import shlex

from android_package_set import EXTENSIONS


def dropped_path(raw):
    # Finder drops shell-quoted paths. Never evaluate the line as shell code.
    if isinstance(raw, str):
        raw = raw.strip()
    path = Path(raw).expanduser()
    if (not raw or not path.exists()) and isinstance(raw, str):
        parts = shlex.split(str(raw))
        if len(parts) != 1:
            raise ValueError("请一次只拖入一个文件或目录。")
        path = Path(parts[0]).expanduser()
    return path


def local_path(raw):
    path = dropped_path(raw)
    if path.is_symlink():
        raise ValueError("请选择实际的安装文件或目录，不支持符号链接。")
    if path.is_dir() and (path / "base.apk").is_file():
        return path.resolve()
    if path.suffix.lower() == ".aab":
        raise ValueError("请先导出适用于 arm64-v8a 的已签名安装包。不能直接运行 AAB。")
    if not path.is_file() or not os.access(path, os.R_OK) or path.suffix.lower() not in (".apk", *EXTENSIONS):
        raise ValueError("请选择可读取的单文件 APK、含 base.apk 的目录、APKS 或单版本 XAPK、APKM。")
    return path.resolve()


def apk_selection(raw):
    """Accept one literal path (including spaces) or Finder's quoted path list."""
    raw = raw.strip()
    if not raw:
        return []
    # A whole line of paths can exceed NAME_MAX or PATH_MAX.
    try:
        literal = Path(raw).expanduser().exists()
    except OSError:
        literal = False
    if literal:
        return [local_path(raw)]
    parts = shlex.split(raw)
    if not parts or not all(parts):
        raise ValueError("请拖入至少一个可读取的 APK。")
    return [local_path(Path(part)) for part in parts]
