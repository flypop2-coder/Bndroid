"""Create private, single-run credentials for the HTTPS fixture."""
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import sys
import tempfile

NAME = "board.bndroid.test"
READER = "read.bndroid.test"


def generate(work):
    exe = shutil.which("openssl")
    if not exe:
        raise ValueError("留言板需要 OpenSSL 生成临时测试证书。")
    # Use extension files for compatibility with OpenSSL and LibreSSL.
    with tempfile.TemporaryDirectory(prefix="bndroid-ca-") as temp:
        def run(*args):
            subprocess.run([exe, *args], cwd=temp, check=True, timeout=20, stdout=subprocess.DEVNULL,
                           stderr=subprocess.PIPE)

        config = Path(temp, "config.cnf")
        config.write_text(f"""[req]
distinguished_name = dn
prompt = no
[dn]
CN = Bndroid temporary demo CA
[ca_ext]
basicConstraints = critical,CA:true,pathlen:0
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
[server_ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature,keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = DNS:{NAME},DNS:{READER}
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
""")
        run("req", "-config", config, "-x509", "-extensions", "ca_ext", "-sha256", "-newkey", "rsa:2048",
            "-nodes", "-days", "2", "-keyout", "root.key", "-out", "root.pem")
        run("req", "-config", config, "-new", "-sha256", "-newkey", "rsa:2048", "-nodes",
            "-subj", "/CN=" + NAME, "-keyout", "server.key", "-out", "server.csr")
        run("x509", "-req", "-in", "server.csr", "-CA", "root.pem", "-CAkey", "root.key",
            "-CAcreateserial", "-days", "1", "-sha256", "-extfile", config, "-extensions", "server_ext",
            "-out", "server.pem")
        # Only the public CA resource is part of the app. Private keys never
        # enter the resource compiler's directory or the guest.
        raw = work / "relay-res/raw"
        raw.mkdir(parents=True)
        shutil.copyfile(Path(temp, "root.pem"), raw / "board_ca.pem")
        shutil.copyfile(Path(temp, "server.pem"), work / "server.pem")
        with os.fdopen(os.open(work / "server.key", os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as out:
            out.write(Path(temp, "server.key").read_bytes())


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


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
