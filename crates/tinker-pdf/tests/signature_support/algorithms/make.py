"""Has OpenSSL sign one document under every algorithm that
`tests/signature_algorithms.rs` holds a verdict to.

Run once, on 26 December 2026, with OpenSSL 3.0.13; the outputs are committed
and nothing re-runs this. For each name below it writes `<name>.cms`, a detached
`SignedData` over the bytes `signed_support` lays out, and `<name>-root.der`,
the certificate its chain ends at. OpenSSL makes every key, certificate and
signature; this aid passes it the arguments and adjudicates nothing (ruling 13).
A regeneration produces different bytes, because the keys are fresh each time
unless <work-dir> holds them, and OpenSSL stamps its own `signingTime`.

    SIGNED_BYTES=<work-dir>/covered.bin cargo test -p tinker-pdf \\
        --test signature_algorithms write_what_is_signed -- --ignored --exact
    python3 make.py <work-dir> [<name> ...]
"""

import hashlib
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = sys.argv[1]
DAYS = "36500"


def run(*args):
    result = subprocess.run(args, capture_output=True)
    if result.returncode != 0:
        raise SystemExit(" ".join(args) + "\n" + result.stderr.decode(errors="replace"))
    return result.stdout


def w(name):
    return os.path.join(WORK, name)


def save(name, data):
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)
    print(name, len(data), hashlib.sha256(data).hexdigest())


def rsa(bits):
    """An RSA key of `bits`, taken from <work-dir> where it is there: a
    16 384-bit one takes minutes."""
    path = w("k%d.pem" % bits)
    if not os.path.exists(path):
        run("openssl", "genrsa", "-out", path, str(bits))
    return path


def sign(name, root_key, leaf_key, root_digest="sha256", digest="sha256", options=()):
    """A root that signs itself, a signer it issues, and the signer's detached
    signature over the document, the root beside it."""
    root, leaf, request = w(name + "-root.pem"), w(name + ".pem"), w(name + ".csr")
    run("openssl", "req", "-x509", "-new", "-key", root_key, "-" + root_digest,
        "-set_serial", "1", "-days", DAYS, "-subj", "/CN=tinker-pdf Root " + name, "-out", root)
    run("openssl", "req", "-new", "-key", leaf_key, "-subj", "/CN=tinker-pdf Signer " + name,
        "-out", request)
    run("openssl", "x509", "-req", "-in", request, "-CA", root, "-CAkey", root_key,
        "-" + root_digest, "-set_serial", "2", "-days", DAYS, "-out", leaf)
    save(name + ".cms", run(
        "openssl", "cms", "-sign", "-binary", "-in", w("covered.bin"), "-signer", leaf,
        "-inkey", leaf_key, "-certfile", root, "-md", digest, "-nosmimecap", *options,
        "-outform", "DER"))
    save(name + "-root.der", run("openssl", "x509", "-in", root, "-outform", "DER"))


BUILDERS = {
    "rsa-16384": lambda name: sign(name, rsa(8192), rsa(16384)),
}

for wanted in sys.argv[2:] or BUILDERS:
    BUILDERS[wanted](wanted)
