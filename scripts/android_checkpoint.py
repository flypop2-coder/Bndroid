"""Opt-in private APK file checkpoints on a disposable QEMU disk."""
from contextlib import contextmanager
import fcntl
import hashlib
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import tempfile

from linux_runtime_evidence import parse_marker

BASE = Path(__file__).resolve().parents[1] / ".bndroid/app-files"
CAPACITY = 8 * 1024 * 1024 + 128 * 1024
HEADER = struct.Struct("<8s32sQII32s")
ENTRY = struct.Struct("<HHIQ")
MAGIC = b"BNFILES1"
MOUNTS = ("data/user/0", "data/user_de/0", "storage/emulated/0/Android/data",
          "storage/emulated/0/Android/obb", "storage/emulated/0/Android/media")
HASH = r"[0-9a-f]{64}"


def require(condition, reason="应用存档不完整或与安装包不匹配。"):
    if not condition:
        raise ValueError(reason)


def validate_name(name):
    require(isinstance(name, str) and re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,31}", name),
            "存档名需以小写字母或数字开头，限 32 个小写字母、数字、短横线或下划线。")
    return name


def identity(package, name):
    """Only the same verified installation can consume the same named file."""
    validate_name(name)
    apk = package["package"]
    signer = package["signer_sha256"]
    install = package.get("install_sha256", package["sha256"])
    require(re.fullmatch(r"[A-Za-z]\w*(?:\.[A-Za-z]\w*)+", apk, re.ASCII) and len(apk) <= 64
            and re.fullmatch(HASH, install) and re.fullmatch(HASH + "(?:," + HASH + ")*", signer)
            and signer == ",".join(sorted(package["certificates"])))
    require(package.get("screen") in ("window", "capture"), "存档需要带界面的 APK。")
    require(not package.get("temporary_contacts") and not package.get("vcard"),
            "临时通讯录不能与存档一起使用。")
    return hashlib.sha256(f"Bndroid files 1\n{name}\n{apk}\n{signer}\n{install}\n".encode("ascii")).digest()


def seed(owner):
    head = HEADER.pack(MAGIC, owner, 0, 0, HEADER.size, bytes(32))[:-32]
    return head + hashlib.sha256(head).digest()


def validate(data, owner, package, *, share=None):
    """Check the entire record without ever materializing a guest path on the host."""
    require(HEADER.size <= len(data) <= CAPACITY)
    magic, key, generation, count, size, digest = HEADER.unpack_from(data)
    require(key == owner, "存档与此包名、签名或安装版本不匹配。请恢复原安装包或使用新存档名。")
    require(magic == MAGIC and size == len(data) and count <= 251)
    require(hashlib.sha256(data[:HEADER.size-32] + data[HEADER.size:]).digest() == digest)
    if not generation:
        require(data == seed(owner))
    else:
        roots = {f"{base}/{package}" for base in MOUNTS}
        dirs = set()
        previous = ""
        at, pages = HEADER.size, 0
        for _ in range(count):
            require(at + ENTRY.size <= size)
            length, flags, n, _ = ENTRY.unpack_from(data, at)
            at += ENTRY.size
            require(0 < length <= 256 and flags & ~0o701 == 0 and at + length + n <= size)
            path = data[at:at+length].decode("utf-8")
            at += length + n
            directory = bool(flags & 1)
            require(path > previous and "\0" not in path and (not directory or n == 0))
            parent, _, leaf = path.rpartition("/")
            require(leaf not in ("", ".", "..") and ((path in roots and directory) or parent in dirs))
            if share is not None and not directory and path == f"data/user/0/{package}/bndroid-share-out.bin":
                share.append(data[at-n:at])
            previous = path
            if directory:
                dirs.add(path)
            pages += (n + 4095) // 4096
        require(at == size and pages <= 2048 and roots <= dirs)
    return dict(generation=generation, entries=count, bytes=size, sha256=hashlib.sha256(data).hexdigest())


def symbol(image):
    """Resolve the sole export range from the matching host-built ELF, never a serial address."""
    def output(*args):
        return subprocess.check_output(args, text=True, timeout=15).strip()

    sysroot = Path(output("rustc", "--print", "sysroot"))
    triple, = re.findall(r"^host: (\S+)$", output("rustc", "-vV"), re.M)
    tools = sysroot / "lib/rustlib" / triple / "bin"
    elf = image.with_suffix("")
    with tempfile.TemporaryDirectory() as work:
        binary = Path(work) / "kernel.img"
        objcopy = tools / "rust-objcopy"
        if not objcopy.exists():
            objcopy = tools / "llvm-objcopy"
        subprocess.run([objcopy, "-O", "binary", elf, binary], check=True, timeout=30)
        require(binary.read_bytes() == image.read_bytes(), "存档内核文件与运行镜像不一致。")
    symbols = output(tools / "llvm-nm", "-S", elf)
    (at, size), = re.findall(r"^([0-9a-f]+) ([0-9a-f]+) [bB] BNDROID_APP_FILES$", symbols, re.M)
    at = int(at, 16)
    require(int(size, 16) == CAPACITY and at % 4096 == 0 and 0x40080000 <= at <= 0x58000000 - CAPACITY)
    return at


def recorded(text, before, after):
    app = parse_marker(text, "APK_PROCESS_END")
    require(app and app.get("uid") == "10000" and app.get("profile") == "2"
            and app.get("reason") == "3" and app.get("code") == "137")
    opened = "APK_FILES_OPEN generation={generation} entries={entries} bytes={bytes}".format(**before)
    closed = ("APK_FILES_SAVED pid=" + app["pid"] +
              " generation={generation} entries={entries} bytes={bytes}".format(**after))
    require([line for line in text.splitlines() if line.startswith("APK_FILES_")] == [opened, closed])
    require(0 <= text.find(opened) < text.find("APK_BOUND ") < text.find("APK_LIFECYCLE_COMPLETE ")
            < text.find(closed)
            < text.find("APK_PROCESS_END ") < text.find("BIONIC_DYNAMIC_RUNTIME_OK "))
    require(after["generation"] == before["generation"] + 1 and 5 <= after["entries"] <= 251)


def proof(text, package, summary):
    state = summary.get("app_files")
    if not state:
        require("app_files" not in summary and not re.search(r"^APK_FILES_", text, re.M))
        return None
    require(isinstance(state, dict) and state.keys() == {"slot", "input", "output"} and re.fullmatch(HASH, state["slot"])
            and not package.get("temporary_contacts") and summary.get("disk_unchanged") is True)
    for info in (state["input"], state["output"]):
        require(info.keys() == {"generation", "entries", "bytes", "sha256"}
                and all(type(info[k]) is int for k in ("generation", "entries", "bytes"))
                and 0 <= info["generation"] < 2**64 and 0 <= info["entries"] <= 251
                and HEADER.size <= info["bytes"] <= CAPACITY and re.fullmatch(HASH, info["sha256"]))
    recorded(text, state["input"], state["output"])
    if state["input"]["generation"] == 0:
        require(state["input"] == validate(seed(bytes.fromhex(state["slot"])), bytes.fromhex(state["slot"]),
                                           package["package"]))
    return state


class Session:
    def __init__(self, path, package, owner):
        self.path, self.package, self.owner = path, package, owner
        self.input = self.read()
        self.before = validate(self.input, owner, package)
        self.result = None

    def read(self):
        if self.path is None:
            return seed(self.owner)
        try:
            fd = os.open(self.path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        except FileNotFoundError:
            return seed(self.owner)
        with os.fdopen(fd, "rb") as stream:
            info = os.fstat(fd)
            require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and info.st_nlink == 1
                    and not info.st_mode & 0o077 and HEADER.size < info.st_size <= CAPACITY)
            data = stream.read(CAPACITY + 1)
            require(len(data) == info.st_size)
            return data

    def prepare(self, command, temporary):
        image = Path(command[command.index("-kernel") + 1])
        self.address = symbol(image)
        path = temporary / "volume.in"
        path.write_bytes(self.input)
        command.extend(["-fw_cfg", f"name=opt/bndroid/app-files,file={path}"])
        if self.path is None:
            return
        print(f"已载入应用存档，第 {self.before['generation']} 次保存，共 {self.before['entries']} 个条目。"
              if self.before["generation"] else "新建应用存档。", flush=True)

    def collect(self, socket, text):
        from mobile_ui_qmp import Qmp
        entry = parse_marker(text, "APK_FILES_SAVED")
        require(entry and entry.get("bytes", "").isdecimal(), "内核未生成应用存档。")
        length = int(entry["bytes"])
        require(HEADER.size < length <= CAPACITY)
        path = socket.parent / "volume.out"
        try:
            qmp = Qmp(str(socket), timeout=15)
            try:
                qmp.command({"execute": "pmemsave",
                             "arguments": {"val": self.address, "size": length, "filename": str(path)}})
            finally:
                qmp.close()
        except SystemExit as error:
            raise ValueError("无法取回应用存档。") from error
        self.result = path.read_bytes()
        after = validate(self.result, self.owner, self.package)
        recorded(text, self.before, after)
        return dict(slot=self.owner.hex(), input=self.before, output=after)

    def shared_bytes(self):
        require(self.path is None and self.result is not None)
        share = []
        validate(self.result, self.owner, self.package, share=share)
        require(len(share) == 1, "未找到已确认的分享文件。")
        return share[0]

    def commit(self):
        require(self.path is not None and self.result is not None)
        after = validate(self.result, self.owner, self.package)
        require(after["generation"] == self.before["generation"] + 1)
        require(self.read() == self.input, "存档已变化，保留原文件。")
        staged = None
        try:
            with tempfile.NamedTemporaryFile(dir=self.path.parent, prefix=".new-", delete=False) as stream:
                staged = Path(stream.name)
                stream.write(self.result)
                stream.flush()
                os.fsync(stream.fileno())
            require(self.read() == self.input, "保存时检测到其他修改，已取消。")
            os.replace(staged, self.path)
        finally:
            if staged is not None:
                staged.unlink(missing_ok=True)


@contextmanager
def session(package, name):
    if package and (package.get("share_out") or package.get("save_to")):
        require(name is None and not package.get("tcp"), "导出需要独立的临时会话。")
        yield Session(None, package["package"], identity(package, "share-out"))
        return
    if name is None:
        yield None
        return
    owner = identity(package, name)
    require(not BASE.parent.is_symlink(), "存档上级目录不能是符号链接。")
    # The name and package choose the slot. A mismatching signer or build
    # must fail without opening a second blank store over a user's old data.
    directory = BASE / name
    for folder in (BASE, directory):
        folder.mkdir(mode=0o700, parents=True, exist_ok=True)
        info = folder.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077,
                "存档目录必须为当前用户独享的普通目录。")
    path = directory / (package["package"] + ".bnfiles")
    fd = os.open(path.with_suffix(".lock"), os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600)
    with os.fdopen(fd, "r+b") as lock:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and info.st_nlink == 1)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise ValueError("该存档正在使用。请等待上一个应用退出。") from exc
        yield Session(path, package["package"], owner)
