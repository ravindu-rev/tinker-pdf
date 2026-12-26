"""Writes the `*.selection.json` files beside this one: selections of Project
Wycheproof's test vectors, small enough to carry.

Each is one of the project's own files with most of its tests left out. The
rule is one for all of them: in the order the file has them, the first few
tests of each combination of `result` and `flags` -- a flag names what a test
is there to catch, so every kind of trap the file sets is in its selection --
and of each group and each test only the fields the crate's tests read. Nothing
that is kept is altered. How many are "the first few" is SELECTED's to say, and
which groups are left out whole, where the crate has no use for what they are
of; each file says for itself what it was taken from, by which rule, and how
many tests there were.

Run over files fetched from the commit below; the output is committed and
nothing re-runs this. The licence is the project's own, LICENSE beside this
file.

    python3 select.py <directory of fetched files> [<name> ...]
"""

import hashlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
COMMIT = "cb2308fa39a7451e03405ef4796d62dc9924d82d"

RSA_GROUP = ["type", "keySize", "sha"]
RSA_KEY = ["modulus", "publicExponent"]
EC_GROUP = ["type", "sha"]
EC_KEY = ["curve", "uncompressed"]
DSA_KEY = ["p", "q", "g", "y"]
TEST = ["tcId", "comment", "flags", "msg", "sig", "result"]

# name: (tests of each combination, the fields kept of a group, of its key and
# of a test[, what a group must have to be there at all])
SELECTED = {
    "aes_gcm_test": (
        6, ["type", "ivSize", "keySize", "tagSize"], [],
        ["tcId", "comment", "flags", "key", "iv", "aad", "msg", "ct", "tag", "result"],
        ("keySize", [128, 256])),
    "rsa_signature_8192_sha256_test": (3, RSA_GROUP, RSA_KEY, TEST),
    "rsa_signature_2048_sha3_256_test": (2, RSA_GROUP, RSA_KEY, TEST),
    "rsa_signature_3072_sha3_384_test": (2, RSA_GROUP, RSA_KEY, TEST),
    "rsa_signature_3072_sha3_512_test": (2, RSA_GROUP, RSA_KEY, TEST),
    "rsa_pss_2048_shake256_test": (3, RSA_GROUP + ["mgf", "sLen"], RSA_KEY, TEST),
    "ecdsa_secp256r1_sha3_256_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_secp384r1_sha3_384_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_secp384r1_sha3_512_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_secp384r1_shake256_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_brainpoolP256r1_sha256_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_brainpoolP384r1_sha384_test": (1, EC_GROUP, EC_KEY, TEST),
    "ecdsa_brainpoolP512r1_sha512_test": (1, EC_GROUP, EC_KEY, TEST),
    "dsa_2048_224_sha224_test": (1, ["type", "sha"], DSA_KEY, TEST),
    "dsa_2048_224_sha256_test": (1, ["type", "sha"], DSA_KEY, TEST),
    "dsa_3072_256_sha256_test": (1, ["type", "sha"], DSA_KEY, TEST),
}


def line(value):
    return json.dumps(value, ensure_ascii=False)


def select(directory, name):
    each, group_fields, key_fields, test_fields, *only = SELECTED[name]
    with open(os.path.join(directory, name + ".json"), "rb") as f:
        fetched = f.read()
    document = json.loads(fetched)
    taken = {}
    groups = []
    for group in document["testGroups"]:
        if any(group[field] not in values for field, values in only):
            continue
        tests = []
        for test in group["tests"]:
            kind = (test["result"], tuple(test["flags"]))
            taken[kind] = taken.get(kind, 0) + 1
            if taken[kind] <= each:
                tests.append({field: test[field] for field in test_fields})
        if tests:
            kept = {field: group[field] for field in group_fields}
            if key_fields:
                kept["publicKey"] = {field: group["publicKey"][field] for field in key_fields}
            groups.append((kept, tests))

    rule = (
        "A selection of testvectors_v1/%s.json, by Project Wycheproof "
        "(https://github.com/C2SP/wycheproof), commit %s, SHA-256 %s, made by select.py "
        "beside this file. CHANGED from the published file: of its %d tests, the first %d "
        "of each combination of result and flags%s; of each group, key and test, the fields "
        "the crate's tests read; and the layout." % (
            name, COMMIT, hashlib.sha256(fetched).hexdigest(), document["numberOfTests"], each,
            "".join(" in the groups whose %s is %s" % (field, " or ".join(map(str, values)))
                    for field, values in only))
    )
    count = sum(len(tests) for _, tests in groups)
    out = ["{"]
    out.append('"selection": %s,' % line(rule))
    out.append('"license": "Apache-2.0",')
    out.append('"algorithm": %s,' % line(document["algorithm"]))
    out.append('"numberOfTests": %d,' % count)
    out.append('"testGroups": [')
    for at, (kept, tests) in enumerate(groups):
        head = line(kept)[:-1]
        out.append(head + ', "tests": [')
        out.append(",\n".join(line(test) for test in tests))
        out.append("]}" + ("," if at + 1 < len(groups) else ""))
    out.append("]")
    out.append("}")
    path = os.path.join(HERE, name.removesuffix("_test") + ".selection.json")
    with open(path, "w", newline="\n") as f:
        f.write("\n".join(out) + "\n")
    print(name, document["numberOfTests"], "tests,", count, "kept,", os.path.getsize(path), "bytes")


for name in sys.argv[2:] or SELECTED:
    select(sys.argv[1], name)
