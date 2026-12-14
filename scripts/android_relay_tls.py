"""Own the host-only TLS server for an ephemeral test board."""
import os
import ssl
import subprocess

from android_rust import tool

NAME = "board.bndroid.test"
READER = "read.bndroid.test"


def generate(work):
    subprocess.run([tool("build-shell"), "--relay-resources"], timeout=60, check=True,
                   env=dict(os.environ, BNDROID_ART_PROBE_DIR=str(work)))


def context(work, expected=NAME, *, last=True):
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.minimum_version = ssl.TLSVersion.TLSv1_2
    server.load_cert_chain(work / "server.pem", work / "server.key")
    if last:
        (work / "server.key").unlink()

    def check_name(sock, name, ctx):
        if name != expected:
            return ssl.ALERT_DESCRIPTION_UNRECOGNIZED_NAME
    server.sni_callback = check_name
    server.set_alpn_protocols(["http/1.1"])
    return server
