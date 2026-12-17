#!/bin/sh
# Fetches the ALTO 4.4 and PAGE XML 2019-07-15 schemas, and the XLink schema
# ALTO imports, which cannot be committed (ROADMAP row FT-24).
#
# `README.md` beside this file has the provenance. The short of it: ALTO
# 4.4's schema names CC BY-SA 4.0, which `deny.toml` does not admit, and
# neither PAGE XML's schema as served at its namespace nor the XLink schema
# states a licence, so nothing of the three lives in this tree. They are
# fetched on demand, checked against the SHA-256 THIRDPARTY.md records, into
# a directory this script refuses to place anywhere in the working tree but
# `target/`.
#
#   sh crates/tinker-pdf/tests/word-box-schemas/fetch.sh [destination]
#
# The destination defaults to `target/word-box-schemas`, which `.gitignore`
# covers. `crates/tinker-pdf/tests/word_box_schemas.rs` reads
# `TINKER_WORD_BOX_SCHEMAS` -- the ABSOLUTE path of that directory -- checks
# each file's SHA-256 again, and prints `word-box-schemas: RAN` or
# `word-box-schemas: SKIPPED`.

set -eu

repo=$(cd "$(dirname "$0")/../../../.." && pwd)
dest=${1:-$repo/target/word-box-schemas}

# A destination inside the working tree but outside `target/` would put files
# no admitted licence covers under version control the next time anybody
# typed `git add -A`.
case $dest in
    "$repo"/target/*) ;;
    "$repo" | "$repo"/*)
        echo "refusing to fetch into $dest: inside the repository and not under target/" >&2
        exit 2
        ;;
    *) ;;
esac

mkdir -p "$dest"
cd "$dest"

# One file: its name, where it is published, and the SHA-256 it must have.
fetch() {
    name=$1
    url=$2
    want=$3
    if [ ! -s "$name" ]; then
        curl -fsSL --retry 6 --retry-delay 5 --retry-all-errors \
            --retry-max-time 180 --max-time 300 -o "$name.part" "$url"
        mv "$name.part" "$name"
    fi
    got=$(sha256sum "$name" | cut -d' ' -f1)
    if [ "$got" != "$want" ]; then
        echo "word-box-schemas: $name is $got, and the pinned one is $want" >&2
        rm -f "$name"
        exit 1
    fi
    echo "word-box-schemas: $name matches its pin"
}

fetch alto-4-4.xsd \
    https://www.loc.gov/standards/alto/v4/alto-4-4.xsd \
    5564fd29d2dd090d8102b8a0aa081906afd677cd5ecc632312e56f21ea14702b
fetch xlink.xsd \
    http://www.loc.gov/standards/xlink/xlink.xsd \
    f1f5bb6003165cdd8f6c1fcc32f8fd1f965e1681010f3b9806d9460bcffa8a3c
fetch pagecontent.xsd \
    https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd \
    5d7da5af5f5e06d3b9cd1e78b407ffca1862f78ad9823ed89c302fb6409932d5

abs=$(pwd)
echo "word-box-schemas: fetched the three schemas to $abs"
echo "word-box-schemas: set TINKER_WORD_BOX_SCHEMAS=$abs to read them"
echo "word-box-schemas: set TINKER_WORD_BOX_SCHEMAS_REQUIRED=1 to make a skip a failure"
