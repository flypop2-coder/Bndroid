"""Exercise the TCP policy, evidence and actual host broker over local sockets."""
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

import android_demo
from android_tcp import (CLOSE, CONNECTED, CREDIT, DATA, ERROR, FIN, HEADER, NUMBER,
                         OPEN, broker, mapping, packet, proof)


def read_exact(sock, length):
    result = bytearray()
    while len(result) < length:
        data = sock.recv(length - len(result))
        if not data:
            raise EOFError("truncated record")
        result.extend(data)
    return result


def record(sock):
    magic, kind, key, length = HEADER.unpack(read_exact(sock, HEADER.size))
    if magic != b"BN1" or key != 11:
        raise ValueError("bad stream")
    return kind, read_exact(sock, length)


def package(policy):
    return dict(tcp=mapping(policy), screen="capture", boot_identity_sha256="a"*64)


class TcpTests(unittest.TestCase):
    def test_single_numeric_target(self):
        self.assertEqual(mapping("203.0.113.7:443")["target"], "203.0.113.7:443")
        for text in ["127.0.0.1:80", "0.0.0.0:80", "10.0.2.15:443", "10.0.2.2:0",
                     "10.0.2.2:65536", "10.0.2.2:80=localhost:80", "10.0.2.2:80=",
                     "10.0.2.2:80=127.0.0.1:80=x", "224.0.0.1:1", "10.0.2.2:1=127.1:2"]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                mapping(text)

    def test_launcher_requires_explicit_access(self):
        spec = "10.0.2.2:80=127.0.0.1:8080"
        with patch.dict(os.environ, BNDROID_APK_TCP=spec):
            self.assertNotIn("BNDROID_APK_TCP", android_demo.environment())
        for args in [dict(name="paint"), dict(name="apk", temporary_contacts=True),
                     dict(name="apk", vcard="demo.vcf")]:
            with self.assertRaises(ValueError):
                android_demo.launch(**args, tcp=spec)
        with patch.dict(os.environ, BNDROID_APK_TCP="10.0.2.2:80"), self.assertRaises(ValueError):
            with broker([], None, package(spec)):
                self.fail("changed target")

    def test_local_apk_permission_and_explicit_mapping(self):
        spec = "10.0.2.2:8080=127.0.0.1:8080"
        info = dict(permissions=[], apk_sha256="a"*64, install_sha256="b"*64)
        with (
            tempfile.TemporaryDirectory() as work,
            patch.object(android_demo, "RUNS", Path(work)),
            patch.object(android_demo, "inspect_apk", return_value=info),
            patch.object(android_demo, "environment", return_value={"BNDROID_APK_STATIC_LAUNCH": "1"}),
            patch.object(android_demo, "describe"), patch.object(android_demo, "preflight"),
            patch.object(android_demo, "choose", return_value="org.example.Home"),
            patch.object(android_demo, "run") as run,
        ):
            apk = Path(work) / "a.apk"
            apk.touch()
            with self.assertRaisesRegex(ValueError, "INTERNET"):
                android_demo.launch("apk", apk, tcp=spec)
            run.assert_not_called()
            info["permissions"].append("android.permission.INTERNET")
            android_demo.launch("apk", apk, tcp=spec)
            env = run.call_args.args[1]
            self.assertEqual(env["BNDROID_APK_TCP"], spec)
            self.assertEqual(env["BNDROID_APK_SET_SHA256"], info["install_sha256"])
            self.assertNotIn("BNDROID_APK_STATIC_LAUNCH", env)

    def test_live_broker(self):
        for refuse in (True, False):
            with self.subTest(refuse=refuse), socket.socket() as service, tempfile.TemporaryDirectory(dir="/tmp") as work:
                service.settimeout(4)
                service.bind(("127.0.0.1", 0))
                if not refuse:
                    service.listen(1)
                spec = "10.0.2.2:8080=127.0.0.1:%d" % service.getsockname()[1]
                if refuse:
                    service.close()  # A bound socket can silently drop SYN on macOS.
                folder = Path(work)
                with patch.dict(os.environ, BNDROID_APK_TCP=spec), broker([], folder, package(spec)) as stats:
                    self.assertEqual((folder / "endpoint").read_bytes(), bytes([10, 0, 2, 2, 31, 144]))
                    with socket.socket(socket.AF_UNIX) as channel:
                        channel.settimeout(4)
                        channel.connect(str(folder / "tcp.sock"))
                        first = packet(OPEN, 11)
                        channel.sendall(first[:5])
                        channel.sendall(first[5:])
                        if refuse:
                            self.assertEqual(record(channel), (ERROR, NUMBER.pack(111)))
                        else:
                            self.assertEqual(record(channel), (CONNECTED, b""))
                            with service.accept()[0] as peer:
                                peer.settimeout(4)
                                channel.sendall(packet(DATA, 11, b"hello") + packet(FIN, 11))
                                self.assertEqual(read_exact(peer, 5), b"hello")
                                self.assertEqual(peer.recv(1), b"")
                                self.assertEqual(record(channel), (CREDIT, NUMBER.pack(5)))
                                peer.sendall(b"x"*16385)
                                peer.shutdown(socket.SHUT_WR)
                                data = bytearray()
                                while len(data) < 16384:
                                    kind, chunk = record(channel)
                                    self.assertEqual(kind, DATA)
                                    data.extend(chunk)
                                channel.sendall(packet(CREDIT, 11, NUMBER.pack(len(data))))
                                self.assertEqual(record(channel), (DATA, b"x"))
                                self.assertEqual(record(channel), (FIN, b""))
                        channel.sendall(packet(CLOSE, 11))
                self.assertEqual(stats, dict(attempts=1, connected=int(not refuse), failed=int(refuse),
                                             sent=0 if refuse else 5, received=0 if refuse else 16385, closed=1))

    def test_proof_checks_both_sides_and_permission(self):
        policy = package("10.0.2.2:8080=127.0.0.1:8888")
        host = dict(attempts=1, connected=1, failed=0, sent=3, received=8, closed=1)
        text = ("APK_TCP_READY address=10.0.2.2 port=8080 queues=2\nLINUX_APK_LOOPBACK pid=1 allowed=1\n"
                "APK_TCP_END attempts=1 connected=1 failed=0 sent=3 received=8 closed=1\nLINUX_POLL_OK live=0\n")
        self.assertEqual(proof(text, policy, host)["guest"], host)
        self.assertIsNone(proof("", {}, None))
        for invalid in [text*2, text.replace("allowed=1", "allowed=0"), text.replace("port=8080", "port=8081"),
                        text.replace("closed=1", "closed=0"), text.replace("sent=3", "sent=1")]:
            with self.assertRaises(ValueError):
                proof(invalid, policy, host)
        with self.assertRaises(ValueError):
            proof(text, {}, host)
        with self.assertRaises(ValueError):
            proof(text, policy, dict(host, received=0))
