"""Has OpenSSL sign one document under every algorithm that
`tests/signature_algorithms.rs` holds a verdict to.

Run once, on 26 December 2026, with OpenSSL 3.0.13; the outputs are committed
and nothing re-runs this. For each name below it writes `<name>.cms`, a detached
`SignedData` over the bytes `signed_support` lays out, and `<name>-root.der`,
the certificate its chain ends at. OpenSSL makes every key, certificate and
signature; this aid passes it the arguments and adjudicates nothing (ruling 13).
A regeneration produces different bytes, because the keys are fresh each time
unless <work-dir> holds them, and OpenSSL stamps its own `signingTime`.

**Who writes the `SignedData`.** `openssl cms` does, where it can (`signed`).
OpenSSL 3.0.13 has no identifier to write for ECDSA or RSASSA-PSS over SHA-3 or
SHAKE256, so for those this aid writes the structure (`assembled`), from RFC
5652 and the RFC that gives each identifier, round a signature value OpenSSL
made over the signed attributes. That half is one author's reading of the RFCs
on both sides; the key, the certificates and the signature are not.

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


def run(*args, stdin=None):
    result = subprocess.run(args, capture_output=True, input=stdin)
    if result.returncode != 0:
        raise SystemExit(" ".join(args) + "\n" + result.stderr.decode(errors="replace"))
    return result.stdout


def w(name):
    return os.path.join(WORK, name)


def read(name):
    with open(w(name), "rb") as f:
        return f.read()


def write(name, data):
    with open(w(name), "wb") as f:
        f.write(data)
    return w(name)


def save(name, data):
    with open(os.path.join(HERE, name), "wb") as f:
        f.write(data)
    print(name, len(data), hashlib.sha256(data).hexdigest())


# ---- keys and certificates --------------------------------------------------

def rsa(bits):
    """An RSA key of `bits`, taken from <work-dir> where it is there: a
    16 384-bit one takes minutes."""
    path = w("k%d.pem" % bits)
    if not os.path.exists(path):
        run("openssl", "genrsa", "-out", path, str(bits))
    return path


def key(name, *options):
    """A fresh key of its own for `name`."""
    path = w(name + ".key")
    if not os.path.exists(path):
        run("openssl", "genpkey", *options, "-out", path)
    return path


def fresh_rsa(name):
    return key(name, "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048")


def ec(name, curve):
    return key(name, "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:" + curve,
               "-pkeyopt", "ec_param_enc:named_curve")


def chain(name, root_key, leaf_key, root_digest):
    """A root that signs itself and a signer it issues, as PEM paths."""
    root, leaf, request = w(name + "-root.pem"), w(name + ".pem"), w(name + ".csr")
    run("openssl", "req", "-x509", "-new", "-key", root_key, "-" + root_digest,
        "-set_serial", "1", "-days", DAYS, "-subj", "/CN=tinker-pdf Root " + name, "-out", root)
    run("openssl", "req", "-new", "-key", leaf_key, "-subj", "/CN=tinker-pdf Signer " + name,
        "-out", request)
    run("openssl", "x509", "-req", "-in", request, "-CA", root, "-CAkey", root_key,
        "-" + root_digest, "-set_serial", "2", "-days", DAYS, "-out", leaf)
    return root, leaf


def certificate(pem):
    return run("openssl", "x509", "-in", pem, "-outform", "DER")


def signed(name, root_key, leaf_key, root_digest="sha256", digest="sha256"):
    """The signer's detached signature, whole from `openssl cms`."""
    root, leaf = chain(name, root_key, leaf_key, root_digest)
    save(name + ".cms", run(
        "openssl", "cms", "-sign", "-binary", "-in", w("covered.bin"), "-signer", leaf,
        "-inkey", leaf_key, "-certfile", root, "-md", digest, "-nosmimecap",
        "-outform", "DER"))
    save(name + "-root.der", certificate(root))


# ---- a SignedData round OpenSSL's signature ---------------------------------

def der(tag, *parts):
    content = b"".join(parts)
    length = len(content)
    if length < 0x80:
        return bytes([tag, length]) + content
    octets = length.to_bytes((length.bit_length() + 7) // 8, "big")
    return bytes([tag, 0x80 | len(octets)]) + octets + content


def elements(content):
    """The whole encodings of the elements one after another in `content`."""
    out, at = [], 0
    while at < len(content):
        first, header = content[at + 1], 2
        length = first
        if first & 0x80:
            header += first & 0x7F
            length = int.from_bytes(content[at + 2:at + header], "big")
        out.append(content[at:at + header + length])
        at += header + length
    return out


def inside(element):
    """The contents of one element."""
    return element[2 + (element[1] & 0x7F if element[1] & 0x80 else 0):]


def oid(dotted):
    arcs = [int(arc) for arc in dotted.split(".")]
    out = bytearray([arcs[0] * 40 + arcs[1]])
    for arc in arcs[2:]:
        octets = [arc & 0x7F]
        while arc >= 0x80:
            arc >>= 7
            octets.append(0x80 | arc & 0x7F)
        out += bytes(reversed(octets))
    return der(0x06, bytes(out))


def identifier(dotted, *parameters):
    return der(0x30, oid(dotted), *parameters)


def integer(value):
    return der(0x02, value.to_bytes(value.bit_length() // 8 + 1, "big"))


DATA, SIGNED_DATA = "1.2.840.113549.1.7.1", "1.2.840.113549.1.7.2"
CONTENT_TYPE, MESSAGE_DIGEST = "1.2.840.113549.1.9.3", "1.2.840.113549.1.9.4"


def assembled(name, root_key, leaf_key, root_digest, digest, digest_id, signature_id, value):
    """The same, the structure written here: `digest` computes the document's
    digest, `digest_id` and `signature_id` are the two algorithm identifiers,
    and `value` has OpenSSL sign the octets it is given with the leaf's key."""
    root, leaf = chain(name, root_key, leaf_key, root_digest)
    # RFC 5280 4.1: a version 1 certificate, which `openssl x509 -req` makes
    # where it is asked for no extension, has no [0] version in front.
    tbs = elements(inside(elements(inside(certificate(leaf)))[0]))
    serial, _, issuer = tbs[1:4] if tbs[0][0] == 0xA0 else tbs[:3]
    # X.690 11.6: the attributes in the order of their encodings.
    attributes = b"".join(sorted([
        der(0x30, oid(CONTENT_TYPE), der(0x31, oid(DATA))),
        der(0x30, oid(MESSAGE_DIGEST), der(0x31, der(0x04, digest(read("covered.bin"))))),
    ]))
    signer = der(
        0x30, integer(1), der(0x30, issuer, serial), digest_id, der(0xA0, attributes),
        signature_id, der(0x04, value(der(0x31, attributes))))
    message = der(
        0x30, integer(1), der(0x31, digest_id), der(0x30, oid(DATA)),
        der(0xA0, certificate(leaf), certificate(root)), der(0x31, signer))
    save(name + ".cms", der(0x30, oid(SIGNED_DATA), der(0xA0, message)))
    save(name + "-root.der", certificate(root))


def digest_and_sign(leaf_key, digest, *options):
    """`openssl dgst -<digest> -sign`, over what is handed to it."""
    return lambda octets: run(
        "openssl", "dgst", "-" + digest, "-sign", leaf_key, *options,
        write("attributes.bin", octets))


def shake256(octets, length=64):
    return hashlib.shake_256(octets).digest(length)


def ecdsa_over_shake256(leaf_key):
    """ECDSA over the 64 octets of SHAKE256 RFC 8702 3.2.2 asks for: OpenSSL
    signs a digest it is handed, having no SHAKE256 to take one with."""
    return lambda octets: run(
        "openssl", "pkeyutl", "-sign", "-inkey", leaf_key,
        "-in", write("digest.bin", shake256(octets)))


def pss_over_shake256(leaf_key):
    """RSASSA-PSS under SHAKE256 (RFC 8702 3.2.1): the encoding of RFC 8017
    9.1.1 is made here, SHAKE256 its digest and its mask generation function,
    and OpenSSL applies the private key to the block as it stands, which it
    calls a decryption without padding."""
    def sign(octets):
        em_len, salt = 256, os.urandom(64)
        hashed = shake256(bytes(8) + shake256(octets) + salt)
        db = bytes(em_len - 64 - 64 - 2) + b"\x01" + salt
        masked = bytearray(a ^ b for a, b in zip(db, shake256(hashed, len(db))))
        masked[0] &= 0x7F
        block = bytes(masked) + hashed + b"\xbc"
        return run("openssl", "pkeyutl", "-decrypt", "-inkey", leaf_key,
                   "-pkeyopt", "rsa_padding_mode:none", "-in", write("block.bin", block))
    return sign


SHA3_256, SHA3_384 = "2.16.840.1.101.3.4.2.8", "2.16.840.1.101.3.4.2.9"
SHAKE256 = "2.16.840.1.101.3.4.2.12"


def rsa_sha3(name):
    signed(name, fresh_rsa(name + "-root"), fresh_rsa(name), "sha3-512", "sha3-256")


def rsa_truncated(name):
    signed(name, fresh_rsa(name + "-root"), fresh_rsa(name), "sha224", "sha512-256")


def rsa_pss_sha3(name):
    # RFC 4055 3.1's parameters, SHA-3's identifiers with none of their own
    # (RFC 9688 2).
    leaf = fresh_rsa(name)
    hashed = identifier(SHA3_384)
    parameters = der(
        0x30, der(0xA0, hashed), der(0xA1, identifier("1.2.840.113549.1.1.8", hashed)),
        der(0xA2, integer(48)))
    assembled(
        name, fresh_rsa(name + "-root"), leaf, "sha3-256",
        lambda octets: hashlib.sha3_384(octets).digest(), hashed,
        identifier("1.2.840.113549.1.1.10", parameters),
        digest_and_sign(leaf, "sha3-384", "-sigopt", "rsa_padding_mode:pss",
                        "-sigopt", "rsa_pss_saltlen:48", "-sigopt", "rsa_mgf1_md:sha3-384"))


def rsa_pss_shake(name):
    leaf = fresh_rsa(name)
    assembled(name, fresh_rsa(name + "-root"), leaf, "sha256", shake256, identifier(SHAKE256),
              identifier("1.3.6.1.5.5.7.6.31"), pss_over_shake256(leaf))


def ecdsa_sha3(name):
    leaf = ec(name, "P-256")
    assembled(
        name, ec(name + "-root", "P-384"), leaf, "sha3-384",
        lambda octets: hashlib.sha3_256(octets).digest(), identifier(SHA3_256),
        identifier("2.16.840.1.101.3.4.3.10"), digest_and_sign(leaf, "sha3-256"))


def ecdsa_shake(name):
    leaf = ec(name, "P-384")
    assembled(name, ec(name + "-root", "P-256"), leaf, "sha3-512", shake256,
              identifier(SHAKE256), identifier("1.3.6.1.5.5.7.6.33"), ecdsa_over_shake256(leaf))


BUILDERS = {
    "rsa-16384": lambda name: signed(name, rsa(8192), rsa(16384)),
    "rsa-sha3-256": rsa_sha3,
    "rsa-sha512-256": rsa_truncated,
    "rsa-pss-sha3-384": rsa_pss_sha3,
    "rsa-pss-shake256": rsa_pss_shake,
    "ecdsa-sha3-256": ecdsa_sha3,
    "ecdsa-shake256": ecdsa_shake,
}

for wanted in sys.argv[2:] or BUILDERS:
    BUILDERS[wanted](wanted)
