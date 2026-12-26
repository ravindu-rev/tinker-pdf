"""Writes rsa-wide.txt beside this file: RSA signatures and encryptions under
public keys wider than 4 096 bits, up to the 16 384 the crate takes, which no
published vector set has past 8 192 bits (Wycheproof's RSASSA-PKCS1-v1_5
files), and none at a width one bit past the narrow keys'.

Run once, on 26 December 2026, with OpenSSL 3.0.13; the output is committed and
nothing re-runs this. OpenSSL makes the keys, the signatures and the
ciphertexts; this aid only prints them as hex -- it adjudicates nothing
(ruling 13). A regeneration produces different bytes, because the keys are
fresh each time unless <work-dir> holds them.

    python3 rsa-wide.py <work-dir>

A 16 384-bit key takes minutes to generate.
"""

import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = sys.argv[1]
os.makedirs(WORK, exist_ok=True)

MESSAGE = b"tinker-pdf: a signature under a modulus wider than 4096 bits"

# Each key's size, and what is signed under it: (scheme, hash, salt length).
# 4 097 bits is the narrowest wide key, and its emBits of 4 096 leaves the
# encoded message an octet short of the modulus.
KEYS = [
    (4097, [("PKCS1", "sha256", None), ("PSS", "sha256", 32)]),
    (8192, [("PSS", "sha384", 48)]),
    (16384, [
        ("PKCS1", "sha256", None),
        ("PKCS1", "sha512", None),
        ("PSS", "sha256", 32),
        ("PSS", "sha512", 64),
    ]),
]


def run(*args, **kwargs):
    print("$", " ".join(args))
    return subprocess.run(args, check=True, capture_output=True, **kwargs).stdout


def w(name):
    return os.path.join(WORK, name)


def read(name):
    with open(w(name), "rb") as f:
        return f.read()


def der(tag, content):
    length = len(content)
    if length < 0x80:
        return bytes([tag, length]) + content
    octets = length.to_bytes((length.bit_length() + 7) // 8, "big")
    return bytes([tag, 0x80 | len(octets)]) + octets + content


def integer(value):
    return der(0x02, value.to_bytes(value.bit_length() // 8 + 1, "big"))


def generate(path, bits):
    """A key of exactly `bits`. `genrsa` rounds an odd size down past 2 048
    bits, so such a key is put together here, as an RSAPrivateKey (RFC 8017
    A.1.2), from two primes OpenSSL makes, and OpenSSL checks it."""
    if bits % 2 == 0:
        run("openssl", "genrsa", "-out", path, str(bits))
        return
    e = 65537
    while True:
        p, q = (int(run("openssl", "prime", "-generate", "-bits", str(size)))
                for size in (bits - bits // 2, bits // 2))
        if (p * q).bit_length() == bits and (p - 1) % e and (q - 1) % e:
            break
    d = pow(e, -1, (p - 1) * (q - 1))
    numbers = [0, p * q, e, d, p, q, d % (p - 1), d % (q - 1), pow(q, -1, p)]
    with open(w("key.der"), "wb") as f:
        f.write(der(0x30, b"".join(integer(value) for value in numbers)))
    run("openssl", "rsa", "-inform", "DER", "-in", w("key.der"), "-check", "-out", path)


version = " ".join(run("openssl", "version").decode().split()[:5])
with open(w("msg.bin"), "wb") as f:
    f.write(MESSAGE)
with open(w("secret.bin"), "wb") as f:
    f.write(bytes(range(32)))

lines = [
    "# RSA (RFC 8017) under moduli wider than 4 096 bits.",
    "# Made once on 2026-12-26 by " + version + ", through rsa-wide.py beside",
    "# this file; for each key:",
    "#   openssl genrsa -out key.pem <bits>",
    "#     (for 4 097 bits, two primes from openssl prime -generate, checked by",
    "#     openssl rsa -check)",
    "#   openssl dgst -<hash> -sign key.pem msg.bin",
    "#   openssl dgst -<hash> -sign key.pem -sigopt rsa_padding_mode:pss \\",
    "#     -sigopt rsa_pss_saltlen:<salt> msg.bin",
    "#   openssl pkeyutl -encrypt -inkey key.pem -in secret.bin",
    "#   openssl pkeyutl -decrypt -inkey key.pem -pkeyopt rsa_padding_mode:none",
    "# The last gives back the block the one before it encrypted, whose padding is",
    "# PS: C is M encrypted by RSAES-PKCS1-v1_5 with that padding.",
    "# The private keys were not kept. Msg is the bytes signed, in hex.",
    "",
    "Msg = " + MESSAGE.hex(),
]
for bits, cases in KEYS:
    key = w("k%d.pem" % bits)
    if not os.path.exists(key):
        generate(key, bits)
    modulus = run("openssl", "rsa", "-in", key, "-noout", "-modulus").decode()
    modulus = modulus.strip().split("=", 1)[1].lower()
    assert int(modulus, 16).bit_length() == bits
    modulus = modulus if len(modulus) % 2 == 0 else "0" + modulus
    lines += ["", "[mod = %d]" % bits, "", "n = " + modulus, "e = 010001"]
    for scheme, hash_name, salt in cases:
        options = []
        if scheme == "PSS":
            options = ["-sigopt", "rsa_padding_mode:pss",
                       "-sigopt", "rsa_pss_saltlen:%d" % salt]
        signature = run("openssl", "dgst", "-" + hash_name, "-sign", key, *options,
                        w("msg.bin"))
        lines += ["", "Scheme = " + scheme, "Hash = " + hash_name.upper()]
        if salt is not None:
            lines += ["SaltLength = %d" % salt]
        lines += ["S = " + signature.hex()]
    run("openssl", "pkeyutl", "-encrypt", "-inkey", key, "-in", w("secret.bin"),
        "-out", w("cipher.bin"))
    block = run("openssl", "pkeyutl", "-decrypt", "-inkey", key,
                "-pkeyopt", "rsa_padding_mode:none", "-in", w("cipher.bin"))
    secret = read("secret.bin")
    assert block[:2] == b"\x00\x02" and block[-33:] == b"\x00" + secret
    lines += ["", "M = " + secret.hex(), "PS = " + block[2:-33].hex(),
              "C = " + read("cipher.bin").hex()]

with open(os.path.join(HERE, "rsa-wide.txt"), "w") as f:
    f.write("\n".join(lines) + "\n")
