"""Guest endpoint selection, isolated TCP streams and two-source capture replay."""
import copy
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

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

    def test_network_state_is_separate_from_socket_permission(self):
        from android_catalog import network_catalog_proof
        policy = config([*SPECS, "read.bndroid.test:8443=127.0.0.1:8001"])
        stage = dict(loopback="1", network_state="1", network_routes="2")
        package = dict(policy, network_api=1)
        self.assertTrue(network_catalog_proof("", stage, package))
        self.assertFalse(network_catalog_proof("", stage, policy))
        for change in [dict(loopback="0"), dict(network_state="0"), dict(network_routes="3")]:
            self.assertFalse(network_catalog_proof("", dict(stage, **change), package))
        hidden = dict(stage, network_state="0", network_routes="0")
        self.assertTrue(network_catalog_proof("", hidden, package))
        self.assertFalse(network_catalog_proof("APK_NETWORK_TRACK id=1 uid=10000", hidden, package))
        self.assertFalse(network_catalog_proof("APK_NETWORK_AVAILABLE id=1 network=100 uid=10000", {}, {}))

    def test_network_callback_and_explicit_socket_evidence(self):
        package = dict(uid=10000, network_api=1)
        events = ["APK_NETWORK_TRACK id=1 uid=10000", "APK_NETWORK_AVAILABLE id=1 network=100 uid=10000",
                  "APK_NETWORK_RELEASE id=1 uid=10000", "APK_SOCKET_NETWORK socket=7 id=100",
                  "APK_NETWORK_CONNECT socket=7 id=100"]
        log = "\n".join(events)
        self.assertEqual(tcp.network_proof(log, package), dict(callbacks=1, released=1, bound=1))
        self.assertEqual(tcp.network_proof("\n".join(events[:2]), package)["released"], 0)
        self.assertIsNone(tcp.network_proof(events[0] + "\n" + events[2], {}))
        with self.assertRaises(ValueError):
            tcp.network_proof(log, {})
        for bad in [log.replace("network=100", "network=101"), log.replace("RELEASE id=1", "RELEASE id=2"),
                    log.replace("uid=10000", "uid=10001"), log.replace("CONNECT socket=7", "CONNECT socket=8"),
                    log.replace(events[1], ""), log.replace(events[3], ""), log + "\n" + events[-1],
                    log.replace(events[3], events[3] + "\nAPK_SOCKET_NETWORK socket=7 id=0")]:
            with self.assertRaises(ValueError):
                tcp.network_proof(bad, package)

    def test_webview_releases_default_and_passive_listeners_independently(self):
        package = dict(uid=10000, network_api=1)
        events = ["APK_NETWORK_TRACK id=1 uid=10000", "APK_NETWORK_AVAILABLE id=1 network=100 uid=10000",
                  "APK_NETWORK_TRACK id=2 uid=10000", "APK_NETWORK_LISTEN id=2",
                  "APK_NETWORK_TRACK id=3 uid=10000", "APK_NETWORK_REQUEST id=3 internet=1 available=0",
                  "APK_NETWORK_RELEASE id=1 uid=10000", "APK_NETWORK_RELEASE id=2 uid=10000"]
        self.assertEqual(tcp.network_proof("\n".join(events), package), dict(callbacks=1, released=1, bound=0))
        for invalid in [events[3], events[4], events[5], events[7],
                        "APK_NETWORK_AVAILABLE id=3 network=100 uid=10000"]:
            with self.assertRaises(ValueError):
                tcp.network_proof("\n".join(events + [invalid]), package)

    def test_relay_requires_framework_delivery_and_both_bound_connections(self):
        sample = ("ANDROID_LOG pid=9 buffer=0 priority=4 tag=bndroid-network message=AVAILABLE "
                  "network=100 interface=bntcp0 hosts=2 default=1 legacy=1 callbacks=4 validated=0")
        events = []
        for key in (1, 2):
            events += [f"APK_NETWORK_TRACK id={key} uid=10000", f"APK_NETWORK_AVAILABLE id={key} network=100 uid=10000",
                       f"APK_NETWORK_RELEASE id={key} uid=10000", sample]
            if key == 1:
                events.append("message=HTTPS_OK method=POST")
        for key in (4, 5):
            events += [f"APK_SOCKET_NETWORK socket={key} id=100", f"APK_NETWORK_CONNECT socket={key} id=100"]
        log = "\n".join(events + ["message=HTTPS_OK method=GET"])
        network = tcp.network_proof(log, dict(uid=10000, network_api=1))
        relay.verify_network(dict(network=network), log, "9")
        for bad in [log.replace("callbacks=4", "callbacks=2"), log.replace("pid=9", "pid=3"),
                    log.replace("hosts=2", "hosts=1"), log.replace("validated=0", "validated=1")]:
            with self.assertRaises(ValueError):
                relay.verify_network(dict(network=network), bad, "9")
        with self.assertRaises(ValueError):
            relay.verify_network(dict(network=dict(network, bound=1)), log, "9")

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
