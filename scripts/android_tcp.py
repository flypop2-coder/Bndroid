"""A fixed set of TCP endpoints per guest. All host socket I/O lives in a child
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
MAX_ROUTES = 16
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


def launch_mapping(value, cache=None):
    """Resolve a user-entered DNS target exactly once, before starting a guest."""
    require(isinstance(value, str), "TCP 目标无效。")
    left, sep, _ = value.partition("=")
    name, colon, port = left.partition(":")
    if sep or not colon or not re.search("[a-zA-Z]", name):
        return mapping(value)
    name = hostname(name)
    _, port = endpoint(f"10.0.2.2:{port}")
    if cache is not None and name in cache:
        return mapping(f"{name}:{port}={cache[name]}:{port}")
    # Resolve an absolute name to avoid appending local search domains.
    try:
        addresses = socket.getaddrinfo(name + ".", port, socket.AF_INET, socket.SOCK_STREAM)
    except socket.gaierror as error:
        raise ValueError(f"主机无法解析 {name}，请检查域名或指定 IPv4 目标。") from error
    for *_, (ip, _) in addresses:
        address = ipaddress.IPv4Address(ip)
        if address.is_global and not address.is_multicast:
            if cache is not None:
                cache[name] = ip
            return mapping(f"{name}:{port}={ip}:{port}")
    raise ValueError("没有可用的公网 IPv4 地址。访问本地服务时请明确指定目标 IP 和端口。")


def routes(policy):
    return policy["routes"] if "routes" in policy else [policy]


def specification(policy):
    return ",".join(f"{r.get('name', r['address'])}:{r['port']}={r['target']}" for r in routes(policy))


def mappings(values, *, resolve=False):
    """Pin named endpoints once. Reserve all explicit IPs before assigning virtual IPs."""
    require(isinstance(values, (list, tuple)) and 1 <= len(values) <= MAX_ROUTES,
            f"每次启动支持 1 到 {MAX_ROUTES} 个 TCP 服务。")
    cache = {}
    table = [launch_mapping(value, cache) if resolve else mapping(value) for value in values]
    reserved = {r["address"] for r in table if "name" not in r}
    addresses = {}
    seen = set()
    pool = (f"10.0.2.{n}" for n in range(2, 255) if n != 15 and f"10.0.2.{n}" not in reserved)
    for r in table:
        if name := r.get("name"):
            if name not in addresses:
                addresses[name] = next(pool)
            r["address"] = addresses[name]
        key = r["address"], r["port"]
        require(key not in seen, "同一个应用地址和端口只能映射一次。")
        seen.add(key)
    return table[0] if len(table) == 1 else dict(routes=table)


def pinned(value):
    require(isinstance(value, str))
    return mappings(value.split(","))


def boot_record(table):
    """Only guest-visible addresses, ports and names enter fw_cfg."""
    out = bytearray(b"\xffBR2" + bytes([len(table)])) if len(table) > 1 else bytearray()
    for route in table:
        name = route.get("name", "").encode("ascii")
        out.extend(socket.inet_aton(route["address"]) + route["port"].to_bytes(2, "big"))
        if len(table) > 1:
            out.append(len(name))
        out.extend(name)
    return bytes(out)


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
    require(isinstance(policy, dict))
    table = routes(policy)
    require(isinstance(table, list) and 1 <= len(table) <= MAX_ROUTES)
    for r in table:
        require(isinstance(r, dict) and type(r.get("port")) is int
                and isinstance(r.get("target"), str) and isinstance(r.get("address"), str))
    require(pinned(specification(policy)) == policy)


def packet(kind, stream, data=b""):
    return HEADER.pack(b"BN1", kind, stream, len(data)) + data


def error_number(code):
    return {errno.ECONNREFUSED: 111, errno.EACCES: 13, errno.EPERM: 13, errno.EPIPE: 32,
            errno.ETIMEDOUT: 110, errno.ENETUNREACH: 101, errno.EHOSTUNREACH: 113}.get(code, 104)


class Stream:
    def __init__(self, stats):
        self.stats = stats
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.setblocking(False)
        self.output = bytearray()
        self.credit = WINDOW
        self.deadline = time.monotonic() + 10
        self.connected = self.fin = self.fin_sent = self.eof = self.closing = False


def totals(usage):
    return {key: sum(r[key] for r in usage) for key in COUNTS}


def serve(channel, targets):
    """Only a bounded slot number can select an entry in this immutable table."""
    require(1 <= len(targets) <= MAX_ROUTES)
    usage = [dict.fromkeys(COUNTS, 0) for _ in targets]
    streams = {}
    # Keep the slot until CLOSE even if an asynchronous connect failed.
    active = {}
    incoming, outgoing = bytearray(), bytearray()
    channel.setblocking(False)

    def close(key):
        if (item := streams.pop(key, None)) is not None:
            item.sock.close()

    def fail(key, code):
        outgoing.extend(packet(ERROR, key, NUMBER.pack(error_number(code))))
        stats = streams[key].stats if key in streams else active[key]
        stats["failed"] += 1
        close(key)

    def receive(kind, key, data):
        if kind == OPEN:
            if len(targets) == 1:
                require(not data)
                slot = 0
            else:
                require(len(data) == 1 and data[0] < len(targets))
                slot = data[0]
            require(key and key not in streams and key not in active and len(active) < LIMIT)
            active[key] = usage[slot]
            usage[slot]["attempts"] += 1
            if len(streams) >= LIMIT:
                fail(key, errno.ECONNREFUSED)
                return
            try:
                streams[key] = item = Stream(usage[slot])
                code = item.sock.connect_ex(targets[slot])
            except OSError as error:
                fail(key, error.errno)
                return
            if code not in (0, errno.EINPROGRESS, errno.EWOULDBLOCK):
                fail(key, code)
            return
        if kind == CLOSE:
            require(not data and key in active)
            active.pop(key)["closed"] += 1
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
                            item.stats["connected"] += 1
                            item.connected = True
                            outgoing.extend(packet(CONNECTED, key))
                        if item.output:
                            n = peer.send(item.output)
                            if not n:
                                fail(key, errno.EPIPE)
                                continue
                            del item.output[:n]
                            item.stats["sent"] += n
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
                            item.stats["received"] += len(data)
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
    if len(targets) == 1:
        return usage[0]
    return dict(**totals(usage), routes=usage)


@contextmanager
def broker(command, folder, package):
    policy = (package or {}).get("tcp")
    if policy is None:
        yield None
        return
    check_policy(policy)
    require(pinned(os.environ.get("BNDROID_APK_TCP")) == policy and package.get("boot_identity_sha256")
            and package.get("screen") in ("window", "capture") and not package.get("temporary_contacts"),
            "TCP 目标与本次授权不一致。")
    addr = folder / "tcp.sock"
    config = folder / "endpoint"
    table = routes(policy)
    config.write_bytes(boot_record(table))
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
                                   str(descriptor), *(r["target"] for r in table)], pass_fds=(descriptor,),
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


def read_counts(line, prefix):
    require(re.fullmatch(re.escape(prefix) + " ".join(k + r"=[0-9]+" for k in COUNTS), line))
    counters = {k: int(v) for k, v in (item.split("=") for item in line[len(prefix):].split())}
    validate_counts(counters)
    return counters


def validate_counts(counts):
    require(isinstance(counts, dict) and set(counts) == set(COUNTS)
            and all(type(v) is int and 0 <= v < 2**64 for v in counts.values()))
    require(counts["closed"] == counts["attempts"] >= counts["connected"]
            and counts["failed"] <= counts["attempts"]
            and (counts["connected"] or not (counts["sent"] or counts["received"])))


def compare(guest, host):
    validate_counts(host)
    require(host["attempts"] == guest["attempts"]
            and guest["connected"] <= host["connected"] and guest["failed"] <= host["failed"]
            and guest["sent"] >= host["sent"] and guest["received"] <= host["received"])


def network_proof(text, package):
    """Cross-check default listener IDs and network-bound guest sockets."""
    events = [line for line in text.splitlines() if line.startswith(("APK_NETWORK_", "APK_SOCKET_NETWORK "))]
    if "network_api" not in package:
        # Mapped guests before the virtual network could already register
        # and release passive listeners while offline.
        require(not any(s.startswith(("APK_NETWORK_AVAILABLE ", "APK_NETWORK_CONNECT ",
                                      "APK_SOCKET_NETWORK ")) for s in events))
        return None
    require(type(package["network_api"]) is int and package["network_api"] == 1)
    active, delivered, marked, bound = set(), set(), set(), set()
    unavailable, observed = set(), set()
    for line in events:
        if match := re.fullmatch(r"APK_NETWORK_(TRACK|AVAILABLE|RELEASE) id=([1-9][0-9]*)( network=100)? uid=([0-9]+)", line):
            kind, key, network, uid = match.groups()
            require(uid == str(package["uid"]) and bool(network) == (kind == "AVAILABLE"))
            if kind == "TRACK":
                require(key not in observed and len(active) < 16)
                observed.add(key)
                active.add(key)
            elif kind == "AVAILABLE":
                require(key in active and key not in delivered and key not in unavailable)
                delivered.add(key)
            else:
                require(key in active and (key in delivered or key in unavailable))
                active.remove(key)
        elif match := re.fullmatch(r"APK_NETWORK_(LISTEN|REQUEST) id=([1-9][0-9]*)( internet=1 available=0)?", line):
            kind, key, details = match.groups()
            require(bool(details) == (kind == "REQUEST"))
            require(key in active and key not in delivered and key not in unavailable)
            unavailable.add(key)
        else:
            match = re.fullmatch(r"APK_(SOCKET_NETWORK|NETWORK_CONNECT) socket=([1-9][0-9]*) id=(0|100)", line)
            require(match)
            kind, key, net = match.groups()
            if kind == "NETWORK_CONNECT":
                require(key in marked and net == "100" and key not in bound)
                bound.add(key)
            elif net == "100":
                marked.add(key)
            else:
                marked.discard(key)
    # The manager drops any retained listeners at process teardown.
    # Passive listeners and unsatisfied INTERNET requests have no
    # availability callback. They still need matching track/release IDs.
    require(active <= delivered | unavailable)
    return dict(callbacks=len(delivered), released=len(delivered - active), bound=len(bound))


def proof(text, package, host):
    policy = package.get("tcp")
    records = [s for s in text.splitlines() if s.startswith(("APK_TCP_", "APK_RESOLVER"))]
    if policy is None:
        require(not records and host is None)
        return None
    check_policy(policy)
    require(not package.get("temporary_contacts") and package.get("boot_identity_sha256")
            and package.get("screen") in ("capture", "window"))
    table = routes(policy)
    multi = len(table) > 1
    if multi:
        expected = [f"APK_TCP_READY routes={len(table)} queues=2"]
        expected.extend(f"APK_TCP_ROUTE index={i} address={r['address']} port={r['port']} name={r.get('name', '-')}"
                        for i, r in enumerate(table))
    else:
        expected = [f"APK_TCP_READY address={policy['address']} port={policy['port']} queues=2"]
    names = any("name" in r for r in table)
    size = len(expected) + int(names) + (len(table) if multi else 0) + 1
    require(len(records) == size and records[:len(expected)] == expected)
    grants = re.findall(r"^LINUX_APK_LOOPBACK pid=[0-9]+ allowed=([01])$", text, re.M)
    require(grants == ["1"] and text.index(expected[-1]) < text.index("LINUX_APK_LOOPBACK ")
            < text.index(records[len(expected)]) <= text.index(records[-1]) < text.index("LINUX_POLL_OK "))
    guest = read_counts(records[-1], "APK_TCP_END ")
    require(isinstance(host, dict))
    actual = dict(host)
    usage = actual.pop("routes", None) if multi else None
    compare(guest, actual)
    result = dict(policy=policy, guest=guest, host=actual)
    network = network_proof(text, package)
    if network is not None:
        result["network"] = network
    if names:
        row = re.fullmatch(r"APK_RESOLVER name=(\S+) mapped=([0-9]+) local=([0-9]+) rejected=([0-9]+)",
                           records[len(expected)])
        require(row and row[1] == ("*" if multi else policy["name"]))
        result["resolver"] = dict(mapped=int(row[2]), local=int(row[3]), rejected=int(row[4]))
    if multi:
        require(isinstance(usage, list) and len(usage) == len(table))
        by_route = []
        for i, (spec, counts) in enumerate(zip(table, usage)):
            reported = read_counts(records[len(expected) + int(names) + i], f"APK_TCP_USAGE index={i} ")
            compare(reported, counts)
            by_route.append(dict(policy=spec, guest=reported, host=counts))
        require(totals(usage) == actual and totals([r["guest"] for r in by_route]) == guest)
        result["routes"] = by_route
    return result


if __name__ == "__main__":
    with socket.socket(fileno=int(sys.argv[1])) as server:
        connection, _ = server.accept()
    with connection:
        print(json.dumps(serve(connection, tuple(endpoint(arg) for arg in sys.argv[2:]))))
