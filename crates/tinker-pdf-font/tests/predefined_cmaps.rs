//! The predefined CMaps of 9.7.5.2, checked against Adobe's own text.
//!
//! Every test here needs the compiled tables, so the file is compiled only
//! with `cmap-predefined`.
//!
//! Gap 03's risk table names the failure this file exists to prevent: "a
//! generated table is wrong in a way no test notices", mitigated by testing
//! "against the registry's own published mappings, not against our own
//! output". A round trip through `build.rs`'s encoder and back proves that
//! the encoder is self-consistent and nothing else — an off-by-one in the
//! delta scheme survives it perfectly.
//!
//! So there are two kinds of test here and both read the registry.
//!
//! The first quotes it. A handful of lines are copied verbatim out of
//! `data/cmap-resources/...` into the test source, with the arithmetic done
//! by hand, so a reviewer can check a claim against the vendored file without
//! running anything.
//!
//! The second re-derives it. `declared` below is a second, deliberately
//! different reader of the same files — line-oriented, no tokenizer, no
//! delta encoding, no compression — and every `cidrange` and `cidchar` in the
//! whole vendored set is checked through it. Two implementations that
//! disagree cannot both be the registry.

#![cfg(feature = "cmap-predefined")]

use std::path::PathBuf;

use tinker_pdf_font::CMap;

/// Where the vendored registry lives.
fn data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/cmap-resources")
}

/// Every CMap file in the vendored set, as `(name, source)`.
fn registry() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![data()];
    while let Some(dir) = stack.pop() {
        let is_cmap_dir = dir.file_name().is_some_and(|d| d == "CMap");
        for entry in std::fs::read_dir(&dir)
            .expect("the vendored tree is readable")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if is_cmap_dir {
                let name = path
                    .file_name()
                    .expect("a file has a name")
                    .to_string_lossy()
                    .into_owned();
                out.push((name, std::fs::read_to_string(&path).expect("ASCII text")));
            }
        }
    }
    out.sort();
    assert_eq!(out.len(), 202, "the vendored registry");
    out
}

/// Every `(code, cid)` pair a CMap source states *itself*, read a second way.
///
/// Deliberately not the build script's parser. This one works a line at a
/// time, splits on whitespace, and knows nothing about tokens, sections
/// nested in other sections, or hex strings spanning a newline — none of
/// which the registry uses. Where it and `build.rs` agree, two independent
/// readings of Adobe's text agree.
///
/// `notdefrange` is skipped, matching the compiled tables: it names a
/// substitute CID for codes the CMap maps to nothing, and honouring it would
/// dress "unmapped" up as an answer. `a_notdefrange_maps_nothing` pins that.
fn declared(source: &str) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    let mut section = "";
    for line in source.lines() {
        let line = line.split('%').next().unwrap_or("").trim();
        if let Some(word) = line.split_whitespace().last() {
            match word {
                "begincidrange" | "begincidchar" => {
                    section = word;
                    continue;
                }
                "endcidrange" | "endcidchar" | "beginnotdefrange" | "endnotdefrange" => {
                    section = "";
                    continue;
                }
                _ => {}
            }
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        match (section, fields.as_slice()) {
            ("begincidrange", [low, high, cid]) => {
                out.push((hex(low), hex(high), cid.parse().expect("a CID is a number")));
            }
            ("begincidchar", [code, cid]) => {
                let code = hex(code);
                out.push((code, code, cid.parse().expect("a CID is a number")));
            }
            _ => {}
        }
    }
    out
}

/// Every codespace range a CMap source declares, read the second way.
fn codespaces(source: &str) -> Vec<(usize, u32, u32)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        let line = line.split('%').next().unwrap_or("").trim();
        if let Some(word) = line.split_whitespace().last() {
            match word {
                "begincodespacerange" => {
                    inside = true;
                    continue;
                }
                "endcodespacerange" => {
                    inside = false;
                    continue;
                }
                _ => {}
            }
        }
        if let (true, [low, high]) = (
            inside,
            line.split_whitespace().collect::<Vec<_>>().as_slice(),
        ) {
            // A bound's *written width* is the code's byte length; `<00>` and
            // `<0000>` are different codespaces.
            out.push((low.len() / 2 - 1, hex(low), hex(high)));
        }
    }
    out
}

/// `<8140>` as a number.
fn hex(text: &str) -> u32 {
    let body = text
        .strip_prefix('<')
        .and_then(|t| t.strip_suffix('>'))
        .unwrap_or_else(|| panic!("{text} is not a hex string"));
    u32::from_str_radix(body, 16).expect("hex digits")
}

// ---------------------------------------------------------------------------
// Milestone 2: the CIDs the registry lists
// ---------------------------------------------------------------------------

/// The exit criterion, quoted.
///
/// From `data/cmap-resources/Adobe-Japan1-7/CMap/90ms-RKSJ-H`, verbatim:
///
/// ```text
/// 100 begincidrange
/// <20> <7d>      231
/// <7e> <7e>      631
/// <8140> <817e>  633
/// <8180> <81ac>  696
/// ```
///
/// and, 100 lines further down and in a *second* `begincidrange` section, so
/// that a reader stopping at the first one fails here:
///
/// ```text
/// 71 begincidrange
/// <9480> <94fc> 3350
/// ```
#[test]
fn ninety_ms_rksj_h_maps_the_cids_the_registry_lists() {
    let cmap = CMap::predefined(b"90ms-RKSJ-H").expect("the registry defines it");

    // `<20> <7d> 231`: a range's base belongs to its low code, and the rest
    // count up from there. 0x7d is 93 past 0x20.
    assert_eq!(cmap.cid(0x20), Some(231));
    assert_eq!(cmap.cid(0x21), Some(232));
    assert_eq!(cmap.cid(0x7d), Some(231 + 93));

    // `<7e> <7e> 631`: the single code immediately after it, which is not
    // 231 + 94. An off-by-one that ran ranges together would say 325.
    assert_eq!(cmap.cid(0x7e), Some(631));

    // `<8140> <817e> 633`, the first two-byte range.
    assert_eq!(cmap.cid(0x8140), Some(633));
    assert_eq!(cmap.cid(0x8150), Some(633 + 0x10));
    assert_eq!(cmap.cid(0x817e), Some(633 + 0x3e));

    // `<8180> <81ac> 696`. 0x817f is between the two ranges and in neither,
    // which is also what the codespace `<8140> <9FFC>` and Shift-JIS agree
    // on: 0x7f is not a lead byte's partner.
    assert_eq!(cmap.cid(0x8180), Some(696));
    assert_eq!(cmap.cid(0x817f), None, "between two ranges, in neither");

    // `<9480> <94fc> 3350`, from the second section.
    assert_eq!(cmap.cid(0x9480), Some(3350));
    assert_eq!(cmap.cid(0x94fc), Some(3350 + 0x7c));

    assert!(!cmap.is_vertical());
    assert!(!cmap.is_approximate(), "the table is compiled in");
}

/// The registry supplies its own decoy.
///
/// `90ms-RKSJ-V` is a differential CMap: `/90ms-RKSJ-H usecmap` and then 78
/// `cidrange`s that restate the codes whose glyphs rotate. Every code below
/// is answered by *both* files, with different numbers, so a merge that let
/// the parent win, or that dropped the parent entirely, produces a value this
/// test names.
///
/// From `.../90ms-RKSJ-V`, verbatim:
///
/// ```text
/// /90ms-RKSJ-H usecmap
/// /WMode 1 def
/// 78 begincidrange
/// <8141> <8142> 7887
/// <8160> <8164> 7894
/// ```
#[test]
fn ninety_ms_rksj_v_overrides_its_parent_and_inherits_the_rest() {
    let h = CMap::predefined(b"90ms-RKSJ-H").expect("the parent");
    let v = CMap::predefined(b"90ms-RKSJ-V").expect("the child");

    assert!(v.is_vertical(), "/WMode 1 def");
    assert!(!h.is_vertical());

    // Restated by the child. The parent's answer for 0x8141 is 634, from
    // `<8140> <817e> 633`, so neither number could arrive by accident.
    assert_eq!(h.cid(0x8141), Some(634));
    assert_eq!(v.cid(0x8141), Some(7887));
    assert_eq!(v.cid(0x8142), Some(7888), "and it offsets from the child's");
    assert_eq!(h.cid(0x8160), Some(633 + 0x20));
    assert_eq!(v.cid(0x8160), Some(7894));

    // Not restated by the child, so the parent's answer survives the merge.
    // Without `usecmap` this is `None`, which is the whole defect gap 04
    // named and this is where a real registry parent finally proves it.
    assert_eq!(v.cid(0x8140), Some(633), "inherited from 90ms-RKSJ-H");
    assert_eq!(v.cid(0x9480), Some(3350), "and from its second section");
    assert_eq!(v.cid(0x20), Some(231), "including the one-byte half");
}

/// Every `cidrange` and `cidchar` in the vendored registry, re-read.
///
/// This is the test that would catch a delta-encoding bug the quoted
/// constants above happen to miss: 402 816 ranges across 202 CMaps, each
/// checked at both ends against a second reader of the same file.
#[test]
fn every_declared_mapping_survives_the_build() {
    let mut checked = 0usize;
    for (name, source) in registry() {
        let Some(cmap) = CMap::predefined(name.as_bytes()) else {
            panic!("{name} is vendored and `predefined` does not know it");
        };
        for (low, high, cid) in declared(&source) {
            // A CMap's own declarations always win over anything it
            // inherits, so every one of them must come back exactly.
            assert_eq!(cmap.cid(low), Some(cid), "{name}: <{low:04X}> low bound");
            let top = cid + (high - low);
            assert_eq!(cmap.cid(high), Some(top), "{name}: <{high:04X}> high bound");
            checked += 2;
        }
    }
    assert_eq!(
        checked, 805_632,
        "the registry's whole declared mapping set, both bounds of each range"
    );
}

/// **Every code a UTF-16 or UTF-8 CMap declares maps as its own text says.**
///
/// `build.rs` holds each `-UTF16-` and `-UTF8-` CMap whose ranges are the
/// form of its `-UTF32-` sibling's as that sibling, and the crate encodes the
/// sibling's ranges when one is read. The bounds of each range are checked
/// above with every other CMap's; this reads every code between them too,
/// through the second reader, so a form cut a code early or late, or a CID
/// carried across a cut wrongly, fails here against Adobe's text rather than
/// against the encoder that made it.
#[test]
fn every_code_a_utf16_or_utf8_cmap_declares_maps_as_its_text_says() {
    let registry = registry();
    let mut forms = 0;
    let mut codes = 0usize;
    for (name, source) in &registry {
        let sibling = ["-UTF16-", "-UTF8-"].iter().find_map(|marker| {
            let (stem, rest) = name.split_once(marker)?;
            Some(format!("{stem}-UTF32-{rest}"))
        });
        let Some(sibling) = sibling else { continue };
        if !registry.iter().any(|(other, _)| *other == sibling) {
            continue;
        }
        forms += 1;
        let cmap = CMap::predefined(name.as_bytes()).expect("vendored");
        for (low, high, cid) in declared(source) {
            for code in low..=high {
                let want = cid + (code - low);
                assert_eq!(cmap.cid(code), Some(want), "{name}: <{code:04X}>");
                codes += 1;
            }
        }
    }
    assert_eq!(forms, 30, "every family's UTF-16 and UTF-8 CMaps, H and V");
    assert!(codes > forms, "the forms declare codes");
}

/// The registry's `Identity-H` and this crate's are the same CMap.
///
/// `CMap::predefined` answers that name from `CMap::identity`, a rule rather
/// than a table, because it is the one name a build with `cmap-predefined`
/// off still has to get right. So the rule has to be checked against the
/// file, and it is not the file a reader would guess: Adobe writes the
/// identity as 256 `cidrange`s of 256 codes each — `<0000> <00ff> 0`,
/// `<0100> <01ff> 256`, and so on — rather than as one range of 65 536,
/// because the format's own `<lo> <hi>` bounds are per-byte.
#[test]
fn the_built_in_identity_agrees_with_the_registry_file() {
    let source =
        std::fs::read_to_string(data().join("Adobe-Identity-0/CMap/Identity-H")).expect("vendored");
    let ranges = declared(&source);
    assert_eq!(ranges.len(), 256);
    assert_eq!(ranges.first(), Some(&(0x0000, 0x00FF, 0)));
    assert_eq!(ranges.last(), Some(&(0xFF00, 0xFFFF, 0xFF00)));
    for (low, high, cid) in &ranges {
        assert_eq!(low, cid, "every range maps a code to itself");
        assert_eq!(high - low, 0xFF);
    }

    let cmap = CMap::predefined(b"Identity-H").expect("built in");
    for code in [0u32, 1, 0x41, 0x3042, 0xFFFF] {
        assert_eq!(cmap.cid(code), Some(code));
    }
    assert!(!cmap.is_vertical());
    assert!(CMap::predefined(b"Identity-V")
        .expect("built in")
        .is_vertical());
}

/// `notdefrange` is read by nothing, deliberately.
///
/// `90ms-RKSJ-H` opens `1 beginnotdefrange <00> <1f> 231`, and 231 is the
/// same CID `<20>` maps to — the collection's space. Honouring it would turn
/// "this code means nothing" into an answer that looks exactly like a real
/// one. The decision is in `build.rs`'s doc comment; this is what pins it.
#[test]
fn a_notdefrange_maps_nothing() {
    let cmap = CMap::predefined(b"90ms-RKSJ-H").expect("the registry defines it");
    for code in [0x00u32, 0x01, 0x1f] {
        assert_eq!(
            cmap.cid(code),
            None,
            "<{code:02X}> is only in a notdefrange"
        );
    }
    assert_eq!(cmap.cid(0x20), Some(231), "and 231 is not unreachable");
}

// ---------------------------------------------------------------------------
// Milestone 3: codespaces, and mixed-width splitting
// ---------------------------------------------------------------------------

/// The exit criterion: one-byte and two-byte codes in the same string.
///
/// `90ms-RKSJ-H`'s codespace declaration, verbatim:
///
/// ```text
/// 4 begincodespacerange
///   <00>   <80>
///   <8140> <9FFC>
///   <A0>   <DF>
///   <E040> <FCFC>
/// endcodespacerange
/// ```
///
/// Four ranges, two of them one byte wide and two of them two — which is
/// Shift-JIS: ASCII low, half-width katakana at 0xA0..0xDF, and two-byte
/// kanji either side of them. A blanket `<0000> <FFFF>`, which is what this
/// engine used, splits every one of those the wrong way.
#[test]
fn a_shift_jis_string_splits_at_the_widths_the_registry_declares() {
    let cmap = CMap::predefined(b"90ms-RKSJ-H").expect("the registry defines it");

    // 'A', kanji lead 0x81 0x40, half-width katakana 0xB1, kanji 0xE0 0x40.
    // Five glyphs' worth of bytes; four codes.
    let split = cmap.decode_codes(&[0x41, 0x81, 0x40, 0xB1, 0xE0, 0x40]);
    assert_eq!(
        split,
        vec![(0x41, 1), (0x8140, 2), (0xB1, 1), (0xE040, 2)],
        "one byte, two bytes, one byte, two bytes"
    );

    // And the CIDs those four codes carry, from the same file:
    // `<20> <7d> 231`, `<8140> <817e> 633`, `<a0> <df> 326`,
    // `<e040> <e07e> 5500`.
    assert_eq!(cmap.cid(0x41), Some(231 + 0x21));
    assert_eq!(cmap.cid(0x8140), Some(633));
    assert_eq!(cmap.cid(0xB1), Some(326 + 0x11));
    assert_eq!(cmap.cid(0xE040), Some(5500));

    // What the blanket two-byte codespace did instead: three codes, none of
    // which the file names, and the last one truncated.
    let blanket = CMap::identity(false);
    assert_eq!(
        blanket.decode_codes(&[0x41, 0x81, 0x40, 0xB1, 0xE0, 0x40]),
        vec![(0x4181, 2), (0x40B1, 2), (0xE040, 2)],
        "the defect, stated as an assertion"
    );
}

/// An undefined code still has a length, and 9.7.6.3 takes it from the first
/// byte.
///
/// This is the half that keeps a damaged string in step. 0x81 begins a
/// two-byte code in `90ms-RKSJ-H` whether or not the pair means anything, so
/// `81 30 41` is one undefined two-byte code and then `A`. Consuming a single
/// byte for the unrecognised lead instead — which is what "a byte sequence
/// matching no range is consumed one byte at a time" produced — re-reads the
/// *trail* byte 0x30 as a lead byte, and 0x30 is a perfectly good one-byte
/// code: CID 247, a glyph this string never contained, followed by `A` in the
/// wrong place.
#[test]
fn an_undefined_code_takes_its_length_from_its_lead_byte() {
    let cmap = CMap::predefined(b"90ms-RKSJ-H").expect("the registry defines it");

    assert_eq!(
        cmap.decode_codes(&[0x81, 0x30, 0x41]),
        vec![(0x8130, 2), (0x41, 1)],
        "two codes, not three"
    );
    assert_eq!(cmap.cid(0x8130), None, "0x30 is not a Shift-JIS trail byte");
    assert_eq!(cmap.cid(0x41), Some(231 + 0x21));
    assert_eq!(
        cmap.cid(0x30),
        Some(231 + 0x10),
        "which is the glyph the one-byte-at-a-time split invented"
    );

    // A lead byte no range claims re-synchronises on the shortest range
    // declared, which is what keeps one bad byte from eating the line.
    assert_eq!(
        cmap.decode_codes(&[0xFD, 0x41]),
        vec![(0xFD, 1), (0x41, 1)],
        "0xFD begins nothing in Shift-JIS"
    );
}

/// 9.7.6.2 is byte by byte, not one interval on an integer.
///
/// `GBK2K-H` is where that stops being pedantry, because GB18030 has two-byte
/// *and* four-byte codes whose lead bytes overlap. Its codespaces, verbatim:
///
/// ```text
/// 3 begincodespacerange
///   <00>       <7F>
///   <81308130> <FE39FE39>
///   <8140>     <FEFE>
/// endcodespacerange
/// ```
///
/// A four-byte code's second byte is 0x30..0x39 and a two-byte code's second
/// byte is 0x40..0xFE, which is the only thing separating them — and it is
/// exactly the distinction an integer comparison throws away. 0x8235 is
/// between 0x8140 and 0xFEFE as a number, so a flat test reads
/// `82 35 87 39` as two two-byte codes. It is one four-byte code, and the
/// registry says which: `<82358739> 30366`.
#[test]
fn a_codespace_bound_is_per_byte() {
    let cmap = CMap::predefined(b"GBK2K-H").expect("the registry defines it");

    assert_eq!(
        cmap.decode_codes(&[0x82, 0x35, 0x87, 0x39]),
        vec![(0x8235_8739, 4)],
        "one four-byte GB18030 code, not two two-byte ones"
    );
    assert_eq!(cmap.cid(0x8235_8739), Some(30366));

    // The two-byte form still works, and its second byte is what says so.
    // `<8253> 9884`, from the same file.
    assert_eq!(cmap.decode_codes(&[0x82, 0x53]), vec![(0x8253, 2)]);
    assert_eq!(cmap.cid(0x8253), Some(9884));

    // Both in one string, which is the shape GB18030 text actually takes.
    assert_eq!(
        cmap.decode_codes(&[0x41, 0x82, 0x53, 0x82, 0x35, 0x87, 0x39]),
        vec![(0x41, 1), (0x8253, 2), (0x8235_8739, 4)]
    );
}

/// The UTF-8 CMaps, where a flat comparison is not a subtlety.
///
/// `UniJIS-UTF8-H` declares, verbatim:
///
/// ```text
/// 4 begincodespacerange
///   <00>       <7F>
///   <C080>     <DFBF>
///   <E08080>   <EFBFBF>
///   <F0808080> <F7BFBFBF>
/// endcodespacerange
/// ```
///
/// which is UTF-8's own shape: a lead byte then continuation bytes that may
/// only be 0x80..0xBF. As integer intervals those admit `E0 00 00`, which is
/// not UTF-8 and never was.
#[test]
fn a_utf8_codespace_rejects_what_is_not_utf8() {
    let cmap = CMap::predefined(b"UniJIS-UTF8-H").expect("the registry defines it");

    // U+3042 HIRAGANA A is E3 81 82, and it is one three-byte code.
    assert_eq!(cmap.decode_codes(&[0xE3, 0x81, 0x82]), vec![(0xE38182, 3)]);
    assert!(cmap.cid(0xE38182).is_some(), "a real Japanese character");

    // `E0 00 00` is inside the three-byte range as a number. Per byte it is
    // not: the continuation bytes have to be 0x80..0xBF. It is still read as
    // three bytes, because its lead byte says so, and it maps to nothing.
    assert_eq!(cmap.decode_codes(&[0xE0, 0x00, 0x00]), vec![(0xE00000, 3)]);
    assert_eq!(cmap.cid(0xE00000), None);

    // Mixed widths in one string: ASCII, then three bytes.
    assert_eq!(
        cmap.decode_codes(&[0x41, 0xE3, 0x81, 0x82]),
        vec![(0x41, 1), (0xE38182, 3)]
    );
}

/// Every codespace the whole registry declares, checked through the same
/// second reader the CID tables get.
///
/// The bound itself is fed in as bytes and has to come back as one code of
/// the width it was written at. `<00>` and `<0000>` are different codespaces,
/// and the width is in how many hex digits Adobe wrote, which is the detail a
/// parser that turns everything into a `u32` first loses.
#[test]
fn every_declared_codespace_splits_at_its_own_width() {
    let mut checked = 0usize;
    for (name, source) in registry() {
        let cmap = CMap::predefined(name.as_bytes()).expect("vendored");
        for (width, low, high) in codespaces(&source) {
            for bound in [low, high] {
                let bytes = &bound.to_be_bytes()[4 - width..];
                assert_eq!(
                    cmap.decode_codes(bytes),
                    vec![(bound, width as u8)],
                    "{name}: <{bound:0width$X}> at {width} bytes",
                    width = width * 2
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 474, "both bounds of all 237 declared codespaces");
}

/// A name the registry does not define is refused rather than guessed.
///
/// Every name below used to produce a CMap: fourteen prefixes matched with
/// `starts_with`, so anything beginning `90ms` or `Ext-` was answered with a
/// blanket two-byte identity. The list also carried `RKSJ`, which no registry
/// name begins with, so it matched nothing at all.
#[test]
fn a_name_outside_the_registry_is_refused() {
    for name in [
        &b"90ms-RKSJ-Q"[..],
        b"UniJIS-Nonsense",
        b"Ext-",
        b"RKSJ-Whatever",
        b"",
        b"H ",
        b"identity-h",
    ] {
        assert!(
            CMap::predefined(name).is_none(),
            "{} was answered with something",
            String::from_utf8_lossy(name)
        );
    }
}

/// The names the gap plan calls out as matching nothing under the old prefix
/// list, all of which the registry does define.
#[test]
fn the_names_the_prefix_list_missed_now_resolve() {
    for name in [
        &b"83pv-RKSJ-H"[..],
        b"78-RKSJ-H",
        b"Hankaku",
        b"Roman",
        b"HKscs-B5-H",
        b"UniHojo-UCS2-H",
        b"Hiragana",
        b"Katakana",
        b"WP-Symbol",
        b"H",
        b"V",
    ] {
        assert!(
            CMap::predefined(name).is_some(),
            "{} is in the registry",
            String::from_utf8_lossy(name)
        );
    }
}

/// The registry read **backwards**: every CID a CMap's own text declares
/// inverts to a code that reads back as that CID, at a width the CMap's own
/// codespaces split correctly.
///
/// A producer needs the direction nothing here tested before. The property
/// asserted is the one that matters to a form fill: what a writer would emit
/// for a CID is a byte string this same CMap reads as exactly one code, and
/// that code means the CID again. A guessed width fails the middle assertion
/// rather than the last, which is the point — `<0041>` where `<41>` was meant
/// still names the right CID as a *number* and reads as a different code.
///
/// `90ms-RKSJ-H` because Shift-JIS is the mixed case: one-byte codes for
/// ASCII and half-width katakana, two-byte for everything else, in one CMap.
/// A `UniJIS` name would pass with the width hard-coded at two.
#[test]
fn the_registrys_own_text_inverts_to_codes_that_read_back() {
    let source = registry()
        .into_iter()
        .find(|(name, _)| name == "90ms-RKSJ-H")
        .map(|(_, source)| source)
        .expect("the vendored set has 90ms-RKSJ-H");
    let cmap = CMap::predefined(b"90ms-RKSJ-H").expect("the registry defines it");

    let entries = declared(&source);
    // 90ms-RKSJ-H is differential: it states its own ranges and inherits the
    // rest through `usecmap`, so this is a hundred-odd entries rather than
    // thousands. The inherited ranges are still inverted — they are in the
    // same compiled blocks — but only what this file's own text declares can
    // be checked *against the registry's text*, which is the point.
    assert!(
        entries.len() > 100,
        "the vendored source read as nothing much"
    );

    let mut widths: Vec<u8> = Vec::new();
    let mut checked = 0usize;
    for (low, high, cid) in entries.iter().copied() {
        // Both ends of every range and one inside it: an off-by-one in the
        // inverse shows at an end, and a range walked from the wrong base
        // shows in the middle.
        for step in [0, (high - low) / 2, high - low] {
            let want = cid + step;
            let (code, bytes) = cmap
                .code_for_cid(want)
                .unwrap_or_else(|| panic!("CID {want} inverts to nothing"));
            assert_eq!(
                cmap.cid(code),
                Some(want),
                "CID {want} inverted to {code:#X}, which means something else"
            );
            let encoded = &code.to_be_bytes()[4 - usize::from(bytes)..];
            assert_eq!(
                cmap.decode_codes(encoded),
                vec![(code, bytes)],
                "the bytes a writer would emit for CID {want} do not read \
                 back as one code"
            );
            if !widths.contains(&bytes) {
                widths.push(bytes);
            }
            checked += 1;
        }
    }

    assert_eq!(
        checked,
        entries.len() * 3,
        "the loop skipped entries it should have checked"
    );
    widths.sort_unstable();
    assert_eq!(
        widths,
        vec![1, 2],
        "Shift-JIS has both widths and the inverse produced only these"
    );
}
