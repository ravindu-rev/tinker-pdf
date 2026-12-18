# Third-party material

tinker-pdf's own code is **MIT OR Apache-2.0**, and every line of PDF logic in
it is hand-rolled (CONTRIBUTING rule 1). Nothing here is a code dependency.

What this file records is the other thing a repository can carry: **data**.
Encoding tables, glyph-name lists and character-collection mappings are
published facts about file formats, and re-deriving them would produce the same
numbers with more mistakes. They are vendored verbatim, with the licence that
came with them, and compiled into static tables by a build script — so the raw
files never reach a released binary, and the compiled numbers ride under the
upstream licence's redistribution terms.

The distinction matters to the licence gate. `cargo deny check licenses` reads
the *crate* graph and has nothing to say about a directory of text files, so a
BSD-3-Clause asset inside an MIT OR Apache-2.0 crate is invisible to it.
`cargo xtask vendor` is the other half: every vendored tree must appear below,
must carry its own licence file, and must declare an SPDX identifier that
`deny.toml` already allows. A data licence the project could not ship therefore
fails the same allowlist a crate licence would.

## Vendored data

| Path | Upstream | SPDX |
| --- | --- | --- |
| `crates/tinker-pdf-font/data/cmap-resources` | [adobe-type-tools/cmap-resources](https://github.com/adobe-type-tools/cmap-resources) at `f5cf3bc` (2023-11-15) | `BSD-3-Clause` |
| `crates/tinker-pdf-filters/data/brotli` | [RFC 7932](https://www.rfc-editor.org/rfc/rfc7932.txt), Appendix A, "Static Dictionary Data" (July 2016) | `BSD-3-Clause` |
| `crates/tinker-pdf-unicode/data/ucd` | [The Unicode Character Database](https://www.unicode.org/Public/17.0.0/ucd/), version 17.0.0 (2025-07-29) | `Unicode-3.0` |
| `crates/tinker-pdf-font/data/liberation` | [liberationfonts/liberation-fonts](https://github.com/liberationfonts/liberation-fonts), release `2.1.5` (2021-10-01) | `OFL-1.1` |
| `crates/tinker-pdf-shape/data/aots` | [adobe-type-tools/aots](https://github.com/adobe-type-tools/aots) at `d256691` (2025-11-29), fonts via [harfbuzz/harfbuzz](https://github.com/harfbuzz/harfbuzz) `test/shape/data/aots/fonts` at `e0d7060` (2021-08-12) | `Apache-2.0` |
| `crates/tinker-pdf-shape/data/ucd` | [The Unicode Character Database](https://www.unicode.org/Public/17.0.0/ucd/), version 17.0.0 (2025-07-29) | `Unicode-3.0` |
| `crates/tinker-pdf-shape/data/text-rendering-tests` | [unicode-org/text-rendering-tests](https://github.com/unicode-org/text-rendering-tests) at `26cfb96` (2026-08-24) | `Unicode-3.0` |
| `crates/tinker-pdf-shape/data/devanagari` | [notofonts/devanagari](https://github.com/notofonts/devanagari), release `NotoSansDevanagari-v2.007` (2026-09-08), its unhinted TrueType Regular as [notofonts/notofonts.github.io](https://github.com/notofonts/notofonts.github.io) publishes it | `OFL-1.1` |
| `crates/tinker-pdf-shape/data/graphite` | Three faces carrying Graphite tables, each the Regular of its release archive: [silnrsi/font-daibannasil](https://github.com/silnrsi/font-daibannasil) release `v4.000` (2022-08-23), [silnrsi/font-tagmukay](https://github.com/silnrsi/font-tagmukay) release `v2.000` (2017-07-21) and [silnrsi/font-awami](https://github.com/silnrsi/font-awami) release `v3.500` (2026-11-05) | `OFL-1.1` |
| `crates/tinker-pdf-xml/data/xhtml-entities` | XHTML 1.0's three entity sets as XHTML Modularization 1.1 (2010-07-29) publishes them, from [w3c/markup-validator](https://github.com/w3c/markup-validator) `htdocs/sgml-lib/REC-xhtml-modularization-20100729/` at `724a15b` (fetched 2026-09-26) | `W3C` |
| `crates/tinker-pdf-content/data/ucd` | The Unicode Character Database, version 17.0.0, via [unicode-org/unicodetools](https://github.com/unicode-org/unicodetools) `unicodetools/data/ucd/17.0.0` at `0509b4b` (fetched 2026-09-26) | `Unicode-3.0` |
| `crates/tinker-pdf-archive/data/zstd-golden` | [facebook/zstd](https://github.com/facebook/zstd) `tests/golden-decompression/` and `tests/golden-decompression-errors/`, branch `dev` as served on 2026-09-26 (no commit could be resolved; pinned by SHA-256 below) | `BSD-3-Clause` |
| `crates/tinker-pdf-xml/data/encoding-indexes` | The WHATWG Encoding Standard's single-byte indexes and label table, from [whatwg/encoding](https://github.com/whatwg/encoding) at `a985b62` (2026-05-21) | `BSD-3-Clause` |
| `crates/tinker-pdf-xml/data/html-entities` | HTML's named character references, `entities/out/entities.json` from [whatwg/html-build](https://github.com/whatwg/html-build) at `283a353` (fetched 2026-10-03) | `BSD-3-Clause` |
| `crates/tinker-pdf-xml/data/html5lib-tests` | [html5lib/html5lib-tests](https://github.com/html5lib/html5lib-tests) `tree-construction/`, `tokenizer/` and `encoding/` at `9329e64` (2026-06-22), the last commit holding the tree-construction tests | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-af` | Afrikaans hyphenation patterns, `hyph-af.tex` of the hyph-utf8 collection, [hyphenation/tex-hyphen](https://github.com/hyphenation/tex-hyphen) at `5684c0f` (fetched 2026-11-13) | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-cu` | Church Slavonic hyphenation patterns, `hyph-cu.tex` of the same collection at the same commit | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-en-gb` | British English hyphenation patterns, `hyph-en-gb.tex` of the same collection at the same commit | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-ga` | Irish hyphenation patterns, `hyph-ga.tex` of the same collection at the same commit, taken under the MIT choice its header offers beside GPL-2.0-or-later | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-nl` | Dutch hyphenation patterns, `hyph-nl.tex` of the same collection at the same commit | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-pl` | Polish hyphenation patterns, `hyph-pl.tex` of the same collection at the same commit, taken under the MIT choice its header offers beside a public-domain notice | `MIT` |
| `crates/tinker-pdf-layout/data/hyphenation-pt` | Portuguese hyphenation patterns, `hyph-pt.tex` of the same collection at the same commit | `BSD-3-Clause` |
| `crates/tinker-pdf-layout/data/hyphenation-sk` | Slovak hyphenation patterns, `hyph-sk.tex` of the same collection at the same commit | `MIT` |
| `crates/tinker-pdf-font-cjk-jp/data/source-han-sans` | [adobe-fonts/source-han-sans](https://github.com/adobe-fonts/source-han-sans), release `2.005R` (2025-06-18), `SubsetOTF/JP/SourceHanSansJP-Regular.otf`, made WOFF2 by Debian's `woff2` 1.0.2-2 | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-cn/data/source-han-sans` | The same release, `SubsetOTF/CN/SourceHanSansCN-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-tw/data/source-han-sans` | The same release, `SubsetOTF/TW/SourceHanSansTW-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-kr/data/source-han-sans` | The same release, `SubsetOTF/KR/SourceHanSansKR-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-content/data/cldr` | CLDR's `Latin-ASCII` transform, `common/transforms/Latin-ASCII.xml` from [unicode-org/cldr](https://github.com/unicode-org/cldr) at tag `release-49`, commit `96e54b2` (2026-10-21) | `Unicode-3.0` |

### `crates/tinker-pdf-font/data/cmap-resources`

Adobe's published CMap resources: the code-to-CID mappings for the
Adobe-Japan1, Adobe-GB1, Adobe-CNS1, Adobe-Korea1, Adobe-KR, Adobe-Manga1 and
Adobe-Identity character collections, plus the deprecated Adobe-Japan2, which
`UniHojo-*` and `Hojo-*` still name in files in circulation. 9.7.5.2 calls
these the predefined CMaps and gives no table of their contents, so this
directory is the normative statement of what `90ms-RKSJ-H` means.

Only the `CMap/` directories are vendored, along with `LICENSE.md` and
`VERSIONS.txt` for provenance. The collections' `cid2code.txt` files and the
JIS mapping tables map CIDs to *character sets* rather than to codes; nothing
in this engine reads them.

Upstream's own licence text is kept beside the data at
`crates/tinker-pdf-font/data/cmap-resources/LICENSE.md`, and every vendored
file additionally repeats it in its `%%Copyright` header. It is reproduced here
in full because BSD-3-Clause requires a binary redistribution to carry it, and
a compiled table is a binary redistribution:

```
Copyright 1990-2023 Adobe. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

Redistributions of source code must retain the above copyright notice,
this list of conditions and the following disclaimer.

Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

Neither the name of Adobe nor the names of its contributors may be
used to endorse or promote products derived from this software without
specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### `crates/tinker-pdf-filters/data/brotli`

RFC 7932 Appendix A's `DICT` array: the 122 784-byte static dictionary every
Brotli stream may reference, which is what makes WOFF2 readable here at all.
§8 is unambiguous that it is not optional — a backward distance that reaches
past the start of the output *is* a dictionary reference, not an error — so a
decoder without these bytes is one that works until it meets a real font.

The bytes are published in the RFC as a hexadecimal dump; `dictionary.bin` is
that dump decoded, which is the form §8's `DOFFSET` arithmetic indexes. Nothing
is paraphrased and nothing is regenerated: the RFC states the length and the
CRC-32 of the array in the sentence that introduces it, and
`the_dictionary_matches_the_published_crc32` checks both against this
repository's own `crc32`, so the specification is what says the copy is right.

```text
122 784 bytes, CRC-32 0x5136cb04
```

**Why this clears the licence gate, checked at the source on 2026-08-30.**
The gate is real: `cargo xtask vendor` requires an SPDX identifier `deny.toml`
already allows, and a dictionary that could not be shipped would have meant
landing WOFF 1.0 and refusing WOFF2 by name. The chain is four links, and each
was read rather than assumed:

1. RFC 7932 is an **IETF-stream** document — its masthead reads "Internet
   Engineering Task Force (IETF)" and its Status section says it "is a product
   of the Internet Engineering Task Force (IETF)" and "has been approved for
   publication by the IESG". This matters because TLP §8.e, §8.f and §8.g
   disapply section 4 entirely for the IAB, Independent Submission and IRTF
   streams. An Independent Submission of the same document would **not** have
   cleared this gate.
2. The Trust Legal Provisions in effect on its publication date are TLP 5.0,
   effective 25 March 2015.
3. TLP §4.a defines Code Components by reference to the Trust's published
   list, and **"tables of values" is an entry on that list** (Code Components
   3.0, 23 April 2009). Appendix A is a named array of 122 784 byte values;
   the RFC calls it "the DICT array".
4. TLP §4.c licenses Code Components under the "Revised BSD License", whose
   text it reproduces and which it states "is intended to be compatible with
   the Revised BSD License template published at
   https://opensource.org/licenses/BSD-3-Clause". Three clauses, so the SPDX
   identifier is `BSD-3-Clause` — which `deny.toml` **already allowed** before
   this tree arrived, for Adobe's cmap-resources. No allowlist edit was needed,
   which was checked rather than assumed.

One wrinkle is recorded rather than smoothed over: RFC 7932's own boilerplate
says "Simplified BSD License", which in SPDX terms would be `BSD-2-Clause`.
That is the Trust's older name for the same clause, not a different licence —
TLP 5.0 renamed it to "Revised BSD License" and the text under both names is
the three-clause one reproduced in §4.c. `BSD-3-Clause` is the stricter of the
two readings and both are on the allowlist, so the identifier here is the one
that is true under either.

`LICENSE.txt` beside the data carries that reasoning and the full licence text,
as TLP §4.e option (1) permits, along with the attribution §4.d requests: this
data was taken from IETF RFC 7932.

Unlike Adobe's CMaps and the UCD, nothing here is compiled by a build script.
A dictionary is already the form the decoder wants, so `include_bytes!` embeds
it as it is — the Liberation faces' case rather than the other two. That puts
120 KiB in every binary that links `tinker-pdf-filters`, unconditionally and
including the wasm one. It is not behind a feature because there is no safe way
to turn it off: a build without it would decode most streams and silently fail
on the ones that reach Appendix A, which is the worst of the three options.

Four smaller tables out of the same RFC are transcribed into
`crates/tinker-pdf-filters/src/brotli.rs` rather than vendored here, because
they are short enough to read in a diff: Appendix B's 121 word
transformations, and §7.1's `Lut0`, `Lut1` and `Lut2`. They ride under the same
licence, and each is checked against **its own published CRC-32** by a unit
test, which is the same evidence the dictionary has.

### `crates/tinker-pdf-font/data/liberation`

The Liberation family: twelve TrueType faces, four each of Sans, Serif and
Mono, metric-compatible with Arial, Times New Roman and Courier New — which
are in turn the faces every reader substitutes for Helvetica, Times and
Courier. That is twelve of the standard 14 fonts 9.6.2.2 requires a reader to
have; the other two are Symbol and ZapfDingbats, and see below.

They are here because of a measurement rather than an argument.
`corpus/ratchet-fonts.json` is the same 4 525 corpus files rendered with a
face supplied, against `corpus/ratchet.json` without one, and **65 % of all
reported degradation was the absence of a face** — 973 files down to 343,
and in qpdf's corpus 530 down to 110. A conforming file that names Helvetica
and embeds nothing is one this engine could not draw, which makes the absence
a conformance gap rather than only a policy
([features/fonts.md](docs/features/fonts.md)).

**Off by default.** The `bundled-fonts` feature is opt-in on `tinker-pdf` and
`tinker-pdf-font`, because a host that has faces of its own should not carry
4.2 MB of ours, and because `FontProvider` is still the better answer where
one exists. With the feature off nothing here is compiled in and the engine
behaves exactly as it always has.

Fetched from the upstream release archive
`liberation-fonts-ttf-2.1.5.tar.gz`, whose SHA-256 is

```text
7191c669bf38899f73a2094ed00f7b800553364f90e2637010a69c0e268f25d0
```

Only the twelve `.ttf` files are vendored, with upstream's `LICENSE` and
`AUTHORS` beside them for provenance. The sources, the build system and the
changelog are not: nothing here builds a font.

Unlike the other two trees, these are **not** compiled into tables by a build
script — a font program is already the form the rasterizer wants, so
`include_bytes!` embeds them as they are. The OFL's redistribution terms
therefore apply to the bytes themselves rather than to a derived table, which
is the simpler case: clause 2 requires the licence to travel with them, and it
does, twice — beside the data and reproduced here in full:

```text
Digitized data copyright (c) 2010 Google Corporation
	with Reserved Font Arimo, Tinos and Cousine.
Copyright (c) 2012 Red Hat, Inc.
	with Reserved Font Name Liberation.

This Font Software is licensed under the SIL Open Font License,
Version 1.1.

This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007

PREAMBLE The goals of the Open Font License (OFL) are to stimulate
worldwide development of collaborative font projects, to support the font
creation efforts of academic and linguistic communities, and to provide
a free and open framework in which fonts may be shared and improved in
partnership with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves.
The fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works.  The fonts and derivatives,
however, cannot be released under any other type of license.  The
requirement for fonts to remain under this license does not apply to
any document created using the fonts or their derivatives.

 

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such.
This may include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components
as distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting ? in part or in whole ?
any of the components of the Original Version, by changing formats or
by porting the Font Software to a new environment.

"Author" refers to any designer, engineer, programmer, technical writer
or other person who contributed to the Font Software.


PERMISSION & CONDITIONS

Permission is hereby granted, free of charge, to any person obtaining a
copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,in
   Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
   redistributed and/or sold with any software, provided that each copy
   contains the above copyright notice and this license. These can be
   included either as stand-alone text files, human-readable headers or
   in the appropriate machine-readable metadata fields within text or
   binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
   Name(s) unless explicit written permission is granted by the
   corresponding Copyright Holder. This restriction only applies to the
   primary font name as presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
   Software shall not be used to promote, endorse or advertise any
   Modified Version, except to acknowledge the contribution(s) of the
   Copyright Holder(s) and the Author(s) or with their explicit written
   permission.

5) The Font Software, modified or unmodified, in part or in whole, must
   be distributed entirely under this license, and must not be distributed
   under any other license. The requirement for fonts to remain under
   this license does not apply to any document created using the Font
   Software.


 
TERMINATION
This license becomes null and void if any of the above conditions are not met.

 

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT.  IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM OTHER
DEALINGS IN THE FONT SOFTWARE.
```

### `crates/tinker-pdf-font-cjk-*/data/source-han-sans`

Four faces, one a crate: **Source Han Sans Regular** for each of the CJK
regions [docs/design/fallback-faces.md](docs/design/fallback-faces.md) names,
the faces `tinker-pdf-font`'s `cjk-fonts` feature draws an unembedded
composite font of the registry's CJK collections with — JP for Adobe-Japan1,
CN for Adobe-GB1, TW for Adobe-CNS1, and KR for Adobe-Korea1 and Adobe-KR.
Ruling 23 answers FT-01.8 with them: the collection FT-01.4's census prefers
passes crates.io's package ceiling in every form, so each region's own file
lives in a crate of its own, `tinker-pdf-font-cjk-jp`, `-cn`, `-tw` and
`-kr`.

| File | What it is |
| --- | --- |
| `SourceHanSansJP-Regular.woff2` | The release's `SubsetOTF/JP/SourceHanSansJP-Regular.otf`, 4 562 224 bytes, as WOFF2: 3 399 196 bytes, in `tinker-pdf-font-cjk-jp` |
| `SourceHanSansCN-Regular.woff2` | `SubsetOTF/CN/SourceHanSansCN-Regular.otf`, 8 429 224 bytes, as WOFF2: 6 200 108 bytes, in `tinker-pdf-font-cjk-cn` |
| `SourceHanSansTW-Regular.woff2` | `SubsetOTF/TW/SourceHanSansTW-Regular.otf`, 5 730 540 bytes, as WOFF2: 4 236 308 bytes, in `tinker-pdf-font-cjk-tw` |
| `SourceHanSansKR-Regular.woff2` | `SubsetOTF/KR/SourceHanSansKR-Regular.otf`, 4 632 304 bytes, as WOFF2: 3 182 156 bytes, in `tinker-pdf-font-cjk-kr` |
| `LICENSE.txt` | Upstream's `LICENSE.txt` at the release, verbatim, in each of the four |

**Where the faces come from.** Release `2.005R` of
[adobe-fonts/source-han-sans](https://github.com/adobe-fonts/source-han-sans),
the tag at `6c709ca`. Each face was taken from the release's region archive —
`17_SourceHanSansJP.zip`, `19_SourceHanSansCN.zip`, `20_SourceHanSansTW.zip`
and `18_SourceHanSansKR.zip` — each of which hashes to the SHA-256 the
release publishes for it, and each is byte for byte the file of the same path
in the tag's tree, whose git object ids are

```text
5c11ef7a56fca42de83614aa7480304814b295d7  SubsetOTF/JP/SourceHanSansJP-Regular.otf
5e6605995d5cbc432c4273f566a5f2b8c376c682  SubsetOTF/CN/SourceHanSansCN-Regular.otf
788ceee86f8eddaeb2456dd1ef3791eff3a4ca0b  SubsetOTF/TW/SourceHanSansTW-Regular.otf
35c9fd399a72c1e9d8f52b36e024bc0f8916f51f  SubsetOTF/KR/SourceHanSansKR-Regular.otf
3ff0ccaba06857bf292ade9a50f16a0f02b3b8d4  LICENSE.txt
```

**Who made the WOFF2 bytes.** The reference encoder, `woff2_compress`, of
Debian 12's `woff2` package, version `1.0.2-2`, over its `libbrotli1`
`1.0.9-2+deb12u1`, run in a `debian:bookworm` container on each published
face and on nothing else. Ruling 23 asks an established encoder named with
its version, and that no outside program vouch for its output:
`crates/tinker-pdf/tests/cjk_faces.rs` unpacks each file with the engine's
own `woff.rs` and holds every table it gives back to the published face's,
through `crates/tinker-pdf/tests/cjk_faces.tsv`, each published table's
length and SHA-256. Three things differ, each by WOFF2 §5, and nothing else:
the `DSIG` table, an eight-byte stub holding no signature, is removed, as §5
has an encoder remove it; bit 11 of `head`'s flags is set, as §5 has an
encoder set it; and `head`'s `checkSumAdjustment` is the one a decoder
recalculates for the font it assembles, as §5 has it do. The files carry no
WOFF metadata and no private data.

The SHA-256 of each file, the four WOFF2 files a build compiles in and the
published faces and licence they were made from:

```text
7adbdb729d1786fca83b235433b48554f4fd125325d95eb52c820006de22cdbf  SourceHanSansJP-Regular.woff2
e15e47db3bdfef885fe35733d2358fdcb5186a707eecc03510d22ca43333bef0  SourceHanSansCN-Regular.woff2
4b1e1f69589ef6c3ffe2a35a5c20e9a73856a425c530646126f1f00e7d3a7ddc  SourceHanSansTW-Regular.woff2
4d05d481fbd0d2598576b727f731cf97dc92b05cc8dea1ed02c3ec95b2c6cb10  SourceHanSansKR-Regular.woff2
40d1b760d1135539f6b6e0ee2b9f415de6d97576f7676840b06306c7c190c074  SourceHanSansJP-Regular.otf
e2bc8a2e7f37474b774fff8db758681ece40bb6947a90d571bce9dd60671a8e4  SourceHanSansCN-Regular.otf
5034bc32aa64bc93ce673fe05752724bb31fc6757c6bc1d23e925052c54fd2ac  SourceHanSansTW-Regular.otf
d8299926a5284f7461b46fa0617cc05d4f1fce8f034ffff78084225ce8b38071  SourceHanSansKR-Regular.otf
fcac737e761ec63dbfbdce11030a1780161920d80315edba9c8beff1c2bac5a2  LICENSE.txt
```

and of the release archives they were taken from, as the release publishes
them:

```text
076a167394a2bf125a7ab13164a5ea1ce529b988d867c11052e83473b2a704f1  17_SourceHanSansJP.zip
3a769d1b082ebd813cdb4c06ea57d29b340bce548edcc8e61976b78ca28e6236  19_SourceHanSansCN.zip
2cbfe304a4d794725d5c1873e159b74d5f874ae4ea007a2dcaa18afbb0f00321  20_SourceHanSansTW.zip
ada0398122ebfebcae9efc1c6bb1dc5512c03b8f54035a8f527cd82a3c0441ac  18_SourceHanSansKR.zip
```

`cjk_faces.rs` holds each crate's compiled-in bytes to the WOFF2 digests
above, and, wherever `TINKER_CJK_FACES` names a directory holding the
published faces, each published face to its digest and its tables to the
record.

**The licence, and the reserved name.** Each face is under the SIL Open Font
License 1.1, `Copyright 2014-2025 Adobe (http://www.adobe.com/), with
Reserved Font Name 'Source'`. The OFL lets a font travel with any software as
long as it is not sold by itself, and clause 2 requires its copyright notice
and licence to travel with it, which they do: the notice in each face's own
`name` table and at the head of `LICENSE.txt`, the licence in that file in
full, beside the face in each crate. Clause 3 binds only a Modified Version,
which may not use the reserved name; the OFL FAQ treats a WOFF or WOFF2 form
of a font as no modification where the font data are unchanged apart from
the compression and the WOFF metadata is absent or complete — which is what
the test above holds, table by table, so each face keeps its name. A subset
would be a Modified Version, which is why each face is vendored whole.
`deny.toml` already allows `OFL-1.1`, and each crate's manifest names it.

**Compiled into the library behind a feature.** Each crate's one `static`
holds its face by `include_bytes!`, and `tinker-pdf-font` decodes a region's
face once a process, on its first request, behind `cjk-fonts`, which
`bundled-fonts` turns on. A build without the feature links none of the
four.

### `crates/tinker-pdf-unicode/data/ucd`

The Unicode Character Database, at the five files [UAX #14](https://www.unicode.org/reports/tr14/)'s
line breaking algorithm needs, two more for [UAX #29](https://www.unicode.org/reports/tr29/)'s extended grapheme
clusters, inside which no line breaks (`css-text-3` §5.5), and three more for `text-transform`. Gap 31's plan calls the alternative by name — an
ASCII heuristic that breaks at spaces *"works on Project Gutenberg's entire
catalogue, and is catastrophically wrong on CJK"* — and CONTRIBUTING rule 1 has
no exception for a line breaker, so the third route is the one taken: published
facts about text, vendored verbatim and compiled by `build.rs` into
run-length tables decoded at first use, as Adobe's CMap registry is compiled
in `tinker-pdf-font`. The tree
is `tinker-pdf-unicode`'s, the leaf both `tinker-pdf-layout` and
`tinker-pdf-cos` break text by.

| File | What it is |
| --- | --- |
| `LineBreak.txt` | The `Line_Break` property, which **is** the algorithm |
| `EastAsianWidth.txt` | UAX #11, needed by LB19a and LB30 rather than by measurement: `a(` is one word and `a（` is two |
| `extracted/DerivedGeneralCategory.txt`, here as `DerivedGeneralCategory.txt` | `Mn`/`Mc` for LB1's `SA` resolution, `Cn` for LB30b's unassigned pictographs, `Pi`/`Pf` for LB15a and LB15b, and `Mn`/`Mc`/`Me` for the one tailoring of the grapheme clusters: a mark never starts one |
| `emoji/emoji-data.txt`, here as `emoji-data.txt` | `Extended_Pictographic`, LB30b's other half and UAX #29's GB11 |
| `auxiliary/LineBreakTest.txt`, here as `LineBreakTest.txt` | **The conformance oracle.** 19 338 cases, run by `tests/uax14_conformance.rs` against the same entry point a book goes through |
| `auxiliary/GraphemeBreakProperty.txt`, here as `GraphemeBreakProperty.txt` | UAX #29's `Grapheme_Cluster_Break`, the property its extended grapheme clusters are written in: every line break opportunity is held to their boundaries (`src/grapheme.rs`). SHA-256 `d6b51d1d2ae5c33b451b7ed994b48f1f4dc62b2272a5831e7fd418514a6bae89` |
| `auxiliary/GraphemeBreakTest.txt`, here as `GraphemeBreakTest.txt` | **The clusters' conformance oracle.** 766 cases, run by `tests/grapheme_conformance.rs` against the algorithm line breaking calls. SHA-256 `e2d134d2c52919bace503ebb6a551c1855fe1a1faec18478c78fff254a1793ec` |
| `UnicodeData.txt` | Fields 12 to 14, the simple case mappings, for `css-text-3` §2.1's `text-transform`. Byte for byte the copy the shaping and content trees carry (SHA-256 `2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c`), which `tinker-pdf-shape/tests/ucd_version.rs` asserts |
| `SpecialCasing.txt` | The full case mappings longer than one character — `ß` to `SS` — and the one language-independent conditional, Final_Sigma. SHA-256 `efc25faf19de21b92c1194c111c932e03d2a5eaf18194e33f1156e96de4c9588` |
| `DerivedCoreProperties.txt` | `Cased` and `Case_Ignorable`, which are Final_Sigma's definition in Unicode §3.13, `Lowercase`, which is `capitalize`'s *"if lowercase"*, and `Indic_Conjunct_Break`, which UAX #29's GB9c is written in. SHA-256 `24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08` |

The two grapheme files are `https://www.unicode.org/Public/17.0.0/ucd/auxiliary/<file>`,
byte for byte the copies the tools repository below carries at the commit it
is pinned to, and each states `17.0.0` on its first line.

The last three arrived on 3 October 2026 with `text-transform`, fetched from
the Unicode Consortium's own tools repository at the commit the content tree
below is pinned to, since unicode.org was not reachable from where they were
vendored:
`https://raw.githubusercontent.com/unicode-org/unicodetools/0509b4b256ff75c65300c8aaecb9e6ec816d9520/unicodetools/data/ucd/17.0.0/<file>`.
`SpecialCasing.txt` and `DerivedCoreProperties.txt` state `17.0.0` on their
first lines, which `ucd_version.rs` reads. The standard library's
`char::to_uppercase` is the same algorithm over the compiler's own Unicode
version, and is not used for exactly that reason: three trees in this
repository pin one version, and a casing table a version apart from the line
breaker measuring its output is the skew that test exists to stop.

The fifth is not compiled into anything and is the one worth defending. A line
breaker's own author can only write the tests that author thought of, and gap
31's whole subject is a build that is plausible and wrong; this file was written
by the people who wrote the algorithm, and it is the only assertion available
that a space-scanner cannot satisfy. It is a test input rather than a
redistributed table, and it is here rather than fetched because gap 20's finding
holds a third time: **a skipped oracle exits 0 and reads exactly like a pass.**
`GraphemeBreakTest.txt` is here for the same reasons, beside the property file
it tests, and is not compiled into anything either.

`LICENSE.txt` is upstream's own, kept beside the data. The Unicode License v3 is
`Unicode-3.0` in SPDX terms, which `deny.toml`'s allowlist **already permitted**
before this tree arrived — checked rather than assumed, and it is the single
fact that made UAX #14 buildable here rather than blocked. Its permission
notice must appear with any redistribution of the data files, which is what
`LICENSE.txt` beside them is for:

```
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2026 Unicode, Inc.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### `crates/tinker-pdf-layout/data/hyphenation-*`

Eight hyphenation dictionaries for `hyphens: auto`, each the pattern file of
one language from the **hyph-utf8** collection the TeX hyphenation project
publishes in [hyphenation/tex-hyphen](https://github.com/hyphenation/tex-hyphen),
at commit `5684c0f51c0b81133db2efbe60a408b4155a3ff5` (2026-02-24, fetched
2026-11-13), from `hyph-utf8/tex/generic/hyph-utf8/patterns/tex/hyph-<tag>.tex`:
`https://raw.githubusercontent.com/hyphenation/tex-hyphen/5684c0f51c0b81133db2efbe60a408b4155a3ff5/hyph-utf8/tex/generic/hyph-utf8/patterns/tex/hyph-<tag>.tex`.
Each file is vendored byte for byte — its git blob is the commit's — in a tree
of its own, because each language's dictionary is its own authors' work under
its own licence. `build.rs` compiles each, under the `hyphenation` feature
alone, into the static tables `tinker_pdf_layout::hyphenate` looks words up in
(`docs/design/hyphenation.md`); nothing under `data/` is opened at run time,
and the raw files never reach a released binary.

| Tree | File | SHA-256 | Licence its header states | Taken under |
| --- | --- | --- | --- | --- |
| `hyphenation-af` | `hyph-af.tex`, Afrikaans, © 2013 Tilla Fick and Chris Swanepoel | `a5de62ec8e5fd38251de838d8ebbdc44b21c76d30e9b486005fbfa641a93abe6` | MIT | `MIT` |
| `hyphenation-cu` | `hyph-cu.tex`, Church Slavonic, © 2016 Aleksandr Andreev, Mike Kroutikov | `f4636573f2e35ac367159d286bf4b8f65fb68d3bc2712b3e763ad53d498a56ca` | MIT | `MIT` |
| `hyphenation-en-gb` | `hyph-en-gb.tex`, British English, © 1992, 1996, 2005, 2016 Dominik Wujastyk, Graham Toal | `e95bb4ab350f620c41c231c4785d7bdb4f91949d3e631b30e08b3ead3c340a52` | MIT | `MIT` |
| `hyphenation-ga` | `hyph-ga.tex`, Irish, © 2004–2015 Kevin P. Scannell | `7856cb341fd978b910c3807aa6918b39791e2f507d803253daccb5c71bbc02c6` | GPL-2.0-or-later or MIT, the reader's choice | `MIT` |
| `hyphenation-nl` | `hyph-nl.tex`, Dutch, © 1996 Piet Tutelaers | `d21499bfbee53e4d50e867ef92a41fd28b65725d7c91c980e4f8f02889bf6b2a` | MIT, named with its URL | `MIT` |
| `hyphenation-pl` | `hyph-pl.tex`, Polish, © 1987–1995 Hanna Kołodziejska, Bogusław Jackowski, Marek Ryćko | `83ddbbd21bc06a44bc4f4a4c49c38782e809cff5f026b764c044daa29e818843` | MIT or a public-domain notice, the reader's choice | `MIT` |
| `hyphenation-pt` | `hyph-pt.tex`, Portuguese, © 1987, 1994, 1996, 2015 Pedro J. de Rezende, 1996, 2015 J. Joao Dias Almeida, 2024 Leonardo Araujo and Aline Benevides | `c110a39e501db372d1d755e1c64464321a2efa7d8e9617f66001000389b941f2` | BSD 3-clause | `BSD-3-Clause` |
| `hyphenation-sk` | `hyph-sk.tex`, Slovak, © 1992 Jana Chlebíková | `55b51962da5ad3f48ff62007006ecb7768bf2665e407c920e968d08b10b40369` | MIT, named with its URL | `MIT` |

**The licence is inside the file.** The collection ships no licence file of
its own: each pattern file states its copyright and licence in its header's
comments, and that header is vendored with it unmodified. `LICENSE` beside
each file is that statement taken out of the comments — the header's
copyright line and its licence text, the comment markers and indentation
removed — so `cargo xtask vendor`'s rule that a tree carries its licence
beside the data is kept. Where the header offers a choice, `LICENSE` holds the
licence the tree is taken under; where it names the MIT licence with its URL
and no text (`hyph-nl.tex`, `hyph-sk.tex`), `LICENSE` holds that licence's
text, the one the collection's other headers carry, under the file's own
copyright line.

These eight are every dictionary of the collection that carries a licence
`deny.toml` admits **and** publishes hyphenated words its patterns can be held
to — its exception list, which `tests/hyphenation_words.rs` reads from the
vendored file. The design lists every other language of the collection with
its licence and the reason it is not here (ruling 18): the American English
patterns, for one, state an all-permissive notice (`FSFAP`) the allowlist does
not admit, and are not committed.

### `crates/tinker-pdf-shape/data/aots`

Adobe's **annotated OpenType specification** test suite: the specification with
a test case attached to almost every clause of `GSUB`, `GPOS` and `GDEF` — a
tiny font exercising one lookup type in one format, a sequence of glyph indices
to feed it, and the glyphs or positions a correct implementation must produce.
`docs/design/shaping.md` names it as one of the two conformance bars for
`tinker-pdf-shape`, and ruling 13 is what makes it admissible: the expected
output is **inside the fixture**, written by the people who wrote the
specification, so nothing outside this repository is being asked whether the
answer is right.

| File | What it is |
| --- | --- |
| `cases.txt` | 275 cases distilled from `src/opentype.xml`: the `inputs`, `outputs`, `xdeltas` and `ydeltas` of every `<aots:gsub-test>`, `<aots:gpos-test>` and `<aots:context-test>`, carried over verbatim |
| `fonts/*.otf` | 185 compiled test faces, one or more per case |
| `LICENSE.md` | Upstream's own, kept beside the data |

**The fonts came the long way round, and it is worth being plain about it.**
aots ships its faces as XML and compiles them with a Java toolchain — Saxon,
plus a compiler generated from that XML by an XSLT stylesheet — which was not
available where this was vendored, so they could not be built from source here.
The `.otf` files are the compiled aots fixtures as redistributed by the
HarfBuzz project, under the same Apache-2.0 licence they carry upstream. They
are *bytes*, which ruling 13 keeps admissible with provenance recorded; **no
expected output was taken from HarfBuzz**, and every number `tests/aots.rs`
asserts against comes from Adobe's XML. The risk that leaves — that a font
differs from what aots's own compiler would emit — is named in that test file
rather than absorbed, and it is bounded by the two halves having independent
origins: a mismatch shows up as a failure rather than as agreement.

`cases.txt` is the committed output of a script run once against
`src/opentype.xml`, which ruling 13 calls a dated measurement rather than a
check. The XML itself is 2.9 MB of specification prose around the numbers and
is not vendored; the distillation keeps the numbers and the case identifiers.

Apache-2.0 was already on `deny.toml`'s allowlist, so nothing there moved. Its
notice, from `LICENSE.md` beside the data:

```text
Copyright 2000-2016 Adobe Systems Incorporated. All Rights Reserved.

Licensed under the Apache License, Version 2.0 (the "License");
you may not use these files except in compliance with the License.
You may obtain a copy of the License at

 http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

These are test inputs and reach no built artefact. They **do** ship with the
published crate: `exclude = ["data/"]` was in the manifest until the release
pipeline's `a_crate_that_vendors_data_publishes_it` refused it, and the manifest
now records at length why — the corpus is the evidence the crate is right, and a
`cargo test` run by whoever downloaded it should reach the same cases it reaches
here.

### `crates/tinker-pdf-shape/data/ucd`

The Unicode Character Database again, at the files [UAX #9](https://www.unicode.org/reports/tr9/)'s
bidirectional algorithm, [UAX #24](https://www.unicode.org/reports/tr24/)'s
script property, [UAX #50](https://www.unicode.org/reports/tr50/)'s vertical
orientation, the shaper's default-ignorable characters and kashida's joining
groups need. It is a **second** tree rather than a share of
`tinker-pdf-unicode`'s because ruling 8 keeps the two crates leaves: neither
depends on the other, and a build script cannot read across a crate boundary.
The cost of the duplication is version skew, which
`tests/ucd_version.rs` asserts away by comparing the two trees' headers — the
mitigation `docs/design/shaping.md`'s risk table names. One file has no header
to compare and is pinned another way; its row below says which.

| File | What it is |
| --- | --- |
| `extracted/DerivedBidiClass.txt`, here as `DerivedBidiClass.txt` | The `Bidi_Class` property, which **is** UAX #9. Its `@missing` lines are applied, unlike `LineBreak.txt`'s block defaults one crate over; `build.rs` says why the two differ |
| `BidiBrackets.txt` | `Bidi_Paired_Bracket` and `Bidi_Paired_Bracket_Type`, which rule N0 is written in terms of |
| `BidiMirroring.txt` | `Bidi_Mirroring_Glyph`, rule L4 |
| `Scripts.txt` | UAX #24's `Script`, which itemization splits a paragraph on |
| `extracted/DerivedJoiningType.txt`, here as `DerivedJoiningType.txt` | `Joining_Type`, which the Arabic cursive-joining state machine is written in. The derived file rather than `ArabicShaping.txt` because it lists the 386 `Transparent` ranges outright instead of leaving them to be re-derived from `General_Category`; `build.rs` says so at length |
| `ArabicShaping.txt` | `Joining_Group`, its fourth field, read for nothing else: kashida's ranking (`docs/design/shaping.md`, *Kashida: opportunities and their ranking*) never elongates a letter of Beh's skeleton — `BEH`, `NOON`, `YEH` — before `AIN`, `SEEN`, `SAD`, `FEH`, `QAF` or `KAF`, and ranks a join after it by `TAH`, `ALEF`, `HAH`, `DAL`, `REH` and `LAM`. `build.rs` compiles those fifteen groups alone and stops the build where the file has no letter of one. Fetched from `https://www.unicode.org/Public/17.0.0/ucd/ArabicShaping.txt`, its first line stating `17.0.0`. SHA-256 `39afa01e680e27d0fd10b67a9b27be13fbaa3d0efecfb5be45991de9a0d267d0` |
| `PropertyValueAliases.txt` | Each script's ISO 15924 code, which an OpenType script tag is derived from, and the long-to-short `Bidi_Class` names the `@missing` lines use |
| `IndicSyllabicCategory.txt`, `IndicPositionalCategory.txt` | What a Brahmic character *is* and which side of its base it is drawn on. The Universal Shaping Engine's cluster model is written in the two together, and neither is enough alone: the pair is what tells a pre-base vowel, which has to be moved in front of its consonant, from an above-base one, which does not |
| `UnicodeData.txt` | `Canonical_Decomposition_Mapping`, field 5, which the cluster model needs before it can reorder: a two-part vowel such as `U+1B40 BALINESE VOWEL SIGN TALING TEDUNG` is drawn on *both* sides of its consonant, and its left half only becomes something that can be moved once the character is `U+1B3E` and `U+1B35`. Field 3's `Canonical_Combining_Class`, which puts a decomposed run's marks in canonical order, so that a Tai Tham mark typed before `SAKOT` and the same two typed the other way round reach the cluster model alike. And field 2's `General_Category`, of which `Ps` and `Pi` are kept — which marks open something, which ruling 14's comma tie-break asks of a line's rightmost mark — and `Mn`, `Mc` and `Me`: which characters continue a grapheme cluster, whose orientation in a column UAX #50 §3.2.1 reads as one. The UCD publishes no extracted file for the decompositions, and this is the one data file it publishes with **no version header** — so `tests/ucd_version.rs` pins it by a repertoire cross-check against `Scripts.txt` rather than by comparing headers, and says which direction of drift that catches |
| `VerticalOrientation.txt` | UAX #50's `Vertical_Orientation`, which `shape::itemize_vertical` cuts a column's runs into upright (`U`, `Tu`, `Tr`) and sideways (`R`) by. Its one `@missing` line — every code point the data does not list is `R` — is applied before the rows, as its header asks; the unassigned code points that default to `U` are rows of their own. SHA-256 `dcef09c3fb24d356b042569c328ec341efc5b53447700d799f2fb4834c3cd3cd` |
| `DerivedCoreProperties.txt` | `Default_Ignorable_Code_Point`, the characters a run draws nothing for: `build.rs` compiles it, and `Shaper::shape` carries each such character through `GSUB` for the lookups that read it and removes it after, but for the variation selectors, which `cmap` format 14 consumes. Fetched from `https://www.unicode.org/Public/17.0.0/ucd/DerivedCoreProperties.txt`, its first line stating `17.0.0`, and byte for byte the copy `crates/tinker-pdf-unicode/data/ucd` carries, which `tests/ucd_version.rs` asserts. SHA-256 `24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08` |
| `BidiTest.txt` | **A conformance oracle.** Every combination of `Bidi_Class` values up to length four: 490 846 data lines, 770 241 resolutions |
| `BidiCharacterTest.txt` | **The other one.** 91 707 cases of real code points, and the only one of the two that reaches bracket pairs |

The last two are 15 MB between them and are not compiled into anything. They
are here for the reason `LineBreakTest.txt` is here one crate over, and gap
20's finding holds a fifth time: **a skipped oracle exits 0 and reads exactly
like a pass.** They compress to a small fraction of that in a published crate,
which is what `crates.io`'s ceiling is measured against.

`LICENSE.txt` is upstream's own, byte for byte the same file
`crates/tinker-pdf-unicode/data/ucd` carries — asserted, so that one tree cannot
end up describing terms the other was not given under. The Unicode License v3
is `Unicode-3.0` in SPDX terms, which `deny.toml` already permits; its text is
reproduced above.

### `crates/tinker-pdf-shape/data/text-rendering-tests`

Unicode's own **text-rendering-tests**: real fonts, real strings, and the
glyphs and positions a correct implementation must produce, written into each
fixture as SVG. `docs/design/shaping.md` names it as the second of the two
conformance bars for `tinker-pdf-shape`, beside aots, and ruling 13 is what
makes it admissible — the expected output is inside the fixture, put there by
the people who publish the tests.

| File | What it is |
| --- | --- |
| `testcases/CMAP-{1,2,3,4}.html`, `GSUB-{1,2,3}.html`, `GPOS-{1,2,3,4,5}.html` | The twelve sections milestone 2 is graded on, **verbatim** — parsed by `tests/text_rendering.rs` rather than distilled first, so nothing stands between what upstream wrote and what the test asserts |
| `testcases/SHARAN-1.html` | Milestone 4's whole bar: Nasta‘līq, the one Arabic-script section the corpus has |
| `testcases/SHBALI-{1,2,3}.html`, `SHKNDA-{1,2,3}.html`, `SHLANA-{1,…,10}.html` | Milestone 5's: Balinese, Kannada and Tai Tham — the corpus's only Indic and Southeast Asian sections |
| `testcases/MORX-{1,…,14,16,…,42}.html`, `MORT-1.html` | The forty-two AAT sections `docs/design/shaping.md`'s *AAT shaping* names: forty-one of the `morx` table, there being no `MORX-15` at this commit, and one of `mort`, its predecessor |
| `fonts/*.ttf`, `fonts/*.otf` | The fifty-three faces those sections name: sixteen for the twenty-nine OpenType sections, and thirty-seven, `TestMORX*.ttf`, `TestAATMorx.ttf` and `TestAATMort.ttf`, for the AAT ones |
| `LICENSE` | Upstream's own |

Only those seventy-one sections are vendored. The variable (`GVAR`, `CVAR`,
`AVAR`, `HVAR`) and outline (`CFF`, `GLYF`, `SFNT`) sections are not: the
variable ones are deferred under ruling 3, and the outline ones test a
rasterizer this crate is not.

The seventeen shaping sections and their six faces arrived with milestones 4
and 5, and the forty-two AAT sections and their thirty-seven faces with the
AAT shaping row, each fetched at the same pinned commit as the first twelve so
that one `ft:render` string cannot be describing a face from a different
revision; each file's git blob hash was checked against that commit's tree
when it was fetched. What each of them adjudicates — and, for the ones this
repository declines, why — is in
`crates/tinker-pdf-shape/tests/text_rendering.rs`, which is the file that has
to stay honest about them; this table only says where the bytes came from.

Upstream's README states that *"the contents of this repository are governed by
the Unicode Terms of Use and are released under LICENSE"*, and that LICENSE is
the Unicode License v3, the same `Unicode-3.0` the UCD carries and `deny.toml`
already allows. Its text is reproduced above.

### `crates/tinker-pdf-shape/data/devanagari`

One face, **Noto Sans Devanagari Regular** at version 2.007: the face the
benchmark set's fonts group shapes its Devanagari paragraph in
(`docs/design/performance.md`, "Fixtures the tree cannot write"). Nothing else
the tree commits covers the script — aots and text-rendering-tests have no
Devanagari section — so without it `fonts/shape 1000 characters of
Devanagari` would have nothing to shape. It sits beside the crate's other
script faces, and the Kannada and Balinese ones text-rendering-tests names
are Noto's too.

| File | What it is |
| --- | --- |
| `NotoSansDevanagari-Regular.ttf` | The release's unhinted TrueType Regular: 845 glyphs in `glyf` outlines, with `GDEF`, `GSUB` and `GPOS`; 184 228 bytes |
| `LICENSE` | Upstream's `OFL.txt` at the release's commit, verbatim |

Fetched as notofonts.github.io publishes the release's build, at
`fonts/NotoSansDevanagari/unhinted/ttf/NotoSansDevanagari-Regular.ttf`. Its
`name` table reads `Version 2.007`, the release's own, and its SHA-256 is

```text
9c7d935139ea6a1e6ad9dbac4f6d27ece1e04bca8123c8888d00a0f9df4724cd
```

**Nothing here is compiled into a binary.** No build script reads the
directory and no `include_bytes!` names it: the benchmarks read the face by
path. It is published with the crate because every tree under a crate's
`data/` is (`xtask`'s `a_crate_that_vendors_data_publishes_it`). That is a
redistribution of the bytes themselves, the Liberation faces' case: the OFL
lets a font travel with any software as long as it is not sold by itself, and
clause 2 requires its copyright notice and licence to travel with it, which
they do — the notice in the face's own `name` table and at the head of
`LICENSE`, the licence in `LICENSE` in full. The licence names no reserved
font name. `deny.toml` already allows `OFL-1.1`.

### `crates/tinker-pdf-shape/data/graphite`

Three faces whose layout is a Graphite description, the fixture faces
[docs/design/shaping.md](docs/design/shaping.md)'s *Graphite shaping* names:
the readers of `Glat`, `Gloc`, `Feat`, `Sill` and `Silf` are held to bytes
their authors' compiler wrote, H-64's person writes expectations against
them, and the fingerprint and the speed row shape through them. Nothing else
the tree commits carries a Graphite table.

| File | What it is |
| --- | --- |
| `DaiBannaSIL-Regular.ttf` | Dai Banna SIL 4.000, New Tai Lue and Latin: `Silf` 4.0, `Glat` 1, `Gloc`, `Feat` 1 and `Sill`, and no `GSUB`, `GPOS` or `GDEF`; 68 172 bytes |
| `LICENSE-DaiBannaSIL` | Its release's `OFL.txt`, verbatim |
| `Tagmukay-Regular.ttf` | Tagmukay 2.000, Tifinagh and Latin: `Silf` 2.0, `Glat` 1, `Gloc`, `Feat` 2 and `Sill` beside `GDEF` and `GSUB`; 124 240 bytes |
| `LICENSE-Tagmukay` | Its release's `OFL.txt`, verbatim |
| `AwamiNastaliq-Regular.ttf` | Awami Nastaliq 3.500, Arabic in Nastaliq: `Silf` 5.1 and `Glat` 3, both compressed, `Gloc`, `Feat` 2 and `Sill` beside a `GPOS` of one lookup; 644 356 bytes |
| `LICENSE-AwamiNastaliq` | Its release's `OFL.txt`, verbatim |

Each face is the release's own file, taken from the archive its GitHub
release publishes (`DaiBannaSIL-4.000.zip`, `Tagmukay-2.000.zip`,
`AwamiNastaliq-3.500.zip`), whole and unmodified; its `name` table reads the
release's version (`Version 4.000`, `Version 2.000`, `Version 3.500`).
Fetched on 2026-11-13. The SHA-256 of each file:

```text
7756d1c25925ba89130aef675d2d11f419602564c1091e9520fef1ac9ed8f193  DaiBannaSIL-Regular.ttf
58e2ecc7d7147a7c8268553c1bed2354331c2003829396fa6f9506852144e46e  LICENSE-DaiBannaSIL
c0beeaac194bfd731e21671a63641dd38eae1332a36d37940faab87990ca9646  Tagmukay-Regular.ttf
33bec58a40ec554cbbf581e1d951dda30a9e2b65c7a1e6501fb98c0bad5235e2  LICENSE-Tagmukay
0c12b56a6209b439d8bc97150422f0212808edd4c69cc5f825a4f401b0160b91  AwamiNastaliq-Regular.ttf
9f75a86a3d90a38dd1c7ad36c19dd9aa4774837c03d2c3dbc807676f250fa86f  LICENSE-AwamiNastaliq
```

**Nothing here is compiled into the library.** No build script reads the
directory; the tests take the faces by `include_bytes!`. It is published with
the crate because every tree under a crate's `data/` is (`xtask`'s
`a_crate_that_vendors_data_publishes_it`), which redistributes the bytes as
the Liberation and Devanagari faces' are: the OFL lets a font travel with any
software as long as it is not sold by itself, and clause 2 requires its
copyright notice and licence to travel with it, which they do — the notice in
each face's own `name` table and at the head of its `LICENSE-` file, the
licence in that file in full. Each licence reserves names — "SIL" for all
three, "Tagmukay" and "Awami" for their own — and clause 3 binds only a
Modified Version, which is why each face is vendored whole: a face with a
table cut out would be one, and could not keep its name. A test that wants a
face's Graphite tables without its OpenType ones builds that view in memory
and never writes it. `deny.toml` already allows `OFL-1.1`.

### `crates/tinker-pdf-xml/data/xhtml-entities`

The three character entity sets every XHTML 1.x DTD declares — Latin-1 (96
names), symbols (124) and special (33), **253 names**, each a single code point
— which is what a document whose `<!DOCTYPE` names XHTML 1.0, XHTML 1.1 or
XHTML Basic has in scope as `&nbsp;`, `&mdash;` and the rest. `tinker-pdf-xml`
resolves them under `Doctype::SkipExternalId` when, and only when, the
declaration names one of those DTDs; `build.rs` compiles the three files into a
sorted `(name, char)` array, and nothing under `data/` is opened at run time.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `xhtml-lat1.ent` | 8 758 | `3535a3cf7672ab1a511e4edd094e8e1da8b5874aba8ee8851bd2861d25b0dfd9` |
| `xhtml-symbol.ent` | 12 771 | `5b173003c47aba07879397bccdd23ef240eb7578c6345a84f3453617410b7e7d` |
| `xhtml-special.ent` | 4 259 | `348d006519736b764a86fd24aed49ad35114f030ede0f263d3c4638f04e12107` |
| `LICENSE` | 2 701 | `df7429635bacfb82b3e92c2fff50553949afd97389890d53a67b67cbf9fba68e` |

**Where they came from.** `w3c/markup-validator` is the W3C's own repository
for the Markup Validation Service, and `htdocs/sgml-lib` is the catalogue of
DTDs it validates against; fetched from `raw.githubusercontent.com` at commit
`724a15b0dd40841b03a7a8bc4abde8bdb16c0385` on 26 September 2026. The three
files sit in its `REC-xhtml-modularization-20100729/` directory, which is where
its own `catalog.xml` maps the public identifiers `-//W3C//ENTITIES Latin 1 for
XHTML//EN`, `…Symbols for XHTML//EN` and `…Special for XHTML//EN` — the three
that `xhtml1-strict.dtd`, `xhtml1-transitional.dtd` and `xhtml1-frameset.dtd`
name directly and that XHTML 1.1 and XHTML Basic reach through
`xhtml-framework-1.mod` → `xhtml-charent-1.mod`, each of which was read at the
same commit to check exactly that. The files are byte-for-byte what was
fetched; `.gitattributes` leaves them as text with LF line ends, which is what
they were.

**The licence.** The repository's README states that its contents are under
the *W3C Software License and Notice* at
`http://www.w3.org/Consortium/Legal/2002/copyright-software-20021231`, which is
SPDX `W3C`; the repository carries no licence file of its own, so `LICENSE`
here is SPDX's canonical text of that identifier, from
[spdx/license-list-data](https://github.com/spdx/license-list-data)
`text/W3C.txt` at `31ba1a50e5397e00a304dbadc76531740e89ee48`, verbatim. Each
`.ent` file also carries, inside its own header comment and therefore inside
every copy, ISO 8879's notice for the portions derived from its entity sets —
*"Permission to copy in any form is granted for use with conforming SGML
systems and applications as defined in ISO 8879, provided this notice is
included in all copies"* — which the verbatim copy satisfies. `W3C` was added
to `deny.toml`'s allowlist for this tree; it is a permissive licence the FSF
lists as GPL-compatible and the OSI approves, and it asks for the notice to
travel with the files, which it does.

**Cross-checked against the HTML standard's list, and it disagrees in two
places, both deliberately.** `whatwg/html-build` at
`283a3531a61106d07d9a7d9fb3e6f3b9bfd33d70`, `entities/out/entities.json`
(145 897 bytes, SHA-256
`d741d877ac77c4194c4ad526b5b4a19aef8dfe411ab840a466891cdbb9f362e6`), holds all
253 names. **251 agree** on their code point. The two that do not are `&lang;`
and `&rang;`: XHTML 1.0 declares U+2329 and U+232A (LEFT- and RIGHT-POINTING
ANGLE BRACKET), and the HTML standard maps them to U+27E8 and U+27E9
(MATHEMATICAL LEFT and RIGHT ANGLE BRACKET), having changed them because
U+2329 and U+232A are canonically equivalent to the CJK brackets U+3008 and
U+3009. A document that names an XHTML DTD gets what that DTD declares, so the
table keeps U+2329 and U+232A, and
`every_vendored_name_decodes_to_the_code_point_its_set_declares` pins both.
The cross-check was a script run once over the two files on 26 September 2026,
recorded here as the measurement it was rather than run by any test (ruling
13). *Amended 3 October 2026*: the HTML list is now vendored too, as
`html-entities` below, for the HTML tokenizer alone. It is still not this
table: its 2 125 names (2 231 entries with the semicolon-less legacy
spellings) include ones that expand to two code points (`&nGt;` is U+226B
U+20D2), which would end the XML reader's invariant that decoded text is never
longer than its source, and it is not what any XHTML DTD declares — so the
XML reader resolves from this table and the HTML tokenizer from that one, and
neither consults the other's.

### `crates/tinker-pdf-xml/data/encoding-indexes`

The Encoding Standard's **single-byte indexes** — the code points each of its
twenty-seven distinct single-byte tables gives bytes 0x80 to 0xFF, with
ISO-8859-8-I reading ISO-8859-8's — and `encodings.json`, its table of every
label every encoding answers to. `tinker-pdf-xml`'s `build.rs` compiles the
indexes into `[u16; 128]` arrays and the labels into one sorted
`(label, name)` array, and `tinker_pdf_xml::encoding` decodes by them: an FB2
whose declaration names `windows-1251` or `koi8-r` (tier 5's FB2 row). It
encodes by them too, the same arrays read backwards: layout text written in a
single-byte encoding (`docs/design/layout-text.md`). The multi-byte indexes
(GBK, Big5, JIS, EUC-KR, gb18030) are **not** here; nothing decodes or encodes
those, and their labels are recognised from `encodings.json` only to say so.

Cloned from `https://github.com/whatwg/encoding` on 3 October 2026, at commit
`a985b62a9b45c17da3e17a9f0a0b4e30c34c4a8a` (committed 2026-05-21); every file
is byte-for-byte that commit's. Each index carries its own `# Identifier:` hash
and `# Date:` line in its header, and `build.rs` refuses a file whose rows are
not `pointer TAB 0xHEX`, a pointer past 127 or given twice, a code point outside
the BMP, and an `encodings.json` whose *Legacy single-byte encodings* group is
not exactly the twenty-eight it compiles.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `LICENSE` | 16 315 | `85dc6f5ccb57a6fe8c33d158f9fc8fc7ee5655a5d3db2cdd131c6a3d0f48a864` |
| `encodings.json` | 8 913 | `078212b3697f60b81225b6671bd9da2604497abff0aa8e96e4d46605c02ac9e7` |
| `index-ibm866.txt` | 6 039 | `1796f4955dbc5c94e3951a940e9250c819580ce5dd1c9ac396ef73a26e938264` |
| `index-iso-8859-2.txt` | 5 550 | `86a09a772c5ff8631dc47b8838f0b7751dc31d53fd2eb4262f0fc858e638468b` |
| `index-iso-8859-3.txt` | 5 214 | `d49c03f3e8cab4fbf861b4471ce121beb937dbd56dfd3106b997326c4b97da0d` |
| `index-iso-8859-4.txt` | 5 522 | `d93b8b6606e1a12ccf28418a629911b497cb7a354c8a740207992059c50917b3` |
| `index-iso-8859-5.txt` | 5 162 | `b42bf0bb8d49701efbd8c0fb2bc7330985ce84c576ac51efe86aeff6b47aea5d` |
| `index-iso-8859-6.txt` | 2 844 | `84b979a90c6a4fb2a2dffe37994647cd4836f918550b46d329b0d798f4b84d52` |
| `index-iso-8859-7.txt` | 4 986 | `fc1d4295d73dfd0dd6e1b2c2ee3de7a52c6e94ddb09358161d02a2adb08a5151` |
| `index-iso-8859-8.txt` | 3 077 | `25a8f4366e7935f2c5d59f34e59c400683a1df86546776e7d4e527ae7235cc9e` |
| `index-iso-8859-10.txt` | 5 677 | `6c1863fca2ad99eed23cc77cce075fcd3cac6bd7b50a584d3067456c2180f16e` |
| `index-iso-8859-13.txt` | 5 410 | `5c5fe48042ef633a88d1aeed72dd3a2e1fb5202b70c5b7696b53e76ac5e56752` |
| `index-iso-8859-14.txt` | 5 818 | `310ec047fbd33d8c02de309f0bc8562e453e7d873cc2093005a5d954fc8f0032` |
| `index-iso-8859-15.txt` | 5 357 | `1171d20bd7c98b5755e8802480d2799527a99847531284cd8d860ffda7cde449` |
| `index-iso-8859-16.txt` | 5 704 | `e7bee177fdf60c5167b7c44351cd25f51caf9780889493c7855c0eb222a31660` |
| `index-koi8-r.txt` | 5 978 | `482889b92f244a03fd33ceee13a248a5fd479a3d1633019cc3b21910b8824f52` |
| `index-koi8-u.txt` | 5 899 | `3b8bfcaa2b7fb125e9790cc4964c4c9e51eee2c9c6e2a80ba7dfd8901546a2c6` |
| `index-macintosh.txt` | 5 531 | `5e2b0aa162f3032cf6c96a119f59f698da80c16d58014080a6bd246d7ade3c38` |
| `index-windows-874.txt` | 4 624 | `81b42398e8bef2acc004f38ed6ae2c4d162dfdc367e5ddfcb1cb752ac8814a1e` |
| `index-windows-1250.txt` | 5 842 | `857f28be0681aae376f1671ab388d8e141cff9648a68803b53887bfdf950f464` |
| `index-windows-1251.txt` | 5 518 | `bf29b6293d8b5f8011804c575b78a3b589a3fd6a4ace29ff788e3445157a13c0` |
| `index-windows-1252.txt` | 5 667 | `2c5fa192d566f92b8b9e6e116255b1f94016b4ece5b9dacb3b98be70b8c60795` |
| `index-windows-1253.txt` | 5 173 | `38390cd918ac2c78c47be62bd486598e7d129e0adceb140c8a7f0165ddbbf3f5` |
| `index-windows-1254.txt` | 5 658 | `88b7acb81b616bec879521d371eee5766b9306eb050b814e4dce9468e0725822` |
| `index-windows-1255.txt` | 4 388 | `4a3ca10dd8ef4ce06b929f6bf66d7ea8932ab3c06e07162b0f8a9536a692e6ac` |
| `index-windows-1256.txt` | 4 974 | `a3e9e6fcf4c3eda90275c791d5d7dad08700374ebe67b17cabdfff1e48f984c1` |
| `index-windows-1257.txt` | 5 478 | `7e56420f3460befff856365b37733f9eabc1342e82be5999ce34c5eb518fddda` |
| `index-windows-1258.txt` | 5 521 | `2236cdac45f5970629881d09908d13af96965f1c67617160734cbefb54aa3176` |
| `index-x-mac-cyrillic.txt` | 5 485 | `a01be0035d0cfbb8da0af780eeb6e7c6169ab26d748d03d15ccd4cd969c5b786` |

**The licence, and why this tree is `BSD-3-Clause` and not `CC-BY-4.0`.** The
repository's `LICENSE`, vendored here verbatim, reads: *"This work is licensed
under a Creative Commons Attribution 4.0 International License. To the extent
portions of it are incorporated into source code, such portions in the source
code are licensed under the BSD 3-Clause License instead."* CC BY 4.0 is **not**
on `deny.toml`'s allowlist, and adding it was not this tree's decision to make.
BSD-3-Clause is, and the second sentence is what applies here: these files are
inputs a build script compiles into the crate's source, which is the use the
grant was written for, and the reading `encoding_rs` — the Encoding Standard's
own editor's crate — ships its compiled tables under ("(Apache-2.0 OR MIT) AND
BSD-3-Clause", the BSD part for the data derived from the standard). The
notice and disclaimer travel with the files in `LICENSE`, which is what
BSD-3-Clause's first two conditions ask. Were the reading ever judged wrong,
the remedy is the allowlist's and not this file's: the data would leave the
tree with the decoders that read it, and an 8-bit FB2 would be an empty page
again.

### `crates/tinker-pdf-xml/data/html-entities`

HTML's **named character references** — 2 231 names, 2 125 of them with their
semicolon and 106 the legacy spellings without it, 93 of them two code points
— as the HTML standard's build publishes them. `tinker-pdf-xml`'s `build.rs`
compiles them into one sorted `(name, first, second)` array for the HTML
tokenizer (`tinker_pdf_xml::html`) and for nothing else: the XML reader keeps
resolving XHTML 1.0's 253 from `xhtml-entities` above, under the declaration
that names them, and never consults this table. `build.rs` refuses a name that
is not ASCII alphanumerics and an optional `;`, a reference of more than two
code points, a total other than 2 231, and any reference whose UTF-8 is longer
than six fifths of its own source — `&nGt;`, five bytes for six, is the most
any name asks, so a reference can lengthen text by a fifth and never multiply
it.

Cloned from `https://github.com/whatwg/html-build` on 3 October 2026 at commit
`283a3531a61106d07d9a7d9fb3e6f3b9bfd33d70`: `entities/out/entities.json`, the
generated file its own README says is checked in because it changes "very
rarely, if ever", byte for byte — the same 145 897 bytes the XHTML section
above cross-checked its 253 names against on 26 September — and the
repository's `LICENSE`, which is the WHATWG's, byte for byte the one
`encoding-indexes` carries.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `entities.json` | 145 897 | `d741d877ac77c4194c4ad526b5b4a19aef8dfe411ab840a466891cdbb9f362e6` |
| `LICENSE` | 16 315 | `85dc6f5ccb57a6fe8c33d158f9fc8fc7ee5655a5d3db2cdd131c6a3d0f48a864` |

**The licence** is the WHATWG's, read as `encoding-indexes` reads it:
CC BY 4.0, with portions incorporated into source code licensed under
BSD-3-Clause instead — and these are compiled into the crate's source by its
build script. The data is derived from the W3C's `unicode.xml`
(`w3c/xml-entities`), under the W3C licence `deny.toml` already allows for the
XHTML sets.

### `crates/tinker-pdf-xml/data/html5lib-tests`

**The conformance suite the HTML parser is held to**: html5lib's
tree-construction tests (57 files, 1 792 tests) and tokenizer tests (13 files
of tests and one of XML-violation tests, 6 806 tests), each an input and the
tree or tokens the WHATWG standard produces from it; and its encoding tests
(three files, 82 tests), each an input and the encoding §13.2.3 decodes it
in. `tests/html5lib.rs` and `src/html/suite.rs` read them at test time;
nothing here reaches a build.

Cloned from `https://github.com/html5lib/html5lib-tests` on 3 October 2026 and
checked out at commit `9329e64694e7835d0dcff9811e22856ef6ad16f9` (committed
2026-06-22). **That is not the repository's head, and the reason is
upstream's**: four days later, at `224991e`, the tree-construction tests were
removed from it — its README now says they "are now solely maintained on
web-platform-tests" — so `9329e64` is the last commit that holds them, and the
tokenizer tests are taken from the same commit so the two halves describe one
standard. (The head, `c777c40` of 1 October 2026, adds tokenizer tests for the
standard's new processing instructions, which this parser does not read; the
module comment of `tinker_pdf_xml::html::tokenizer` says so.) The
`tree-construction/scripted/` tests, which need a script engine, are not
vendored, nor are `encoding/scripted/` and `encoding/chardet/`, which need a
script engine and a frequency-analysis guesser this parser does not have. The
three encoding files were added on 9 October 2026 from the same commit,
fetched from `raw.githubusercontent.com` at `9329e64` and identical to the
clone's; `tests1.dat` is not UTF-8 (one test's input is a raw 0xFE), which is
the point of it. `LICENSE` and `AUTHORS.rst` are upstream's own; the suite is MIT,
and the copyright line names its authors.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `LICENSE` | 1 103 | `ff512aac9ef231d504be5afaf4429005024e4b2aaf257be39524f37b8402aaf2` |
| `AUTHORS.rst` | 460 | `ff66841d2cb8863976712fefb8c2f964b649cdca4480ec3faa31ed43c05c8eb1` |

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `tree-construction/adoption01.dat` | 6 084 | `b2aba05bd1d832f73a0c6103b3c8b151b283bab7c56887274d81f3a062c4963e` |
| `tree-construction/adoption02.dat` | 1 035 | `b73bf9b375e8ee4b1e4364a7d6fec4eaf862930c26fdbdb59b87b75e468fd3dd` |
| `tree-construction/blocks.dat` | 9 688 | `e3b7da1b57a4ec6991443dfc7ab3270f41d0f5959092a49be3e0edca0dae2104` |
| `tree-construction/comments01.dat` | 3 502 | `79a7a42412b6dc48fa0c779dd8ba48d4d50033e7e9e417619288eec1e59d8db2` |
| `tree-construction/doctype01.dat` | 9 076 | `f3a286c09d729eeed9aa63e0aec13ab12336af04590c169543e6d1e1ef4723b2` |
| `tree-construction/domjs-unsafe.dat` | 10 356 | `eef4fb719e027ffaadfb854787d172893850fc561c29efe72d90c5bfa3c8b7ac` |
| `tree-construction/entities01.dat` | 17 640 | `b73605caac5aed5656184ab8db3f08edff5457ac3186cb04afa28384bca955e3` |
| `tree-construction/entities02.dat` | 4 952 | `f4e0cd461204b0184709be040c00811b776fbde1a6d002bb1c75d02056d9e54a` |
| `tree-construction/foreign-fragment.dat` | 9 082 | `73e1785753c66420c067e5b29f89b17e7ebe1079687a512040ef19c6d42ac2c2` |
| `tree-construction/html5test-com.dat` | 4 790 | `71d2ecbd0947599e82c876ce0300ecfc3a8cafd9d1736b33913f6a6152993bde` |
| `tree-construction/inbody01.dat` | 836 | `cb722f2853ec9613b71ea68e8bb26f474cc450b64612930591ab2656406222fe` |
| `tree-construction/isindex.dat` | 774 | `d152de773e276a07a1cfc91e93f01f3ce52c447c110192f2828dab51be2721b6` |
| `tree-construction/main-element.dat` | 727 | `d56e382994e1a5228ddb2ea49a5ff51ab68487f9a8f79ad34bcad05d40dc1e8f` |
| `tree-construction/math.dat` | 1 862 | `3c2ecc07272c175676ecfafa0cf6e18e74c3293075703702a4b7929fcb0d07bd` |
| `tree-construction/menuitem-element.dat` | 4 015 | `08e5e25f38bbc181c840ce5c5203b2566dc03129aeaf105ca2311645d40aae4d` |
| `tree-construction/namespace-sensitivity.dat` | 518 | `318fbc9926eddf5863524f1503c711ddaea93b55bcbd1eaab71b7e354ddfeb09` |
| `tree-construction/noscript01.dat` | 4 619 | `e82449304a6371c14ed490384b6d814b7b1eeb1022dbc5caa2045fc8400655d7` |
| `tree-construction/pending-spec-changes-plain-text-unsafe.dat` | 927 | `f45151f8dc7a4fe1a4b36710cf33606ff43cc98a42f1d2f085a77680683b0c99` |
| `tree-construction/pending-spec-changes.dat` | 851 | `a6b7c4ecccabe70de2f24184245e4a73a8d12ed44ee658c3d5d25cce04c9d27f` |
| `tree-construction/plain-text-unsafe.dat` | 9 486 | `1aef5e36b7ea04bb1d70684b33529a183938b7604283c562c698d6dad4e3878d` |
| `tree-construction/quirks01.dat` | 1 170 | `b6717cc15d4ed573ccf6755bc9d52073e675b4d09f23bde07961e27592b9717c` |
| `tree-construction/ruby.dat` | 4 471 | `5ae76ac4570d40e6648066798dd3ff729231bec98d3e010fdd67e0257f23a742` |
| `tree-construction/scriptdata01.dat` | 6 624 | `e32ea3adc3d68c90e62ea50b3a41bf80369d1491958532bf00787b3509667322` |
| `tree-construction/search-element.dat` | 741 | `30be0e9e8cbeea825e0323a7a3a518ab88f44fcada9b4f82b0cc7bbeb9334b76` |
| `tree-construction/svg.dat` | 1 606 | `4c819b8dbdfbd98cfbce9a535a304b0a16597eb29ccc04077131a62810f309cd` |
| `tree-construction/tables01.dat` | 7 041 | `bfd4a53246e3acc527c8bb214cc743082e19260e72365001aad3f1d8f4bd08dc` |
| `tree-construction/template.dat` | 25 142 | `74bc8308e673589d81b63eb71411a6f8ecea6fd6af649b5802c22615b7102a03` |
| `tree-construction/tests1.dat` | 39 802 | `8438d7948b366c77821cff1fc71826a8090759a78ac8a691a5c82a51fc7e5d57` |
| `tree-construction/tests10.dat` | 16 458 | `2d2624a819c323661e396d864ac23440053127b5ea7adb44a5904f5ceee5fa64` |
| `tree-construction/tests11.dat` | 17 679 | `276190e2a7b97e8fcf3bd863a4b4b5346b555a8336c00143cb1d0e8956b94a07` |
| `tree-construction/tests12.dat` | 1 612 | `e6c506cea74979a0d6ca47f6b175c7b6177d6e57db708920a89694e31dfd8a42` |
| `tree-construction/tests14.dat` | 1 067 | `d151b2426f38de40a5d4ae726e2a56dbc7742a9b1c95299d60c1e2e0fdad1f98` |
| `tree-construction/tests15.dat` | 3 649 | `ef784ece74cbd760da3a6947aaf4478810246b73c753f25a04be4d11dd806b2d` |
| `tree-construction/tests16.dat` | 46 454 | `3350be682713afc1f6dad37059f2551709497a3643c38c26e1fe36fd07d23745` |
| `tree-construction/tests17.dat` | 2 819 | `0567680775f58a5b2ad24e234f41d53f68fb2fc3ef7809bebaec0920e2f13c89` |
| `tree-construction/tests18.dat` | 12 119 | `5d0019ae43bb4e0b0da9f2e1d57ac0618a607bd8a1324b163ec7a23a1dc120f3` |
| `tree-construction/tests19.dat` | 22 988 | `a9316b1eb4d2821a18e2c840394c6218bfcdb598857b92631490d9c3c1840ce4` |
| `tree-construction/tests2.dat` | 13 193 | `9cf76b5f4890065c04fc82ae828379a55b85cbe76f584fb1ef23dcef0a77b86b` |
| `tree-construction/tests20.dat` | 13 524 | `07f7661690c4cd7cc0bbb0f1b9c1e1d65135e07c4dde8bbf106692f687e7d33d` |
| `tree-construction/tests21.dat` | 5 092 | `b1a67420c79a5131002fefc987084ffb6b6094a3a74b272c6f545a47df06452c` |
| `tree-construction/tests22.dat` | 4 243 | `78488328181d0f82f34b1a5e9e456ff7c713b3ff86dab6ace1530f6f07d5370d` |
| `tree-construction/tests23.dat` | 3 478 | `2e4752ff4ef898e4a0cf9a450e481440095163d45075a662846a062552afe148` |
| `tree-construction/tests24.dat` | 929 | `fdd5c21f60f42235ded224a03e7182d289088328f460525adaf3c14e772a24ac` |
| `tree-construction/tests25.dat` | 3 586 | `f2e08fda6d15a08faf9ff0001ec38560d942069cee6b4e264aeedbbacde7da8d` |
| `tree-construction/tests26.dat` | 8 865 | `d55d24dfca2444fba759d59346cbab21f7e70340dbb14e2c7af8da3d44abd4ab` |
| `tree-construction/tests3.dat` | 4 601 | `c4b4d8e0ea3d978c49d1e6a985d427164858b71ec980153c4526ed0c398f43b9` |
| `tree-construction/tests4.dat` | 1 041 | `e6003a52e1cbffc361eca7c739cdd4459074ac8c59766d1eb171b9c9eb42f517` |
| `tree-construction/tests5.dat` | 3 160 | `bf80b927082290541781844906abdcb72f091488f7a11e8b7d9ac00076dd4fce` |
| `tree-construction/tests6.dat` | 11 065 | `be16c74d2a9862283262968439c95b9bfce6182ea61055a3c886c28d14f3e01a` |
| `tree-construction/tests7.dat` | 7 339 | `aeb9569589c809b1a563c0b163173e8cf980a6a4028cb7c210f19c181b56999a` |
| `tree-construction/tests8.dat` | 2 664 | `f3c8b1baece162e7e8c394540cdf9057266bb738bb0ad539a9d9b2f9d365f162` |
| `tree-construction/tests9.dat` | 10 391 | `857820f088506a6d20ea6acefbf19c0a6c4de87a39b24988878066397516b36f` |
| `tree-construction/tests_innerHTML_1.dat` | 11 205 | `acb9f835119e302d33204f437d54637a84ae26608ccb7bc961c6f7f44202a44c` |
| `tree-construction/tricky01.dat` | 6 690 | `3fb6d24c5e371860d096ef07f5fff38be3ceaa85f1239bee35cce548b596198a` |
| `tree-construction/void-in-phrasing.dat` | 1 890 | `c8855173aca8ecbd218abc26db34a631393ce0285fffebffdaf69b8bdd6224e9` |
| `tree-construction/webkit01.dat` | 14 034 | `063ca232535a792fa238ae769eeb0ddcc9bd2ee961d3da327ca134612d35d93c` |
| `tree-construction/webkit02.dat` | 14 921 | `03b215350d352faf110df2cc6eac23a44a7f70945b4ea962f0b17bed103459f7` |

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `tokenizer/contentModelFlags.test` | 3 055 | `77784a505a528950761cfb3c76617afade28b27c3be2a8c37dce3c3d8988391d` |
| `tokenizer/domjs.test` | 13 430 | `3273e7861bbdb094571e4b0813ffdd934fe2bfd65864600fef62e8e3b807131a` |
| `tokenizer/entities.test` | 19 147 | `fe17483810a00247579f5f129ca9c007fbab6755ba839523e29aa9f8875f4085` |
| `tokenizer/escapeFlag.test` | 1 378 | `edbd2e070a14fc67f6bbc104e50207f0fe206a21891c260deea3d227b32c93c9` |
| `tokenizer/namedEntities.test` | 1 128 317 | `a7f0e59ff7653820330548776cb3031c18e45f5fd1481a9813d9c7acee89bd6e` |
| `tokenizer/numericEntities.test` | 49 842 | `679296c976252322ece27e2b113a5358a0aa3b0b8ecd2d6d9b365f9d1b0f9632` |
| `tokenizer/pendingSpecChanges.test` | 162 | `6b56d81ca09afa47d8cb0f33e3fb7169010c3a64493e608ebec921ac098ff8e9` |
| `tokenizer/test1.test` | 10 006 | `524fcfa4d561a14f0c4e72e0573549abe6341fd4dfb8e16bc2dcf59a608a7219` |
| `tokenizer/test2.test` | 8 647 | `f6450e77760cea823258de86f8e08894a1815671dbec0d74e7fbdab075596e37` |
| `tokenizer/test3.test` | 349 970 | `9912fa27f03344243f1baa96d9690a5c2a4a9c9426c70da5cbf5c62391d62de4` |
| `tokenizer/test4.test` | 16 339 | `c4967118aecbf8eb2ca34d5c5306f536614acca03e58610f75fbd9efa89fbb42` |
| `tokenizer/unicodeChars.test` | 43 771 | `22b7263a840da38179b13693bbfe72f0507dcd41951622456a0d3f5300ba42bd` |
| `tokenizer/unicodeCharsProblematic.test` | 1 107 | `3c166d5cfa24ee60fd7310ff0f5057e4ae0c649842ec446b5949215759e19a68` |
| `tokenizer/xmlViolation.test` | 442 | `193a2f52d81adb4df4e056e3489f3bae79b3fc65253ccf31423a0e2f9c128d5c` |

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `encoding/test-yahoo-jp.dat` | 502 | `dc353a7ceaa9428a668e7846e78efd18f7e0a09e768d6be61166c12fc223a432` |
| `encoding/tests1.dat` | 45 380 | `ef54dd3d9c256a6830c266808c0277545a156a241b350c613c996a4cea52e5f7` |
| `encoding/tests2.dat` | 3 113 | `5e00d81e6207307f1186ea85f85b5f58003af94f5a7c6a3e06ca19c17567f51b` |

### `crates/tinker-pdf-content/data/ucd`

The Unicode Character Database a third time, at the files
[UAX #29](https://www.unicode.org/reports/tr29/)'s word boundaries need, for
`TextLine::words` and the word boxes it returns, the ones its sentence
boundaries need, for `sentence_boundaries`, the two the search
options' diacritic folding needs, for `TextPage::search_with`, and
[UAX #11](https://www.unicode.org/reports/tr11/)'s widths, for the columns a
character takes in `Page::layout_text`'s grid. A **third** tree
rather than a share of either existing one, for the reason the second exists:
this crate may depend on neither `tinker-pdf-unicode` nor `tinker-pdf-shape`
(`cargo xtask dag`), and a build script cannot read across a crate boundary.
`crates/tinker-pdf-shape/tests/ucd_version.rs` holds all three trees to one
Unicode version, one licence text and a fixed list of files each.

unicode.org itself was not reachable from where this was vendored, so the
files were fetched from the Unicode Consortium's own tools repository, which
carries the published release under `unicodetools/data/ucd/<version>/`, pinned
to commit `0509b4b256ff75c65300c8aaecb9e6ec816d9520` so the URL names one set
of bytes:
`https://raw.githubusercontent.com/unicode-org/unicodetools/0509b4b256ff75c65300c8aaecb9e6ec816d9520/unicodetools/data/ucd/17.0.0/<path>`.
Each file's first line states its own version — except `UnicodeData.txt`,
which has no header anywhere — and `emoji-data.txt`, `UnicodeData.txt` and
`EastAsianWidth.txt` are byte for byte the copies
`crates/tinker-pdf-unicode/data/ucd` and `crates/tinker-pdf-shape/data/ucd`
already carried; `tests/ucd_version.rs` asserts the second and the third. The
third is served byte for byte by the pinned commit and by
`https://www.unicode.org/Public/17.0.0/ucd/EastAsianWidth.txt` alike.

| File | Upstream path | SHA-256 | What it is |
| --- | --- | --- | --- |
| `WordBreakProperty.txt` | `auxiliary/WordBreakProperty.txt` | `72274cac1e6b919507db35655c3e175aa27274668a1ece95c28d2069f2ad9852` | The `Word_Break` property, which **is** UAX #29's word algorithm |
| `emoji-data.txt` | `emoji/emoji-data.txt` | `2cb2bb9455cda83e8481541ecf5b6dfda66a3bb89efa3fa7c5297eccf607b72b` | `Extended_Pictographic`, which rule WB3c is written in |
| `UnicodeData.txt` | `UnicodeData.txt` | `2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c` | Field 5's canonical decompositions — published nowhere else — and field 2's `General_Category`, for diacritic-insensitive search; and field 5's tagged decompositions of the presentation forms' blocks, the letters extraction splits a ligature form into where a caller asks |
| `PropList.txt` | `PropList.txt` | `130dcddcaadaf071008bdfce1e7743e04fdfbc910886f017d9f9ac931d8c64dd` | `Diacritic`: a nonspacing mark that is also `Diacritic` is what that search removes, so a Devanagari vowel sign, which is `Mn` and not an accent, stays |
| `EastAsianWidth.txt` | `EastAsianWidth.txt` | `ea7ce50f3444a050333448dffef1cadd9325af55cbb764b4a2280faf52170a33` | UAX #11's `East_Asian_Width`: a `W` or `F` character takes two columns of layout text's grid; with `UnicodeData.txt`'s field 2, whose `Mn` and `Me` take none |
| `SentenceBreakProperty.txt` | `auxiliary/SentenceBreakProperty.txt` | `871c0c985ad95125e25b302414065a10839d068970bceb383ecec138f22a0a18` | The `Sentence_Break` property, which **is** UAX #29's sentence algorithm |
| `WordBreakTest.txt` | `auxiliary/WordBreakTest.txt` | `1de23a75f37904abc7d206239ee8d34f8fdf0fb4ab32a7174dfbabbde25419b2` | **The conformance oracle.** 1 944 cases, every one run by `tests/uax29_conformance.rs` against the function `TextLine::words` calls |
| `SentenceBreakTest.txt` | `auxiliary/SentenceBreakTest.txt` | `12cb47d028ded0c1cb8a28558f95479cbcd24559c46977015c82f3b50a1cc6e4` | **The sentences' conformance oracle.** 512 cases, every one run by `tests/uax29_conformance.rs` against `sentence_boundaries` |
| `LICENSE.txt` | — | `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96` | The Unicode License v3, byte for byte the file the other two UCD trees carry |

The first six are compiled into static tables by `build.rs` and never opened
at run time; `WordBreakTest.txt` and `SentenceBreakTest.txt` are test inputs
and are not compiled into anything. They are here rather than fetched for the
reason `LineBreakTest.txt` is: a skipped oracle exits 0 and reads exactly like
a pass. The two sentence files are served byte for byte by the pinned commit
and by `https://www.unicode.org/Public/17.0.0/ucd/auxiliary/<file>` alike. `Unicode-3.0` is
already on `deny.toml`'s allowlist, and its text is reproduced above.

### `crates/tinker-pdf-content/data/cldr`

The Unicode Common Locale Data Repository's `Latin-ASCII` transform: the
letters and punctuation of the Latin and common scripts the UCD gives no
decomposition, each with the ASCII it is written as — `Ł` to `L`, `Ø` to `O`,
`ß` to `ss`, `“` and `”` to `"`, the dashes to `-`. Layout text reads it,
beside the content tree's `UnicodeData.txt` decompositions, to transliterate
a character an output encoding lacks (`docs/design/layout-text.md`,
*Transliteration*). `build.rs` compiles the rules whose source is one code
point and which carry no context into a static table and refuses a rule of a
shape it does not read; nothing here is opened at run time.

Fetched on 17 December 2026 from the repository's release tag `release-49`,
which names commit `96e54b273d2da4ec6fbad350ba19ff23fa24a588` (committed
2026-10-21): `https://raw.githubusercontent.com/unicode-org/cldr/release-49/<path>`,
byte for byte what
`https://raw.githubusercontent.com/unicode-org/cldr/96e54b273d2da4ec6fbad350ba19ff23fa24a588/<path>`
serves.

| File | Upstream path | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `Latin-ASCII.xml` | `common/transforms/Latin-ASCII.xml` | 48 701 | `4686f5643c75039583281cf3a91688ef7dfb665420f185c03982664740e66523` |
| `LICENSE` | `LICENSE` | 3 193 | `65eb33419e22a297550a811b5b535f5e532f9a7e0114b516c0ea18afd53c3804` |

**The licence.** The repository's `LICENSE`, vendored here verbatim, holds
two grants. Its first paragraph keeps the LDML specification, UTS #35, under
the Unicode Terms of Use; no part of the specification is here. Its second
reads *"All other content in this repo is released under UNICODE LICENSE
V3"*, followed by that licence's text and `SPDX-License-Identifier:
Unicode-3.0` — the licence the UCD trees carry, which `deny.toml`'s allowlist
already admits. The transform is data of the repository and not the
specification, so it is that grant's, and its permission notice travels with
it in `LICENSE`, as the licence's condition (a) asks.

### `crates/tinker-pdf-archive/data/zstd-golden`

The zstd project's own golden decompression files: seven frames that pin
corners of RFC 8878 an encoder is careful never to write, four a decoder must
accept and three it must refuse. `tinker-pdf-archive`'s Zstandard decoder is
held to all seven by `the_golden_files_decode_to_what_zstd_s_own_tests_say`
and `the_golden_error_files_are_refused_for_their_reasons`
(`src/zstd/tests.rs`), and the expected answers are upstream's, not another
decoder's: `tests/playTests.sh` compares `rle-first-block.zst` against a
mebibyte of `/dev/zero` and `empty-block.zst` against an empty file; the other
two accepted files are `zstd -t` there, and what they decode to is written in
each as raw literals; and `tests/cli-tests/decompression/detectErrors.sh`
requires every file in the errors directory to fail. They are test inputs,
compiled into nothing.

| File | Bytes | SHA-256 | What it pins |
| --- | ---: | --- | --- |
| `golden-decompression/rle-first-block.zst` | 45 | `dd31b3fa6bb8601710cbde2c625660763bf38adc5255501e3d3a681cc0e4e1a4` | An RLE block as a frame's first, which libzstd never writes because, in `playTests.sh`'s words, "older versions of zstd cli are not able to decode such corner case" |
| `golden-decompression/empty-block.zst` | 11 | `ab5463fa31429bf81ced9f05e99b96b2fe88b1da37235a233f6bc96242332fbc` | A compressed block of no literals and no sequences |
| `golden-decompression/zeroSeq_2B.zst` | 25 | `8505867ac00fb49eb455da1b1e44e7cba5126f03114a72fb195170f7c95f2ca7` | A sequence count of zero in its two-byte form |
| `golden-decompression/block-128k.zst` | 131 081 | `6a226ab40e6abcfc4a36baa04bf48f7ee56f166b8a26fbe2adb8fe771dceccba` | A compressed block exactly `Block_Maximum_Size` long, as large as the format allows and larger than any encoder needs |
| `golden-decompression-errors/zeroSeq_extraneous.zst` | 27 | `85d7b2010abde2ff96ab8e6798b422d3cb78f8dd2108f83dbdd488da7056a6db` | Bytes after a sequence count of zero |
| `golden-decompression-errors/off0.bin.zst` | 17 | `144e2f029389c67c361bd3879ac142671592802f01f805a6c0c2b3e564d8022c` | A repeat offset of zero (the first repeat minus one, when the first is one) |
| `golden-decompression-errors/truncated_huff_state.zst` | 19 | `c91a09d8824609d0643291803cbfb04b14213c02c890d5637bc3aed18e8a24f8` | A Huffman weight stream too short for its two initial states |
| `LICENSE` | 1 549 | `7055266497633c9025b777c78eb7235af13922117480ed5c674677adc381c9d8` | Upstream's root `LICENSE`, verbatim |

**Where they came from, and what is not known about that.** Fetched on
26 September 2026 from
`https://raw.githubusercontent.com/facebook/zstd/dev/tests/<directory>/<file>`,
byte for byte. They are **not pinned to a commit**: `dev` was fetched as
served, because no commit could be resolved from where this was vendored —
`api.github.com` and `github.com`'s own pages both answered 403 through the
proxy, and that refusal was taken as final rather than routed around. The
SHA-256s above are the pin. For the same reason **the set may be
incomplete**: neither directory could be listed, so what is here is the four
files upstream's own scripts name (`playTests.sh`: `rle-first-block`,
`empty-block`, `zeroSeq_2B`, `zeroSeq_extraneous`) and three more fetched by
the names this author knew the directories to hold (`block-128k`, `off0.bin`,
`truncated_huff_state`). A golden file added upstream under another name is
not here, and nothing here would notice.

**The licence.** Every zstd source file offers *"both the BSD-style license
... and the GPLv2 ... You may select, at your option, one of the
above-listed licenses"*; this repository selects the first. `LICENSE` is that
BSD licence — SPDX `BSD-3-Clause`, already on `deny.toml`'s allowlist for
cmap-resources and Brotli's dictionary — fetched from the same branch on the
same day. The golden files carry no header of their own.

### The predefined XMP schemas' property tables

Transcribed into `crates/tinker-pdf/src/pdfa/xmp_schemas.rs` rather than
vendored as a tree, for the reason the four Brotli tables above are: 443 lines
of `(name, value type)` pairs are short enough to read in a diff, and
`cargo xtask vendor` checks directories under `crates/<crate>/data`, which this
is deliberately not.

**Two sources, because the standards cite two revisions.** ISO 19005-1 cites
the January 2004 revision of Adobe's XMP specification; ISO 19005-2 and
ISO 19005-3 are governed by the September 2005 revision; ISO 19005-4 carries no
predefined-schema requirement at all, so it reads neither table.

| table | document | fetched from | bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `PREDEFINED_2004` | *XMP Specification*, Adobe Systems Incorporated, January 2004, 94 pp | `https://printtechnologies.org/standards/files/xmp-specification-jan04.pdf` | 601 059 | `a452d9629814e5dd502dac6d245bb8484a543f5aced178e9405f2e87a41a072d` |
| `PREDEFINED_2005` | *XMP Specification*, Adobe Systems Incorporated, September 2005, 112 pp | `https://printtechnologies.org/standards/files/xmp-specification-sep05.pdf` | 931 213 | `6fd7659bbb8d859aee598b928feb24ec50bb430924fe4038d5ed4f1276988ddc` |

**Nothing is vendored, and what was taken is not either document's text.** Both
PDFs carry "All rights reserved" and neither grants a redistribution licence;
neither file is in this repository and neither is redistributed by anything
this repository builds. What was taken is chapter 4 "XMP Schemas"' tabulated
**facts** — for each property, the namespace URI, the preferred prefix, the
property name and the value type the table's own column prints — read off
pages 37–58 of the January 2004 document and pages 39–70 of the September 2005
one, with the page recorded beside every row and every row read back against
that page a second time before it was written into the source. Eleven schemas
and 169 properties from the first; fourteen and 274 from the second. Each value
type is then narrowed to one of four **forms** an RDF/XML serialisation can be
distinguished into without reading the value — a simple value, an array, a
language alternative, or a structure — which is the only thing the engine
stores and the only thing the rule reads.

Because nothing of either document is reproduced, there is no licence text to
carry here; the rows above record where the facts were read, which is what this
file exists to make checkable. The BSD-3-Clause notice this entry used to carry
belonged to Adobe's `xmp-docs` namespace tables, which were Adobe's *current*
revision and are the tables these two replaced. Nothing from that repository is
in the engine any more, so the notice is gone with it.

The names **are** read as a membership list, and only alongside the exception
that makes one safe. ISO 19005-1 6.7.2 and ISO 19005-2 6.6.2.3 require every
property to belong to a predefined schema *or* be described by an extension
schema, and 6.7.8 is the second half of that sentence: a packet may declare a
schema of its own and carry properties neither revision defines. A membership
rule written before that declaration is read would report every conforming file
that uses one, so neither half landed before the other;
`crates/tinker-pdf/src/pdfa/xmp_extension.rs` reads the declarations and
`crates/tinker-pdf/src/pdfa/xmp_schemas.rs` argues the tables at length. Two
names are read out of these documents and **not** used as membership: the
`pdfaid` identification schema and the `pdfaExtension` vocabularies are ISO
19005's own and no XMP revision prints them, so the rule exempts them by
namespace rather than pretending a table names them.

*Amended 14 September 2026, at the commit that landed the membership half. The
paragraph above said the restraint was what made the tables safe to compile in;
what makes them safe is the exception, and it is now read.*

The evidence that the transcription is right is a count, a difference and a
corpus. `both_revision_tables_are_sorted_and_have_no_duplicate_property` pins
11 schemas and 169 properties against 14 and 274;
`the_two_tables_differ_exactly_where_the_two_specifications_do` pins the three
schemas September 2005 added, the two `xmp` properties it added, the one `exif`
property it dropped, and the single property whose form it changed
(`photoshop:SupplementalCategories`, `Text` on page 47 of January 2004 and
`bag Text` on page 55 of September 2005 — a change the September 2005 document's
own changelog records under April 2005). And the rule runs over all 2 371
annotated PDF/A files the veraPDF corpus carries without moving the
false-positive count by one file: the tables replaced a single table of Adobe's
current revision, on which every shared property kept its form, and the eleven
files the agreement gained are eleven `fail` fixtures whose properties the
cited revisions name and the current tables had dropped.

### The word-box formats' published definitions

Transcribed into [docs/design/word-boxes.md](docs/design/word-boxes.md), which
names each format by its role; the sources are named here (ruling 21). Two of
the five formats have no specification of their own, only another tool's
published documentation of its output, which ruling 21 lets an implementer
read and never the tool's code; nothing of either tool was read but the pages
below. Nothing is vendored: what was taken is the formats' vocabulary — column,
element, attribute, class and property names, levels and number forms — and
the design's tables record it. Every source was read on 2026-11-13.

| Format | What was read | Revision | SHA-256 |
| --- | --- | --- | --- |
| TSV word boxes | The OCR engine Tesseract's documentation, `Command-Line-Usage.md` in [tesseract-ocr/tessdoc](https://github.com/tesseract-ocr/tessdoc), section "TSV output": the header line and the example rows | `f619d6e` (2023-12-05) | `0651b96b22813bb686b027f5d28882955e0b85e0c466897dc30394fc8433d2df` |
| TSV word boxes | Tesseract's manual, `doc/tesseract.1.asc` in [tesseract-ocr/tesseract](https://github.com/tesseract-ocr/tesseract): the `tsv` configuration and `tessedit_create_tsv`, one row a word with its box, confidence and text | `6e5ad3d` (2026-11-06) | `6ed807fab73352de42812522d74d117c593218198618ee8bf3f34f4353cdb640` |
| TSV's encoding | The IANA registration of the media type [`text/tab-separated-values`](https://www.iana.org/assignments/media-types/text/tab-separated-values) | as served | — |
| bbox HTML | The PDF text converter `pdftotext`'s manual, `pdftotext(1)` of poppler-utils 22.12.0 as [Debian bookworm](https://manpages.debian.org/bookworm/poppler-utils/pdftotext.1.en.html) publishes it, the page dated 15 August 2011: `-bbox`, `-bbox-layout`, `-cropbox` and `-r` | 22.12.0-2+deb12u1 | — |
| bbox HTML | A published sample of `pdftotext -bbox`'s output, in the README of [MrOrz/pdftojson](https://github.com/MrOrz/pdftojson), a wrapper that reads it: the `word` element and its `xMin`, `yMin`, `xMax` and `yMax` | `200eaec` (2015-07-11) | `687106a000f6199d70df274fd0b065383cc90daad439670cac35627bab2c74d9` |
| hOCR | *hOCR — OCR Workflow and Output embedded in HTML*, version 1.2, the Living Standard of 26 February 2020, <https://kba.github.io/hocr-spec/1.2/>, which its editors place under CC0 and the Open Web Foundation Agreement 1.0 | as served | `f21f8debe655bd2d53faaa4f219a79a65ed79d754b55b77ed99c84759e7758a0` |
| ALTO v4 | The ALTO schema 4.4, <https://www.loc.gov/standards/alto/v4/alto-4-4.xsd>, 65 111 bytes | 4.4 | `5564fd29d2dd090d8102b8a0aa081906afd677cd5ecc632312e56f21ea14702b` |
| ALTO v4 | The XLink schema it imports, <http://www.loc.gov/standards/xlink/xlink.xsd>, "METS XLink Schema, v. 2", 3 180 bytes | v. 2 | `f1f5bb6003165cdd8f6c1fcc32f8fd1f965e1681010f3b9806d9460bcffa8a3c` |
| PAGE XML | The PAGE content schema 2019-07-15, <https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd>, 85 826 bytes | 2019-07-15 | `5d7da5af5f5e06d3b9cd1e78b407ffca1862f78ad9823ed89c302fb6409932d5` |

**The three schemas are fetched, never committed**, for their licences:
`crates/tinker-pdf/tests/word-box-schemas/fetch.sh` fetches them into
`target/` and checks each against its SHA-256 above, and
`crates/tinker-pdf/tests/word_box_schemas.rs` checks each again before it
reads them into the test-side validator; the directory's `README.md` says how
to run it. ALTO 4.4's file names Creative Commons
Attribution-ShareAlike 4.0 as its licence, which `deny.toml` does not admit;
the sentence beside it, that the editorial board has waived all rights to it,
names no licence, and which of the two governs is the owner's to read before
anything is committed (ruling 18). PAGE XML's file, as served at its namespace,
states no licence; [PRImA-Research-Lab/PAGE-XML](https://github.com/PRImA-Research-Lab/PAGE-XML),
which publishes the schema's releases, is Apache-2.0, and its copies at the
tags `2019-07-15_2` and `2019-07-15_3` and on `master` (now the 2024-07-15
schema) differ from the served file's bytes, so the licence is not shown to
cover the file the namespace names. The XLink schema states none.

### The Netpbm family's published definitions

Transcribed into `crates/tinker-pdf-filters/src/netpbm.rs`'s module note,
which names each format by its role; the sources are named here (ruling 21).
PBM, PGM, PPM, PAM and PFM are read from the Netpbm project's format
descriptions. The portable inkmap, PKM, has no description of its own, only
two producers' published documentation of their output, which ruling 21 lets
an implementer read and never the producers' code; nothing of either was read
but the pages below. Nothing is vendored: what was taken is each format's
layout — magic numbers, header fields and their white space, sample widths,
byte orders, row order and tuple types — and the module note records it. Every
source was read on 2026-11-13.

| Format | What was read | Revision | SHA-256 |
| --- | --- | --- | --- |
| PBM | *pbm — Netpbm bi-level image format*, <https://netpbm.sourceforge.net/doc/pbm.html>: the layout, plain PBM and the comment rule | updated 07 November 2025 | `b56089e0c386e2cc43e44a8124569185b7b1db863daed19da27c3045ca64e9d9` |
| PGM | *PGM Format Specification*, <https://netpbm.sourceforge.net/doc/pgm.html> | updated 07 November 2025 | `b9c11d3613c1953e5e77e93ef4c0f4a010cd55138e1c4710a14e913f0f38f3de` |
| PPM | *PPM Format Specification*, <https://netpbm.sourceforge.net/doc/ppm.html> | updated 07 November 2025 | `d029cd9c665322af35f94f77097aa0c6f02829ce8a9e5ffb1bcd3abbdd3a3805` |
| PNM | *The PNM Format*, <https://netpbm.sourceforge.net/doc/pnm.html> | updated 27 November 2013 | `5aa17b2f873aa5312a3ff801742fea59ca202a91610d74100bbf7c9d79d483a8` |
| PAM | *PAM format specification*, <https://netpbm.sourceforge.net/doc/pam.html>: the header lines, the raster and the defined tuple types | updated 27 November 2013 | `a5616fea88fdfc2a635f7188043574bcf50d7f360f08d9332084b57837dda8bb` |
| PFM | *PFM Format Description*, <https://netpbm.sourceforge.net/doc/pfm.html>, the PFM of the project's `pamtopfm` and `pfmtopam` | updated 27 February 2024 | `e9356180c21576d8002789385fdfb9ad1a65200ce2e70b0c9ef1f3bd4e68f1fa` |
| PKM as RGB | The PostScript interpreter Ghostscript's *Ghostscript User Manual* by Thomas Merz, version 1.3, covering Ghostscript 5.01, <https://ftp.gwdg.de/pub/misc/ghostscript/gs5man_e.pdf>, read with this repository's own `tpdf text`: chapter 4's table of file-format drivers, whose rows are "PKM (Portable Inkmap), CMYK internally, RGB output, ASCII" for the `pkm` device and "PKM, (raw format)" for `pkmraw` | 1.3 (1997) | `0d7ffdaeeae5b4bab90557ad83b0368df931b1323f64946f88b400b1aeaab48b` |
| PKM as RGB | The same manual's version 1.2, covering Ghostscript 4.03, <https://mirror.gutenberg-asso.fr/pub/GUTenberg/doc/gsman_e.pdf>: the same two rows | 1.2 | `13a155cfe330dca615b17fc46b6b843afef4d376b1f3abac2174bb0fe5af4987` |
| PKM as RGB | Ghostscript's *Details of Ghostscript Output Devices*, <https://ghostscript.readthedocs.io/en/latest/Devices.html>, section "PNM": the device names `pkm` and `pkmraw`, and nothing of their files | as served | `377da32192d00475a727a722ac4a8d6b1a925165ca5d83e13c832734b8b79464` |
| PKM as a PAM | The PDF library MuPDF's guide *MuPDF Explored* by Robin Watts, section 14.6 "PKM", <https://ghostscript.com/~robin/mupdf_explored/mupdf_exploredse64.html>: bitmaps drawn to CMYK and halftoned "to give 1bpc cmyk", saved "as a PAM image file" | as served | `c0d5ae85b11098de527b1d82d78e4e4af535f470c2dcd9f2fd399c219b16446c` |
| PKM as a PAM | The same guide's section 14.4 "PAM", <https://ghostscript.com/~robin/mupdf_explored/mupdf_exploredse62.html>: the tuple type "reflects the color and alpha configuration", the string not given | as served | `e94552705c118284506a9d6b0c4d7d9404bde3d8dc8d7439ef600e55fde37558` |
| PKM as a PAM | The same guide's section 10.4 "Bitmaps", <https://ghostscript.com/~robin/mupdf_explored/mupdf_exploredse40.html>: one bit a component, components packed into a byte, most significant bit first | as served | `8426e71b6a192454fc1d1f12dd07628ceb1edc4575f2cc0a0c2dec25adf17d56` |
| PKM as a PAM | MuPDF's *mutool draw* and *Document Writer Options* pages, <https://mupdf.readthedocs.io/en/latest/tools/mutool-draw.html> and <https://mupdf.readthedocs.io/en/1.28.0/reference/common/document-writer-options.html>: `pkm` in the list of raster formats, and nothing of its file | as served | `876deae8bd97eef9e6bc1fad178816201a649efbaa1d1d0b25433eabf768b0f1`, `f814d36b0ac9494ca5ed7a0532c185e6f30ee982e076b2d8b6dc87d77d613d47` |

**The two inkmaps are two files.** The interpreter's manual makes one an RGB
file in the ASCII and the raw form of the family, which is a plain or a raw
PPM; the library's guide makes the other a PAM of one-bit CMYK, and neither
source writes down a header byte, the CMYK-to-RGB conversion or the PAM tuple
type. So the reader decodes each as the file it is — a PPM, and a PAM read
where its tuple type is `CMYK` — and nothing in it claims more about either
producer than the rows above say.

### The Graphite tables' published definitions

Transcribed into [docs/design/shaping.md](docs/design/shaping.md)'s *Graphite
shaping*, which names each document by its role; the sources are named here
(ruling 21). The Graphite Table Format and its stack machine are SIL's
published specification of the tables. What a pass, a rule, a scan position
or an attribute means it leaves to the Graphite Description Language, so the
language's manual and its compiler's documentation of the files it writes are
read as the published documentation of that tool's output, which ruling 21
lets an implementer read and never the tool's code. Nothing of the compiler or
of any engine was read but the documents below, and nothing is vendored: what
was taken is the tables' layouts, the opcodes and their operands, and the
meaning of the passes, rules and attributes, which the design records. Every
source was read on 2026-11-13.

| Document | What was read | Revision | SHA-256 |
| --- | --- | --- | --- |
| *Graphite Table Format*, the edition headed "version 4.0" with the version-5 notes, `doc/GTF.adoc` in [silnrsi/graphite](https://github.com/silnrsi/graphite) | every table: the compressed form, `Glat`, `Gloc`, `Feat`, `Silf` and its subtable, the justification level, the pseudo-glyph and class maps, the pass and its contents, `Sile`, `Sill` and `Sild` | `f9dad5a` (2022-10-25) | `fff485532f3845d32f5424121ce6e19d85d38cc6395eea4bbd2e89009e6b1673` |
| *Stack Machine Commands*, the same edition's appendix, `doc/OpCodes.adoc` in the same repository | the opcodes 0x00 to 0x42 and their operands | `fe6d99f` (2022-10-25) | `3301a2a897ab021c1c709b82b2b8b67303b11e6973eba24defe3f842187b1797` |
| *Graphite Table Format*, Version 6, revision 70 of 25 September 2019, describing table format 5.0, `doc/GTF_6_0.pdf` in [silnrsi/grcompiler](https://github.com/silnrsi/grcompiler), read with this repository's own `tpdf text` | the same tables | `92dd239` (2019-10-01) | `8e0e7d1ec35335b37f227986f07d23715577028275169b7fec4f9f798bd56b1e` |
| *Stack Machine Commands*, the standalone document last modified on 20 October 2000, `doc/StackMachineCommands.pdf` in the same repository, read with `tpdf text` | the opcodes and their operands as first written | `d0ae8d0` (2012-06-28) | `ee331a2f6145c3dff4ddbaca6b8bba91596e1b6288d65e572469615882af3297` |
| *Graphite Description Language*, version 4.000, revision 408 of 20 May 2020, `doc/GDL.pdf` in the same repository, read with `tpdf text` | passes, streams and slots; the scan position, rule order and optional items; features and the language table; substitution, associations, insertion, deletion and ligatures; directionality; positioning, attachment and composite metrics; pseudo-glyphs; user attributes; backing up; justification; mirroring; pass constraints and key slots; collision avoidance; backward-compatible feature ids; the attribute reference | `eb99771` (2020-05-20) | `2ba4297e535f501c533528f5ae10a7a3393f8fa06e5e5adc80a83860e2c28e9b` |
| *Graphite Compiler Debug Files*, version 4 of 3 October 2011, `doc/CompilerDebugFiles.pdf` in the same repository, read with `tpdf text` | the jammed state's zero, rule precedence, and the worked substitution classes | `53eed7d` (2011-10-04) | `fdaa798362647454b6b01da663a8f05ae3e17f9bdc1f2ac071bdceb6f6c152ae` |
| *Graphite Overview*, version 3 of 3 October 2011, `doc/GraphiteOverview.pdf` in the same repository, read with `tpdf text` | the five kinds of pass and their order; nothing of it is in the design that the manual does not also state | `53eed7d` (2011-10-04) | — |
| The Graphite project's *Font Topics* and *Font Features*, `doc/font.adoc` and `doc/features.adoc` in [silnrsi/graphite](https://github.com/silnrsi/graphite) | guard space; a face's default feature values for each language it lists and for every other | as served on 2026-11-13 | — |
| The TrueType Reference Manual's [`feat` table](https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6feat.html) | the table header, the feature name record, the setting name record and the default setting | as served | — |
| *LZ4 Block Format Description*, `doc/lz4_Block_format.md` in [lz4/lz4](https://github.com/lz4/lz4) | the compressed block format, its three worked literal lengths, the overlapping match and the end-of-block conditions | `d60bbae` (2026-10-27) | `5055dcfa77c209ea3a9f692d5768f46e0e686631941eb0fb14e110b0b8b0a6d0` |

**Where they disagree, the faces decide.** The two GTF editions list an
octabox's four diagonal bytes in opposite orders, give a lookup class's search
range with and without a factor of four, and give `PushFeat` one operand and
two; the GTF says `pseudosOffset` names the pseudo-glyph mappings where the
compiled faces point it at the count before them. Each is settled in the
design by the bytes of the faces vendored under
`crates/tinker-pdf-shape/data/graphite`, as a test there states.

### The symbolic standard fonts' encodings and their glyph lists

Transcribed into `crates/tinker-pdf-font/src/encoding.rs` (`BuiltInEncoding`)
rather than vendored, for the reason the XMP schema tables above are: 391 rows
of `(code, name, value)` are short enough to read in a diff, and `cargo xtask
vendor` checks directories under `crates/<crate>/data`, which this is
deliberately not.

| Table | Source | Revision | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `SYMBOL`'s and `DINGBATS`' codes and names | ISO 32000-2:2020 with errata collection 3, Annex D, Table D.5 "Symbol set and encoding" and Table D.6 "ZapfDingbats set and encoding", the PDF Association's sponsored copy, read with this repository's own `tpdf text` on its pages 887 to 891 | 2020, EC3 | 19 216 586 | `b0217fcea6f11bce566bcc059e97268bc496d68db64243ed1ebc17ef418899db` |
| The values of Symbol's names and of `space` | The Adobe Glyph List, `glyphlist.txt` in [adobe-type-tools/agl-aglfn](https://github.com/adobe-type-tools/agl-aglfn), table version 2.0 | `4036a9c` (2019-10-31) | 78 060 | `a3b2f61ced9f3644cc0d4ecde5c59df34ca286c689d9484a43a710a81c466789` |
| The values of ZapfDingbats' `a` names, `DINGBATS_UNENCODED` | The ITC Zapf Dingbats Glyph List, `zapfdingbats.txt` in the same repository, table version 2.0 | `4036a9c` (2019-10-31) | 3 879 | `f6394e3cb8a447e84a1dad75d4baaf2aa7f45dc104faf369f4720e1a774ef2dc` |

**The two tables were read twice.** Once in the text's reading order, a name
and the code after it, and once by the cells' positions on the page, each name
taken with the code beside it on its row; the two readings agree on all 189
Symbol and 188 ZapfDingbats pairs, and `encoding.rs`'s tests hold the source
table, keyed by code, to the second reading, keyed by name. Nothing of the
standard's text is reproduced: what was taken is the tables' facts — a code
and the glyph name the table gives it — and the standard's pictures of the
characters are not used.

**The values are the lists', never the tables' pictures.** Each name of the
two encodings has exactly one value in its list. The ITC list's fourteen names
Table D.6 gives no code (`a85` to `a96`, `a205`, `a206`) are kept with their
values for a `/Differences` array that names them.

Both lists carry Adobe's BSD licence — SPDX `BSD-3-Clause`, already on
`deny.toml`'s allowlist — and their values are compiled into the crate, which
is a binary redistribution, so the notice the lists carry is reproduced here
in full:

```
Copyright 2002-2019 Adobe (http://www.adobe.com/).

Redistribution and use in source and binary forms, with or
without modification, are permitted provided that the
following conditions are met:

Redistributions of source code must retain the above
copyright notice, this list of conditions and the following
disclaimer.

Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following
disclaimer in the documentation and/or other materials
provided with the distribution.

Neither the name of Adobe nor the names of its contributors
may be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND
CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### The `post` table's standard Macintosh order

Transcribed into `crates/tinker-pdf-font/src/sfnt.rs` (`MAC_STANDARD_NAMES`):
the 258 glyph names a `post` table of version 1.0 means by its glyphs and one
of version 2.0 or 2.5 by an index below 258, in their order. Nothing is
vendored; what was taken is the order's facts, an index and a name each.

| Table | Source | Revision | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `MAC_STANDARD_NAMES` | Apple's *TrueType Reference Manual*, chapter 6, "The `'post'` table", <https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6post.html>: its table of the standard order, read from the page's own HTML cells | as served on 2026-11-13 | 132 332 | `66261b47e2857758e2b585605c351146024e4be2ab59a100a33015ae79a5d69d` |

The rows were read as the page's index and name cells, the run from index 0,
`.notdef`, to index 257, `dcroat`, unbroken; no name appears twice in it, and
`sfnt.rs`'s tests hold the order's first and last names and several between.

### The symbolic standard fonts' advances

Transcribed into `crates/tinker-pdf-font/src/base14.rs` (`SYMBOL_ADVANCES`,
`DINGBATS_ADVANCES`), as the twelve text faces' advances there are, and not
vendored: each glyph name the two files' character metrics list and its
advance, `WX`, sorted by name — 190 rows from `Symbol.afm` and 202 from
`ZapfDingbats.afm`.

| Table | Source | Revision | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `Core14_AFMs.zip` | Adobe's Core 14 AFM files as Adobe published them at `partners.adobe.com/public/developer/en/pdf/Core14_AFMs.zip`, read through the Internet Archive's copy, <http://web.archive.org/web/20161003133536/http://partners.adobe.com/public/developer/en/pdf/Core14_AFMs.zip> | archived 2016-10-03 | 127 150 | `8c892c3c49553cfd2d2a27c4495b4bb12e2875115be7fd127ed3876df19d8654` |
| `SYMBOL_ADVANCES` | `Symbol.afm` in that archive | `Version 001.008`, created 1997-05-01 | 9 953 | `3d2128a820375a10de9bc8bf6cfb15ded482c01ca0f95cc0b3277f37ec8bde66` |
| `DINGBATS_ADVANCES` | `ZapfDingbats.afm` in that archive | `Version 002.000`, created 1997-05-01 | 9 752 | `a32565c90afd1b57a7008fc567b78d95cf1c22adff5e086094d666d88b039859` |

**The files' codes agree with Annex D.** Each file's encoded `C`/`N` pairs are
Table D.5's 189 and Table D.6's 188, code for code and name for name, as
`encoding.rs` holds them; `Symbol.afm` lists `apple` with no code, and
`ZapfDingbats.afm` encodes fourteen names Table D.6 does not, `a85` to `a96`,
`a205` and `a206`, at 128 to 141. Every name keeps its advance, so a
`/Differences` array that names one is measured by it.

The archive's `MustRead.html` lets the AFM files be used, copied and
distributed "for any purpose and without charge, with or without
modification, provided that all copyright notices are retained" and that they
are not distributed without it — SPDX `APAFML`, which is not on `deny.toml`'s
allowlist. So nothing of the files is vendored or reproduced: what was taken
is their facts, a glyph name and its advance, and the two notices they carry
are recorded here:

```
Copyright (c) 1985, 1987, 1989, 1990, 1997 Adobe Systems Incorporated. All rights reserved.
Copyright (c) 1985, 1987, 1988, 1989, 1997 Adobe Systems Incorporated. All Rights Reserved.
ITC Zapf Dingbats is a registered trademark of International Typeface Corporation.
```

## Test fixtures

`testdata/` holds PDFs written by mutool, copied from Tinker; see
[`testdata/README.md`](testdata/README.md). They are inputs to tests and are
not redistributed in any built artefact.

`crates/tinker-pdf-crypto/tests/data/cavp/` holds NIST CAVP known-answer
vectors for RSA and ECDSA signature verification, for RSA signature
generation, for Triple DES, for AES-128 and AES-256 in CBC mode, and for
SHA-224, SHA-256, SHA-512/224 and SHA-512/256, from the DSS, block-cipher and
secure-hashing test-vector archives at csrc.nist.gov (the AES files are
AESAVS's, from `aes/KAT_AES.zip`, `aes/aesmmt.zip` and `aes/aesmct.zip`; the
hashing ones are from `shs/shabytetestvectors.zip`, its byte-oriented SHAVS
files). NIST publications are works of the United States Government and carry
no copyright, so there is no licence to reproduce. Each file's own header
comment records the archive it came from, the date it was fetched, the
SHA-256 of that archive, the SHA-256 of the file inside it, and what was
taken — for the two ECDSA files, which curve groups were dropped and why; for
the seven Triple DES files, the twelve AES files, the twelve SHA-2 files and
the four signature-generation files, that nothing was dropped at all. They
are `cargo test` inputs, compiled in only under `#[cfg(test)]` or into
`tests/`, and are not in any built artefact.

The four signature-generation files — `rsa_siggen15.rsp`,
`rsa_siggen15_truncated.rsp`, `rsa_siggen_pss.rsp` and
`rsa_siggen_pss_truncated.rsp` — are `SigGen15_186-3.txt`,
`SigGen15_186-3_TruncatedSHAs.txt`, `SigGenPSS_186-3.txt` and
`SigGenPSS_186-3_TruncatedSHAs.txt` from `dss/186-3rsatestvectors.zip`,
fetched on 13 November 2026, SHA-256
`8405aeb3572a4f98ed4b1a3ccb3f2f49e725462dd28ec4759d6a15d88855d19c` as
served. The archive's `ReadmeRSA.txt` says its `.txt` files are the `.rsp`
files of the same names with the private exponent `d` added for testing (and,
for PSS, each signature's salt), which is why the `.txt` ones were taken: a
signature-generation vector without its private key is a verification vector.
Each member is CRLF in the archive, normalised to LF here, and its header
records the member's own SHA-256; `crates/tinker-pdf-crypto/tests/rsa_sign.rs`
restores the CRLF and holds each committed body to that SHA-256.

`crates/tinker-pdf-crypto/tests/data/wycheproof/` holds five of Project
Wycheproof's test-vector files — `rsa_pkcs1_1024_sig_gen_test.json`,
`rsa_pkcs1_1536_sig_gen_test.json`, `rsa_pkcs1_2048_sig_gen_test.json`,
`rsa_pkcs1_3072_sig_gen_test.json` and `rsa_pkcs1_4096_sig_gen_test.json`, its
RSASSA-PKCS1-v1_5 signature-generation vectors, each group's private key as
PKCS#8 beside the signatures it makes — and the project's `LICENSE`, the
Apache License 2.0 under which it publishes them, which `deny.toml` admits
(ruling 18). The project ships no `NOTICE` file. They were fetched on 13
November 2026 from `https://github.com/C2SP/wycheproof` at commit
`65ca494727a52944c204441c860b039e6786b99b`, from `testvectors_v1/`, and are
committed byte for byte as served, which `.gitattributes` keeps (`-text`):
nothing in them is changed. JSON carries no comment for a header, so their
SHA-256s are recorded here and `tests/rsa_sign.rs` holds each file to its own:

| File | SHA-256 |
| --- | --- |
| `rsa_pkcs1_1024_sig_gen_test.json` | `d29bb1d43016e8932937554291e997dc509455373b0d3cfe89ebffaee80ec9cd` |
| `rsa_pkcs1_1536_sig_gen_test.json` | `251da3f00f11cba07f8e89c94363e25ea16ef4b35aaa270063e4f763c283a8bd` |
| `rsa_pkcs1_2048_sig_gen_test.json` | `587b3d27d3429f2118cb02818da4d08eb3f36f50c747939eb550fae4337ccbf0` |
| `rsa_pkcs1_3072_sig_gen_test.json` | `45153219d486fd135d35aa968a957a0c015c7829e8dc59bea5f87e6c30912677` |
| `rsa_pkcs1_4096_sig_gen_test.json` | `f13eadbec6c45291cb33e6b2fa0a0c2b862d0bd2eaec29f930d3b78067cd48c7` |
| `LICENSE` | `58d1e17ffe5109a7ae296caafcadfdbe6a7d176f0bc4ab01e12a689b0499d8bd` |

Like the CAVP files they are `cargo test` inputs only and reach no built
artefact.

`crates/tinker-pdf-crypto/tests/data/pkcs1/pss-vect.txt` is RSA Laboratories'
PKCS #1 v2.1 RSASSA-PSS test vectors (`pkcs-1v2-1d2-vec.zip`), which RSA no
longer serves; it was fetched on 2 October 2026 from the verbatim mirror
pyca/cryptography keeps at
`https://raw.githubusercontent.com/pyca/cryptography/main/vectors/cryptography_vectors/asymmetric/RSA/pkcs-1v2-1d2-vec/pss-vect.txt`,
SHA-256 `20a90aa5d8506b3251b5790c860df0673329cf9f4fc3e36c11a6cfcdc7258299` as
served (CRLF line endings, which `.gitattributes` normalises here). The file
carries no licence of its own; pyca/cryptography distributes its vector
collection under `Apache-2.0 OR BSD-3-Clause`. Its header comment records the
same facts, and like the CAVP files it is a `cargo test` input compiled in
only under `#[cfg(test)]`. `rsa_sigver_pss.rsp` beside the other CAVP files
came from the same `186-2rsatestvectors.zip` as `rsa_sigver15.rsp`.

`crates/tinker-pdf-crypto/tests/data/pkcs1/pkcs1v15crypt-vectors.txt` is the
same archive's RSAES-PKCS1-v1_5 encryption vectors: fifteen keys, twenty
messages each, every one printed with the padding it was encrypted under. It
was fetched on 2 October 2026 from the same mirror, at
`https://raw.githubusercontent.com/pyca/cryptography/main/vectors/cryptography_vectors/asymmetric/RSA/pkcs1v15crypt-vectors.txt`,
SHA-256 `56489d946ad17b0b043812a06294e282d2b7ce095fd3f5899a7e8b60eaea7cba` as
served (CRLF, normalised here), under the same licence terms and with the same
header comment; a `cargo test` input only.

`crates/tinker-pdf-crypto/tests/data/openssl/pss-mgf1.txt` is the output of
**OpenSSL 3.0.13**, run once on 3 October 2026 through `pss-mgf1.py` beside it
and committed: one fresh 2048-bit public key and four RSASSA-PSS signatures
whose MGF1 hash differs from the message hash, which neither published set
above carries. The private key was not kept. Its header records the command;
like the rest it is a `cargo test` input only, and OpenSSL supplied the bytes
and adjudicates nothing (ruling 13).

These sit under `tests/data/` rather than `crates/<crate>/data/` because they
are neither vendored *into* the engine nor redistributed by it; `cargo xtask
vendor`'s allowlist governs the latter, and this is the former.

`crates/tinker-pdf/tests/signature_support/` holds the output of **OpenSSL
3.5.5 (27 Jan 2026)**, run once on this machine and committed — which is the
half of ruling 13 that permits a third-party program to *supply data* and
never to adjudicate one. Three artefacts, and none of them was in this file
before the third arrived:

- `certificates.tsv`, the expected subject, issuer, validity, SPKI digest and
  serial for seventeen certificates the fetched corpora carry, produced
  28 August 2026. Its own header records the commands.
- `pubsec_support/pubsec-rc4-128.pdf` and `content-key.bin` (7.6.5's
  public-key security handler), sealed 28 August 2026; `tests/pubsec.rs`
  states which half of that fixture is interop and which half is one author
  agreeing with themselves.
- `ecdsa-p256.pdf`, `ecdsa-p384.pdf` and the two `-root.der` anchors, built
  14 September 2026 by `ecdsa-fixtures.py` and OpenSSL: two throwaway
  elliptic-curve key pairs, two certificate chains, and two detached CMS
  `SignedData` blobs signed with ECDSA. They exist because **no signature in
  any fetched corpus uses ECDSA**, so the verdict path's P-256 and P-384 arms
  had nothing real to be held to; see
  [`crates/tinker-pdf/tests/signature_support/README.md`](crates/tinker-pdf/tests/signature_support/README.md).
- `rsa-pss.pdf` and `rsa-pss-root.der`, built 2 October 2026 by
  `signature-fixtures.py` and **OpenSSL 3.0.13 (30 Jan 2024)** — a different
  OpenSSL from the three above, because it is the one on the machine that
  built them: an RSASSA-PSS-signed CMS under a PSS-restricted key and a root
  that signs certificates with PSS, because no corpus signature uses PSS.
- `no-signed-attributes.pdf` and its root, built the same day the same way:
  a detached signer with no signed attributes (`cms -sign -noattr`), the
  shape the corpus has one of.
- `pkcs7-sha1.pdf`, `pkcs7-sha1-no-attributes.pdf` and their roots, the same
  day the same way: ISO 32000-1 12.8.3.3.1's `adbe.pkcs7.sha1`, whose CMS
  encapsulates the document's SHA-1 (`cms -sign -nodetach`), with and without
  signed attributes, because the corpus's one such file never reaches a parser.
- `cades-general-names.pdf` and its root, the same day the same way: a CAdES
  signature (`cms -sign -cades`) whose signer certificate and
  `signingCertificateV2` carry RFC 5280 `GeneralNames` of eight kinds.
- `signature-timestamp.pdf` and its two roots, the same day: a signature
  countersigned by an RFC 3161 token from OpenSSL's own timestamping
  authority (`openssl ts -reply`), spliced into its unsigned attributes.
- `document-timestamp.pdf`, `engine-timestamp-token.der` and their two
  authorities' roots, the same day: ISO 32000-2 12.8.5 document timestamps,
  the second a token over the digest of a file this engine wrote.
- `no-signed-attributes-crl.der` and `-ocsp.der`, the same day: a CRL and an
  OCSP response OpenSSL issued for that fixture's signer, the host-supplied
  material a document security store is written from.

The keys and certificates are generated for the fixtures and belong to nobody;
there is no licence on any of it. Nothing re-runs OpenSSL — `cargo xtask
oracles` refuses a test that tries — and these are `cargo test` inputs that
reach no built artefact.

The seven Triple DES files were added 15 September 2026 with the `des-ede3-cbc`
content cipher, and they are **committed rather than fetched**, deliberately.
This repository commits small vector sets and fetches large corpora, and the
rule that decides between them is that a check which quietly succeeds when its
data is missing is worse than no check. These total 71 KB — smaller than the
ECDSA `SigVer` file already beside them and a fifteenth of the RSA one — so
committing them costs little and makes the gate unconditional: there is no
`SKIPPED` path, because there is nothing to skip. `TCBCvartext`, `TCBCvarkey`,
`TCBCsubtab`, `TCBCpermop` and `TCBCinvperm` come from `KAT_TDES.zip`, and
`TCBCMMT3` and `TCBCMMT2` from `tdesmmt.zip`, both under
`https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Algorithm-Validation-Program/documents/des/`.
The CBC-mode files are taken in preference to the ECB ones because CBC is what
a CMS envelope uses, and every KAT in them is single-block under a zero IV, so
they exercise the bare block cipher as well as the mode. The two `MMT` files
are the multi-block ones, and they are what the KATs cannot be: `TCBCMMT3` is
the only file whose three keys differ, so it is the only one that can see the
order of EDE3's sub-keys, and `TCBCMMT2` is the only published answer keying
option 2 has at all. Both were chosen by a counted-injection campaign rather
than by taste — the sub-key order and the 16-byte key bundle were each caught
by exactly nothing until the file that sees them was committed.

Each of the seven was checked back against its archive when it was committed:
re-fetching both zips, hashing them, and comparing each committed file's body,
after the LF normalisation `.gitattributes` applies to the whole tree, against
the member inside — all seven are byte-for-byte the archive, and the SHA-256s
their headers pin are the SHA-256s the archives yield.

**The tables those vectors adjudicate** are from **FIPS 46-3** (reaffirmed 25
October 1999, withdrawn 19 May 2005), the archived PDF at
`https://csrc.nist.gov/files/pubs/fips/46-3/final/docs/fips46-3.pdf`, SHA-256
`38dc009ca59d391814328fbbf3df0dfe30c69e75dc22b280efd807621e0244b1` — fetched
and hashed again on 15 September 2026, and it is that document. Also a United
States Government work and also uncopyrighted; the document itself is not
committed, only the eight S-boxes and six permutation tables it specifies,
which are the algorithm and not the text.

The vector files sit under `tests/data/` rather than `crates/<crate>/data/`
because they are neither vendored *into* the engine nor redistributed by it;
`cargo xtask vendor`'s allowlist governs the latter, and this is the former.
`crates/tinker-pdf-filters/tests/jxr/*.jxr` are JPEG XR encodings of rasters
this repository authors, produced by the Windows Imaging Component codec
through WPF's `WmpBitmapEncoder` on Windows 11 Pro build 10.0.26200.0, 30
August 2026; see
[`crates/tinker-pdf-filters/tests/jxr/README.md`](crates/tinker-pdf-filters/tests/jxr/README.md).
The *content* of every one of them — a ramp, a gradient, a checkerboard, a
rectangle and a diagonal — is generated by integer arithmetic in
`crates/tinker-pdf-filters/tests/jxr_fixtures.rs`, so these are this
repository's own images through a third party's encoder, which is the same
reading under which `fuzz/corpus/jpx` holds `opj_compress` output of our own
32 x 32 images. ITU-T T.832's conformance bitstreams are **not** here and are
not admissible: they are not freely licensed. They are inputs to tests and are
not redistributed in any built artefact.

## What is deliberately not here

**No VP8 test vectors.** The WebM project's
[`webmproject/vp8-test-vectors`](https://github.com/webmproject/vp8-test-vectors)
— 61 IVF files and the MD5 of every frame the reference decoder makes of each,
which the lossy WebP decoder is held to — carries no licence file and no
licence statement, and material with no stated terms is not redistributable.
So it is fetched rather than committed:
`crates/tinker-pdf-filters/tests/vp8-vectors/fetch.sh` fetches commit
`8afcf0579a9d5221ff892dd197af21ac3d56962d` (2013-06-06, the repository's last)
into `target/`, and checks each of the 122 files it reads against the SHA-256
recorded in `SHA256SUMS` beside the script on 2026-10-02. The script and the
test that reads what it fetched run locally, and nothing of the vectors
reaches the tree or a built artefact.

No typefaces beyond the twelve above. Symbol and ZapfDingbats — the two of the
standard 14 that are not text faces — have no Liberation equivalent, and
substituting a text face for a symbolic font draws confidently wrong glyphs,
which `FontProvider::substitute` names as the reason declining is a legitimate
answer. Nothing reads a font directory either: that is an operating-system
dependency, and `wasm32-unknown-unknown` has no filesystem at all. A host with
faces of its own still supplies them through `FontProvider`, which remains the
seam whether the feature is on or off.
**No ICC profile file is vendored: the ICC's own stay out (NG-03), and the
engine's sRGB profile (RC-19) is computed instead.** This is the second
decision this file made rather than recorded. `docs/design/pdfa.md`'s writer
profile needs an output intent, an output intent needs an ICC destination
profile, and the obvious convenience is to vendor sRGB and default to it. The
gate at the top of this file decides the vendoring, on the licence and on
nothing else:

- **the ICC's own sRGB profiles**, the ones every other producer embeds, carry
  the International Color Consortium's bespoke permission notice. It is
  permissive in substance - copy, distribute, embed, sell, without restriction
  - and it is **not an SPDX-identified licence**. `cargo xtask vendor`
  requires every vendored tree to declare an identifier `deny.toml` already
  allows, and there is no identifier to declare. It fails the gate at the
  first requirement rather than at the allowlist;
- **a third party's CC0 regeneration** would clear the gate on the licence and
  is a different object: one person's rebuild of the numbers, from a personal
  repository rather than the standards body that owns them. Everything else in
  the table above is a *published fact about a file format* - Adobe's own CMap
  resources, the Unicode Character Database, the conformance suites. A colour
  profile is not that. It is a characterisation of a particular device, and
  which device an archival document's colours are *for* is a statement about
  the caller's document.

What the engine carries instead is computed, not vendored:
`crates/tinker-pdf-color/build.rs` writes an sRGB profile of its own from IEC
61966-2-1's published primaries, white point and transfer function and the
adaptation ICC.1 publishes, when the engine is built
(`docs/design/icc.md`, RC-19), and the facade hands it out as
`tinker_pdf::SRGB_PROFILE`. No file of anyone else's is read to make it, so
there is nothing here to list: the numbers are a standard's published facts,
as the CMap resources are a format's. It is still not a default, for the
second bullet's reason. So `ArchivalProfile::destination_profile` is a
mandatory `Vec<u8>` with no `Option` around it, and the type's own
documentation says why; a caller who wants sRGB states `SRGB_PROFILE` there.
It is the same answer, for the same kind of reason, that the paragraph above
gives about typefaces: this engine does not decide on a caller's behalf what
their file is made of.
