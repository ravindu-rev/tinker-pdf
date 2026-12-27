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
| `crates/tinker-pdf-font/data/agl` | The Adobe Glyph List, `glyphlist.txt` from [adobe-type-tools/agl-aglfn](https://github.com/adobe-type-tools/agl-aglfn) at `4036a9c` (2019-10-31), table version 2.0 | `BSD-3-Clause` |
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
| `crates/tinker-pdf-xml/data/encoding-indexes` | The WHATWG Encoding Standard's indexes, single-byte and multi-byte, and its label table, from [whatwg/encoding](https://github.com/whatwg/encoding) at `a985b62` (2026-05-21) | `BSD-3-Clause` |
| `crates/tinker-pdf-xml/data/encoding-tests` | The Encoding Standard's tests of the legacy multi-byte decoders, `encoding/legacy-mb-*` of [web-platform-tests/wpt](https://github.com/web-platform-tests/wpt) at `632168c` (2026-12-26) | `BSD-3-Clause` |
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
| `crates/tinker-pdf-unicode/data/mathml-operators` | MathML's operator dictionary, the `operator-dictionary` entries of `unicode.xml` from [w3c/xml-entities](https://github.com/w3c/xml-entities) at `efed20d` (2026-09-28, fetched 2026-12-22) | `W3C` |
| `crates/tinker-pdf-font-cjk-jp/data/source-han-sans` | [adobe-fonts/source-han-sans](https://github.com/adobe-fonts/source-han-sans), release `2.005R` (2025-06-18), `SubsetOTF/JP/SourceHanSansJP-Regular.otf`, made WOFF2 by Debian's `woff2` 1.0.2-2 | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-cn/data/source-han-sans` | The same release, `SubsetOTF/CN/SourceHanSansCN-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-tw/data/source-han-sans` | The same release, `SubsetOTF/TW/SourceHanSansTW-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-cjk-kr/data/source-han-sans` | The same release, `SubsetOTF/KR/SourceHanSansKR-Regular.otf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-scripts/data/noto` | [notofonts/notofonts.github.io](https://github.com/notofonts/notofonts.github.io) at `3460ae9` (2026-11-13), the Regular of each family that draws one of UAX #31's Recommended Scripts, `fonts/<Family>/unhinted/ttf/<Family>-Regular.ttf`, made WOFF2 by Debian's `woff2` 1.0.2-2 | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-scripts-limited/data/noto` | The same commit, the Regular of each family that draws one of its Limited Use Scripts, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-scripts-historic/data/noto` | The same commit, the Regular of each family that draws one of its Excluded Scripts, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-emoji/data/noto-emoji` | [google/fonts](https://github.com/google/fonts) at `29b4ec6` (2026-11-13), `ofl/notoemoji/NotoEmoji[wght].ttf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-math/data/noto` | notofonts.github.io at `3460ae9`, `fonts/NotoSansMath/unhinted/ttf/NotoSansMath-Regular.ttf`, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-music/data/noto` | notofonts.github.io at `3460ae9`, the Regular of Noto Music and of Noto Znamenny Musical Notation, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-font-fallback-symbols/data/noto` | notofonts.github.io at `3460ae9`, the Regular of each of the five symbol families, made WOFF2 by the same encoder | `OFL-1.1` |
| `crates/tinker-pdf-cos/data/grammar` | The PDF Association's Arlington PDF Model, `tsv/1.0` to `tsv/2.0` of [pdf-association/arlington-pdf-model](https://github.com/pdf-association/arlington-pdf-model) at `0983c7d` (2026-12-20) | `Apache-2.0` |
| `crates/tinker-pdf-content/data/cldr` | CLDR's `Latin-ASCII` transform, `common/transforms/Latin-ASCII.xml` from [unicode-org/cldr](https://github.com/unicode-org/cldr) at tag `release-49`, commit `96e54b2` (2026-10-21) | `Unicode-3.0` |
| `crates/tinker-pdf-css/data/quotes` | The quotation marks of each locale, cut from the `delimiters` of [CLDR 49](https://www.unicode.org/Public/cldr/49/), the same release | `Unicode-3.0` |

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

### `crates/tinker-pdf-font/data/agl`

The Adobe Glyph List: 4 281 glyph names, each with the Unicode scalar value it
stands for, or for 81 of them the sequence. 9.10.2 sends a reader to it for the
text of a simple font's code whose glyph `/Differences` names, 9.6.5.4 for the
glyph such a code draws of a TrueType program, and ISO 19005-2 6.2.11.6 and
ISO 14289-1 7.21.6 judge a font's names by it.

`crates/tinker-pdf-font/src/agl.rs` reads the published file where it stands.
Nothing in it is edited, its copyright notice among its comments, and its
SHA-256 is the one the symbolic encodings' values below were read from:

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `glyphlist.txt` | 78 060 | `a3b2f61ced9f3644cc0d4ecde5c59df34ca286c689d9484a43a710a81c466789` |

The repository's other lists are not vendored: `aglfn.txt` is the subset
recommended for new fonts, whose names are all on this one, and
`zapfdingbats.txt` is transcribed (*The symbolic standard fonts' encodings and
their glyph lists*, below, which reproduces the notice both lists carry).
Upstream's `LICENSE.md` is beside the data at
`crates/tinker-pdf-font/data/agl/LICENSE.md`.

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

### `crates/tinker-pdf-font-fallback-*/data`

The fallback faces [docs/design/fallback-faces.md](docs/design/fallback-faces.md)
names for every script, emoji, mathematics, music and symbols: the faces
`tinker-pdf-font`'s seven fallback groups draw a character with, each group a
feature and the only data of a crate of its own —
`tinker-pdf-font-fallback-scripts`, `-scripts-limited` and `-scripts-historic`
for UAX #31's Recommended, Limited Use and Excluded Scripts, and
`tinker-pdf-font-fallback-emoji`, `-math`, `-music` and `-symbols` for the
classes. They are exactly the faces FT-02.2's census priced and its `group`
rows count, each group's every candidate but, of the two mathematics
candidates, Noto Sans Math alone, the one the census's rule chooses; STIX Two
Math is not vendored. Noto Sans Math is also the face the tests of the `MATH`
table's reader and of the MathML layout are computed from
(`docs/design/mathml.md`), read from this crate's data in every build. Their bytes, as published and as WOFF2, are the
census's `storage` rows, and what each group adds to a build its `group` row
(`crates/tinker-pdf/tests/fallback_coverage.tsv`, ruling 16).

Each face is stored in WOFF2 as its published file's stem with `.woff2`, in
its group's crate, under `data/noto/` — or `data/noto-emoji/` for Noto Emoji —
beside the licence it travels with:

| File | Crate | What it is |
| --- | --- | --- |
| `NotoSansArabic-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Arabic: `fonts/NotoSansArabic/unhinted/ttf/NotoSansArabic-Regular.ttf`, as WOFF2 |
| `NotoSansArmenian-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Armenian: `fonts/NotoSansArmenian/unhinted/ttf/NotoSansArmenian-Regular.ttf`, as WOFF2 |
| `NotoSansBengali-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Bengali: `fonts/NotoSansBengali/unhinted/ttf/NotoSansBengali-Regular.ttf`, as WOFF2 |
| `NotoSans-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans: `fonts/NotoSans/unhinted/ttf/NotoSans-Regular.ttf`, as WOFF2 |
| `NotoSansDevanagari-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Devanagari: `fonts/NotoSansDevanagari/unhinted/ttf/NotoSansDevanagari-Regular.ttf`, as WOFF2 |
| `NotoSansEthiopic-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Ethiopic: `fonts/NotoSansEthiopic/unhinted/ttf/NotoSansEthiopic-Regular.ttf`, as WOFF2 |
| `NotoSansGeorgian-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Georgian: `fonts/NotoSansGeorgian/unhinted/ttf/NotoSansGeorgian-Regular.ttf`, as WOFF2 |
| `NotoSansGujarati-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Gujarati: `fonts/NotoSansGujarati/unhinted/ttf/NotoSansGujarati-Regular.ttf`, as WOFF2 |
| `NotoSansGurmukhi-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Gurmukhi: `fonts/NotoSansGurmukhi/unhinted/ttf/NotoSansGurmukhi-Regular.ttf`, as WOFF2 |
| `NotoSansHebrew-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Hebrew: `fonts/NotoSansHebrew/unhinted/ttf/NotoSansHebrew-Regular.ttf`, as WOFF2 |
| `NotoSansKannada-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Kannada: `fonts/NotoSansKannada/unhinted/ttf/NotoSansKannada-Regular.ttf`, as WOFF2 |
| `NotoSansKhmer-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Khmer: `fonts/NotoSansKhmer/unhinted/ttf/NotoSansKhmer-Regular.ttf`, as WOFF2 |
| `NotoSansLao-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Lao: `fonts/NotoSansLao/unhinted/ttf/NotoSansLao-Regular.ttf`, as WOFF2 |
| `NotoSansMalayalam-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Malayalam: `fonts/NotoSansMalayalam/unhinted/ttf/NotoSansMalayalam-Regular.ttf`, as WOFF2 |
| `NotoSansMyanmar-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Myanmar: `fonts/NotoSansMyanmar/unhinted/ttf/NotoSansMyanmar-Regular.ttf`, as WOFF2 |
| `NotoSansOriya-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Oriya: `fonts/NotoSansOriya/unhinted/ttf/NotoSansOriya-Regular.ttf`, as WOFF2 |
| `NotoSansSinhala-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Sinhala: `fonts/NotoSansSinhala/unhinted/ttf/NotoSansSinhala-Regular.ttf`, as WOFF2 |
| `NotoSansTamil-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Tamil: `fonts/NotoSansTamil/unhinted/ttf/NotoSansTamil-Regular.ttf`, as WOFF2 |
| `NotoSansTelugu-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Telugu: `fonts/NotoSansTelugu/unhinted/ttf/NotoSansTelugu-Regular.ttf`, as WOFF2 |
| `NotoSansThaana-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Thaana: `fonts/NotoSansThaana/unhinted/ttf/NotoSansThaana-Regular.ttf`, as WOFF2 |
| `NotoSansThai-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Sans Thai: `fonts/NotoSansThai/unhinted/ttf/NotoSansThai-Regular.ttf`, as WOFF2 |
| `NotoSerifTibetan-Regular.woff2` | `tinker-pdf-font-fallback-scripts` | Noto Serif Tibetan: `fonts/NotoSerifTibetan/unhinted/ttf/NotoSerifTibetan-Regular.ttf`, as WOFF2 |
| `NotoSansAdlam-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Adlam: `fonts/NotoSansAdlam/unhinted/ttf/NotoSansAdlam-Regular.ttf`, as WOFF2 |
| `NotoSansBalinese-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Balinese: `fonts/NotoSansBalinese/unhinted/ttf/NotoSansBalinese-Regular.ttf`, as WOFF2 |
| `NotoSansBamum-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Bamum: `fonts/NotoSansBamum/unhinted/ttf/NotoSansBamum-Regular.ttf`, as WOFF2 |
| `NotoSansBatak-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Batak: `fonts/NotoSansBatak/unhinted/ttf/NotoSansBatak-Regular.ttf`, as WOFF2 |
| `NotoSansChakma-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Chakma: `fonts/NotoSansChakma/unhinted/ttf/NotoSansChakma-Regular.ttf`, as WOFF2 |
| `NotoSansCanadianAboriginal-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Canadian Aboriginal: `fonts/NotoSansCanadianAboriginal/unhinted/ttf/NotoSansCanadianAboriginal-Regular.ttf`, as WOFF2 |
| `NotoSansCham-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Cham: `fonts/NotoSansCham/unhinted/ttf/NotoSansCham-Regular.ttf`, as WOFF2 |
| `NotoSansCherokee-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Cherokee: `fonts/NotoSansCherokee/unhinted/ttf/NotoSansCherokee-Regular.ttf`, as WOFF2 |
| `NotoSerifNPHmong-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Serif NP Hmong: `fonts/NotoSerifNPHmong/unhinted/ttf/NotoSerifNPHmong-Regular.ttf`, as WOFF2 |
| `NotoSansJavanese-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Javanese: `fonts/NotoSansJavanese/unhinted/ttf/NotoSansJavanese-Regular.ttf`, as WOFF2 |
| `NotoSansKayahLi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Kayah Li: `fonts/NotoSansKayahLi/unhinted/ttf/NotoSansKayahLi-Regular.ttf`, as WOFF2 |
| `NotoSansTaiTham-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Tai Tham: `fonts/NotoSansTaiTham/unhinted/ttf/NotoSansTaiTham-Regular.ttf`, as WOFF2 |
| `NotoSansLepcha-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Lepcha: `fonts/NotoSansLepcha/unhinted/ttf/NotoSansLepcha-Regular.ttf`, as WOFF2 |
| `NotoSansLimbu-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Limbu: `fonts/NotoSansLimbu/unhinted/ttf/NotoSansLimbu-Regular.ttf`, as WOFF2 |
| `NotoSansLisu-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Lisu: `fonts/NotoSansLisu/unhinted/ttf/NotoSansLisu-Regular.ttf`, as WOFF2 |
| `NotoSansMandaic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Mandaic: `fonts/NotoSansMandaic/unhinted/ttf/NotoSansMandaic-Regular.ttf`, as WOFF2 |
| `NotoSansMeeteiMayek-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Meetei Mayek: `fonts/NotoSansMeeteiMayek/unhinted/ttf/NotoSansMeeteiMayek-Regular.ttf`, as WOFF2 |
| `NotoSansNewa-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Newa: `fonts/NotoSansNewa/unhinted/ttf/NotoSansNewa-Regular.ttf`, as WOFF2 |
| `NotoSansNKo-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans NKo: `fonts/NotoSansNKo/unhinted/ttf/NotoSansNKo-Regular.ttf`, as WOFF2 |
| `NotoSansOlChiki-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Ol Chiki: `fonts/NotoSansOlChiki/unhinted/ttf/NotoSansOlChiki-Regular.ttf`, as WOFF2 |
| `NotoSansOsage-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Osage: `fonts/NotoSansOsage/unhinted/ttf/NotoSansOsage-Regular.ttf`, as WOFF2 |
| `NotoSansMiao-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Miao: `fonts/NotoSansMiao/unhinted/ttf/NotoSansMiao-Regular.ttf`, as WOFF2 |
| `NotoSansHanifiRohingya-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Hanifi Rohingya: `fonts/NotoSansHanifiRohingya/unhinted/ttf/NotoSansHanifiRohingya-Regular.ttf`, as WOFF2 |
| `NotoSansSaurashtra-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Saurashtra: `fonts/NotoSansSaurashtra/unhinted/ttf/NotoSansSaurashtra-Regular.ttf`, as WOFF2 |
| `NotoSansSundanese-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Sundanese: `fonts/NotoSansSundanese/unhinted/ttf/NotoSansSundanese-Regular.ttf`, as WOFF2 |
| `NotoSansSylotiNagri-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Syloti Nagri: `fonts/NotoSansSylotiNagri/unhinted/ttf/NotoSansSylotiNagri-Regular.ttf`, as WOFF2 |
| `NotoSansSyriac-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Syriac: `fonts/NotoSansSyriac/unhinted/ttf/NotoSansSyriac-Regular.ttf`, as WOFF2 |
| `NotoSansTaiLe-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Tai Le: `fonts/NotoSansTaiLe/unhinted/ttf/NotoSansTaiLe-Regular.ttf`, as WOFF2 |
| `NotoSansNewTaiLue-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans New Tai Lue: `fonts/NotoSansNewTaiLue/unhinted/ttf/NotoSansNewTaiLue-Regular.ttf`, as WOFF2 |
| `NotoSansTaiViet-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Tai Viet: `fonts/NotoSansTaiViet/unhinted/ttf/NotoSansTaiViet-Regular.ttf`, as WOFF2 |
| `NotoSansTifinagh-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Tifinagh: `fonts/NotoSansTifinagh/unhinted/ttf/NotoSansTifinagh-Regular.ttf`, as WOFF2 |
| `NotoSansVai-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Vai: `fonts/NotoSansVai/unhinted/ttf/NotoSansVai-Regular.ttf`, as WOFF2 |
| `NotoSansWancho-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Wancho: `fonts/NotoSansWancho/unhinted/ttf/NotoSansWancho-Regular.ttf`, as WOFF2 |
| `NotoSansYi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-limited` | Noto Sans Yi: `fonts/NotoSansYi/unhinted/ttf/NotoSansYi-Regular.ttf`, as WOFF2 |
| `NotoSansCaucasianAlbanian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Caucasian Albanian: `fonts/NotoSansCaucasianAlbanian/unhinted/ttf/NotoSansCaucasianAlbanian-Regular.ttf`, as WOFF2 |
| `NotoSerifAhom-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Ahom: `fonts/NotoSerifAhom/unhinted/ttf/NotoSerifAhom-Regular.ttf`, as WOFF2 |
| `NotoSansImperialAramaic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Imperial Aramaic: `fonts/NotoSansImperialAramaic/unhinted/ttf/NotoSansImperialAramaic-Regular.ttf`, as WOFF2 |
| `NotoSansAvestan-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Avestan: `fonts/NotoSansAvestan/unhinted/ttf/NotoSansAvestan-Regular.ttf`, as WOFF2 |
| `NotoSansBassaVah-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Bassa Vah: `fonts/NotoSansBassaVah/unhinted/ttf/NotoSansBassaVah-Regular.ttf`, as WOFF2 |
| `NotoSansBhaiksuki-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Bhaiksuki: `fonts/NotoSansBhaiksuki/unhinted/ttf/NotoSansBhaiksuki-Regular.ttf`, as WOFF2 |
| `NotoSansBrahmi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Brahmi: `fonts/NotoSansBrahmi/unhinted/ttf/NotoSansBrahmi-Regular.ttf`, as WOFF2 |
| `NotoSansBuginese-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Buginese: `fonts/NotoSansBuginese/unhinted/ttf/NotoSansBuginese-Regular.ttf`, as WOFF2 |
| `NotoSansBuhid-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Buhid: `fonts/NotoSansBuhid/unhinted/ttf/NotoSansBuhid-Regular.ttf`, as WOFF2 |
| `NotoSansCarian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Carian: `fonts/NotoSansCarian/unhinted/ttf/NotoSansCarian-Regular.ttf`, as WOFF2 |
| `NotoSansChorasmian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Chorasmian: `fonts/NotoSansChorasmian/unhinted/ttf/NotoSansChorasmian-Regular.ttf`, as WOFF2 |
| `NotoSansCoptic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Coptic: `fonts/NotoSansCoptic/unhinted/ttf/NotoSansCoptic-Regular.ttf`, as WOFF2 |
| `NotoSansCyproMinoan-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Cypro Minoan: `fonts/NotoSansCyproMinoan/unhinted/ttf/NotoSansCyproMinoan-Regular.ttf`, as WOFF2 |
| `NotoSansCypriot-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Cypriot: `fonts/NotoSansCypriot/unhinted/ttf/NotoSansCypriot-Regular.ttf`, as WOFF2 |
| `NotoSerifDivesAkuru-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Dives Akuru: `fonts/NotoSerifDivesAkuru/unhinted/ttf/NotoSerifDivesAkuru-Regular.ttf`, as WOFF2 |
| `NotoSerifDogra-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Dogra: `fonts/NotoSerifDogra/unhinted/ttf/NotoSerifDogra-Regular.ttf`, as WOFF2 |
| `NotoSansDeseret-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Deseret: `fonts/NotoSansDeseret/unhinted/ttf/NotoSansDeseret-Regular.ttf`, as WOFF2 |
| `NotoSansDuployan-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Duployan: `fonts/NotoSansDuployan/unhinted/ttf/NotoSansDuployan-Regular.ttf`, as WOFF2 |
| `NotoSansEgyptianHieroglyphs-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Egyptian Hieroglyphs: `fonts/NotoSansEgyptianHieroglyphs/unhinted/ttf/NotoSansEgyptianHieroglyphs-Regular.ttf`, as WOFF2 |
| `NotoSansElbasan-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Elbasan: `fonts/NotoSansElbasan/unhinted/ttf/NotoSansElbasan-Regular.ttf`, as WOFF2 |
| `NotoSansElymaic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Elymaic: `fonts/NotoSansElymaic/unhinted/ttf/NotoSansElymaic-Regular.ttf`, as WOFF2 |
| `NotoSansGlagolitic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Glagolitic: `fonts/NotoSansGlagolitic/unhinted/ttf/NotoSansGlagolitic-Regular.ttf`, as WOFF2 |
| `NotoSansGunjalaGondi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Gunjala Gondi: `fonts/NotoSansGunjalaGondi/unhinted/ttf/NotoSansGunjalaGondi-Regular.ttf`, as WOFF2 |
| `NotoSansMasaramGondi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Masaram Gondi: `fonts/NotoSansMasaramGondi/unhinted/ttf/NotoSansMasaramGondi-Regular.ttf`, as WOFF2 |
| `NotoSansGothic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Gothic: `fonts/NotoSansGothic/unhinted/ttf/NotoSansGothic-Regular.ttf`, as WOFF2 |
| `NotoSansGrantha-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Grantha: `fonts/NotoSansGrantha/unhinted/ttf/NotoSansGrantha-Regular.ttf`, as WOFF2 |
| `NotoSansHanunoo-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Hanunoo: `fonts/NotoSansHanunoo/unhinted/ttf/NotoSansHanunoo-Regular.ttf`, as WOFF2 |
| `NotoSansHatran-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Hatran: `fonts/NotoSansHatran/unhinted/ttf/NotoSansHatran-Regular.ttf`, as WOFF2 |
| `NotoSansAnatolianHieroglyphs-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Anatolian Hieroglyphs: `fonts/NotoSansAnatolianHieroglyphs/unhinted/ttf/NotoSansAnatolianHieroglyphs-Regular.ttf`, as WOFF2 |
| `NotoSansPahawhHmong-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Pahawh Hmong: `fonts/NotoSansPahawhHmong/unhinted/ttf/NotoSansPahawhHmong-Regular.ttf`, as WOFF2 |
| `NotoSansOldHungarian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Hungarian: `fonts/NotoSansOldHungarian/unhinted/ttf/NotoSansOldHungarian-Regular.ttf`, as WOFF2 |
| `NotoSansOldItalic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Italic: `fonts/NotoSansOldItalic/unhinted/ttf/NotoSansOldItalic-Regular.ttf`, as WOFF2 |
| `NotoSansKawi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Kawi: `fonts/NotoSansKawi/unhinted/ttf/NotoSansKawi-Regular.ttf`, as WOFF2 |
| `NotoSansKharoshthi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Kharoshthi: `fonts/NotoSansKharoshthi/unhinted/ttf/NotoSansKharoshthi-Regular.ttf`, as WOFF2 |
| `NotoSansKhojki-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Khojki: `fonts/NotoSansKhojki/unhinted/ttf/NotoSansKhojki-Regular.ttf`, as WOFF2 |
| `NotoSerifKhitanSmallScript-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Khitan Small Script: `fonts/NotoSerifKhitanSmallScript/unhinted/ttf/NotoSerifKhitanSmallScript-Regular.ttf`, as WOFF2 |
| `NotoSansKaithi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Kaithi: `fonts/NotoSansKaithi/unhinted/ttf/NotoSansKaithi-Regular.ttf`, as WOFF2 |
| `NotoSansLinearA-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Linear A: `fonts/NotoSansLinearA/unhinted/ttf/NotoSansLinearA-Regular.ttf`, as WOFF2 |
| `NotoSansLinearB-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Linear B: `fonts/NotoSansLinearB/unhinted/ttf/NotoSansLinearB-Regular.ttf`, as WOFF2 |
| `NotoSansLycian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Lycian: `fonts/NotoSansLycian/unhinted/ttf/NotoSansLycian-Regular.ttf`, as WOFF2 |
| `NotoSansLydian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Lydian: `fonts/NotoSansLydian/unhinted/ttf/NotoSansLydian-Regular.ttf`, as WOFF2 |
| `NotoSerifMakasar-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Makasar: `fonts/NotoSerifMakasar/unhinted/ttf/NotoSerifMakasar-Regular.ttf`, as WOFF2 |
| `NotoSansMahajani-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Mahajani: `fonts/NotoSansMahajani/unhinted/ttf/NotoSansMahajani-Regular.ttf`, as WOFF2 |
| `NotoSansManichaean-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Manichaean: `fonts/NotoSansManichaean/unhinted/ttf/NotoSansManichaean-Regular.ttf`, as WOFF2 |
| `NotoSansMarchen-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Marchen: `fonts/NotoSansMarchen/unhinted/ttf/NotoSansMarchen-Regular.ttf`, as WOFF2 |
| `NotoSansMedefaidrin-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Medefaidrin: `fonts/NotoSansMedefaidrin/unhinted/ttf/NotoSansMedefaidrin-Regular.ttf`, as WOFF2 |
| `NotoSansMendeKikakui-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Mende Kikakui: `fonts/NotoSansMendeKikakui/unhinted/ttf/NotoSansMendeKikakui-Regular.ttf`, as WOFF2 |
| `NotoSansMeroitic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Meroitic: `fonts/NotoSansMeroitic/unhinted/ttf/NotoSansMeroitic-Regular.ttf`, as WOFF2 |
| `NotoSansModi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Modi: `fonts/NotoSansModi/unhinted/ttf/NotoSansModi-Regular.ttf`, as WOFF2 |
| `NotoSansMongolian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Mongolian: `fonts/NotoSansMongolian/unhinted/ttf/NotoSansMongolian-Regular.ttf`, as WOFF2 |
| `NotoSansMro-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Mro: `fonts/NotoSansMro/unhinted/ttf/NotoSansMro-Regular.ttf`, as WOFF2 |
| `NotoSansMultani-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Multani: `fonts/NotoSansMultani/unhinted/ttf/NotoSansMultani-Regular.ttf`, as WOFF2 |
| `NotoSansNagMundari-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Nag Mundari: `fonts/NotoSansNagMundari/unhinted/ttf/NotoSansNagMundari-Regular.ttf`, as WOFF2 |
| `NotoSansOldNorthArabian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old North Arabian: `fonts/NotoSansOldNorthArabian/unhinted/ttf/NotoSansOldNorthArabian-Regular.ttf`, as WOFF2 |
| `NotoSansNandinagari-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Nandinagari: `fonts/NotoSansNandinagari/unhinted/ttf/NotoSansNandinagari-Regular.ttf`, as WOFF2 |
| `NotoSansNabataean-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Nabataean: `fonts/NotoSansNabataean/unhinted/ttf/NotoSansNabataean-Regular.ttf`, as WOFF2 |
| `NotoSansNushu-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Nushu: `fonts/NotoSansNushu/unhinted/ttf/NotoSansNushu-Regular.ttf`, as WOFF2 |
| `NotoSansOgham-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Ogham: `fonts/NotoSansOgham/unhinted/ttf/NotoSansOgham-Regular.ttf`, as WOFF2 |
| `NotoSansOldTurkic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Turkic: `fonts/NotoSansOldTurkic/unhinted/ttf/NotoSansOldTurkic-Regular.ttf`, as WOFF2 |
| `NotoSansOsmanya-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Osmanya: `fonts/NotoSansOsmanya/unhinted/ttf/NotoSansOsmanya-Regular.ttf`, as WOFF2 |
| `NotoSerifOldUyghur-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Old Uyghur: `fonts/NotoSerifOldUyghur/unhinted/ttf/NotoSerifOldUyghur-Regular.ttf`, as WOFF2 |
| `NotoSansPalmyrene-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Palmyrene: `fonts/NotoSansPalmyrene/unhinted/ttf/NotoSansPalmyrene-Regular.ttf`, as WOFF2 |
| `NotoSansPauCinHau-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Pau Cin Hau: `fonts/NotoSansPauCinHau/unhinted/ttf/NotoSansPauCinHau-Regular.ttf`, as WOFF2 |
| `NotoSansOldPermic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Permic: `fonts/NotoSansOldPermic/unhinted/ttf/NotoSansOldPermic-Regular.ttf`, as WOFF2 |
| `NotoSansPhagsPa-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Phags Pa: `fonts/NotoSansPhagsPa/unhinted/ttf/NotoSansPhagsPa-Regular.ttf`, as WOFF2 |
| `NotoSansInscriptionalPahlavi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Inscriptional Pahlavi: `fonts/NotoSansInscriptionalPahlavi/unhinted/ttf/NotoSansInscriptionalPahlavi-Regular.ttf`, as WOFF2 |
| `NotoSansPsalterPahlavi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Psalter Pahlavi: `fonts/NotoSansPsalterPahlavi/unhinted/ttf/NotoSansPsalterPahlavi-Regular.ttf`, as WOFF2 |
| `NotoSansPhoenician-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Phoenician: `fonts/NotoSansPhoenician/unhinted/ttf/NotoSansPhoenician-Regular.ttf`, as WOFF2 |
| `NotoSansInscriptionalParthian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Inscriptional Parthian: `fonts/NotoSansInscriptionalParthian/unhinted/ttf/NotoSansInscriptionalParthian-Regular.ttf`, as WOFF2 |
| `NotoSansRejang-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Rejang: `fonts/NotoSansRejang/unhinted/ttf/NotoSansRejang-Regular.ttf`, as WOFF2 |
| `NotoSansRunic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Runic: `fonts/NotoSansRunic/unhinted/ttf/NotoSansRunic-Regular.ttf`, as WOFF2 |
| `NotoSansSamaritan-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Samaritan: `fonts/NotoSansSamaritan/unhinted/ttf/NotoSansSamaritan-Regular.ttf`, as WOFF2 |
| `NotoSansOldSouthArabian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old South Arabian: `fonts/NotoSansOldSouthArabian/unhinted/ttf/NotoSansOldSouthArabian-Regular.ttf`, as WOFF2 |
| `NotoSansSignWriting-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Sign Writing: `fonts/NotoSansSignWriting/unhinted/ttf/NotoSansSignWriting-Regular.ttf`, as WOFF2 |
| `NotoSansShavian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Shavian: `fonts/NotoSansShavian/unhinted/ttf/NotoSansShavian-Regular.ttf`, as WOFF2 |
| `NotoSansSharada-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Sharada: `fonts/NotoSansSharada/unhinted/ttf/NotoSansSharada-Regular.ttf`, as WOFF2 |
| `NotoSansSiddham-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Siddham: `fonts/NotoSansSiddham/unhinted/ttf/NotoSansSiddham-Regular.ttf`, as WOFF2 |
| `NotoSansKhudawadi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Khudawadi: `fonts/NotoSansKhudawadi/unhinted/ttf/NotoSansKhudawadi-Regular.ttf`, as WOFF2 |
| `NotoSansSoraSompeng-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Sora Sompeng: `fonts/NotoSansSoraSompeng/unhinted/ttf/NotoSansSoraSompeng-Regular.ttf`, as WOFF2 |
| `NotoSansSogdian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Sogdian: `fonts/NotoSansSogdian/unhinted/ttf/NotoSansSogdian-Regular.ttf`, as WOFF2 |
| `NotoSansOldSogdian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Sogdian: `fonts/NotoSansOldSogdian/unhinted/ttf/NotoSansOldSogdian-Regular.ttf`, as WOFF2 |
| `NotoSansSoyombo-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Soyombo: `fonts/NotoSansSoyombo/unhinted/ttf/NotoSansSoyombo-Regular.ttf`, as WOFF2 |
| `NotoSansSunuwar-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Sunuwar: `fonts/NotoSansSunuwar/unhinted/ttf/NotoSansSunuwar-Regular.ttf`, as WOFF2 |
| `NotoSansTagbanwa-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Tagbanwa: `fonts/NotoSansTagbanwa/unhinted/ttf/NotoSansTagbanwa-Regular.ttf`, as WOFF2 |
| `NotoSansTakri-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Takri: `fonts/NotoSansTakri/unhinted/ttf/NotoSansTakri-Regular.ttf`, as WOFF2 |
| `NotoSerifTangut-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Tangut: `fonts/NotoSerifTangut/unhinted/ttf/NotoSerifTangut-Regular.ttf`, as WOFF2 |
| `NotoSansTagalog-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Tagalog: `fonts/NotoSansTagalog/unhinted/ttf/NotoSansTagalog-Regular.ttf`, as WOFF2 |
| `NotoSansTirhuta-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Tirhuta: `fonts/NotoSansTirhuta/unhinted/ttf/NotoSansTirhuta-Regular.ttf`, as WOFF2 |
| `NotoSansTangsa-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Tangsa: `fonts/NotoSansTangsa/unhinted/ttf/NotoSansTangsa-Regular.ttf`, as WOFF2 |
| `NotoSerifTodhri-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Todhri: `fonts/NotoSerifTodhri/unhinted/ttf/NotoSerifTodhri-Regular.ttf`, as WOFF2 |
| `NotoSerifToto-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Toto: `fonts/NotoSerifToto/unhinted/ttf/NotoSerifToto-Regular.ttf`, as WOFF2 |
| `NotoSansUgaritic-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Ugaritic: `fonts/NotoSansUgaritic/unhinted/ttf/NotoSansUgaritic-Regular.ttf`, as WOFF2 |
| `NotoSansVithkuqi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Vithkuqi: `fonts/NotoSansVithkuqi/unhinted/ttf/NotoSansVithkuqi-Regular.ttf`, as WOFF2 |
| `NotoSansWarangCiti-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Warang Citi: `fonts/NotoSansWarangCiti/unhinted/ttf/NotoSansWarangCiti-Regular.ttf`, as WOFF2 |
| `NotoSansOldPersian-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Old Persian: `fonts/NotoSansOldPersian/unhinted/ttf/NotoSansOldPersian-Regular.ttf`, as WOFF2 |
| `NotoSansCuneiform-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Cuneiform: `fonts/NotoSansCuneiform/unhinted/ttf/NotoSansCuneiform-Regular.ttf`, as WOFF2 |
| `NotoSerifYezidi-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Serif Yezidi: `fonts/NotoSerifYezidi/unhinted/ttf/NotoSerifYezidi-Regular.ttf`, as WOFF2 |
| `NotoSansZanabazarSquare-Regular.woff2` | `tinker-pdf-font-fallback-scripts-historic` | Noto Sans Zanabazar Square: `fonts/NotoSansZanabazarSquare/unhinted/ttf/NotoSansZanabazarSquare-Regular.ttf`, as WOFF2 |
| `NotoEmoji[wght].woff2` | `tinker-pdf-font-fallback-emoji` | Noto Emoji: google/fonts' `ofl/notoemoji/NotoEmoji[wght].ttf`, as WOFF2 |
| `NotoSansMath-Regular.woff2` | `tinker-pdf-font-fallback-math` | Noto Sans Math: `fonts/NotoSansMath/unhinted/ttf/NotoSansMath-Regular.ttf`, as WOFF2 |
| `NotoMusic-Regular.woff2` | `tinker-pdf-font-fallback-music` | Noto Music: `fonts/NotoMusic/unhinted/ttf/NotoMusic-Regular.ttf`, as WOFF2 |
| `NotoZnamennyMusicalNotation-Regular.woff2` | `tinker-pdf-font-fallback-music` | Noto Znamenny Musical Notation: `fonts/NotoZnamennyMusicalNotation/unhinted/ttf/NotoZnamennyMusicalNotation-Regular.ttf`, as WOFF2 |
| `NotoSansSymbols-Regular.woff2` | `tinker-pdf-font-fallback-symbols` | Noto Sans Symbols: `fonts/NotoSansSymbols/unhinted/ttf/NotoSansSymbols-Regular.ttf`, as WOFF2 |
| `NotoSansSymbols2-Regular.woff2` | `tinker-pdf-font-fallback-symbols` | Noto Sans Symbols 2: `fonts/NotoSansSymbols2/unhinted/ttf/NotoSansSymbols2-Regular.ttf`, as WOFF2 |
| `NotoSansMayanNumerals-Regular.woff2` | `tinker-pdf-font-fallback-symbols` | Noto Sans Mayan Numerals: `fonts/NotoSansMayanNumerals/unhinted/ttf/NotoSansMayanNumerals-Regular.ttf`, as WOFF2 |
| `NotoSansIndicSiyaqNumbers-Regular.woff2` | `tinker-pdf-font-fallback-symbols` | Noto Sans Indic Siyaq Numbers: `fonts/NotoSansIndicSiyaqNumbers/unhinted/ttf/NotoSansIndicSiyaqNumbers-Regular.ttf`, as WOFF2 |
| `NotoSerifOttomanSiyaq-Regular.woff2` | `tinker-pdf-font-fallback-symbols` | Noto Serif Ottoman Siyaq: `fonts/NotoSerifOttomanSiyaq/unhinted/ttf/NotoSerifOttomanSiyaq-Regular.ttf`, as WOFF2 |
| `LICENSE` | each but `tinker-pdf-font-fallback-emoji`, in `data/noto/` | notofonts.github.io's `fonts/LICENSE` at the commit, verbatim |
| `LICENSE` | `tinker-pdf-font-fallback-emoji`, in `data/noto-emoji/` | google/fonts' `ofl/notoemoji/OFL.txt` at the commit, verbatim, under the name `cargo xtask vendor` asks for |

**Where the faces come from.** Every face but Noto Emoji from
[notofonts/notofonts.github.io](https://github.com/notofonts/notofonts.github.io),
the Noto project's publication of its families' builds, at commit `3460ae9`,
in full `3460ae9d93e7ac7a90d38a247d5d4d0f6147d239`: each family's sans-serif
Regular, or its serif one where the family has no sans, in
`fonts/<Family>/unhinted/ttf/`. Noto Emoji from
[google/fonts](https://github.com/google/fonts) at commit `29b4ec6`, in full
`29b4ec6df2522a8aee279414b78a07910b065874`: its variable face, which draws
its Regular at its default instance. Each was fetched from the commit's raw
content by its path, and each is byte for byte the file of that path in the
commit's tree, whose git object ids are

```text
5466f861fcd30084f640badd377945c284f876bf  fonts/NotoSansArabic/unhinted/ttf/NotoSansArabic-Regular.ttf
7a086a76c1cfdf538b8bd3261fbd0bc4cebc5958  fonts/NotoSansArmenian/unhinted/ttf/NotoSansArmenian-Regular.ttf
30612718a5df3903cb9e131037954764bb593f87  fonts/NotoSansBengali/unhinted/ttf/NotoSansBengali-Regular.ttf
cb427d582a6eec36a8fc64783f1ce6a022aa4f39  fonts/NotoSans/unhinted/ttf/NotoSans-Regular.ttf
dfec2d7318031ff8ee83b1de001a779bf0bb8017  fonts/NotoSansDevanagari/unhinted/ttf/NotoSansDevanagari-Regular.ttf
550395cb549435dc38cf30219b31cc77b439c7fe  fonts/NotoSansEthiopic/unhinted/ttf/NotoSansEthiopic-Regular.ttf
d189f4d8c727ec2f5676ae0480d252e29e071174  fonts/NotoSansGeorgian/unhinted/ttf/NotoSansGeorgian-Regular.ttf
3011bb6ff0c47af01a7839487fb9919157ce9b19  fonts/NotoSansGujarati/unhinted/ttf/NotoSansGujarati-Regular.ttf
e74a8562d7734482fd0dc2f13a4cfe25c972cbc2  fonts/NotoSansGurmukhi/unhinted/ttf/NotoSansGurmukhi-Regular.ttf
6c71d56f76c8b2f8889fc16e85236146a88dc406  fonts/NotoSansHebrew/unhinted/ttf/NotoSansHebrew-Regular.ttf
9e644e23d80f2a1b5ac84c4f5e86b752d7fcf647  fonts/NotoSansKannada/unhinted/ttf/NotoSansKannada-Regular.ttf
654126feecd707ef9d84dbe1272ca63b57cc8504  fonts/NotoSansKhmer/unhinted/ttf/NotoSansKhmer-Regular.ttf
92a1a73ae6a34791cabdd794f935242d20eccdb7  fonts/NotoSansLao/unhinted/ttf/NotoSansLao-Regular.ttf
a5a0fe65abb3b1798870ffe5f918ceda5d7b6823  fonts/NotoSansMalayalam/unhinted/ttf/NotoSansMalayalam-Regular.ttf
00dd3b24ebc5ef1d4a805c6c15ad078608dd6ae1  fonts/NotoSansMyanmar/unhinted/ttf/NotoSansMyanmar-Regular.ttf
aab55a7f3f389a931cb29593208319f240718f4a  fonts/NotoSansOriya/unhinted/ttf/NotoSansOriya-Regular.ttf
d53e623aa9233da5866fbdb2e6d44368a029b513  fonts/NotoSansSinhala/unhinted/ttf/NotoSansSinhala-Regular.ttf
0a62a26ec048fb376c3df7222b5195c80513b9b1  fonts/NotoSansTamil/unhinted/ttf/NotoSansTamil-Regular.ttf
37463d50cbbf91d6ab0b03daa01e53b861d90c91  fonts/NotoSansTelugu/unhinted/ttf/NotoSansTelugu-Regular.ttf
8b15530ece7e506299873dc3a056d86a2b3dcff4  fonts/NotoSansThaana/unhinted/ttf/NotoSansThaana-Regular.ttf
d2f9f8289aa439efc1ea4b21eed7d7f5cf39415b  fonts/NotoSansThai/unhinted/ttf/NotoSansThai-Regular.ttf
06b817d5ca2cd37aa5105ee8c667d1e61b2231be  fonts/NotoSerifTibetan/unhinted/ttf/NotoSerifTibetan-Regular.ttf
784fad10e040fc016e2b02087a952d075e006cf5  fonts/NotoSansAdlam/unhinted/ttf/NotoSansAdlam-Regular.ttf
528a32810cfcf79f2e347c2120f999caa78ba1f1  fonts/NotoSansBalinese/unhinted/ttf/NotoSansBalinese-Regular.ttf
82874d6fc15b3574e4434538e956a7bea9d2629e  fonts/NotoSansBamum/unhinted/ttf/NotoSansBamum-Regular.ttf
65dd05490584afded431e0ed9127ed24e89b76c3  fonts/NotoSansBatak/unhinted/ttf/NotoSansBatak-Regular.ttf
fbf42512f33467979f731e06d1b0b56cb1030c52  fonts/NotoSansChakma/unhinted/ttf/NotoSansChakma-Regular.ttf
e733bd24279ce62e493b13b1b0b5d27a5109ac83  fonts/NotoSansCanadianAboriginal/unhinted/ttf/NotoSansCanadianAboriginal-Regular.ttf
d48424e487bbf8a9eca4acffa8557787f8dc864b  fonts/NotoSansCham/unhinted/ttf/NotoSansCham-Regular.ttf
d01fa2242c734cd5564b5d70fa3190c4bb1339be  fonts/NotoSansCherokee/unhinted/ttf/NotoSansCherokee-Regular.ttf
34642326aafb37e919cda71ed605f8b50cd2813a  fonts/NotoSerifNPHmong/unhinted/ttf/NotoSerifNPHmong-Regular.ttf
63e0f29e6a42a02c852a6d72231ea53836793d03  fonts/NotoSansJavanese/unhinted/ttf/NotoSansJavanese-Regular.ttf
eebdc7bd0003d5ca7da80934c96d096bf9a58b0c  fonts/NotoSansKayahLi/unhinted/ttf/NotoSansKayahLi-Regular.ttf
cc423500f321ff45f4922c278bd1a8c505541f97  fonts/NotoSansTaiTham/unhinted/ttf/NotoSansTaiTham-Regular.ttf
5dd1a6977af1000cc47da4fdb4b1b64d95242262  fonts/NotoSansLepcha/unhinted/ttf/NotoSansLepcha-Regular.ttf
2daf97572d2a09eddf63821d409b6c4b312c7607  fonts/NotoSansLimbu/unhinted/ttf/NotoSansLimbu-Regular.ttf
06dfa25634e5d05829277cbca3bf0adbba6d3ac2  fonts/NotoSansLisu/unhinted/ttf/NotoSansLisu-Regular.ttf
32f42ee05f8b66c5c99dcb7cb4cfda3239c9e3b4  fonts/NotoSansMandaic/unhinted/ttf/NotoSansMandaic-Regular.ttf
8af41a418671df390976a3515244281a4bc5c920  fonts/NotoSansMeeteiMayek/unhinted/ttf/NotoSansMeeteiMayek-Regular.ttf
2315810d151cf5f2c205db5ea1a971764d97213a  fonts/NotoSansNewa/unhinted/ttf/NotoSansNewa-Regular.ttf
40449f9c9d7e7e612ec4e574f30d8a469da7d420  fonts/NotoSansNKo/unhinted/ttf/NotoSansNKo-Regular.ttf
a88f94834a4d8beb7c5ce74ab33013bf5508ebb2  fonts/NotoSansOlChiki/unhinted/ttf/NotoSansOlChiki-Regular.ttf
ed953ea18239b5bd3c7a350529b9b0b7a53a73bb  fonts/NotoSansOsage/unhinted/ttf/NotoSansOsage-Regular.ttf
98640a5376c66c24aa09d2ba205037437ec81518  fonts/NotoSansMiao/unhinted/ttf/NotoSansMiao-Regular.ttf
380578501c7b74d0ec13add3cbb8119dc4b816a2  fonts/NotoSansHanifiRohingya/unhinted/ttf/NotoSansHanifiRohingya-Regular.ttf
256280e85b5d7628e2a69a53625ea4a71c18de48  fonts/NotoSansSaurashtra/unhinted/ttf/NotoSansSaurashtra-Regular.ttf
f04815c56740bfd54e41d26b43ea331a5a82eb83  fonts/NotoSansSundanese/unhinted/ttf/NotoSansSundanese-Regular.ttf
5e695124edafeea5824adad14894bf0b8062ee6e  fonts/NotoSansSylotiNagri/unhinted/ttf/NotoSansSylotiNagri-Regular.ttf
d0a0a15941df5db0fe6b4aa6e29d81c103ed88d2  fonts/NotoSansSyriac/unhinted/ttf/NotoSansSyriac-Regular.ttf
eddba9766387ce4629dbd434033f0f0d883c1a8e  fonts/NotoSansTaiLe/unhinted/ttf/NotoSansTaiLe-Regular.ttf
b4e7ed035e14015ddacf1429c693b633cb6dd143  fonts/NotoSansNewTaiLue/unhinted/ttf/NotoSansNewTaiLue-Regular.ttf
8a53dbac3047fd171921fc1d570443266109f0c5  fonts/NotoSansTaiViet/unhinted/ttf/NotoSansTaiViet-Regular.ttf
43db7a24a4f26329ee02d6c5cab5b3b8110eff94  fonts/NotoSansTifinagh/unhinted/ttf/NotoSansTifinagh-Regular.ttf
8747fe6273c8b8a8a70cc240e111faf63c38add3  fonts/NotoSansVai/unhinted/ttf/NotoSansVai-Regular.ttf
f661e1bbe6850da04b3aa6474da8423dd6ca1ba3  fonts/NotoSansWancho/unhinted/ttf/NotoSansWancho-Regular.ttf
cd8c49b3e696c226dc3602c59bb0154633c3d72e  fonts/NotoSansYi/unhinted/ttf/NotoSansYi-Regular.ttf
b4717b5873dc0ace0e865bc9b55d9ecd3b18adc7  fonts/NotoSansCaucasianAlbanian/unhinted/ttf/NotoSansCaucasianAlbanian-Regular.ttf
23da0b9e4743150c60c1309f0c5a190d732457a3  fonts/NotoSerifAhom/unhinted/ttf/NotoSerifAhom-Regular.ttf
3575fe6e071e980bff6288c565e72887c7182209  fonts/NotoSansImperialAramaic/unhinted/ttf/NotoSansImperialAramaic-Regular.ttf
e664741776cf9139dd972f85f6fa8a23e11a462a  fonts/NotoSansAvestan/unhinted/ttf/NotoSansAvestan-Regular.ttf
b524befd0d69ee2f4f32739e005fce0d81179f08  fonts/NotoSansBassaVah/unhinted/ttf/NotoSansBassaVah-Regular.ttf
0799c28a02ef315ac7aba9796f8192fbf1252b7c  fonts/NotoSansBhaiksuki/unhinted/ttf/NotoSansBhaiksuki-Regular.ttf
051bfd2f52506f535e89c8f9c1266a6288720e30  fonts/NotoSansBrahmi/unhinted/ttf/NotoSansBrahmi-Regular.ttf
b3369cbef496db1b33955fd77ef88c2cf8916ccf  fonts/NotoSansBuginese/unhinted/ttf/NotoSansBuginese-Regular.ttf
69553bdefbe2b9506d7064c1d7620bc3a75eaeff  fonts/NotoSansBuhid/unhinted/ttf/NotoSansBuhid-Regular.ttf
8ba10d66c8904bef8e1647c0b2997894b749ea82  fonts/NotoSansCarian/unhinted/ttf/NotoSansCarian-Regular.ttf
7d93e07713a400e0c41fc4c256f3f9170b8a6ac6  fonts/NotoSansChorasmian/unhinted/ttf/NotoSansChorasmian-Regular.ttf
fc79cc291d0710bb061475d8962e4aef98922373  fonts/NotoSansCoptic/unhinted/ttf/NotoSansCoptic-Regular.ttf
ab775e1971d39aac5ef70d4471f09a377ab45944  fonts/NotoSansCyproMinoan/unhinted/ttf/NotoSansCyproMinoan-Regular.ttf
881698d1a0af9b5dfe68fa4ac2e8499e51befc59  fonts/NotoSansCypriot/unhinted/ttf/NotoSansCypriot-Regular.ttf
67975bf4dcc3e0ec5cbad1817f782cedde54efe3  fonts/NotoSerifDivesAkuru/unhinted/ttf/NotoSerifDivesAkuru-Regular.ttf
d5b841f2038feeb0762699bdd009222c209e4879  fonts/NotoSerifDogra/unhinted/ttf/NotoSerifDogra-Regular.ttf
de4a3db8a75e1ac37a97501cbb372aa7fef4c9a0  fonts/NotoSansDeseret/unhinted/ttf/NotoSansDeseret-Regular.ttf
7009e03267e5eb7c1577273925ace404e079ea8f  fonts/NotoSansDuployan/unhinted/ttf/NotoSansDuployan-Regular.ttf
57d9bfa41e7ac28091d6b7abe0cc5b96ac8b9e34  fonts/NotoSansEgyptianHieroglyphs/unhinted/ttf/NotoSansEgyptianHieroglyphs-Regular.ttf
2c472eccce2fbd3d12973320e0e12e8412c79e70  fonts/NotoSansElbasan/unhinted/ttf/NotoSansElbasan-Regular.ttf
ab110a9993ac2b8b17b624de8fd1aaf2d1f6a56d  fonts/NotoSansElymaic/unhinted/ttf/NotoSansElymaic-Regular.ttf
1b95b697649d25f8661ba397fa387513065b8c17  fonts/NotoSansGlagolitic/unhinted/ttf/NotoSansGlagolitic-Regular.ttf
49ce0ce34d7662aa001fedb3651c57bc0d13d518  fonts/NotoSansGunjalaGondi/unhinted/ttf/NotoSansGunjalaGondi-Regular.ttf
e31e8bbe4e8ae2708bee48d9b5042c4bb26da6e0  fonts/NotoSansMasaramGondi/unhinted/ttf/NotoSansMasaramGondi-Regular.ttf
c39fbd74e5d5fc81dee58d28296ea376d56ecf70  fonts/NotoSansGothic/unhinted/ttf/NotoSansGothic-Regular.ttf
c1c1884bc5ab26bb2ceeadee6ce1d20f04609a1a  fonts/NotoSansGrantha/unhinted/ttf/NotoSansGrantha-Regular.ttf
680844c7760c5fa96afd4a4fcc394dcf8ef295dd  fonts/NotoSansHanunoo/unhinted/ttf/NotoSansHanunoo-Regular.ttf
f5afcfa17c3b8a26d5241fecc4a8a6f4ef297406  fonts/NotoSansHatran/unhinted/ttf/NotoSansHatran-Regular.ttf
88375a7c909aeb06f576aa0282bbca06021b6a98  fonts/NotoSansAnatolianHieroglyphs/unhinted/ttf/NotoSansAnatolianHieroglyphs-Regular.ttf
e4a11d5a628e70c35f2a5da7f126312420ffec78  fonts/NotoSansPahawhHmong/unhinted/ttf/NotoSansPahawhHmong-Regular.ttf
b9b6e36b7cc904776ad16ec76bc4b2ae164f779f  fonts/NotoSansOldHungarian/unhinted/ttf/NotoSansOldHungarian-Regular.ttf
ae474197473252a2ad5e746ce64759dc1341fa29  fonts/NotoSansOldItalic/unhinted/ttf/NotoSansOldItalic-Regular.ttf
865c77963b6bf8c3b44a795682bb3caf0acba94e  fonts/NotoSansKawi/unhinted/ttf/NotoSansKawi-Regular.ttf
6cbeba4293309e7bc21956591ed4c2e00be02740  fonts/NotoSansKharoshthi/unhinted/ttf/NotoSansKharoshthi-Regular.ttf
5afd53677e4af1dce1ca8ae623b2e00a99d8da37  fonts/NotoSansKhojki/unhinted/ttf/NotoSansKhojki-Regular.ttf
be4fa0687bc200716f85fa94161b672678019e49  fonts/NotoSerifKhitanSmallScript/unhinted/ttf/NotoSerifKhitanSmallScript-Regular.ttf
a7044d9b407945451cecc947bf422cb4f382d541  fonts/NotoSansKaithi/unhinted/ttf/NotoSansKaithi-Regular.ttf
bc821ce016832194bef95a71d10713f3d3913971  fonts/NotoSansLinearA/unhinted/ttf/NotoSansLinearA-Regular.ttf
17a5a60626c5a9c436a9a9f742a6065bde36fbd1  fonts/NotoSansLinearB/unhinted/ttf/NotoSansLinearB-Regular.ttf
a74e5e7a7d9fbbfdda2bcc27bbfe19f4fb55f036  fonts/NotoSansLycian/unhinted/ttf/NotoSansLycian-Regular.ttf
0a3a4a7d462a111082a7609dce1265d15087d803  fonts/NotoSansLydian/unhinted/ttf/NotoSansLydian-Regular.ttf
5b1a9e120e96dc898f9b519f4ea3b6af43529a9f  fonts/NotoSerifMakasar/unhinted/ttf/NotoSerifMakasar-Regular.ttf
69b97861a87a547bf52ca2d6032396e6d9a63261  fonts/NotoSansMahajani/unhinted/ttf/NotoSansMahajani-Regular.ttf
5a32328f0ca3871b68987d193537b5fc11046c1b  fonts/NotoSansManichaean/unhinted/ttf/NotoSansManichaean-Regular.ttf
fd6bb81eecc546567ab204fb88827bd8d41da846  fonts/NotoSansMarchen/unhinted/ttf/NotoSansMarchen-Regular.ttf
7b20a1235bb1ff82c2f3d3a6972effbb6bb03b06  fonts/NotoSansMedefaidrin/unhinted/ttf/NotoSansMedefaidrin-Regular.ttf
b1b7e08b37a229d798acd017e61ef2d94ec7bf2a  fonts/NotoSansMendeKikakui/unhinted/ttf/NotoSansMendeKikakui-Regular.ttf
52a4505bca05ad2084cb30a46789fcdf6d08de96  fonts/NotoSansMeroitic/unhinted/ttf/NotoSansMeroitic-Regular.ttf
ff12475b7596f42932586d76ca45b71dee8bdf0b  fonts/NotoSansModi/unhinted/ttf/NotoSansModi-Regular.ttf
2713950664d338c61e7374a4ea06ce0af9760952  fonts/NotoSansMongolian/unhinted/ttf/NotoSansMongolian-Regular.ttf
543b62cff7bd4e186f30567a49a2185ab7ff70f0  fonts/NotoSansMro/unhinted/ttf/NotoSansMro-Regular.ttf
9c3502977cc5588df48302af4e24beb9d8809e92  fonts/NotoSansMultani/unhinted/ttf/NotoSansMultani-Regular.ttf
a12ea2a50f322c9fc53ac2028a377c48a6ad27f7  fonts/NotoSansNagMundari/unhinted/ttf/NotoSansNagMundari-Regular.ttf
ab11abd8209b1a36f7df37cb203eb0a01f5afe65  fonts/NotoSansOldNorthArabian/unhinted/ttf/NotoSansOldNorthArabian-Regular.ttf
c6cef65d6410889e85492378c6458497737aa698  fonts/NotoSansNandinagari/unhinted/ttf/NotoSansNandinagari-Regular.ttf
2294576ea4a0f730b4382a098afa50e9084049ba  fonts/NotoSansNabataean/unhinted/ttf/NotoSansNabataean-Regular.ttf
8583b3d91bab8fe5aa0deb65759772a8a047d72e  fonts/NotoSansNushu/unhinted/ttf/NotoSansNushu-Regular.ttf
f7a62e1fb205fd9031f22e988fb384e7876d7cee  fonts/NotoSansOgham/unhinted/ttf/NotoSansOgham-Regular.ttf
debf11c0957a4664c75a103fca44c319133f6e60  fonts/NotoSansOldTurkic/unhinted/ttf/NotoSansOldTurkic-Regular.ttf
813c04e55469bbbb6f1a580eb0adf0a7b3a0f1db  fonts/NotoSansOsmanya/unhinted/ttf/NotoSansOsmanya-Regular.ttf
a8e69bb45b43a2d0c6ed94f4c1233cb3c84c70b0  fonts/NotoSerifOldUyghur/unhinted/ttf/NotoSerifOldUyghur-Regular.ttf
9120a4d8849ebb049576b5df041515b332bff0a8  fonts/NotoSansPalmyrene/unhinted/ttf/NotoSansPalmyrene-Regular.ttf
e90edaf8c74192973b1841f02bccb51e7c064328  fonts/NotoSansPauCinHau/unhinted/ttf/NotoSansPauCinHau-Regular.ttf
5e36dbc7ba307a1b812256328e2915cd356b8d8c  fonts/NotoSansOldPermic/unhinted/ttf/NotoSansOldPermic-Regular.ttf
e8a94388be53ddc86613c353862d7ac81e13d3b4  fonts/NotoSansPhagsPa/unhinted/ttf/NotoSansPhagsPa-Regular.ttf
de94099920799c2bd3fb187c729289cd6564cb8a  fonts/NotoSansInscriptionalPahlavi/unhinted/ttf/NotoSansInscriptionalPahlavi-Regular.ttf
280fd11a62214af1a12c8f9eb87c13fe602b64d1  fonts/NotoSansPsalterPahlavi/unhinted/ttf/NotoSansPsalterPahlavi-Regular.ttf
f879447ad292389dd998ae5371d4b2485b36bf32  fonts/NotoSansPhoenician/unhinted/ttf/NotoSansPhoenician-Regular.ttf
32e52d380980aa676a052a3c0e003efdc50df3b5  fonts/NotoSansInscriptionalParthian/unhinted/ttf/NotoSansInscriptionalParthian-Regular.ttf
1c9707ae389566a01a11572e0405a6c3b7532b2c  fonts/NotoSansRejang/unhinted/ttf/NotoSansRejang-Regular.ttf
a4cf9421a5c18da9fbe5614d3513fdb7ec778737  fonts/NotoSansRunic/unhinted/ttf/NotoSansRunic-Regular.ttf
9366041020160256ae5546c898fffa96b93e2050  fonts/NotoSansSamaritan/unhinted/ttf/NotoSansSamaritan-Regular.ttf
efb88b06fd5d7dcc936b09af1b51db9664b9d32b  fonts/NotoSansOldSouthArabian/unhinted/ttf/NotoSansOldSouthArabian-Regular.ttf
9fdf73a6b55f3fbc2b7b9d681d5485e2f2741473  fonts/NotoSansSignWriting/unhinted/ttf/NotoSansSignWriting-Regular.ttf
4a282ee5e7f008b73f65f08a98a3a7c7c94fcbb5  fonts/NotoSansShavian/unhinted/ttf/NotoSansShavian-Regular.ttf
638c676aecf9a67defabd92275eb94ffdaf38026  fonts/NotoSansSharada/unhinted/ttf/NotoSansSharada-Regular.ttf
88c2c0313b0ff864b2e00b185acb6cb072464456  fonts/NotoSansSiddham/unhinted/ttf/NotoSansSiddham-Regular.ttf
c0b2c3d0aa1489094a9ae8c11da44525fb6d0213  fonts/NotoSansKhudawadi/unhinted/ttf/NotoSansKhudawadi-Regular.ttf
b292f2192fc29c05a1a353eadca814dc04756969  fonts/NotoSansSoraSompeng/unhinted/ttf/NotoSansSoraSompeng-Regular.ttf
cbf49a67d0c0076d330a72e7621af5df0f9e66df  fonts/NotoSansSogdian/unhinted/ttf/NotoSansSogdian-Regular.ttf
1ac676a754f12777be5482a494d65e9e1c4012eb  fonts/NotoSansOldSogdian/unhinted/ttf/NotoSansOldSogdian-Regular.ttf
250c2e611c01842be917e3eeae9f99b428b59551  fonts/NotoSansSoyombo/unhinted/ttf/NotoSansSoyombo-Regular.ttf
d8c11438f1dc445f84ecd9c9a8f0a93162d132b8  fonts/NotoSansSunuwar/unhinted/ttf/NotoSansSunuwar-Regular.ttf
2c178168fd92b548973b9bd7ea6b7293b4def5b7  fonts/NotoSansTagbanwa/unhinted/ttf/NotoSansTagbanwa-Regular.ttf
712b01317c84e570b0582a7d2b864b0edf8e7759  fonts/NotoSansTakri/unhinted/ttf/NotoSansTakri-Regular.ttf
e1331c043bd07b512f7f35a7b8c4a668ad4e6bc0  fonts/NotoSerifTangut/unhinted/ttf/NotoSerifTangut-Regular.ttf
eb7b504bce703c130050004937fda63d49857083  fonts/NotoSansTagalog/unhinted/ttf/NotoSansTagalog-Regular.ttf
952c97e1d0d104d33ec13ff9fc81379c43589fd8  fonts/NotoSansTirhuta/unhinted/ttf/NotoSansTirhuta-Regular.ttf
5fd5ac3aaea456e17cc5e7f4fee7fd355cdbd012  fonts/NotoSansTangsa/unhinted/ttf/NotoSansTangsa-Regular.ttf
af8aca51b49b018d53f0a3e9b3ca5e68aace3649  fonts/NotoSerifTodhri/unhinted/ttf/NotoSerifTodhri-Regular.ttf
5a058550de607424cb5b618654f541a29ffcc3ff  fonts/NotoSerifToto/unhinted/ttf/NotoSerifToto-Regular.ttf
03d2ab8b85402634cabdb53c5b806d164d1e1ee1  fonts/NotoSansUgaritic/unhinted/ttf/NotoSansUgaritic-Regular.ttf
2870cf9182e1c9e6189c6fd2e539ebac72ff1d0f  fonts/NotoSansVithkuqi/unhinted/ttf/NotoSansVithkuqi-Regular.ttf
c37f4a4b509f6df26fbc3a8072d3856ef447af7c  fonts/NotoSansWarangCiti/unhinted/ttf/NotoSansWarangCiti-Regular.ttf
a4f882be4123720059e0ccc603e8f3d8fc3638fe  fonts/NotoSansOldPersian/unhinted/ttf/NotoSansOldPersian-Regular.ttf
b1b1630ba0b8fdc255024e007c39a141e3253640  fonts/NotoSansCuneiform/unhinted/ttf/NotoSansCuneiform-Regular.ttf
abdf736b079003e06a59d6794e52c340634275e9  fonts/NotoSerifYezidi/unhinted/ttf/NotoSerifYezidi-Regular.ttf
e775d5e383d65ce71b5bb4c2fb277e90a3dd162c  fonts/NotoSansZanabazarSquare/unhinted/ttf/NotoSansZanabazarSquare-Regular.ttf
c2c26ab612a88a8610ff9cfbb89299bf2aea6c7a  ofl/notoemoji/NotoEmoji[wght].ttf
c7d5c6c486b2ead7c88fab72f703bb17b8cec8e9  fonts/NotoSansMath/unhinted/ttf/NotoSansMath-Regular.ttf
f899927c68fb8a0cfb584788a15eb8e303852844  fonts/NotoMusic/unhinted/ttf/NotoMusic-Regular.ttf
90beef720f35fe83f2ce0d1ee19cd0182fd120d0  fonts/NotoZnamennyMusicalNotation/unhinted/ttf/NotoZnamennyMusicalNotation-Regular.ttf
e6de00cc4eedd71d35b11d6900c8836007d6e1b4  fonts/NotoSansSymbols/unhinted/ttf/NotoSansSymbols-Regular.ttf
a0a8cfe09d1b8bc0a0c2b43f8279fa392e9eb411  fonts/NotoSansSymbols2/unhinted/ttf/NotoSansSymbols2-Regular.ttf
735740b88bed5fa5bec94d61099dea3e04700a73  fonts/NotoSansMayanNumerals/unhinted/ttf/NotoSansMayanNumerals-Regular.ttf
99abf58afe561c8420ae2565c16ef41c315776bc  fonts/NotoSansIndicSiyaqNumbers/unhinted/ttf/NotoSansIndicSiyaqNumbers-Regular.ttf
8adb2fde2f8b130fb4958b52f890ca8e668bb51e  fonts/NotoSerifOttomanSiyaq/unhinted/ttf/NotoSerifOttomanSiyaq-Regular.ttf
9651ea7d51c39a7778cc327a423fb200350aa948  fonts/LICENSE
d09d3d0e09169f6747754e6b25faf5ba5ef6402d  ofl/notoemoji/OFL.txt
```

**Who made the WOFF2 bytes.** The reference encoder, `woff2_compress`, of
Debian 12's `woff2` package, version `1.0.2-2`, with its `libwoff1`
`1.0.2-2`, over `libbrotli1` `1.0.9-2+deb12u1` — the encoder of FT-01's
faces — each package unpacked with `dpkg-deb -x` and the encoder run from
them on Ubuntu 24.04, on each published face and on nothing else. The
packages, from Debian's archive and its security archive, hash to

```text
31399555ca39074f0cea7b45af6b1cc11874c37073a984cba2925e26a1e80627  woff2_1.0.2-2_amd64.deb
b34b287d9a63dc70902063a7a738451613b09fcac8481958bb423c24dab8518e  libwoff1_1.0.2-2_amd64.deb
e27b3d655fa6fadd7a56f706687e94573c0af68b7d6df394a32a381a3a6c6d8b  libbrotli1_1.0.9-2+deb12u1_amd64.deb
```

Ruling 23 asks an established encoder named with its version, and that no
outside program vouch for its output: `crates/tinker-pdf/tests/fallback_tables.rs`
unpacks each file with the engine's own `woff.rs` and holds every table it
gives back to the published face's, through
`crates/tinker-pdf/tests/fallback_tables.tsv`: every table but `glyf` and
`loca` by its length and SHA-256, and those two, which WOFF2 §5.1 transforms
and a decoder rebuilds in its own packing, by a digest of every glyph as the
engine's `glyf` reader reads it. Two things differ, each by WOFF2 §5, and
nothing else: bit 11 of `head`'s flags is set, as §5 has an encoder set it;
and `head`'s `checkSumAdjustment` is the one a decoder recalculates for the
font it assembles, as §5 has it do. No published face carries a `DSIG` table,
so §5's removal of one removes nothing here. The files carry no WOFF metadata
and no private data.

The SHA-256 of each file: the WOFF2 files a build compiles in, the published
faces they were made from, and the two licences, by their upstream paths:

```text
dd0eeffbf91bc598cbde6276109f14a2d490d7e053a981a5277a8a2f106b2381  NotoSansArabic-Regular.woff2
03871ce20df67ca4ee995ab65ea64e76c8819733d0bc84fc4fc7afe6fdddb98b  NotoSansArmenian-Regular.woff2
0d76695bbb16d01846e130e60a573af6ef511b4987a3f92a9bfef79c3f44f9b9  NotoSansBengali-Regular.woff2
d74f41b39e8de6c56ae0ce235364ddfe58fe5aa6e07e9988e1d6e6855797ff1e  NotoSans-Regular.woff2
148af5b115be0f2a92b9fd16a75fa1c87a3c2c9e29822879bd2f0e0361f5eae7  NotoSansDevanagari-Regular.woff2
e9d3915068f907e36bc69725ae31b626dc3631f7ffad73a496d028573520c7fa  NotoSansEthiopic-Regular.woff2
ef7942bbec207b37920bfc4300f5a032d3879bfd0a5fb3076e3e22f022c17fdc  NotoSansGeorgian-Regular.woff2
f1123b2cf518bc325b6cc1c1366c9ddae864ef1622a08fe7ecaf084d37136380  NotoSansGujarati-Regular.woff2
9c5a4573dbc25c27e47c6ae569c59663cec8cbf604f4c26454c07ee216af7ae7  NotoSansGurmukhi-Regular.woff2
06068dc89adf6045e66e3811eb19dd805e0073c5fa37c7d769004ee960e90efb  NotoSansHebrew-Regular.woff2
122e2399e6f7f606f0139ae2ad1dac893415c7033bfa3b8567a99be99bdbbc4b  NotoSansKannada-Regular.woff2
cb704ed823d2008d9ea54f7ad2a35614b215116b8b53d18ade52c6528894c312  NotoSansKhmer-Regular.woff2
9e0f3c6e90e03cf4b5d1f3d822182f3b548b5689e7d8d5072b01db03549a579d  NotoSansLao-Regular.woff2
3367faa93e80ddeb39fa62e3b031d70b5677f807f42ef7bedc66c994b42f1cf9  NotoSansMalayalam-Regular.woff2
009f762bc9b0a253a701bb14c6cb2459929ae6fc1e32bb1bf091280843567fb5  NotoSansMyanmar-Regular.woff2
06c20538598c75b2ccc73ca46f0dff38a6e3bd53dfba0dc9637b32e01138007e  NotoSansOriya-Regular.woff2
03c15ddd073fe184d55393bec9e69f94181b5c013c24e5980d17e9325fcfa9f6  NotoSansSinhala-Regular.woff2
6f34b437960b19f653af78c3a41b42724e6da3df2cb0e6b462e68fdc44cd3c99  NotoSansTamil-Regular.woff2
c95c60efb367b1773087567f206b881a8ba49205f7267abd85402f88fa0034d3  NotoSansTelugu-Regular.woff2
2d80f35b4ce659e76e66cd34671a1ddbe8e4866fd854eb077c5de9bbfd35b058  NotoSansThaana-Regular.woff2
ce1d8dfafff80e58768d6c389086eec7b7b996f2532e8e0203eaf41f9152ca65  NotoSansThai-Regular.woff2
3b217b5ad3c99e33a16c55faa4879e9f7f9ea0598759a562fed8e2ef6927a147  NotoSerifTibetan-Regular.woff2
ad9f0344b141b07fed05331410b9c20e9aabe820671e548156679ed61ec6e37a  NotoSansAdlam-Regular.woff2
98420542d3301b55ac4d8fdab0d6d4069b001b6dc418c8f0f7d5cc491637bbfc  NotoSansBalinese-Regular.woff2
f71c9418cb337657e54f0c74fed70e4dd1648e27de3431073b2b493e1c418230  NotoSansBamum-Regular.woff2
097ef5cb4d0ba9bb85a09188f674fbeaa1d45b11a2010cac85bbe63b79fa0f78  NotoSansBatak-Regular.woff2
c343870ab862a6b375854babfb73d6ad75c69319dd364ab20b867ce6385c1b13  NotoSansChakma-Regular.woff2
d533d6ef8271d5cf8b8dc511b6321ef054cb24302f8b50a3cd3734c15e9a47a5  NotoSansCanadianAboriginal-Regular.woff2
966cb2d886df8e1f8e5501104f44c785748ee413ad50ba9b56be729aff0f12d1  NotoSansCham-Regular.woff2
6478474ec3c8d1b236d0840a469a5280eb44cd1800b26f6c04f2dd134958c458  NotoSansCherokee-Regular.woff2
10deb0c21551236a0cba865ea61c610a197984bdee2d7df9e1e59e1730733061  NotoSerifNPHmong-Regular.woff2
d740f5ca762fe694672e146cfebd1eceb8934fc888dcd9ef195ac4e3d4899314  NotoSansJavanese-Regular.woff2
f10075c9c3fe22f63a81f42712a2444b2c330c5abbcaec705fb35bbc10d16125  NotoSansKayahLi-Regular.woff2
19452e701471fe8b47b6e432df735af798ae480f8851fe0909bea25dda8c4912  NotoSansTaiTham-Regular.woff2
7f0cb20ca0a764d1e3e850ce0fa8f3958647bef5d2795fbffc4e0114e224a628  NotoSansLepcha-Regular.woff2
3a864c4a55d728f825e2684699b93a9bb30e4e8b5fa52487c2efafdadd35d371  NotoSansLimbu-Regular.woff2
92fc0e375b7cea299a0f73fa3b916b61382cd452356ba0afc30b04b58375bbb4  NotoSansLisu-Regular.woff2
6b051e883c41a7c8e03b440b131f67dec74961f68f6dc5f4c8b37f7915930b8d  NotoSansMandaic-Regular.woff2
639adf026f26daf399fd6a543b88cd97e76079b0c624f81a8577f702b9921e67  NotoSansMeeteiMayek-Regular.woff2
6d46cf0606549ca96fb7406e9ff1234f0d523742639e8f00ccc95ca45a2b1a8e  NotoSansNewa-Regular.woff2
e96cfa2b768239c298ed333fd7ab94e21d10ed4f751cae983c9e394fb317450f  NotoSansNKo-Regular.woff2
95aef3ed44c8d2502d84ef87395316e04987309d4d8fb3ec6d2001c9aa40c260  NotoSansOlChiki-Regular.woff2
bf74b4300a4e2d5a86b0ee705f2d9a4614de108b2437f1f2a0db1c4e2ddafe4a  NotoSansOsage-Regular.woff2
9fd99e40314e725bdd5d4b438030a2affab9c4409a7cddafb6824572a3ad6e07  NotoSansMiao-Regular.woff2
2989cfab08852cd4a4f95955f94452bf5beaf63f30d4b22ae3127116fb1364ea  NotoSansHanifiRohingya-Regular.woff2
cdcc2ae48a591e0671186206629fbba90b0744d9804b8adfdffa414925644e48  NotoSansSaurashtra-Regular.woff2
ebfe33af16b0d1402de694f37baa6fd4d3af162369b0d9573f741109e01b5d26  NotoSansSundanese-Regular.woff2
84fab2aa7a7f45e6a7c432e19bc4ff8a798f695819773a51d38fde3e6f03a75c  NotoSansSylotiNagri-Regular.woff2
89ce144a80e165f2854b2ba78111f9a1283c377ef67f95e818a7093d77c88371  NotoSansSyriac-Regular.woff2
efeeba9893a58284800fb592a09f1e0d77d444f2ce8c47d188dceaf1903ebf48  NotoSansTaiLe-Regular.woff2
65e0d94db67fa85c3a38998d2d79514cf4a428c703041607f72f4356feb7149f  NotoSansNewTaiLue-Regular.woff2
a468a71f30907736dcbae3419608f78f22e3bfc80f8bc9d57310b3220b1ef5d1  NotoSansTaiViet-Regular.woff2
a2be05931b45e0b231682cd76b26fadc9b0ec8c2f6dcb04f1034fe3c54a17ba9  NotoSansTifinagh-Regular.woff2
d91618403f24258a60087d113d5ffb38302e8eaab8feb27025a2fd3e9d8e5304  NotoSansVai-Regular.woff2
6515bbc7400b8a28a820213933926f99892159125b2f95bba227658ea3632161  NotoSansWancho-Regular.woff2
627b90f1f4335c9ec780c604706073b225d9e197e9ef243b05383e21f2c31af8  NotoSansYi-Regular.woff2
0dd387c572f97be4b60d08b513320b59bdf5a76bde0fd7c9ec5c0d9890399146  NotoSansCaucasianAlbanian-Regular.woff2
addeb83e27a93e7dfd52f901aa1693d8d85b7e45f5c2743c090558c37e8c17ea  NotoSerifAhom-Regular.woff2
e746cbc388f052cfedd6d1bc4738e13e87360d33f2e792719ef5d6021a7a2588  NotoSansImperialAramaic-Regular.woff2
731d4774b90a9ddf49eb22045bf164631b07e319f8376a01bb55410d7c9a9e5c  NotoSansAvestan-Regular.woff2
0bf4b578be63230a55996832b14c4f141df1aab9be72d4a5122526f044603c8c  NotoSansBassaVah-Regular.woff2
9905fa317a5071cb99e006cb8e242a655e411f64b0e93d04d79cd4a0f1265b64  NotoSansBhaiksuki-Regular.woff2
a2849fdc4e72d957bda6b6717137540c65237f5ec8b0845cf27e898d3841cfcd  NotoSansBrahmi-Regular.woff2
1efe79259b77a4379fa81344adfb0f528e1cf1fb0172f96836efd6af9aa22c4d  NotoSansBuginese-Regular.woff2
fc926e3e6fa5809247316cc0b2551f03ddd35ebda51a303e7ed8a3c8cd458a72  NotoSansBuhid-Regular.woff2
0fa1308e2614e22a5e14249ac86f497857d45472624d12f0e5535a27f3ec4fa7  NotoSansCarian-Regular.woff2
d0ba8763f36149727423080881b7f71fd18835875cc8df31e3494ee185fc83c4  NotoSansChorasmian-Regular.woff2
7c4cbf0f215b838dd79ecbef214504a013bf64c022afee649af6a246eb23e9d5  NotoSansCoptic-Regular.woff2
e77e5bd9356f30edc1f1406d2e7336b21383f72ebebef5f9fe0109fbab6113b4  NotoSansCyproMinoan-Regular.woff2
a75f68a8d2af4c5e59d04789c7f6a0bede5a9585222892c5a38b23643952b08a  NotoSansCypriot-Regular.woff2
6bb31780624361f2c25f91641fc25f38fa4adc6390475b6944b4afdce6f8efb0  NotoSerifDivesAkuru-Regular.woff2
fcb11afb56b739850a36ed25dea4ce0f850007ce35cc36d2a3cedde160776af5  NotoSerifDogra-Regular.woff2
f37f684f82f17ae3e9d092a6a6ad8f74bce421603cb287e546faefae0d90f6f8  NotoSansDeseret-Regular.woff2
0bbfb3355f6f77044094031699e8951589ad2060e3ba8f2a1663b39ce166a5df  NotoSansDuployan-Regular.woff2
c7cf50400b861ff958734be476558a08c0a1fd67c3cc72c969d4d2460cf16ceb  NotoSansEgyptianHieroglyphs-Regular.woff2
6bf7047ef0ce7e26e828e1cfbef92a4c6161301d02e1f7e4c582d8c42fa16a3b  NotoSansElbasan-Regular.woff2
dd7a29d1c232f454a622d1cf444e483e64d0ff92cd5e5f6c1aed697d8773eb38  NotoSansElymaic-Regular.woff2
fcc92ca28293396655959ae577cd579c9a8fc83aff485e11635045d8b29d3db3  NotoSansGlagolitic-Regular.woff2
96635ef8025e613a9ab66e42d2cfda2e1184b403764e51d451124b250c07badf  NotoSansGunjalaGondi-Regular.woff2
f37435cb7109ad90e9daa6d566539fcbd41f74f9ac6c7d0b828a16622c7ba65e  NotoSansMasaramGondi-Regular.woff2
7cf8e074404bc0fc749dc5b0c5c13aa81bb8019de9397fd237ab436902860995  NotoSansGothic-Regular.woff2
1b6311c08db0906d90b8e6f6ef3ae471f1c2a4022837498e40a21dd0efb0402c  NotoSansGrantha-Regular.woff2
c6cc5e8166a5c520d2a339829e92ce424762c8f0242aecb44c9460c5fd69778c  NotoSansHanunoo-Regular.woff2
dc62bd57ce55bcef27988d68cbd99ab111aebc60dcb9cb6741061add616abb07  NotoSansHatran-Regular.woff2
984ee72993d33a792e872d87adbea9a73cdf9f4fd7a3bbb491a37d748391fc91  NotoSansAnatolianHieroglyphs-Regular.woff2
db515e64024b4de33140d44417fbb3b2bbe76ef9406e1110d3255c09a43c5d08  NotoSansPahawhHmong-Regular.woff2
f01c794cec4182b0a724227c2ec23555ed4fc1322727edaaf581717883d85571  NotoSansOldHungarian-Regular.woff2
df4bd6933a869db638093b72ae0612e1ce42c69921ea176ef14421d31e220a1b  NotoSansOldItalic-Regular.woff2
310f45db0c15bf78045f19dc57a45f629874e2f067d0623be2d2261c5226b804  NotoSansKawi-Regular.woff2
aea9aede2e98d6e3d595fbb607ec48475a6d24f10358b00b040f2540b793c9df  NotoSansKharoshthi-Regular.woff2
1cca84fb993085bca91835df3f7e4684cbb3a0a7528b36874011d9bf60a2a1a1  NotoSansKhojki-Regular.woff2
d6ffcea579a47bd7209d36eacd5498021e008561e70db96cc056726a9d5b39bf  NotoSerifKhitanSmallScript-Regular.woff2
17340a8614efe0623764f04b3cf7cb6e81f21ac5a5c1f772732a67ff263a30b9  NotoSansKaithi-Regular.woff2
c061b3728c8d5e556f848ecf814491f0c8f11325b530efb151f53775eca9780d  NotoSansLinearA-Regular.woff2
483870a6b1c806e9bbf127a74d4b34870b9c81de15504224d3c188f8c039b970  NotoSansLinearB-Regular.woff2
f03af61fdb97ded385d78c889c27d5291968f36be7b48b2b7b5ddbf084c84ce1  NotoSansLycian-Regular.woff2
fb54c0d13d9b7cf6066660f388527dbd92f99c41c14f70ffdbaf158f5ca1d662  NotoSansLydian-Regular.woff2
550ffff30eafac31db8455fca9ea82fac699941fe43bc39c8be75817ef828a6e  NotoSerifMakasar-Regular.woff2
3d32d21d60e702b39dee1264eb964c0a0e949e81b15b29174a9b9b3a5f3fec50  NotoSansMahajani-Regular.woff2
41c0f0a2818db8bbcbaddafcc8b5fa6ae08dc04536e35194f560bee66798c6cc  NotoSansManichaean-Regular.woff2
9b313f62cafcb28f0b9d83908a5dab5ab88393bc1c7cdfeb9782fd4091c85f99  NotoSansMarchen-Regular.woff2
061196981d5b8009617a29ac3b7d35faf27f46e3dd4174ead6ba89fbfd6e7dec  NotoSansMedefaidrin-Regular.woff2
34de6a4ea9781aada967af99290f7afffdeda464e0fdefdf4e549bfbd8f6cce0  NotoSansMendeKikakui-Regular.woff2
8add2ad8d311e4be3815d1435d40c242e6c2793a486935c8d137dfe925db9f27  NotoSansMeroitic-Regular.woff2
1b5d00cec4fb2f2cf208ff331427217549a87169d90ffe00524da4a39fa7c9c8  NotoSansModi-Regular.woff2
1a9dcb4c45e733bb50d208aff579538bf128dc061684589bd521656bbd648848  NotoSansMongolian-Regular.woff2
e0e26309d9490860b8cfa2e5e2ce508af2639ce0066189a6b4c430660f0a0df2  NotoSansMro-Regular.woff2
f2056f8ec53157cad20f2f0f067216289615ba92ced0e080e44bbeefb2fa2df0  NotoSansMultani-Regular.woff2
e2a75019ca6d9bf1b5b58e35e0ac3cf43fc9d2bcab5b07b7bd4e9e5b35cd8393  NotoSansNagMundari-Regular.woff2
701c19f7fe81839f8f96095a3f4ff2e7a58fa75d2b795b5ca59005a878d50a63  NotoSansOldNorthArabian-Regular.woff2
8449fc3e1da386ebce45d446758c8585fd356ee8769e101f7ee7f4fa720b78b5  NotoSansNandinagari-Regular.woff2
58e763f611b75e26e82cb635bc62a07e91d1b7af180e7390ff19ba28b9cae7b4  NotoSansNabataean-Regular.woff2
cedc0e66e35dcff73098c733298d772b9a75795e47fbc6f69a68dfcd8537c24f  NotoSansNushu-Regular.woff2
618d945bf4984ba95e5eeaa354e00d56e59c1d1e47704a3832e61a899fc94650  NotoSansOgham-Regular.woff2
10d38657b8583843195125d36a306da150d9b52d46fa6ddadf7de9e4ef02b7e7  NotoSansOldTurkic-Regular.woff2
150b514e08ec1192d88a445b948d32098a347e8eb35ef8d99b7092f240604b89  NotoSansOsmanya-Regular.woff2
ebe4f1c28a5b07d79b3caeee47a45dde9a215d03fbf48211c0c8a21dc42490ea  NotoSerifOldUyghur-Regular.woff2
091fed840df780389fa5d23ae41788ca034d1ff7fbd9e3b2f3425113e6977eb7  NotoSansPalmyrene-Regular.woff2
bd9eeaf714fc013021aa8908118689edb0ecb986cfe25536ea9db54dca78ce6d  NotoSansPauCinHau-Regular.woff2
e0dcd10355725ce3bfb8c4ca04143e3e605dbb1384d88a2de1b4cb01def5e5d1  NotoSansOldPermic-Regular.woff2
b3f8aa85efb17e9017f2eff478e8f2f680b7e67c1de36c0281f93cb8ba4f5063  NotoSansPhagsPa-Regular.woff2
307e053677bd47dec29190539d42e28087c04cc2677b0321695d5ba24297d444  NotoSansInscriptionalPahlavi-Regular.woff2
903e406337032d99c76da2c8bf07617516d54309c9ccae1a34667d35e711ba0b  NotoSansPsalterPahlavi-Regular.woff2
e9f92078457c892b6cdb79bf5c4f9ff60070f973c76f1da26bfcc33bfcf8ce98  NotoSansPhoenician-Regular.woff2
9412c315e03b86182e07d04c3fea9d68cf9d31555571c13420e4696b3462df6c  NotoSansInscriptionalParthian-Regular.woff2
40037554a71db6d14d0fa41cf07f8713383d1f7e53a2f3da8955d12fded203a3  NotoSansRejang-Regular.woff2
02cac4b8dc69d4e3f022c0ac5ff7c687e2c9ac8c034a4bca2e92a8f2366bf878  NotoSansRunic-Regular.woff2
0359378d4ee10a5ae1d79db154e27ac54d47716c6a5439407f1dd1cbbd166f5b  NotoSansSamaritan-Regular.woff2
e32cbe2ae7d30cdee5ef1c1feef0965493ba33694120491b5433cdadab393482  NotoSansOldSouthArabian-Regular.woff2
d2181c84b9f54418aa44cd931fd3bee605794bd94745c24a63c70ac7aa2b9afd  NotoSansSignWriting-Regular.woff2
4ec88ae6e4c3d64d39bd276f2e1d6b9185aabf3c3979265cf44df30f8caa4fee  NotoSansShavian-Regular.woff2
9080636b9362a3b2aa79fd0adf0e8b87f57ea7fab13420e5fd05228930cd90b5  NotoSansSharada-Regular.woff2
5609912a5026c9e3efe92f115ee3ad6a9e11f44f8a038c41b4bff2e259ff990c  NotoSansSiddham-Regular.woff2
3ec9311ab0e0263fec15202020f11e6aaa7076f1c013d2f784bbb34ddb2aa29e  NotoSansKhudawadi-Regular.woff2
cdfdeb9fd568a618f1e64f36aae7685bcf74f56cb59efafe13a2061e407c16d9  NotoSansSoraSompeng-Regular.woff2
3bb3809f061cfae89cfd03e4900f7fc0ca99737ed53e4c5f97600977547f12a2  NotoSansSogdian-Regular.woff2
49e6e5184e10dea75ee8948094dc2b21f317aa33ab7ea96a5fdef5ff5a76d963  NotoSansOldSogdian-Regular.woff2
e6a1cd5ec19b1c85d408a2080c2b9bcf8163091bc40ec9708c3fccdc6ba3ce16  NotoSansSoyombo-Regular.woff2
f96f88d77eea726c21d5138a9441acc831e0c5eefae792b4f15a9f0d4b54f139  NotoSansSunuwar-Regular.woff2
0451afd604d426c0e80bc2aa09223960b3ee6ca80346d9a8a0412828569f3644  NotoSansTagbanwa-Regular.woff2
18177e167ff160350b7193ea256ae8c63f1020fbc2598fbf32d5b1b4a3e675d9  NotoSansTakri-Regular.woff2
693f88ab17ef43d9869c67107c8c213ed4718c9015dd5b7d4b5d2a30a4589922  NotoSerifTangut-Regular.woff2
84676982781ede611af94543f1bf01759c5ea47d3e4735c5359624d1722333ee  NotoSansTagalog-Regular.woff2
37e684e3252b5f46944776e6d3df9a29c9f5e9b5fc030cf39e288cb031ffb8d3  NotoSansTirhuta-Regular.woff2
1a2885d4252d07faf5b013dc80c842ff1caee6e9624f884cd519592b5d13edca  NotoSansTangsa-Regular.woff2
31dc3cb4653890c98bcdd42ade71ed152f90b68dc7d30fb5a5407350bcc36aa3  NotoSerifTodhri-Regular.woff2
d08a74b85b8183ed8035d049adf817c37b6a2860a99c79a406fd5e03cea30db6  NotoSerifToto-Regular.woff2
5e15a85ffcab43977ef7304348f8eba53b90f479968ad5f162c5d29de2e354a6  NotoSansUgaritic-Regular.woff2
d0130b0e288a5a0395f5f116c47016e3e86235f1d069a8a97622cca1827cf198  NotoSansVithkuqi-Regular.woff2
304e1d013f26e5dbe823866a2419eb4e19421e66a3d91dc1ded348eeb6f142aa  NotoSansWarangCiti-Regular.woff2
8bf70441f3bff990b37d5ce7e5bee2ef50effa81aee744fe5bcc87ec3e7050d8  NotoSansOldPersian-Regular.woff2
a6445f9363e34f5d5f3194eacf1cde9beb402c074c5b96ca1047a36d18bc557b  NotoSansCuneiform-Regular.woff2
2a3945e67f1e69d604e93d90cac2eeb2652e681dcbf957fa2e8e3c2732376556  NotoSerifYezidi-Regular.woff2
e45ead9e0e30e4c2a5e3f80f61a851f0f48e80d239dbcc8ebf38ae86359f501f  NotoSansZanabazarSquare-Regular.woff2
04f79c94a3b29cbfc882c6cddbe4a2daade6e7e5bcee3e1989c1fed40f6e63ba  NotoEmoji[wght].woff2
98946a67c0feaead52758ec7e0a981b62a40e8bfa2c925415f6a219058098820  NotoSansMath-Regular.woff2
6cc768ce66ef3e6c4d909005c39a94182106060fc2b0acec86bf0fd9bcaf4cf8  NotoMusic-Regular.woff2
adafa251df73a0c300ca03e0fdb4c3b457e4b5cd122ac3570ec123958b29dd96  NotoZnamennyMusicalNotation-Regular.woff2
8e1e700971f33bba9fe36c13b6b1e4788ed59dd526b6457f6c33f82760f2b811  NotoSansSymbols-Regular.woff2
39029a9928c61b81e63d3e2f3428da05984b970aa47fb3cb022dab5068fa6d61  NotoSansSymbols2-Regular.woff2
a9bf3fb075e8b7f1a8635e29c736049a564de7a08081c3f7360abb38ea89b098  NotoSansMayanNumerals-Regular.woff2
e6285aa3aae1252d48034cdb94fda0f45fbb1e379e1de48152c05aec954653a5  NotoSansIndicSiyaqNumbers-Regular.woff2
5d7e12ffd57648c2bb25b51e6136ec81deea00494e28c47516ef26ee29815a03  NotoSerifOttomanSiyaq-Regular.woff2
bd86ca02f087d7f3c3788ba458fb6b73744c7639ed276b8d870dba6def6c40d0  NotoSansArabic-Regular.ttf
73bde9f3c63aa5ed39236e8a2837224605210a98b54d65724676c0119fcaa24c  NotoSansArmenian-Regular.ttf
5dceda02816fece18ea6796f474f5d3170f1d862f21b1e809cdc94b1caa4b6ec  NotoSansBengali-Regular.ttf
f3961a9cde016d41a4879aecda1474d3a36d6bf54fa0e4643de029cc2248b0e8  NotoSans-Regular.ttf
9c7d935139ea6a1e6ad9dbac4f6d27ece1e04bca8123c8888d00a0f9df4724cd  NotoSansDevanagari-Regular.ttf
86b9c07c049e68438388d00a34033fa28cabeef91b26e1bbed67512d360166d4  NotoSansEthiopic-Regular.ttf
f4b229b126859725b75031dd8c051335d20c85e4eb6d525af28f3e83e471baa4  NotoSansGeorgian-Regular.ttf
18727143b8eadade0a59dca80959ef784bf8d55e07285d1b4096594dbf829f0a  NotoSansGujarati-Regular.ttf
2454c944fda799d2861f11c03e492c453e33083dd1e8d99bd6baac8de71ad0f0  NotoSansGurmukhi-Regular.ttf
04272f5600d0ec816d31d0df73b23aa8d3501ea359ebe820da31c11ffcf00853  NotoSansHebrew-Regular.ttf
2870274619c2a4abe5d6b11fcb7c4a372eba765b6b7881d459b0eb0a609a68eb  NotoSansKannada-Regular.ttf
60c10dbfae33a44f1897cd939789bd173aedb7c7dc0a9af389a737e33cb7e548  NotoSansKhmer-Regular.ttf
d3976b0ac08702c54999ff42eae295d1597fd73b44e0c57d7f4917524e18afbe  NotoSansLao-Regular.ttf
cc39bb1f7d63b582a2aec1abf2469a43b805a3523a27e0a0eee8cd32702541d5  NotoSansMalayalam-Regular.ttf
f4be6ef43871516d8347c5217a2033991b8ecda2dd1200007c2fb431a66d64db  NotoSansMyanmar-Regular.ttf
a16645d056017927406546aa78e4ce15e782fd8783467267b75450453d007415  NotoSansOriya-Regular.ttf
46d5b54952a624e6e3981e0968aecc5464f3b1081131dd7a1fcd42fbf7966471  NotoSansSinhala-Regular.ttf
6634d9cc97a726e670df41281dd32b167a6b9b71f2036e19671ff08fdde0c292  NotoSansTamil-Regular.ttf
dcb86a5da09365a2d73d725e429403dca988e6d50c1b1d564579a25dbc18bd29  NotoSansTelugu-Regular.ttf
7543935bdcef770c9d3dd54222651b29040e5ec82f3bc58542392b2c7a9cbd3c  NotoSansThaana-Regular.ttf
d4303fe9c63ebb72759ca8b6d2040c8ae81689f7d08d7b91c656154382b49313  NotoSansThai-Regular.ttf
7292b2c76cf5c9b81e5362d88e0cb0a16b9d92827f86f945203014b049fd2fc5  NotoSerifTibetan-Regular.ttf
e723b210127ffd4aa2f467c3d417d0764168296c9457ca42e498c7258956f2ce  NotoSansAdlam-Regular.ttf
cee58a184e7e00c4332087ac01870a69ac52fd5fa17ea3783ac728c945af1827  NotoSansBalinese-Regular.ttf
cdcda48acdf2bf3d39accd6b3ba8d4a61a34df5e80c58e10366a346c97388ec6  NotoSansBamum-Regular.ttf
e92e4bffffc64f7265ca9da1097e8b8be31fb963b8148edd06d1a22e1a449160  NotoSansBatak-Regular.ttf
dc9af5661f93742f3c8ae5ae524268c77d915c8e1c70d02e37a5b57dca97d34e  NotoSansChakma-Regular.ttf
dc212a1c1cd2d9c30d954b3fbda0abfbd2e30273032a3d4352e1a8644f50e39a  NotoSansCanadianAboriginal-Regular.ttf
d48a34e02b4096eb3f2e008b74459789540598c2274d65fc53012517d0b08d92  NotoSansCham-Regular.ttf
4460410f1a089f79af329d5d26e09381ba553a05baa7c1f3c352fc43bb96878d  NotoSansCherokee-Regular.ttf
e9b64378074f005e35de1a563a05aba00c2de83116d5e923532a77b2d9a37b2f  NotoSerifNPHmong-Regular.ttf
016f43b042c0b01e29688f71607e5d6fdb0effef6fc7aa3aa8eae6b4427fdca8  NotoSansJavanese-Regular.ttf
b4ed32acfe50f0019f55b5440a6ea67cc3806b9f9522d542391ecc9beb5d4772  NotoSansKayahLi-Regular.ttf
f07591d877c315027d1e8945143c6aed351f43561af1b102364ad9ea70d47d2f  NotoSansTaiTham-Regular.ttf
e3f52772d537a0156efa2dbfb7057f154485990df555ef15bd37e5046907dee6  NotoSansLepcha-Regular.ttf
5cea5d0f2a089c36ea24e8481f65a2aff5d4b0890db440326cea2c808f82d582  NotoSansLimbu-Regular.ttf
61bbab80b823643a4db2ec31c1f64167dd023fc85b245f0f53de4cdbb853e849  NotoSansLisu-Regular.ttf
a4b3656eda324e5d895abdef3796b56e96bff04818b07c0298b85c1e5f061c85  NotoSansMandaic-Regular.ttf
2b66fa8f6a094d50a55b5db6385567f2252b1a89e765a9c30c8b66c5bdf466fa  NotoSansMeeteiMayek-Regular.ttf
b772e089e2298380589f8cdea1f53da9e8ad0aa3e2edbaaaeb8704cd5072309c  NotoSansNewa-Regular.ttf
72107ca6885331147fb0ca4d7a71f96e6b3e989a75d66ef979a96966b28f8526  NotoSansNKo-Regular.ttf
47cff9f151ef1eeffb79f1bf2fb303896e1f817a2b14dcdb23b9acb649cc55ce  NotoSansOlChiki-Regular.ttf
c40ee76873264230f5052e3609dc2069ba77b13782652e156bc1af1fa9005f19  NotoSansOsage-Regular.ttf
d8cb66dfa18893b9eb525f204d7225d8d7ee675eb2140164aa0e583f51c52936  NotoSansMiao-Regular.ttf
d0ac376c8eefb67d3df502b81248c9f2c340385016398c6ccd7b14dcf82a4b44  NotoSansHanifiRohingya-Regular.ttf
3fe489f7eb2e7b235f24e05a4403777d3b2c9ad735deecafe05303bb4716d2d2  NotoSansSaurashtra-Regular.ttf
509e8c42367fab9d06dfcbd0327fd9512149812609c7f500c7b159ed17c5fe05  NotoSansSundanese-Regular.ttf
4b594b82bb7481e9154cbc8eb7fcdbd02748c73cbc7c40790961044033ceb946  NotoSansSylotiNagri-Regular.ttf
1ec0391c549b5e63e4f8d810b4485a64c5551445bfb2bdbf309ce8368bef9d4c  NotoSansSyriac-Regular.ttf
34263113e4d53e377faeaafc53d2c7b142a0e344e190b9de7b185a66756c4631  NotoSansTaiLe-Regular.ttf
8fbdf8c1ad04aad87ba087069db7b7ec6194e251522da01489fe28a73153aec9  NotoSansNewTaiLue-Regular.ttf
6857db6428a228ee990a511dfb931fb74b99568e26e71afc12942bf6bbe56450  NotoSansTaiViet-Regular.ttf
bfc82bcdf511b49a1579023610a7aeb98256b7d8dab5cb0c75d7a09eac2d5431  NotoSansTifinagh-Regular.ttf
ea03a953e2c578c56e17c5baa2e717e9ef0218ccb4ab221c11ec0604814377b3  NotoSansVai-Regular.ttf
01668a00c1c7a3a65f6269c27c3295c09aa714a7677914bba137ebf18e7918a7  NotoSansWancho-Regular.ttf
ab2c82578a368ad99e08ec4b299303c7f16830768df7278605d382fa1d0ee14b  NotoSansYi-Regular.ttf
8bd42b9e9a852e38dfc7d6821d8c939697886e691e15cf644d1eccc40f7ac2b4  NotoSansCaucasianAlbanian-Regular.ttf
8153650d7fc1362a40b6cb355291e1d2718d82835790cd542a2521cba53c8fd4  NotoSerifAhom-Regular.ttf
5b3bd3e7b17591a957bdb22fd411202e37badecabe6386a1b419e60116e3199f  NotoSansImperialAramaic-Regular.ttf
ef45f335aa9dd2d3feecd52ee4195dfe509a6f17dfb06f31c7b955724feb734f  NotoSansAvestan-Regular.ttf
7d8e76424575d11c8bd1e749e3c88bed1849a7d7678afe9f4792534f6672e110  NotoSansBassaVah-Regular.ttf
da638c47aecc6d7fdb945ce98ddcddbbe8a141e4bfbaf34380254e70f1b239ff  NotoSansBhaiksuki-Regular.ttf
5607e874c4793381e22ba7800b748de43f801829e6b9b49f7b7b2cc3973027f6  NotoSansBrahmi-Regular.ttf
bc005e5bec25e6f80514023397c620850f766783f194316c341a14db610ad36f  NotoSansBuginese-Regular.ttf
c617e108d7b95c105cfe8cccf3113b25c05b06466c21e44d2595e57d608e9718  NotoSansBuhid-Regular.ttf
51684a2abf9bdb8a2709e4792d7577aa80ac7d31d505735b5d6750406f11b43d  NotoSansCarian-Regular.ttf
9d5a0971077f541748b88fa93f8a01c21f6089aaf7fe446b6bd9f20e5300edef  NotoSansChorasmian-Regular.ttf
37712bf2c7e2d0b9597769663a7b7db97a7845a34ae1bff85d8285a45a4771c0  NotoSansCoptic-Regular.ttf
cdf993c13853889cad11d6f840d6cf8926ce28b0e6dd1fbfd6305f538fef43e3  NotoSansCyproMinoan-Regular.ttf
23f97e6a1d6f64d464e6a209e607da9e2b1fc3b2aab39ffe285371df72d70723  NotoSansCypriot-Regular.ttf
330cbe918a0cf52cc3e1eaa27114a077466d680af7819867b85cb27b64a2b07d  NotoSerifDivesAkuru-Regular.ttf
f2a5287a3b9d0a9a833c80b6c037fc998bc70544ee5f91f0245869013e171ae3  NotoSerifDogra-Regular.ttf
0813aa095d67ca91a8741cc30e08ad0bda57e3444ce5240c9fc1821a7a978d70  NotoSansDeseret-Regular.ttf
969d84fe2f971de6bc7bf9b25698a63019967ca2739e4ec9ddb7e355aebbe0f5  NotoSansDuployan-Regular.ttf
38a33a230624671eebedce95bd4237f7b3b2bb1fa25688ff959bed4070a1ea95  NotoSansEgyptianHieroglyphs-Regular.ttf
4c0703284483476a1077ae50b93976573197a9e673193bb2eb7202bf6e2f3446  NotoSansElbasan-Regular.ttf
29571749fede39715b09cbadbfedcac089acf33475137a0aac7addd91d333181  NotoSansElymaic-Regular.ttf
bff02d40f6854f3e1c8bc2825277876f29b79a95c1ab26acf973237d8b17883e  NotoSansGlagolitic-Regular.ttf
a95ad487aa1249e0fb2a52c0f760c5e539d345c55afb72f714f616b046a3a762  NotoSansGunjalaGondi-Regular.ttf
da26087eb956e722a316a531a42f9f1ee8f8b60bf1a313c5763d71361c729c80  NotoSansMasaramGondi-Regular.ttf
244b01edb423d34cd4e4ee3b10ff442adafb6debc1e69bd268efae0ec917c0f1  NotoSansGothic-Regular.ttf
8b1ee1ea887d181bd68fe41792c75feabe387f8e663da51348233a2193ab277f  NotoSansGrantha-Regular.ttf
00c44c4375203825b1a2e2ad489291f6695724c7340418c725be919581a55d5d  NotoSansHanunoo-Regular.ttf
fe2ef794621b1f9a491c027a5537b6c6f96db5a30ff561cfb2a7cb037e843403  NotoSansHatran-Regular.ttf
42d15a8dbf397f967f23f662a57990c269137002f52ca5087c444c1465da0dd2  NotoSansAnatolianHieroglyphs-Regular.ttf
5282a795a69ccf857dee740255293c6eaadc14d0d2744d69a54ea604bfc82814  NotoSansPahawhHmong-Regular.ttf
eb429f5e054e264205f20264aac9e1df1afaf2f9fb51f404e28d850e563dd87c  NotoSansOldHungarian-Regular.ttf
71ceb944bcbb377b2684110fb700cf8274e9064c7043354baca00c8e9bb939da  NotoSansOldItalic-Regular.ttf
a39966194d54a22e284f381ff3d39b5b6739bb8dc1132cce3fe1dafc985d9981  NotoSansKawi-Regular.ttf
c1f02de3088c06cbe8824f8c92707e34fd56593a7a0e3a33b92288b558b93e76  NotoSansKharoshthi-Regular.ttf
763f5d2042c2816ccf43b48372b25d31275788bfe7edd6f24643b83497980a26  NotoSansKhojki-Regular.ttf
53434afa8313ffb127235c1b0b9a9eb396b8f831a75bcf111e8887eff20ebf57  NotoSerifKhitanSmallScript-Regular.ttf
ba33fd78d18df942260c53df4080254901aa7c3b69678c7571d680bf063a5e2d  NotoSansKaithi-Regular.ttf
d02555d4ac3b990d8078c7aa83cb38e95ea25860383b2071dba7c39279569dce  NotoSansLinearA-Regular.ttf
122f80a3b0a582b175fbd7cc3c30d8fba36b9bb965316f85ee9e9afe9415de4e  NotoSansLinearB-Regular.ttf
917624bc78331f84dd338eab83f21e0cdddd91ef94a2bb6f1dfff631fb3e634d  NotoSansLycian-Regular.ttf
6dbc48fbf04ae04021c78273492dbab284eb8ffc2cd12fd3d0b61813b123162b  NotoSansLydian-Regular.ttf
59f80cf2f403ada5b38d0d03fa59bf68acdc48165dc35b39817bcaf951f1015a  NotoSerifMakasar-Regular.ttf
b1d815db4fccdf7053d798d0c98a5a40574529ac9b1bcf08050c47edabaac079  NotoSansMahajani-Regular.ttf
8d4b476b91110463e44d6eb91885b4457167598a6566f39bdbe13208e3460256  NotoSansManichaean-Regular.ttf
fb40b1294e8f7f4e93f9276b2c3d2972a2643511394eb3db806e0e257b62b893  NotoSansMarchen-Regular.ttf
4c0c75d21179cf4064275febe19948c4142ce9922e5c7b6d14ca949af917c383  NotoSansMedefaidrin-Regular.ttf
b102ac61dfe23f1f8344559ff38f4a5e99837edc66a65b6431c630d74d5d2dc1  NotoSansMendeKikakui-Regular.ttf
2baf503fa5c041fd025493de311e45b8680c9f0bb471a8a2418aa4e47a4b7edb  NotoSansMeroitic-Regular.ttf
d4515137b7da6ede55d1b0fb2bb34ac83822f847b8243a4960709c67739bce48  NotoSansModi-Regular.ttf
2986e50b7c66b7cbc42a0d82cc8143697a25ef56e134fe19adfd685c5f4ea57f  NotoSansMongolian-Regular.ttf
7751f55ca7a4648cb08def4be602de973a5783bcd7a67e302c5b186eaccf3821  NotoSansMro-Regular.ttf
aaf2224f8be8042764e7d6f38331c95918459d416fa3cdb7b60260cdfc0630d5  NotoSansMultani-Regular.ttf
9a5453c6749680e2fa4b21335aca32077dea6476f71e4c406a8650bf72eaac40  NotoSansNagMundari-Regular.ttf
807b2d62cd2a99986bd9f17a56f0a5e93c720eb223bee3dda47a126a9b7365b3  NotoSansOldNorthArabian-Regular.ttf
8a8aec2e37aec3e34c0601fc61c4b54ec9e3facb1b62bc3e18b7910df1ffd442  NotoSansNandinagari-Regular.ttf
7ce0e1a9d18e15b1a7925a6e10ec8681e6fee131eb5536e80b0e7d7f3d2e2e33  NotoSansNabataean-Regular.ttf
1a596b0a53d4352e92aefe9f462b29461a70cb6705f38bb2c9ff2fdead35e0c4  NotoSansNushu-Regular.ttf
05bc7419c03f7346b9a4199fd7b6cfc29dbf7f9b27f6a769ccff482f6dd242d6  NotoSansOgham-Regular.ttf
48618c6966523002d336fbad247b01d26ccfa084d93cf7d029784980ea1162c8  NotoSansOldTurkic-Regular.ttf
70f7728a382ef1aa6974e7cd66e6eb7b1ca433742d27747e143c139bca64d097  NotoSansOsmanya-Regular.ttf
43dbcace1c1cdaea006a6d7d7c9d9b3486125b438b0419d1408ca64c93cc7539  NotoSerifOldUyghur-Regular.ttf
22796645aff3c6eca0fc0d329aa5f2a9cd760402af19260e5bcdf325989a19e4  NotoSansPalmyrene-Regular.ttf
e86c01e4f3a893853ab01aaebf03fb44bf1f7e1dbd9d4d2f799b8ef4a4211e06  NotoSansPauCinHau-Regular.ttf
e3a949984a83c0d8b37ba44f82857f2ca1e2c23ae91e7d11cfd414039d356abf  NotoSansOldPermic-Regular.ttf
ad1d57202a3d71241822d984d53b4f458a89fa403c73e56010ea65fb367a9299  NotoSansPhagsPa-Regular.ttf
1776a4a688e99a5c9720058e798fb82775b5763d57553f8912ef0fed3433ccbc  NotoSansInscriptionalPahlavi-Regular.ttf
24e4b484f2d59453af1f01b90c422d0d21ed9fd137acb8f4b576c3be99f266e8  NotoSansPsalterPahlavi-Regular.ttf
2634eebf43388ca27d9079c8b2fcae53eb026af46ba166ef4c977392f862219f  NotoSansPhoenician-Regular.ttf
70c2c24e5442cf4ae70af6b8274fccedc4807317fa7c3cf78272349c35bfb506  NotoSansInscriptionalParthian-Regular.ttf
ac84f549caba39e85d0d22a62f4fcf7dcacdf263d01527eb44388e96ce58d785  NotoSansRejang-Regular.ttf
3510a352a373b87ebc4564109903a833d9f8239251601189f5f0719b9b389acf  NotoSansRunic-Regular.ttf
03d28559df8c63f62311222b8bf568855b6175e7bbf2a8456af0811b54877395  NotoSansSamaritan-Regular.ttf
a4b93a852a42903fe8537f2d365e6121f0099506907ae9bdb4c6426d8bfccd8a  NotoSansOldSouthArabian-Regular.ttf
40fc556a170e3d22ecf943a610bee9efe3200d50604f17b0e25207f6535daad5  NotoSansSignWriting-Regular.ttf
d438d0b0df1fc1a70738418da70815336fa3b417b96323af7b9e3a678b9a5d56  NotoSansShavian-Regular.ttf
18642acfd4e849da32c5205ba7f55b9d946abc47292c24d88bfeecefb9430e8f  NotoSansSharada-Regular.ttf
eec5b7fffcee0a05f68d6cf390048bc90e8f6e0ec67590bfa1059f37175b3a02  NotoSansSiddham-Regular.ttf
9efe023882dd36fbf7d838a7c5ec30e1b22a44f9733af8209dc7b8b30fdd0711  NotoSansKhudawadi-Regular.ttf
387b007c076d16255f8e336ea2a6c3e1daa131528c1c05ef6bf0477ace32b132  NotoSansSoraSompeng-Regular.ttf
d549e30091f1039520f8e4aa372576a6174c7d7d6182d48e145deae10b287e15  NotoSansSogdian-Regular.ttf
a3b8c9799aab7b9b9170b6eb4955e8d8c58e52c37266faaca168d9fbaea65fec  NotoSansOldSogdian-Regular.ttf
e8bea2a22cc0502ce995b1615bb1c7d63598646458142e23b2386578bf7c3e50  NotoSansSoyombo-Regular.ttf
0d66add3f652f618c9ed996efb1b425a515231b313881b4c06b2e1c6d0700525  NotoSansSunuwar-Regular.ttf
7907b4a45f437347ff9f17bf3738f63a89bf42aec614f391eebdb11f4d3d518b  NotoSansTagbanwa-Regular.ttf
c14fb3d442ee9330d54d22aed37a9ee78ec4038055faa195d62661e4bb9988f9  NotoSansTakri-Regular.ttf
edcc5b7727fa4d1345d2fca93305c8b90ad88d4975152d4aed79564c9117db91  NotoSerifTangut-Regular.ttf
69087a0b8ad9a405b065aefefe0c298d9aa7f61b0de345566baf282c9e8282e0  NotoSansTagalog-Regular.ttf
3e3afdd9e75a3170565686f97d9b2024b77ef471000527275949a051c124011b  NotoSansTirhuta-Regular.ttf
38d92ec4dbba7a23966c2de72736224f94d02e5fb2b4d839344e732cdf3a4cad  NotoSansTangsa-Regular.ttf
4ded6e98752b13363cf01dad267efdd9481d556b9f2d5291ddcbda7fc7342727  NotoSerifTodhri-Regular.ttf
d0e8fa7de36fec052bb7074b8d705acf5bf2d451148610f4c2f97214b7e759b2  NotoSerifToto-Regular.ttf
971c2b4cc83996eb42b69f4da755f5f17abbf7de809edcf2dd97904d84899fb1  NotoSansUgaritic-Regular.ttf
599b581fdd5456aec9330bbb39a6f4ef72296c8e321dd87894868188b14bf894  NotoSansVithkuqi-Regular.ttf
faac53f5072d5b682f347c620d30068530a707a032c127359b6c55647700f3aa  NotoSansWarangCiti-Regular.ttf
9dd27b6ae6aec1a8a79e4778dfb2d7371a1a342635b9bbba2a7b32c7671d936c  NotoSansOldPersian-Regular.ttf
e287671738e7f686d4f5ad2166a03d66ee4f6eb6c087aa47778fe2039f84f2cc  NotoSansCuneiform-Regular.ttf
b222255b6e83acf0569734741b143eb0bfc3b0f7b18e06f31cf7cc9e52d251e7  NotoSerifYezidi-Regular.ttf
52f57958db04b118f4e8a61ab19d0a8da4cd3a29421fbce9e04f8a463ee1fc0b  NotoSansZanabazarSquare-Regular.ttf
de6c18832938afc99caf132b39d6a30a19bac7f2e812e28db2535b4608d27551  NotoEmoji[wght].ttf
b127e84699212b6b2ef50aff58e0ebebeec04ffe6db1b9eb9e209c8c3d97b4aa  NotoSansMath-Regular.ttf
26c0a28d7c6f96c70f1401db23066c5ea0ee1cdf155c79bc01ad2efb040de816  NotoMusic-Regular.ttf
b6ed2a11d2a653e14137a35e4c6fdaf5093434ac12964791ee195270828e7508  NotoZnamennyMusicalNotation-Regular.ttf
6eea9cb4cd39269ea9f95ba5c2735f80ae74049dfc9e1a7c932a5cfc8f0c3030  NotoSansSymbols-Regular.ttf
c4a0a80f0041ce4be81e2478faad22776d23edb98ae3f0d19bd37044820ecf9d  NotoSansSymbols2-Regular.ttf
ba50b51c3e404a5bb64ccc89fed3d6737c2379deeb7428e24c2bb9f6b52585cf  NotoSansMayanNumerals-Regular.ttf
5cf6d646800be777ca5fa822ff26101aa714c339b1eb8ca21629882014336e7f  NotoSansIndicSiyaqNumbers-Regular.ttf
bbbe47b57cd6145e63d084e2b62d84c6dcfde2fbce9cc3512c48c367ced44654  NotoSerifOttomanSiyaq-Regular.ttf
f2095b08bed08b23a6fe26112fcd679a2bee3f002eef077eb05d215ed1051bd8  fonts/LICENSE
500bb1ccf43df7bbb522112f9133a52b16e1c35e809632f5d8609b179152de5b  ofl/notoemoji/OFL.txt
```

`fallback_tables.rs` holds each crate's compiled-in bytes to the WOFF2
digests above, and, wherever `TINKER_FALLBACK_FACES` names a directory holding
the published faces, each published face to its digest and its tables and
glyphs to the record.

**The licence, and no reserved name.** Each face is under the SIL Open Font
License 1.1. For the faces of notofonts.github.io it is `fonts/LICENSE`,
`Copyright 2022 The Noto Project Authors`, the licence of the tree every face
is published in, which no family's directory overrides; the repository's
root `LICENSE` is the Apache License 2.0 its site's code is under, and covers
no face. For Noto Emoji it is google/fonts' `ofl/notoemoji/OFL.txt`,
`Copyright 2013 Google LLC`. The OFL lets a font travel with any software as
long as it is not sold by itself, and clause 2 requires its copyright notice
and licence to travel with it, which they do: each face's notice in its own
`name` table, and the licence in full beside the faces in each crate.
Neither licence nor any face's `name` table reserves a font name, so clause 3
binds no name of these, and a WOFF2 form whose font data are the published
face's but for the compression, which the test above holds, is no Modified
Version in the OFL FAQ's reading either way. `deny.toml` already allows `OFL-1.1`, and
each crate's manifest names it.

**Compiled into the library behind a feature.** Each crate's one `static`
holds its group's faces by `include_bytes!`, and `tinker-pdf-font` decodes a
face once a process, on its first request, behind its group's feature —
`fallback-scripts`, `fallback-scripts-limited`, `fallback-scripts-historic`,
`fallback-emoji`, `fallback-math`, `fallback-music` or `fallback-symbols` —
which `fallback-fonts` turns on together and `bundled-fonts` does not. A build
without a group's feature links none of its faces.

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
| `UnicodeData.txt` | Fields 12 to 14, the simple case mappings, for `css-text-3` §2.1's `text-transform`, with field 3, the combining class that the context of a mapping is stated over, and the `<wide>` and `<narrow>` decompositions of field 5, which its `full-width` maps by. Byte for byte the copy the shaping and content trees carry (SHA-256 `2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c`), which `tinker-pdf-shape/tests/ucd_version.rs` asserts |
| `SpecialCasing.txt` | The full case mappings longer than one character — `ß` to `SS` — the one language-independent conditional, Final_Sigma, and the rows of Lithuanian, Turkish and Azeri. SHA-256 `efc25faf19de21b92c1194c111c932e03d2a5eaf18194e33f1156e96de4c9588` |
| `DerivedCoreProperties.txt` | `Cased` and `Case_Ignorable`, which are Final_Sigma's definition in Unicode §3.13, `Lowercase`, which is `capitalize`'s *"if lowercase"*, and `Indic_Conjunct_Break`, which UAX #29's GB9c is written in. SHA-256 `24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08` |
| `PropList.txt` | `Soft_Dotted`, which one of Lithuanian's rows of `SpecialCasing.txt` is about. Byte for byte the copy the content tree carries (SHA-256 `130dcddcaadaf071008bdfce1e7743e04fdfbc910886f017d9f9ac931d8c64dd`) |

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

### `crates/tinker-pdf-unicode/data/mathml-operators`

The **operator dictionary**: for each operator of mathematics and each place it
can stand in, before an operand, between two or after one, the space either
side of it in eighteenths of an em and whether it stretches, is symmetric, is
set large, moves its limits, or is a fence or a separator. It is what an `mo`
is by default (MathML Core 3.2.4.2). The W3C keeps it in `unicode.xml`, the
source its *XML Entity Definitions for Characters* are made from, and MathML
Core's Appendix B is generated from the same entries.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `operator-dictionary.xml` | 151 109 | `1080e140ec75e6a9d0de03e17d6975abe732a071c37113a6e0b5a6285d166ca8` |
| `LICENSE` | 2 701 | `df7429635bacfb82b3e92c2fff50553949afd97389890d53a67b67cbf9fba68e` |

**What was taken.** `unicode.xml` at commit
`efed20d963c6f4f9f26645f385b28439f069f4e3` is 10 963 791 bytes, SHA-256
`8ad442b9360ea43f3ba0704f033c4e6db4c15356184838d000a4ac12182fb935`, and says
far more of each character than how it is spaced. `operator-dictionary.xml` is
the part of it that is the dictionary: every `character` element with an
`operator-dictionary` child, 1 156 of them, on one line with its `id` and `dec`
and those children, 1 177 of them, as they stand; the comment at its head is the
file's own copyright notice and says what was changed and when, as the licence
asks. `crates/tinker-pdf-unicode/build.rs` compiles it into tables, and nothing
under `data/` is opened at run time.

**The licence.** The file states that its use and distribution are permitted
under the *W3C Software Notice and License* at
`http://www.w3.org/Consortium/Legal/2002/copyright-software-20021231.html`,
which is SPDX `W3C`, already on `deny.toml`'s allowlist for XHTML's entity sets
below; `LICENSE` is SPDX's canonical text of that identifier, byte for byte the
file those have. The licence asks that its text travel with the work and its derivatives,
so it is what the tables compiled from this tree are distributed under too.

**What is not in it.** Three short tables the specification prints and
publishes no data file for are transcribed into
`crates/tinker-pdf-unicode/src/math/`, as facts and in this repository's own
form: which operators stretch along the line (Core's figure 28) and the
characters a tall or wide operator is built from (B.4) in `operators.rs`, and
the italic letter of each letter (C.1) in `letters.rs`, which the test of each
holds to rows of the specification.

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

The Encoding Standard's **indexes** and `encodings.json`, its table of every
label every encoding answers to. The **single-byte** indexes are the code
points each of its twenty-seven distinct single-byte tables gives bytes 0x80 to
0xFF, with ISO-8859-8-I reading ISO-8859-8's. `tinker-pdf-xml`'s `build.rs`
compiles them into `[u16; 128]` arrays and the labels into one sorted
`(label, name)` array, and `tinker_pdf_xml::encoding` decodes by them: an FB2
whose declaration names `windows-1251` or `koi8-r` (tier 5's FB2 row). It
encodes by them too, the same arrays read backwards: layout text written in a
single-byte encoding (`docs/design/layout-text.md`). The **multi-byte** ones —
index gb18030 and its ranges, Big5, jis0208, jis0212, ISO-2022-JP katakana and
EUC-KR — are the code points of the seven multi-byte encodings' pointers.
`build.rs` compiles all but jis0212, and `tinker_pdf_xml::encoding` encodes by
them: layout text in gb18030, GBK, Big5, EUC-JP, ISO-2022-JP, Shift_JIS or
EUC-KR. Index jis0212 is the standard's for EUC-JP's decoder alone, so no
encoder reads it, and `tests/encode_indexes.rs` holds that EUC-JP's writes
nothing of what only it maps. `MultiByte::decode` decodes by the same tables, all
of the seven but EUC-JP and ISO-2022-JP. No document is read by it, so a file
whose label names one of them, recognised from `encodings.json`, is said to be in
an encoding that is not read.

Cloned from `https://github.com/whatwg/encoding` on 3 October 2026, at commit
`a985b62a9b45c17da3e17a9f0a0b4e30c34c4a8a` (committed 2026-05-21); every file
is byte-for-byte that commit's. Each index carries its own `# Identifier:` hash
and `# Date:` line in its header, and `build.rs` refuses a file whose rows are
not `pointer TAB 0xHEX`, whose pointers do not ascend, a single-byte one with a
pointer past 127 or a code point outside the BMP, a multi-byte one of another
number of rows than it was vendored with, and an `encodings.json` whose
*Legacy single-byte encodings* group is not exactly the twenty-eight it
compiles.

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
| `index-gb18030.txt` | 843 967 | `746b3c55f1a8ec4b90b451f384437a17fd37cd51cd668456a28071a758d10784` |
| `index-gb18030-ranges.txt` | 3 110 | `874c6b6f6f74cf7d427ad228d5b41ddd9354fffd92a2259bf429f86e6baa7a1e` |
| `index-big5.txt` | 688 943 | `08e24270c8e95d998c994c03f907e972480dc01f58743e078654cc466203c8ff` |
| `index-jis0208.txt` | 275 768 | `341dcde7e8b984e9c7bbf5ed75c8da7c6087d47083a1a2b3ed558bfd5bef9468` |
| `index-jis0212.txt` | 210 734 | `6ac698a473822b282ff4f4d4f17873b970612ef9bd232e03941854c09b67c7ee` |
| `index-iso-2022-jp-katakana.txt` | 2 530 | `185c3c20c896eca514cde0aabf570523d3ae3624d0a3d39f71455f2d3ff0e207` |
| `index-euc-kr.txt` | 671 621 | `89af20dd867c84cefb710b1790229786cfef2bf11916361a210d81b90381e267` |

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
tree with the decoders and encoders that read it, and an 8-bit FB2 would be an
empty page again.

### `crates/tinker-pdf-xml/data/encoding-tests`

**What the multi-byte decoders are held to besides their indexes**: the tests that
go with the Encoding Standard, of Shift_JIS, EUC-KR, Big5, gb18030 and GBK, which
`tests/legacy_decoders.rs` reads at test time; nothing here reaches a build. For
each of the first three, a page of every character the encoding has, in its own
bytes, each beside the bytes and the code point it is stated to be (for Big5 a second
one of the characters that only its decoder has), a page of byte sequences that are no
character, and the test that states what each of those decodes to. For gb18030 and GBK
the scripts of their tests, whose sequences and expected characters are written in
them, with the first character of each range of gb18030's four-byte ones.

Fetched from `raw.githubusercontent.com/web-platform-tests/wpt` on 26 December 2026 at
commit `632168c802cb34916c0400998424dbe0e4f65a9e` (committed 2026-12-26), each file the
blob that the commit's tree has. They are the copies under the plain names,
`sjis_chars.html` and its like: the repository holds each page again for every other
label of its encoding, and tests of the encoders and of forms, and none of those is
here. `ranges.js` stands in `gb18030/resources/` there. `LICENSE.md` is upstream's
own, the three-clause BSD licence.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `LICENSE.md` | 1 500 | `5fac07febb0e2a97fb0d7b0def149ec08b642e1ba4b9c345283ab1cbd2af6570` |
| `shift_jis/sjis_chars.html` | 369 368 | `1009e8b18f1191684494cf7e4d582cf8ba2680dd698c3f201822438cb94f76cd` |
| `shift_jis/sjis_errors.html` | 282 | `c500d92164fed90690eb0a1a2fa5014a8167194be7c6a67c80c26d09238c21a6` |
| `shift_jis/sjis-decode-errors.html` | 2 865 | `f2168c8c1c59d88d050ba96ffe850c5d3c27b281d20225833d192f88b9311534` |
| `euc-kr/euckr_chars.html` | 852 307 | `1391918e232f6a0146a1a5993e24e6aa38fb3dfccb8567f955422ab53d976c96` |
| `euc-kr/euckr_errors.html` | 246 | `bd3f3d69755753290ebf11bb5d89615e8a3d72ba012385ae8fad777d8b24e702` |
| `euc-kr/euckr-decode-errors.html` | 2 418 | `11bbc1c1592d648a5a323b2ff22fe665231056f1e6de2faf017ae4c5c7f8adb5` |
| `big5/big5_chars.html` | 732 797 | `d0882e654706361afb03ca855f1d02bcc884d553dedbed9e8ac88601eb7abcd6` |
| `big5/big5_chars_extra.html` | 123 646 | `2571ddb84c895734d842e0acff0e8e88c2b977726a30032d89fa1da32b90f170` |
| `big5/big5_errors.html` | 242 | `43510258c146da1be1c38d66ea9788ad19ed69b7b2f4f07f984fa5f71aa09ec4` |
| `big5/big5-decode-errors.html` | 2 411 | `a85ac2e7a3cb95957e9af04c30ddc42f252804b182414090115284d5cb075475` |
| `gb18030/gb18030-decoder.any.js` | 4 573 | `c7871d3d6fcf91b59519ae299ca620d912760f4d47d4656026f73d4a207ec11d` |
| `gb18030/ranges.js` | 4 080 | `8b730dc548944e5923e9e94e5ea2dc2730a6d0f0de65c638c0c700f6a9d0af1a` |
| `gbk/gbk-decoder.any.js` | 1 842 | `8ba750a62001e502135fdec8698e45744838bb1ff3008ac3e49f86fbcf8b4dbf` |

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

### `crates/tinker-pdf-cos/data/grammar`

The **grammar of PDF's objects**: each type of object that ISO 32000 and the
references before it define, and of each of its keys the types its value may be
of, the version that brought it and the one that deprecated it, whether it has to
be there, whether it has to be an object of its own, its default, the values
there may be, the types of object it leads to, and where the standard says so.
The PDF Association keeps it as the Arlington PDF Model, a set of tables for each
version of PDF.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `tables.tsv` | 608 437 | `40cb2c6f52743cb23a8ffe144294fbdae10979effcd0a6aebebc06e618688bfb` |
| `LICENSE` | 11 357 | `c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4` |
| `NOTICE.txt` | 1 247 | `bd4078caebd7842fe203a6c33001da4de9d70e7c7652212b35f74483833e0995` |

**What was taken.** The nine sets of commit
`0983c7dd39f2c7ac82f43c1f492b62187a241384`, `tsv/1.0` to `tsv/2.0`: 2 852 files,
one for each type of object of each version, of 18 179 lines. Much of one set is
in the next, so `tables.tsv` is all of them in one: each type a heading, each line
once, behind the versions whose set has it, in an order that is that of every
set. Nothing else is changed and no cell is left out. The file states of each set
its types, its lines and the SHA-256 of its files, and a test writes each set out
again from the tables that are built of it and holds it to that
(`every_type_and_every_line_of_the_tables_is_loaded`).
`crates/tinker-pdf-cos/build.rs` compiles it into tables, and nothing under
`data/` is opened at run time.

**The licence.** The model's software, which its tables are, is under the Apache
License, Version 2.0, SPDX `Apache-2.0`, already on `deny.toml`'s allowlist;
`LICENSE` is its text and `NOTICE.txt` the model's notice, byte for byte, which
the licence asks to travel with the work and its derivatives. The comment at the
head of `tables.tsv` says whose it is and what was changed, as the licence asks.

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

### `crates/tinker-pdf-css/data/quotes`

The quotation marks of each locale of the Unicode Common Locale Data Repository, which
`quotes: auto` has in a text of its language (`css-content-3` §2.4.1, whose note names the
repository as where such marks are kept). `tinker_pdf_css::quotes` reads the table where a
mark is asked for, and it is in every build.

Cut from release 49's `core.zip`
(`https://www.unicode.org/Public/cldr/49/core.zip`, 37 372 589 bytes, SHA-256
`78403d8d6fb1fed6e208bf9001bf5be00bb5abfd9f8110dae062bf49309d6a89`), of which the whole tree
is a hundred times what the marks are. Each line of `quotes.txt` is one system of marks, the
`quotationStart`, `quotationEnd`, `alternateQuotationStart` and `alternateQuotationEnd` of a
`delimiters` element, and after them the tags that have it, in lower case with hyphens. They
are:

- each locale of `common/main` with the marks that it resolves to: its own, in no lesser
  draft status than *contributed*, and where it states none its parent's, which is that of
  `supplementalData.xml`'s `parentLocales`, `root` for a language in a script that is not its
  likely one, and otherwise the locale without the last part of its name;
- a language and region that `likelySubtags.xml` gives another script than the language has by
  itself, such as `zh-tw`, with the marks of the locale in that script;
- a tag of `supplementalMetadata.xml`'s `languageAlias` that is deprecated, legacy or of a
  language in a macrolanguage, with the marks of what replaces it.

A tag that has the marks of the one it is cut down to is left out, as is one that has the
root locale's and is cut down to nothing. The lines are the longest first.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `quotes.txt` | 1 128 | `1888a079db851fac51dd7760b5c6fdfa83d44927725e3aeba7275426d8b9f11e` |
| `LICENSE` | 3 193 | `65eb33419e22a297550a811b5b535f5e532f9a7e0114b516c0ea18afd53c3804` |

**The licence** is that of the transform above, by the same file of the repository: the
marks are its data and not its specification.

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

### The prefixes of XMP's structures

`KNOWN` in `crates/tinker-pdf/src/xmp/write.rs` has eight pairs of a namespace
and the prefix that its document prefers for it, for the fields of the
structures that properties are made of. They are facts read off the lists that
define each structure, and nothing of either document's text is here; both
carry "All rights reserved", and neither is in this repository.

| pairs | document | fetched from | bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `stRef` | *XMP Specification Part 1*, Adobe Systems Incorporated, April 2012, the text of ISO 16684-1, 8.2.2.9 | `https://raw.githubusercontent.com/adobe/XMP-Toolkit-SDK/main/docs/XMPSpecificationPart1.pdf` | 511 034 | `e0056b9d5c29d4d21eda1856cf947b54cee3013944638a9871aed7d67a949090` |
| the others | *XMP Specification Part 2: Additional Properties*, Adobe Inc., 1.2 | `https://raw.githubusercontent.com/adobe/XMP-Toolkit-SDK/main/docs/XMPSpecificationPart2.pdf` | 445 056 | `1749401a460699a4f5f69d74f6f4a619e94632d136584fd86d3dc3f59189f759` |

The first is what the model of a packet is written from, by its clauses.

### What tells a number from another

The tables in `crates/tinker-pdf/src/patterns/` are facts: which codes and
lengths numbers have, and by which weights their check digits are reckoned.
Nothing of a document's text is here, and none of the documents is in this
repository. [docs/features/editing.md](docs/features/editing.md) names the
publisher of each national identifier's rule beside the rule.

| table | what it has | from |
| --- | --- | --- |
| `CODES`, `LONG_CODES` in `phones.rs` | the country codes that are assigned | ITU, *List of Recommendation ITU-T E.164 assigned country codes*, 2016, fetched from `https://www.itu.int/dms_pub/itu-t/opb/sp/T-SP-E.164D-2016-PDF-E.pdf`: 497 873 bytes, SHA-256 `c52a37282b51777656f18b5200de3433b8af5985384037d4c5dd963424955ce2` |
| `PLANS` in `phones.rs` | the lengths and the first digits of twenty plans' numbers, and how they are grouped | the plan of each region |
| `ACCOUNTS` in `numbers.rs` | the length and the make-up of each country's account number | the IBAN registry of ISO 13616-2, which SWIFT publishes; the example that it has for each country is in `tests.rs`, and each row is held to its own |
| `SCHEMES` in `numbers.rs` | the first digits and the lengths of the card schemes' numbers | the schemes |
| `american` in `national.rs` | the numbers that are impossible | Social Security Administration, POMS RM 10201.035, `https://secure.ssa.gov/poms.nsf/lnx/0110201035` |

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
source was read on 2026-11-13. The numbers an instruction gives a slot
attribute, a glyph metric and a process state are in none of them, and are
read off compiled faces: the ones vendored under
`crates/tinker-pdf-shape/data/graphite`, and for justification, which none of
those uses, one of this repository's own that the compiler was run over once
(*Test fixtures*, `tests/graphite_compiled/`).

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
`deny.toml`'s allowlist — and their values are compiled into the crate, the
first list's whole file with them, which is a binary redistribution, so the
notice the lists carry is reproduced here in full:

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

### The standard fonts' published metrics

Transcribed into `crates/tinker-pdf-font/src/base14.rs` and not vendored. The
symbolic fonts' (`SYMBOL_ADVANCES`, `DINGBATS_ADVANCES`) are each glyph name
the two files' character metrics list and its advance, `WX`, sorted by name —
190 rows from `Symbol.afm` and 202 from `ZapfDingbats.afm`. The text faces' are
each character the glyphs stand for and its advance: the printable ASCII range
in a table a face, and the 219 past it in `LATIN`, a row each with the six
proportional faces' advances. The two obliques list the advances their uprights
do, and every glyph of the four Couriers is 600.

And into `crates/tinker-pdf-font/src/base14/ink.rs`, how far each glyph's ink
reaches above and below the baseline, the two heights of its bounding box `B`:
for Symbol's 190 names, and for the characters of `WinAnsiEncoding` and the six
marks only `StandardEncoding` has, with their advances, in seven of the text
faces' files.

| Table | Source | Revision | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `Core14_AFMs.zip` | Adobe's Core 14 AFM files as Adobe published them at `partners.adobe.com/public/developer/en/pdf/Core14_AFMs.zip`, read through the Internet Archive's copy, <http://web.archive.org/web/20161003133536/http://partners.adobe.com/public/developer/en/pdf/Core14_AFMs.zip> | archived 2016-10-03 | 127 150 | `8c892c3c49553cfd2d2a27c4495b4bb12e2875115be7fd127ed3876df19d8654` |
| `SYMBOL_ADVANCES` | `Symbol.afm` in that archive | `Version 001.008`, created 1997-05-01 | 9 953 | `3d2128a820375a10de9bc8bf6cfb15ded482c01ca0f95cc0b3277f37ec8bde66` |
| `DINGBATS_ADVANCES` | `ZapfDingbats.afm` in that archive | `Version 002.000`, created 1997-05-01 | 9 752 | `a32565c90afd1b57a7008fc567b78d95cf1c22adff5e086094d666d88b039859` |

**The text faces' files**, and the box heights of `Symbol.afm`, were read from
the copies the `matplotlib` 3.11.2 wheel on PyPI carries at
`matplotlib/mpl-data/fonts/pdfcorefonts/`, fetched 2026-12-22 (the
`cp313-manylinux2014_x86_64` wheel, 9 861 060 bytes, SHA-256
`1944895967f87c84c9b4bad29a707b31f5b36df4a3a2339ea1f8ea3ce5105539`). Its files
end their lines with LF alone. Given the CR and LF the archive's files have, its
`Symbol.afm` and `ZapfDingbats.afm` are the archive's, digest for digest, so its
text faces' files are taken for Adobe's as well; each digest here is of the
file with those line ends.

| Table | Source | Revision | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `HELVETICA`, `LATIN`, `HELVETICA_MARKS` | `Helvetica.afm` | `Version 002.000`, created 1997-05-01 | 77 343 | `da33f1870474c8e68bfe3e2353ff107ab6c6eea1f9836ce2aaf1e1a07b17982f` |
| `HELVETICA_BOLD`, `LATIN`, `HELVETICA_BOLD_MARKS` | `Helvetica-Bold.afm` | `Version 002.000`, created 1997-05-01 | 72 096 | `b880d96baf56d0cc059f258f60b4d764ef49b555ab9db294b959c0016dee41f2` |
| `TIMES_ROMAN`, `LATIN`, `TIMES_ROMAN_MARKS` | `Times-Roman.afm` | `Version 002.000`, created 1997-05-01 | 62 879 | `768e1cabea085d489a63da3e80b96bc5abf0ec98d3073c9b4d6ba76e7bccba64` |
| `TIMES_BOLD`, `LATIN`, `TIMES_BOLD_MARKS` | `Times-Bold.afm` | `Version 002.000`, created 1997-05-01 | 66 839 | `b4a000ed85cb22c6cdd985aa0fd3f6f78ed5079b7c6860dc4f0234e0d0e3c522` |
| `TIMES_ITALIC`, `LATIN`, `TIMES_ITALIC_MARKS` | `Times-Italic.afm` | `Version 002.000`, created 1997-05-01 | 68 995 | `ed37fa2e6a67b5b17dfd47f36fc7e90df32891a4408860dbc8d4cbbe9959e242` |
| `TIMES_BOLD_ITALIC`, `LATIN`, `TIMES_BOLD_ITALIC_MARKS` | `Times-BoldItalic.afm` | `Version 002.000`, created 1997-05-01 | 62 026 | `93c4744ba955215de02c4aae0b777133442ada2f7ab5a2af30a040b792b3c55d` |
| `COURIER`, `COURIER_MARKS` | `Courier.afm` | `Version 003.000`, created 1997-05-01 | 15 677 | `521e0d7c7521efd4be78a5a9c5398e4c67d0771e396115b0346bc4ef74ada53d` |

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
is their facts, a glyph name, its advance and its box, and the notices they
carry are recorded here:

```
Copyright (c) 1985, 1987, 1989, 1990, 1997 Adobe Systems Incorporated. All rights reserved.
Copyright (c) 1985, 1987, 1989, 1990, 1993, 1997 Adobe Systems Incorporated.  All Rights Reserved.
Copyright (c) 1989, 1990, 1991, 1992, 1993, 1997 Adobe Systems Incorporated.  All Rights Reserved.
Helvetica and Times are trademarks of Linotype-Hell AG and/or its subsidiaries.
Copyright (c) 1985, 1987, 1988, 1989, 1997 Adobe Systems Incorporated. All Rights Reserved.
ITC Zapf Dingbats is a registered trademark of International Typeface Corporation.
```

## Test fixtures

`testdata/` holds four PDFs written by mutool, copied from Tinker, beside this
repository's own; see [`testdata/README.md`](testdata/README.md). They are
inputs to tests and are not redistributed in any built artefact.

`crates/tinker-pdf-crypto/tests/data/cavp/` holds NIST CAVP known-answer
vectors for RSA, ECDSA and DSA signature verification, for RSA signature
generation, for Triple DES, for AES-128 and AES-256 in CBC and in GCM mode, for
SHA-224, SHA-256, SHA-512/224 and SHA-512/256, and for SHA3-256, SHA3-384,
SHA3-512 and SHAKE256, from the DSS, block-cipher and secure-hashing
test-vector archives at csrc.nist.gov (the AES-CBC files are AESAVS's, from
`aes/KAT_AES.zip`, `aes/aesmmt.zip` and `aes/aesmct.zip`; the AES-GCM ones are
from `mac/gcmtestvectors.zip`; the hashing ones are from
`shs/shabytetestvectors.zip`, its byte-oriented SHAVS files, and from
`sha3/sha-3bytetestvectors.zip` and `sha3/shakebytetestvectors.zip`, the
byte-oriented SHA3VS ones). NIST publications are works of the United States
Government and carry no copyright, so there is no licence to reproduce. Each
file's own header comment records the archive it came from, the date it was
fetched, the SHA-256 of that archive, the SHA-256 of the file inside it, and
what was taken — for the two ECDSA files, which curve groups were dropped and
why; for the DSA file, that five signatures of each group's fifteen are kept,
one of each result, and no private key; for the two AES-GCM files, that they
are the groups with a whole tag and of each the first ciphertext that opens and
the first that does not; for the seven Triple DES files, the twelve AES-CBC
files, the twelve SHA-2 files and the four signature-generation files, that
nothing was dropped at all; and of the thirteen SHA-3 files, that eight are
whole, that the four of long messages keep the shortest eight of a hundred, and
that SHAKE256's variable outputs keep one record in twenty-five, which is one
for every fifth length. They are `cargo test` inputs, compiled in only under
`#[cfg(test)]` or into `tests/`, and are not in any built artefact.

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

The `*.selection.json` files in the same directory are **changed copies** of
other files of the project, under the same licence: each has most of the
file's tests left out, and of what is kept only the fields the crate's tests
read. `select.py` beside them made them on 26 December 2026 from files fetched
that day from `testvectors_v1/` at commit
`cb2308fa39a7451e03405ef4796d62dc9924d82d`, by one rule for all of them: in
the order the file has them, the first few tests of each combination of
`result` and `flags`. A flag names what a test is there to catch, so every
kind of trap the file sets a verifier is in its selection. Each selection says
of itself, in its `selection` member, which file it is of, that file's SHA-256,
how many tests it had and how many of each combination were taken:

| Selection | Of each combination | SHA-256 of the file it is of |
| --- | --- | --- |
| `aes_gcm.selection.json` | 6, under keys of 128 and 256 bits | `985e5ecc172e181eaf49e89508b9470dcf478002eb7e8559c707eb42dc97dfe7` |
| `rsa_signature_8192_sha256.selection.json` | 3 | `86df4075b4ce5954726abfa00cc19ebe8b608d6d99094d5e123d6a3a86568bd9` |
| `rsa_signature_2048_sha3_256.selection.json` | 2 | `1f9598c12de63d235788a46f518ccc6c7f7e76329d17e2d6813a86dd126b16f8` |
| `rsa_signature_3072_sha3_384.selection.json` | 2 | `508c37189e9d6204a0d457f5e6d612093207b1e9f5f49dd3858d5b8488c7bccd` |
| `rsa_signature_3072_sha3_512.selection.json` | 2 | `e8b1a2d2914c9f5475b1c15cc90f6a49ccff708de8645626f49c941de77f66f9` |
| `rsa_pss_2048_shake256.selection.json` | 3 | `6c94843f5ffd957c793a163c3e795d5ee3d3a280b64aa6656253faca53b1e931` |
| `ecdsa_secp256r1_sha3_256.selection.json` | 1 | `8e88fe7c0c33d103392e0cdadb928b9299393e3262d324d185c79a4682dfe289` |
| `ecdsa_secp384r1_sha3_384.selection.json` | 1 | `4f0de3f8591ca70913996585f4699e96b909ab69f50cb6af70c20697ce4f8e64` |
| `ecdsa_secp384r1_sha3_512.selection.json` | 1 | `52ed6a0138408346a5886fe9135700d3e76407308fa9ef685fa4e28d1c343446` |
| `ecdsa_secp384r1_shake256.selection.json` | 1 | `72b780ca3cef8985c25cd7c5ccffcdb1d6f5b2ee12cb9374362ee41a2a4057ac` |
| `ecdsa_brainpoolP256r1_sha256.selection.json` | 1 | `0c1bb62a715cf20a0de88d5e81d05dbd8d0b439e4e8edd88d2229e98961583d4` |
| `ecdsa_brainpoolP384r1_sha384.selection.json` | 1 | `b7338b35a71d3269abde4c2548ea6f95dff17f80ba5f34c20f9821da37963694` |
| `ecdsa_brainpoolP512r1_sha512.selection.json` | 1 | `4977b4e1effc815adb4d9cbeeb7d3d5896bda5078b29deda5a7d03c2e750d02b` |
| `dsa_2048_224_sha224.selection.json` | 1 | `b7d1838d85e539985b4de37d363e66cfb9f47af1d0817efd07901046c2040fb7` |
| `dsa_2048_224_sha256.selection.json` | 1 | `892abcf306947823a979597c15452db6a21f5ab4b6d2cd85960ec7744067f4da` |
| `dsa_3072_256_sha256.selection.json` | 1 | `a21e6d1fb4201b80f8b4fc1b8c263eff8fc3b5015f2d2a6c5ff86b2b8d64aebd` |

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

`crates/tinker-pdf-crypto/tests/data/openssl/rsa-wide.txt` is the output of
**OpenSSL 3.0.13** too, run once on 26 December 2026 through `rsa-wide.py`
beside it: public keys of 4 097, 8 192 and 16 384 bits, seven signatures made
under them by RSASSA-PKCS1-v1_5 and RSASSA-PSS, and a message encrypted to each
by RSAES-PKCS1-v1_5 with the padding it was encrypted under. No published set
has a key past 8 192 bits. The private keys were not kept, its header records
the commands, and it is a `cargo test` input only.

These sit under `tests/data/` rather than `crates/<crate>/data/` because they
are neither vendored *into* the engine nor redistributed by it; `cargo xtask
vendor`'s allowlist governs the latter, and this is the former.

`crates/tinker-pdf-shape/tests/graphite_compiled/justify.ttf` is the output of
the **Graphite Compiler, version 5.2.1**, run on 25 December 2026 over this
repository's own program, `justify.gdl`, and this repository's own face, which
`make-fixture.py` beside it writes; the script runs
`GDLPP=gdlpp grcompiler -D -wall justify.gdl boxes.ttf justify.ttf`, and a
second run wrote the same 2 316 bytes, SHA-256
`b3f0af14aa582ec42d802336a7b705b6fb3ac50aebfeda8ac2ecc0ad2c6d5887`. The
compiler is Ubuntu 24.04's `grcompiler` package, 5.2.1-1build1 for amd64,
SHA-256 `8f3fcda14eabf6136271040971a21da57dc8ec356dc36c1b4c710a2e774ff60f`,
unpacked for the run and not installed. The program includes the package's
header of names, `stddef.gdh`, SHA-256
`19bed8ebdf5e1d5d3ec909ad67f02d7979a8e766a1e36bc89820237ed8ab8309`, which is
offered under the LGPL 2.1 or later or the CPL and is not copied here. The
compiler supplied bytes and adjudicates nothing (ruling 13); its code was not
read (ruling 21). It is a `cargo test` input only, and in no built artefact;
[its README](crates/tinker-pdf-shape/tests/graphite_compiled/README.md) says
what is read off it.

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
- `algorithms/`, made 26 December 2026 by `algorithms/make.py` and OpenSSL
  3.0.13: for each signature algorithm no corpus document uses, a detached CMS
  `SignedData` over the one document `tests/signed_support/` lays out, and the
  root its chain ends at.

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
