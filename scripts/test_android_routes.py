"""Guest endpoint selection, isolated TCP streams and two-source capture replay."""
import copy
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

import android_demo
import android_relay as relay
import android_tcp as tcp
from test_android_tcp import read_exact

SPECS = ["board.bndroid.test:443=127.0.0.1:9000", "read.bndroid.test:443=127.0.0.1:9001"]


def config(values):
    return dict(tcp=tcp.mappings(values), screen="capture", boot_identity_sha256="b"*64)


def frame(channel):
    magic, kind, key, n = tcp.HEADER.unpack(read_exact(channel, tcp.HEADER.size))
    if magic != b"BN1" or n > tcp.CHUNK:
        raise ValueError("Invalid header")
    return kind, key, bytes(read_exact(channel, n))


class RoutesTests(unittest.TestCase):
    def test_repeated_cli_mapping_preserves_order(self):
        argv = ["Bndroid.command", "--apk", "local.apk", "--tcp", SPECS[0], "--tcp", SPECS[1]]
        with patch("sys.argv", argv), patch.object(android_demo, "launch") as launch:
            self.assertEqual(android_demo.main(), 0)
            self.assertEqual(launch.call_args.kwargs["tcp"], SPECS)

    def test_stable_addresses_and_shared_name_across_ports(self):
        with patch("socket.getaddrinfo", return_value=[(2, 1, 6, "", ("1.1.1.1", 80))]) as resolve:
            table = tcp.mappings(["api.test:80", "API.test:443", "10.0.2.2:443=127.0.0.1:7000",
                                  "cdn.test:443=127.0.0.1:8443"], resolve=True)
            self.assertEqual(resolve.call_count, 1)
            self.assertEqual(tcp.pinned(tcp.specification(table)), table)
            self.assertEqual([r["address"] for r in table["routes"]],
                             ["10.0.2.3", "10.0.2.3", "10.0.2.2", "10.0.2.4"])
            self.assertEqual(table["routes"][1]["target"], "1.1.1.1:443")
            self.assertEqual(resolve.call_count, 1)
        for bad in [[], SPECS*9, SPECS + [SPECS[0].upper()], ["10.0.2.2:80", "10.0.2.2:80=127.0.0.1:8000"]]:
            with self.assertRaises(ValueError):
                tcp.mappings(bad)
        table["routes"][2]["address"] = "10.0.2.3"
        with self.assertRaises(ValueError):
            tcp.check_policy(table)

    def test_concurrent_broker_streams_use_separate_services(self):
        with socket.socket() as a, socket.socket() as b, tempfile.TemporaryDirectory(dir="/tmp") as work:
            values = []
            for spec, service in zip(SPECS, [a, b]):
                service.bind(("127.0.0.1", 0))
                service.settimeout(5)
                service.listen(1)
                values.append(spec.rsplit(":", 1)[0] + ":" + str(service.getsockname()[1]))
            package = config(values)
            folder = Path(work)
            with patch.dict(os.environ, BNDROID_APK_TCP=",".join(values)), tcp.broker([], folder, package) as stats:
                record = (folder / "endpoint").read_bytes()
                self.assertEqual(record, b"\xffBR2\x02\x0a\0\x02\x02\x01\xbb\x12board.bndroid.test"
                                         b"\x0a\0\x02\x03\x01\xbb\x11read.bndroid.test")
                with socket.socket(socket.AF_UNIX) as channel:
                    channel.settimeout(5)
                    channel.connect(str(folder / "tcp.sock"))
                    channel.sendall(tcp.packet(tcp.OPEN, 5, b"\1") + tcp.packet(tcp.OPEN, 6, b"\0"))
                    self.assertEqual({frame(channel), frame(channel)}, {(tcp.CONNECTED, 5, b""),
                                                                         (tcp.CONNECTED, 6, b"")})
                    with a.accept()[0] as first, b.accept()[0] as second:
                        first.settimeout(5)
                        second.settimeout(5)
                        channel.sendall(tcp.packet(tcp.DATA, 5, b"read") + tcp.packet(tcp.DATA, 6, b"board"))
                        self.assertEqual(read_exact(first, 5), b"board")
                        self.assertEqual(read_exact(second, 4), b"read")
                        self.assertEqual({frame(channel)[0], frame(channel)[0]}, {tcp.CREDIT})
                        second.sendall(b"R")
                        first.sendall(b"B")
                        self.assertEqual({frame(channel), frame(channel)}, {(tcp.DATA, 5, b"R"), (tcp.DATA, 6, b"B")})
                        channel.sendall(tcp.packet(tcp.CLOSE, 6) + tcp.packet(tcp.CLOSE, 5))
            self.assertEqual(stats["connected"], 2)
            self.assertEqual(stats["sent"], 9)
            self.assertEqual([s["sent"] for s in stats["routes"]], [5, 4])

    def test_unauthorized_index_or_address_never_dials(self):
        for data in [b"", b"\x02", b"\xff", b"\0\0", b"127.0.0.1:80"]:
            a, b = socket.socketpair()
            with a, b, patch("android_tcp.Stream") as stream:
                a.sendall(tcp.packet(tcp.OPEN, 5, data))
                a.shutdown(socket.SHUT_WR)
                with self.assertRaises(ValueError):
                    tcp.serve(b, [("127.0.0.1", 9000), ("127.0.0.1", 9001)])
                stream.assert_not_called()

    def test_history_and_byte_counts_match_each_route(self):
        package = config(SPECS)
        usage = [dict(attempts=n, connected=n, failed=0, sent=n*200, received=n*400, closed=n)
                 for n in (2, 1)]
        host = dict(**tcp.totals(usage), routes=usage)
        log = ("APK_TCP_READY routes=2 queues=2\n"
               "APK_TCP_ROUTE index=0 address=10.0.2.2 port=443 name=board.bndroid.test\n"
               "APK_TCP_ROUTE index=1 address=10.0.2.3 port=443 name=read.bndroid.test\n"
               "LINUX_APK_LOOPBACK pid=4 allowed=1\n"
               "APK_RESOLVER name=* mapped=2 local=0 rejected=1\n"
               "APK_TCP_USAGE index=0 attempts=2 connected=2 failed=0 sent=400 received=800 closed=2\n"
               "APK_TCP_USAGE index=1 attempts=1 connected=1 failed=0 sent=200 received=400 closed=1\n"
               "APK_TCP_END attempts=3 connected=3 failed=0 sent=600 received=1200 closed=3\n"
               "LINUX_POLL_OK live=0\n")
        result = tcp.proof(log, package, host)
        for bad in [log.replace("address=10.0.2.3", "address=10.0.2.2"), log.replace("index=1", "index=0"),
                    log.replace("sent=600", "sent=601"), log.replace("allowed=1", "allowed=0"),
                    log.replace("name=read", "name=other"), log.replace("mapped=2", "mapped=-1")]:
            with self.assertRaises(ValueError):
                tcp.proof(bad, package, host)
        wrong = copy.deepcopy(host)
        wrong["routes"].reverse()
        with self.assertRaises(ValueError):
            tcp.proof(log, package, wrong)
        events = [[relay.NAME, "POST", 200, "TLSv1.3"], [relay.NAME, "GET", 302, "TLSv1.3"],
                  [relay.READER, "GET", 200, "TLSv1.3"]]
        records = []
        for host_name, method, n in [(relay.NAME, "POST", 1), (relay.READER, "GET", 3)]:
            records.extend([f"HTTPS_OK method={method} host={host_name} cipher=TLS_AES_256_GCM_SHA384",
                            "ANDROID_CA_STORE count=143",
                            f"TRAFFIC uid=10000 rx={n*400} tx={n*200} total_rx={n*400} total_tx={n*200}"])
        relay.verify_redirect(result, records, events, 143)
        for k, v in [("uid=10000", "uid=10001"), ("rx=1200", "rx=0"), ("tx=600", "tx=701"),
                     ("host=read", "host=board"), ("rx=1200", "rx=1199"), ("tx=600", "tx=599"),
                     ("total_rx=400", "total_rx=401"), ("tx=200", "tx=401")]:
            with self.assertRaises(ValueError):
                relay.verify_redirect(result, [line.replace(k, v) for line in records], events, 143)
        with self.assertRaises(ValueError):
            relay.verify_redirect(result, records, events[::-1], 143)
