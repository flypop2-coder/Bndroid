"""One explicit TCP mapping per guest. All host socket I/O lives in a child
process which never takes an address, port or path from the guest stream.
"""
from contextlib import contextmanager
import errno
import ipaddress
import json
import os
from pathlib import Path
import re
import select
import socket
import struct
import subprocess
import sys
import time

HEADER = struct.Struct("<3sBQI")
NUMBER = struct.Struct("<I")
OPEN, CONNECTED, DATA, CREDIT, FIN, CLOSE, ERROR = range(1, 8)
WINDOW, CHUNK, LIMIT = 16384, 4080, 8
COUNTS = ("attempts", "connected", "failed", "sent", "received", "closed")


def require(condition, message="TCP 转发记录不完整。"):
    if not condition:
        raise ValueError(message)


def endpoint(value):
    message = "请使用 IPv4:端口，例如 127.0.0.1:8080。"
    require(isinstance(value, str) and re.fullmatch(r"[0-9.]{7,15}:[1-9][0-9]{0,4}", value), message)
    ip, port = value.split(":")
    address = ipaddress.IPv4Address(ip)
    require(0 < address.packed[0] < 224 and int(port) <= 65535, message)
    return ip, int(port)


def hostname(value):
    name = value.lower()
    require(value.isascii() and 1 <= len(name) <= 253 and "." in name
            and any(ch.isalpha() for ch in name.rsplit(".", 1)[1])
            and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part) for part in name.split("."))
            and not name.endswith(".localhost"), "请输入完整域名，例如 api.example.com。")
    return name


def launch_mapping(value):
    """Resolve a user-entered DNS target exactly once, before starting a guest."""
    require(isinstance(value, str), "TCP 目标无效。")
    left, sep, _ = value.partition("=")
    name, colon, port = left.partition(":")
    if sep or not colon or not re.search("[a-zA-Z]", name):
        return mapping(value)
    name = hostname(name)
    _, port = endpoint(f"10.0.2.2:{port}")
    # Resolve an absolute name to avoid appending local search domains.
    try:
        addresses = socket.getaddrinfo(name + ".", port, socket.AF_INET, socket.SOCK_STREAM)
    except socket.gaierror as error:
        raise ValueError(f"主机无法解析 {name}，请检查域名或指定 IPv4 目标。") from error
    for *_, (ip, _) in addresses:
        address = ipaddress.IPv4Address(ip)
        if address.is_global and not address.is_multicast:
            return mapping(f"{name}:{port}={ip}:{port}")
    raise ValueError("没有可用的公网 IPv4 地址。访问本地服务时请明确指定目标 IP 和端口。")


def specification(policy):
    return f"{policy.get('name', policy.get('address'))}:{policy['port']}={policy.get('target')}"


def mapping(value):
    """Parse a pinned policy without performing any network lookup."""
    require(isinstance(value, str), "TCP 目标无效。")
    guest, sep, target = value.partition("=")
    host, colon, service = guest.partition(":")
    if re.search("[a-zA-Z]", host):
        name = hostname(host)
        require(sep and colon, "域名需要先固定到 IPv4 地址。")
        ip, port = endpoint("10.0.2.2:" + service)
        endpoint(target)
        return dict(address=ip, port=port, target=target, name=name)
    ip, port = endpoint(guest)
    require(not ip.startswith("127.") and ip != "10.0.2.15",
            "请使用虚拟机可访问的地址，例如 10.0.2.2:8080=127.0.0.1:8080。")
    target = target if sep else guest
    endpoint(target)
    return dict(address=ip, port=port, target=target)


def check_policy(policy):
    require(isinstance(policy, dict) and type(policy.get("port")) is int)
    require(mapping(specification(policy)) == policy)


def packet(kind, stream, data=b""):
    return HEADER.pack(b"BN1", kind, stream, len(data)) + data


def error_number(code):
    return {errno.ECONNREFUSED: 111, errno.EACCES: 13, errno.EPERM: 13, errno.EPIPE: 32,
            errno.ETIMEDOUT: 110, errno.ENETUNREACH: 101, errno.EHOSTUNREACH: 113}.get(code, 104)


class Stream:
    def __init__(self):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.setblocking(False)
        self.output = bytearray()
        self.credit = WINDOW
        self.deadline = time.monotonic() + 10
        self.connected = self.fin = self.fin_sent = self.eof = self.closing = False


def serve(channel, target):
    """Nonblocking per-stream windows bound both sides of the byte stream."""
    counts = dict.fromkeys(COUNTS, 0)
    streams = {}
    incoming, outgoing = bytearray(), bytearray()
    channel.setblocking(False)

    def close(key):
        if (item := streams.pop(key, None)) is not None:
            item.sock.close()

    def fail(key, code):
        outgoing.extend(packet(ERROR, key, NUMBER.pack(error_number(code))))
        counts["failed"] += 1
        close(key)

    def receive(kind, key, data):
        if kind == OPEN:
            require(not data and key and key not in streams)
            counts["attempts"] += 1
            if len(streams) >= LIMIT:
                fail(key, errno.ECONNREFUSED)
                return
            try:
                streams[key] = item = Stream()
                code = item.sock.connect_ex(target)
            except OSError as error:
                fail(key, error.errno)
                return
            if code not in (0, errno.EINPROGRESS, errno.EWOULDBLOCK):
                fail(key, code)
            return
        if kind == CLOSE:
            require(not data)
            counts["closed"] += 1
        item = streams.get(key)
        if not item:
            return  # A failed connect or reset may cross a final close.
        if kind == CLOSE:
            if not item.output:
                close(key)
            else:
                item.closing = True
                item.deadline = time.monotonic() + 10
        elif kind == DATA:
            require(item.connected and not item.fin and not item.closing and data
                    and len(data) + len(item.output) <= WINDOW)
            item.output.extend(data)
        elif kind == CREDIT:
            require(item.connected and len(data) == NUMBER.size)
            credit, = NUMBER.unpack(data)
            require(0 < credit <= WINDOW - item.credit)
            item.credit += credit
        elif kind == FIN:
            require(item.connected and not data and not item.fin)
            item.fin = True
        else:
            raise ValueError("Unexpected TCP record")

    try:
        while True:
            read = [channel] if len(outgoing) < WINDOW * LIMIT else []
            write = [channel] if outgoing else []
            for key, item in list(streams.items()):
                if (not item.connected or item.closing) and time.monotonic() > item.deadline:
                    fail(key, errno.ETIMEDOUT)
                    continue
                if not item.connected or item.output:
                    write.append(item.sock)
                if (item.connected and item.credit and not item.eof and not item.closing
                        and len(outgoing) < WINDOW * LIMIT):
                    read.append(item.sock)
            readers, writers, _ = select.select(read, write, [], 0.25)
            if channel in writers:
                try:
                    del outgoing[:channel.send(outgoing)]
                except BlockingIOError:
                    pass
            if channel in readers:
                try:
                    buf = channel.recv(WINDOW)
                except BlockingIOError:
                    continue
                if not buf:
                    break
                incoming.extend(buf)
                while len(incoming) >= HEADER.size:
                    magic, kind, key, length = HEADER.unpack_from(incoming)
                    require(magic == b"BN1" and length <= CHUNK and key != 0)
                    end = HEADER.size + length
                    if len(incoming) < end:
                        break
                    receive(kind, key, incoming[HEADER.size:end])
                    del incoming[:end]
            for key, item in list(streams.items()):
                peer = item.sock
                try:
                    if peer in writers:
                        if not item.connected:
                            code = peer.getsockopt(socket.SOL_SOCKET, socket.SO_ERROR)
                            if code:
                                fail(key, code)
                                continue
                            counts["connected"] += 1
                            item.connected = True
                            outgoing.extend(packet(CONNECTED, key))
                        if item.output:
                            n = peer.send(item.output)
                            if not n:
                                fail(key, errno.EPIPE)
                                continue
                            del item.output[:n]
                            counts["sent"] += n
                            outgoing.extend(packet(CREDIT, key, NUMBER.pack(n)))
                    if not item.output:
                        if item.closing:
                            close(key)
                            continue
                        if item.fin and not item.fin_sent:
                            peer.shutdown(socket.SHUT_WR)
                            item.fin_sent = True
                    if peer in readers and not item.closing:
                        data = peer.recv(min(item.credit, CHUNK))
                        if data:
                            outgoing.extend(packet(DATA, key, data))
                            item.credit -= len(data)
                            counts["received"] += len(data)
                        else:
                            item.eof = True
                            outgoing.extend(packet(FIN, key))
                except BlockingIOError:
                    continue
                except OSError as error:
                    fail(key, error.errno)
    except (BrokenPipeError, ConnectionResetError):
        pass
    finally:
        for key in list(streams):
            close(key)
    return counts


@contextmanager
def broker(command, folder, package):
    policy = (package or {}).get("tcp")
    if policy is None:
        yield None
        return
    check_policy(policy)
    require(mapping(os.environ.get("BNDROID_APK_TCP")) == policy and package.get("boot_identity_sha256")
            and package.get("screen") in ("window", "capture") and not package.get("temporary_contacts"),
            "TCP 目标与本次授权不一致。")
    addr = folder / "tcp.sock"
    config = folder / "endpoint"
    config.write_bytes(socket.inet_aton(policy["address"]) + policy["port"].to_bytes(2, "big")
                       + policy.get("name", "").encode("ascii"))
    result = {}
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
        listener.bind(str(addr))
        listener.listen(1)
        command.extend(["-fw_cfg", f"name=opt/bndroid/tcp,file={config}",
                        "-chardev", f"socket,id=bntcp,path={addr},server=off",
                        "-device", "virtio-serial-device,id=bnserial,max_ports=1",
                        "-device", "virtconsole,bus=bnserial.0,nr=0,chardev=bntcp"])
        descriptor = listener.fileno()
        # Use a minimal environment and inherit only the private listener.
        worker = subprocess.Popen([sys.executable, "-I", str(Path(__file__).resolve()),
                                   str(descriptor), policy["target"]], pass_fds=(descriptor,),
                                  stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, env={})
        try:
            yield result
        finally:
            try:
                output, _ = worker.communicate(timeout=3)
            except subprocess.TimeoutExpired:
                worker.kill()
                worker.communicate()
            else:
                if worker.returncode == 0:
                    result.update(json.loads(output))


def guest_counts(text, package):
    policy = package.get("tcp")
    records = [line for line in text.splitlines() if line.startswith("APK_TCP_")]
    if policy is None:
        require(not records)
        return None
    check_policy(policy)
    require(len(records) == 2 and records[0] ==
            f"APK_TCP_READY address={policy['address']} port={policy['port']} queues=2")
    require(re.fullmatch("APK_TCP_END " + " ".join(key + r"=[0-9]+" for key in COUNTS), records[1]))
    require(not package.get("temporary_contacts") and package.get("boot_identity_sha256")
            and package.get("screen") in ("capture", "window"))
    grant, = re.findall(r"^LINUX_APK_LOOPBACK pid=[0-9]+ allowed=([01])$", text, re.M)
    require(grant == "1" and text.index(records[0]) < text.index("LINUX_APK_LOOPBACK ")
            < text.index(records[1]) < text.index("LINUX_POLL_OK "))
    counts = {k: int(v) for k, v in (item.split("=") for item in records[1].split()[1:])}
    require(counts["closed"] == counts["attempts"] >= counts["connected"]
            and counts["failed"] <= counts["attempts"]
            and (counts["connected"] or not (counts["sent"] or counts["received"])))
    return counts


def resolver_counts(text, policy):
    lines = [s for s in text.splitlines() if s.startswith("APK_RESOLVER")]
    if not policy or "name" not in policy:
        require(not lines)
        return None
    require(len(lines) == 1)
    row = re.fullmatch(r"APK_RESOLVER name=(\S+) mapped=([0-9]+) local=([0-9]+) rejected=([0-9]+)", lines[0])
    require(row and row[1] == policy["name"]
            and text.index("LINUX_APK_LOOPBACK ") < text.index(lines[0]) < text.index("APK_TCP_END "))
    return dict(mapped=int(row[2]), local=int(row[3]), rejected=int(row[4]))


def proof(text, package, host):
    guest = guest_counts(text, package)
    resolver = resolver_counts(text, package.get("tcp"))
    if guest is None:
        require(host is None)
        return None
    require(isinstance(host, dict) and set(host) == set(COUNTS)
            and all(type(v) is int and v >= 0 for v in host.values()))
    require(host["attempts"] == host["closed"] == guest["attempts"]
            and guest["connected"] <= host["connected"] <= host["attempts"]
            and guest["failed"] <= host["failed"] <= host["attempts"]
            and guest["sent"] >= host["sent"] and guest["received"] <= host["received"]
            and (host["connected"] or not (host["sent"] or host["received"])))
    result = dict(policy=package["tcp"], guest=guest, host=host)
    if resolver is not None:
        result["resolver"] = resolver
    return result


if __name__ == "__main__":
    with socket.socket(fileno=int(sys.argv[1])) as server:
        connection, _ = server.accept()
    with connection:
        print(json.dumps(serve(connection, endpoint(sys.argv[2]))))
