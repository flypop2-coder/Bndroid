"""Pinned resolver, source receipts, ephemeral TLS and Android HTTPS evidence."""
import copy
from pathlib import Path
import socket
import ssl
import tempfile
import unittest
from unittest.mock import patch

import android_cacerts as ca
import android_relay as relay
from android_flow import identity
from android_relay_tls import NAME, context, generate
from android_tcp import launch_mapping, mapping, proof, specification


class HttpsTests(unittest.TestCase):
    def test_pins_public_ipv4_once_and_never_resolves_guest_queries(self):
        with patch("socket.getaddrinfo") as resolve:
            resolve.return_value = [(2, 1, 6, "", ("127.0.0.1", 443)), (2, 1, 6, "", ("1.1.1.1", 443))]
            policy = launch_mapping("Example.test:443")
            self.assertEqual(policy, dict(name="example.test", address="10.0.2.2", port=443,
                                          target="1.1.1.1:443"))
            self.assertEqual(mapping(specification(policy)), policy)
            resolve.assert_called_once_with("example.test.", 443, socket.AF_INET, socket.SOCK_STREAM)
            resolve.return_value = [(2, 1, 6, "", ("192.168.0.1", 443))]
            with self.assertRaises(ValueError):
                launch_mapping("example.test:443")
            resolve.reset_mock()
            self.assertEqual(launch_mapping("example.test:443=127.0.0.1:8888")["target"], "127.0.0.1:8888")
            resolve.assert_not_called()
            for bad in ["*.example.org", "x.evil/local", "foo..test", "127.0.0.1", "ns.localhost",
                        "bad-.test", "x"*64 + ".example", "x.xyz.", "a.123", "a.test\n"]:
                with self.subTest(bad=bad), self.assertRaises(ValueError):
                    mapping(bad + ":80=127.0.0.1:8080")

    def test_resolver_bound_to_mapping_and_lifetime(self):
        spec = mapping(NAME + ":443=127.0.0.1:8443")
        pkg = dict(tcp=spec, boot_identity_sha256="c"*64, screen="capture")
        counts = dict(attempts=2, connected=2, failed=0, sent=23, received=98, closed=2)
        log = ("APK_TCP_READY address=10.0.2.2 port=443 queues=2\nLINUX_APK_LOOPBACK pid=1 allowed=1\n"
               f"APK_RESOLVER name={NAME} mapped=1 local=0 rejected=1\n"
               "APK_TCP_END attempts=2 connected=2 failed=0 sent=23 received=98 closed=2\nLINUX_POLL_OK live=0\n")
        self.assertEqual(proof(log, pkg, counts)["resolver"], dict(mapped=1, local=0, rejected=1))
        for bad in [log.replace(NAME, "unknown.test"), log.replace("APK_RESOLVER", "MISSING"),
                    log.replace("mapped=1", "mapped=-1"), log.replace("allowed=1", "allowed=0")]:
            with self.assertRaises(ValueError):
                proof(bad, pkg, counts)
        with self.assertRaises(ValueError):
            proof(log, dict(pkg, tcp=mapping("10.0.2.2:443")), counts)

    def test_directory_sources_and_legacy_receipts(self):
        path = ca.PREFIX + "fe123456.0"
        apex = dict(apex_payloads={ca.MODULE: "7"*64}, source_image_sha256="b"*64)
        receipt = dict(files={path: dict(size=1024, sha256="a"*64, source_image_sha256="b"*64,
                                        source_path=path)}, apk=copy.deepcopy(apex), activitythread=apex,
                       services=dict(source_image_sha256="b"*64))
        spec = dict(tcp=mapping(NAME + ":443=127.0.0.1:8443"), cacerts=ca.facts(receipt))
        receipt["apk"]["cacerts"] = spec["cacerts"]
        ca.check_source(receipt, spec)
        for field in ("size", "source_path", "source_image_sha256", "sha256"):
            bad = copy.deepcopy(receipt)
            bad["files"][path][field] = "e"*64
            with self.assertRaises(ValueError):
                ca.check_source(bad, spec)
        with self.assertRaises(ValueError):
            ca.check_source(dict(files={}), spec)
        ca.check_source(dict(files={}), dict(tcp=mapping("10.0.2.2:443")))

    def test_only_public_fixture_ca_is_packaged(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            generate(folder)
            context(folder)
            self.assertFalse((folder / "server.key").exists())
            files = list((folder / "relay-res").rglob("*.*"))
            self.assertEqual(len(files), 1)
            ca_pem = files[0].read_text()
            self.assertNotIn("PRIVATE KEY", ca_pem)
            config = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            config.load_verify_locations(cadata=ca_pem)
            self.assertEqual(len(config.get_ca_certs()), 1)

    def test_https_receipt_requires_both_app_and_service(self):
        token, digest = "abcdef12", "b"*64
        evidence = dict(receipt=token, events=[["POST", "TLSv1.3"], ["GET", "TLSv1.3"]])
        log = "ANDROID_LOG pid=8 buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android.app.ActivityThread\n"
        prefix = "ANDROID_LOG pid=8 buffer=0 priority=4 tag=bndroid-relay message="
        for method, _ in evidence["events"]:
            log += f"{prefix}HTTPS_OK method={method} cipher=TLS_AES_128_GCM_SHA256\n{prefix}ANDROID_CA_STORE count=120\n"
        stats = dict(connected=2, attempts=2, failed=0, sent=300, received=200, closed=2)
        row = dict(package=relay.PACKAGE, version=2, component=relay.ENTRY, install_sha256=digest,
                   checks=["flow", "TCP exchange", "hostname"], flow_sha256=identity(relay.plan(digest, token)),
                   cacerts=dict(count=120), tcp=dict(host=stats, guest=stats, resolver=dict(rejected=1),
                                                   policy=mapping(NAME + ":443=127.0.0.1:8443")))
        summary = dict(package=dict(signer_sha256=relay.CERT, tcp=row["tcp"]["policy"]),
                       screenshots={"activity.png": "a", "step_01.png": "b", "step_02.png": "c"})
        relay.verify(row, summary, evidence, log)
        with self.assertRaises(ValueError):
            relay.verify(row, dict(summary, package=dict(summary["package"], signer_sha256="a"*64)), evidence, log)
        self.assertIn("HTTPS", row["checks"])
        for bad in [log.replace("count=120", "count=121"), log.replace("GET", "POST"),
                    log.replace("pid=8 buffer=0 priority=4", "pid=9 buffer=0 priority=4")]:
            with self.assertRaises(ValueError):
                relay.verify(row, summary, evidence, bad)
        with self.assertRaises(ValueError):
            relay.verify(row, summary, dict(evidence, receipt="01234567"), log)
