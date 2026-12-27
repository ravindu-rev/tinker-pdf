//! The writer profile: what `DocumentBuilder::archival` produces, and what it
//! refuses (milestone 6 of `docs/design/pdfa.md`).
//!
//! # The limit this file does not close, and does not pretend to
//!
//! Every document below is judged by **this repository's own validator**, the
//! one milestone 5 built. Nothing outside this repository ever sees a file
//! this engine wrote (ruling 13), so a defect the writer emits and the rule
//! table would accept is invisible here by construction. The near-miss twins
//! narrow that and do not close it: for each fixture built at the edge of a
//! clause there is a second document differing in one call, asserted to
//! *fail* — which shows the rule discriminates rather than merely passes, but
//! shows it with the same rule.
//!
//! What is genuinely independent is the second gate every fixture goes
//! through: the validate-on-save helper holds each one to its claim and to
//! `tinker_pdf_cos::validate`, the strict structural validator, which reads the
//! bytes rather than the object graph and was written for the writer rather
//! than for PDF/A. A file that satisfies the conformance rules and not that one
//! is a file with a defect the conformance rules had no opinion about, and
//! there is one such gate per fixture here.
//!
//! # Injections, counted, of the workspace's 3 613 tests
//!
//! Each of the five things the profile does to a document was undone in turn
//! and the suite counted, so that "the fixture validates" is known to depend
//! on each of them rather than on any one:
//!
//! - the standard 14 admitted under a profile after all: **1** test;
//! - the XMP packet not written: **4**;
//! - the output intent not written: **1**;
//! - part 1 no longer refusing transparency: **1**;
//! - the header version left at the writer's default rather than the part's:
//!   **1**.
//!
//! The output-intent and header injections failing exactly one test each is
//! worth reading twice: both are caught by
//! [`every_flavour_the_writer_claims_validates_with_no_findings`], which is
//! the round trip through the whole validator, and by nothing else. A rule
//! group that stopped running would take that test's evidence with it.

mod codec_support;
mod committed_support;
mod pdfa_support;
mod written_support;

use codec_support::{jp2, Last};
use committed_support::{committed, Source};
use pdfa_support::{cmyk_like, srgb_like};
use tinker_pdf::write::{save_archival, NotArchival, SaveOptions};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, BlendMode, BrotliLevel,
    CalculatorOp, CompressedImage, Dict, Document, DocumentBuilder, DocumentEditor, Encryption,
    ExtGState, FileRelationship, FindingKind, Function, ImageColorSpace, ImageData, ImageFilter,
    LayerEntry, LegacyCipher, LegacyEncryption, Name, NewAssociatedFile, NewLayerConfiguration,
    ObjRef, Object, PdfString, SoftMask, StateMask, StreamCoding, StreamData, ViewerPreferences,
    WriteMode, WriteOptions,
};
use tinker_pdf_cos::{
    DeviceSpace, FormXObject, MaskKind, TilingPattern, TilingType, TransparencyGroup,
};
use tinker_pdf_filters::{jpx_encode, JpxColour, JpxContainer, JpxOptions, JpxSource};
use written_support::{authored, expecting, Expected};

// ---- a font program the builder will embed --------------------------------

/// How many glyphs the fixture face has: `.notdef` and the twenty-six capitals.
const GLYPHS: u16 = 27;

/// A minimal TrueType face with real `cmap`, `glyf`, `hmtx` and `loca` tables.
///
/// Every table here is one `DocumentBuilder::add_embedded_font` reads: it
/// refuses a program `tinker_pdf_font` cannot parse, takes each glyph's
/// advance out of `hmtx` to write `/Widths`, and resolves a character through
/// `cmap` to know which advance it wants. A face made of filler would be
/// refused at the first call and there would be nothing to embed.
///
/// The outlines are empty — a `loca` whose entries repeat, which is how a font
/// says "this glyph has no shape". Conformance is about the *program* being
/// there and being the format its key claims, and an empty outline is a
/// legitimate glyph; drawing a real one would test the outline builder rather
/// than the profile.
fn face() -> Vec<u8> {
    let glyphs = usize::from(GLYPHS);

    // Every glyph empty: `loca` has one more entry than there are glyphs, and
    // repeating an offset is an empty range.
    let mut loca = Vec::with_capacity((glyphs + 1) * 4);
    for _ in 0..=glyphs {
        loca.extend_from_slice(&0u32.to_be_bytes());
    }
    // A `glyf` table has to exist for the program to be a TrueType one at all;
    // four zero bytes is a table with nothing in it, which every `loca` entry
    // points at.
    let glyf = vec![0u8; 4];

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca offsets

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&GLYPHS.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[34..36].copy_from_slice(&GLYPHS.to_be_bytes()); // numberOfHMetrics

    let mut hmtx = Vec::with_capacity(glyphs * 4);
    for _ in 0..glyphs {
        hmtx.extend_from_slice(&600u16.to_be_bytes()); // advance
        hmtx.extend_from_slice(&0i16.to_be_bytes()); // left side bearing
    }

    let cmap = cmap_table();
    let tables: [(&[u8; 4], &[u8]); 7] = [
        (b"cmap", &cmap),
        (b"glyf", &glyf),
        (b"head", &head),
        (b"hhea", &hhea),
        (b"hmtx", &hmtx),
        (b"loca", &loca),
        (b"maxp", &maxp),
    ];
    sfnt(&tables)
}

/// A `cmap` with one format 4 subtable mapping `A`..=`Z` onto glyphs 1..=26.
fn cmap_table() -> Vec<u8> {
    // Two segments: the capitals, and the terminating 0xFFFF segment format 4
    // requires.
    let segments: [(u16, u16, i16); 2] = [(0x0041, 0x005A, 1 - 0x0041), (0xFFFF, 0xFFFF, 1)];
    let count = segments.len() as u16;
    let search = 2 * count.next_power_of_two() / 2;

    let mut sub = Vec::new();
    sub.extend_from_slice(&4u16.to_be_bytes()); // format
    sub.extend_from_slice(&(16 + 8 * count).to_be_bytes()); // length
    sub.extend_from_slice(&0u16.to_be_bytes()); // language
    sub.extend_from_slice(&(count * 2).to_be_bytes()); // segCountX2
    sub.extend_from_slice(&search.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
    sub.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    for (_, end, _) in segments {
        sub.extend_from_slice(&end.to_be_bytes());
    }
    sub.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    for (start, _, _) in segments {
        sub.extend_from_slice(&start.to_be_bytes());
    }
    for (_, _, delta) in segments {
        sub.extend_from_slice(&delta.to_be_bytes());
    }
    for _ in segments {
        sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes()); // version
    out.extend_from_slice(&1u16.to_be_bytes()); // one table
    out.extend_from_slice(&3u16.to_be_bytes()); // platform: Windows
    out.extend_from_slice(&1u16.to_be_bytes()); // encoding: BMP
    out.extend_from_slice(&12u32.to_be_bytes()); // offset
    out.extend_from_slice(&sub);
    out
}

/// A table directory over `tables`, in the order given.
fn sfnt(tables: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let count = tables.len();
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(count as u16).to_be_bytes());
    for value in [0u16, 0, 0] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    let mut at = 12 + count * 16;
    for (tag, data) in tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        at += data.len().div_ceil(4) * 4;
    }
    for (_, data) in tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    out
}

// ---- building a conforming document ---------------------------------------

/// The profile every fixture below starts from: part 2, level B, an RGB
/// destination.
fn rgb_profile(part: ArchivalPart, level: Option<ArchivalLevel>) -> ArchivalProfile {
    ArchivalProfile {
        part,
        level,
        destination_profile: srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    }
}

/// A one-page document drawing text in an embedded face and a red rectangle,
/// built under `profile`.
fn built(profile: ArchivalProfile) -> Vec<u8> {
    let mut builder = DocumentBuilder::archival(profile);
    assert!(
        builder.add_embedded_font(b"F1", b"Fixture", &face()),
        "the fixture face is one the builder embeds"
    );
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.set_fill_rgb(1.0, 0.0, 0.0));
        page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5);
        page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
    });
    assert!(builder.refusals().is_empty(), "{:?}", builder.refusals());
    builder
        .finish_archival()
        .expect("the profile is satisfiable")
}

// ---- the fixtures ---------------------------------------------------------

/// Every flavour the writer can claim, built and held to the validate-on-save
/// helper: zero findings under its claim, and clean under the strict validator
/// too.
#[test]
fn every_flavour_the_writer_claims_validates_with_no_findings() {
    for (part, level) in [
        (ArchivalPart::One, Some(ArchivalLevel::B)),
        (ArchivalPart::Two, Some(ArchivalLevel::B)),
        (ArchivalPart::Two, Some(ArchivalLevel::U)),
        (ArchivalPart::Three, Some(ArchivalLevel::B)),
        (ArchivalPart::Four, None),
        (ArchivalPart::Four, Some(ArchivalLevel::E)),
        (ArchivalPart::Four, Some(ArchivalLevel::F)),
    ] {
        authored(
            &format!("part {} level {level:?}", part.number()),
            built(rgb_profile(part, level)),
        );
    }
}

/// **The engine's own sRGB profile is a destination every flavour admits**
/// (`docs/design/icc.md`, RC-19): each flavour the test above builds, built
/// with [`tinker_pdf::SRGB_PROFILE`] as its RGB destination, validates with no
/// finding under its claim and clean under the strict validator, its output
/// intent naming the very bytes the facade hands out.
#[test]
fn the_first_party_srgb_profile_is_a_destination_every_flavour_admits() {
    for (part, level) in [
        (ArchivalPart::One, Some(ArchivalLevel::B)),
        (ArchivalPart::Two, Some(ArchivalLevel::B)),
        (ArchivalPart::Two, Some(ArchivalLevel::U)),
        (ArchivalPart::Three, Some(ArchivalLevel::B)),
        (ArchivalPart::Four, None),
        (ArchivalPart::Four, Some(ArchivalLevel::E)),
        (ArchivalPart::Four, Some(ArchivalLevel::F)),
    ] {
        let profile = ArchivalProfile {
            destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
            ..rgb_profile(part, level)
        };
        let label = format!(
            "part {} level {level:?}, the first-party sRGB",
            part.number()
        );
        let document = authored(&label, built(profile));
        let cos = document.cos();
        let catalog = cos.catalog().expect("a catalog");
        let intents = cos.resolve_key(&catalog, cos.intern(b"OutputIntents"));
        let intent = cos.resolve(
            intents
                .as_array()
                .and_then(<[tinker_pdf_cos::Object]>::first)
                .unwrap_or_else(|| panic!("{label}: one output intent")),
        );
        let profile = intent
            .as_dict()
            .and_then(|intent| intent.get_ref(cos.intern(b"DestOutputProfile")))
            .unwrap_or_else(|| panic!("{label}: a destination profile"));
        assert_eq!(
            cos.stream_decoded(profile)
                .unwrap_or_else(|error| panic!("{label}: the profile decodes: {error}"))
                .as_slice(),
            tinker_pdf::SRGB_PROFILE,
            "{label}: the facade's bytes, embedded as they are"
        );
    }
}

/// **The near-miss twin for the whole profile.** The same document built
/// without one is not a PDF/A, and the validator says so.
///
/// Without this, "the built fixture validates" would be a statement about the
/// validator's leniency rather than about the writer.
#[test]
fn the_same_document_built_without_a_profile_does_not_conform() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    builder.add_page(200.0, 200.0, |page| {
        page.set_fill_rgb(1.0, 0.0, 0.0);
        page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
    });
    let document = authored("the fixture built with no profile", builder.finish());
    let findings: Vec<FindingKind> = document
        .validate_pdfa()
        .findings
        .into_iter()
        .map(|f| f.kind)
        .collect();
    assert!(
        findings.contains(&FindingKind::MetadataMissing),
        "no packet, so no claim: {findings:#?}"
    );
}

/// The flavour the file claims is the flavour the profile asked for, read back
/// through the validator's own XMP parser rather than out of the bytes.
#[test]
fn the_generated_packet_says_what_the_profile_said() {
    for (part, level, expected) in [
        (ArchivalPart::One, Some(ArchivalLevel::B), "PDF/A-1B"),
        (ArchivalPart::Two, Some(ArchivalLevel::U), "PDF/A-2U"),
        (ArchivalPart::Four, None, "PDF/A-4"),
        (ArchivalPart::Four, Some(ArchivalLevel::E), "PDF/A-4E"),
    ] {
        let document = authored(expected, built(rgb_profile(part, level)));
        assert_eq!(
            document.validate_pdfa().flavour.map(|f| f.to_string()),
            Some(expected.to_string())
        );
    }
}

/// ISO 19005-1 6.7.3: the `/Info` dictionary and the packet say the same
/// thing, because one table writes both.
///
/// The near-miss twin is the value changed by one character in the `/Info`
/// dictionary alone, which the validator must report — asserted by building
/// the document, editing the `/Info` string in the bytes, and revalidating.
#[test]
fn the_info_dictionary_and_the_packet_agree_and_a_changed_one_does_not() {
    let mut builder =
        DocumentBuilder::archival(rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B)));
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    assert!(builder.set_info(b"Title", "Marmalade"));
    assert!(builder.set_info(b"Author", "A Person"));
    assert!(builder.set_info(b"Producer", "tinker-pdf"));
    assert!(builder.set_info(b"CreationDate", "D:20240102030405+01'00'"));
    builder.add_page(200.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
    });
    let bytes = builder.finish_archival().expect("satisfiable");
    authored("the /Info dictionary and the packet, agreeing", &bytes);

    // The twin: the `/Info` title alone, changed in the file's bytes. The
    // packet still says `Marmalade` and the dictionary no longer does, which
    // is exactly the defect 6.7.3 is about.
    let mut edited = bytes.clone();
    let at = find(&edited, b"(Marmalade)").expect("the literal string is in the file");
    edited[at + 1] = b'M';
    edited[at + 2] = b'a';
    edited[at + 3] = b'r';
    edited[at + 4] = b'z';
    expecting(
        "the /Info title changed alone",
        &edited,
        &[Expected::PdfA(FindingKind::InfoXmpMismatch {
            key: "Title".to_string(),
        })],
    );
}

/// **A conforming document saved with Brotli conforms no longer**, by its
/// streams' filter and nothing else. ISO 19005-4 6.1.6 admits the filters
/// ISO 32000-2 defines, and `/BrotliDecode` is an extension's: each stream
/// coded so is a finding, the declaration that names the extension none, and
/// the same save with Flate conforms.
#[test]
fn a_conforming_document_saved_with_brotli_names_the_filter_no_part_admits() {
    let bytes = built(rgb_profile(ArchivalPart::Four, None));
    let document = authored("the part 4 fixture", bytes);
    let options = WriteOptions {
        compress: true,
        version: (2, 0),
        ..WriteOptions::default()
    };
    authored(
        "the part 4 fixture, saved with Flate",
        document.editor().save(&options),
    );
    let coded = document.editor().save(&WriteOptions {
        coding: StreamCoding::Brotli(BrotliLevel::Ratio),
        ..options
    });
    let finding = Expected::PdfA(FindingKind::FilterNotStandard {
        filter: "BrotliDecode".to_string(),
    });
    let streams = coded
        .windows(b"/Filter /BrotliDecode".len())
        .filter(|window| *window == b"/Filter /BrotliDecode")
        .count();
    assert!(streams > 1, "the face and the page, among others");
    expecting(
        "the part 4 fixture, saved with Brotli",
        coded,
        &vec![finding; streams],
    );
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Ruling 4: the same program produces the same bytes.
///
/// The packet is the part of a profiled document most likely to break this —
/// a producer that stamped the current time into `xmp:CreateDate` would be
/// writing a different file every second — so the assertion is over the whole
/// document and the twin is a second run of the same builder.
#[test]
fn two_builds_of_one_profiled_document_are_byte_identical() {
    let first = built(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    let second = built(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    authored("the first build", &first);
    authored("the second build", &second);
    assert_eq!(first, second, "a profiled document is byte-deterministic");
    assert!(
        !first.windows(9).any(|w| w == b"xmp:Metad"),
        "nothing here writes a metadata date it read from a clock"
    );
}

/// The archival fixture's bytes, hashed, in the shape
/// `crates/tinker-pdf/tests/determinism.rs` states its document hashes in.
///
/// **Why a PDF/A document belongs among the byte-hashes and not only among the
/// rendered ones.** Every other written-document hash in this repository is
/// about geometry the writer laid down. This one is about a *claim*: the
/// packet says "this file is PDF/A-2B", and a producer whose claim moved
/// between runs would be issuing a different archival document every time it
/// was asked for the same one. The packet is also the one part of a written
/// document with an obvious way to become nondeterministic - a producer that
/// stamped the current time into `xmp:CreateDate` - and the hash is what makes
/// that a test failure rather than a difference nobody diffs.
///
/// The hash is over the fixture [`built`] makes, which depends on [`face`] and
/// on `pdfa_support::srgb_like`. Moving the assertion without moving those
/// moves the hash. The other is over a document that was there and is saved under
/// the same profile, whose packet is put together of the claim and of [`OWN`].
#[test]
fn the_archival_fixture_hashes_the_same_on_every_target() {
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let digest = |label: &str, bytes: &[u8]| -> String {
        authored(label, bytes);
        let digest = tinker_pdf_crypto::sha2::sha256(bytes);
        digest.iter().map(|b| format!("{b:02x}")).collect()
    };
    assert_eq!(
        digest("the archival fixture", &built(two.clone())),
        "d6915d9006d5c880f5aab2af35b099ba21d89dcfab6179f3c6b89ebc907ada1c",
        "the archival fixture's bytes moved"
    );
    let saved = archived(&saying(OWN), &SaveOptions::default(), &two);
    let saved = saved.unwrap_or_else(|not| panic!("{not}"));
    assert_eq!(
        digest("a document saved under the profile", &saved),
        "7439897e98d93e9f204e2f489d799dee7b088f750aba353ea74bde22ddb65875",
        "the saved document's bytes moved"
    );
}

/// Level A is reachable, because `PageBuilder::tagged` exists.
///
/// The writer claims A by tagging (`docs/design/pdfa.md`, *Level A*) — and
/// the two ways of getting it wrong are refused rather than written.
#[test]
fn level_a_is_written_when_the_pages_are_tagged_and_refused_when_they_are_not() {
    let mut profile = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::A));
    profile.language = Some("en-GB".to_string());

    let mut builder = DocumentBuilder::archival(profile.clone());
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
    });
    let bytes = builder
        .finish_archival()
        .expect("a tagged page satisfies A");
    let document = authored("a tagged page at level A", bytes);
    assert_eq!(
        document.validate_pdfa().flavour.map(|f| f.to_string()),
        Some("PDF/A-2A".to_string())
    );

    // The first near-miss: an untagged page.
    let mut untagged = DocumentBuilder::archival(profile.clone());
    assert!(untagged.add_embedded_font(b"F1", b"Fixture", &face()));
    untagged.add_page(200.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
    });
    assert_eq!(
        untagged.finish_archival(),
        Err(ArchivalRefusal::UntaggedPage { page: 0 })
    );

    // The second: no natural language.
    let mut speechless = ArchivalProfile {
        language: None,
        ..profile
    };
    speechless.language = None;
    let mut builder = DocumentBuilder::archival(speechless);
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
    });
    assert_eq!(
        builder.finish_archival(),
        Err(ArchivalRefusal::LanguageMissing)
    );
}

/// **The writer's level A output, judged by the validator's level A rules.**
///
/// `level_a_is_written_when_the_pages_are_tagged_and_refused_when_they_are_not`
/// above asserts the built document is clean, and until the level A rule group
/// landed it was clean because nothing looked. This is the assertion that the
/// looking happens: the same builder, told to tag with a type ISO 32000-1
/// 14.8.4 does not define, produces a file the validator reports — so the zero
/// findings above are a verdict rather than a silence.
///
/// It was also an honest statement of a writer gap, closed by the
/// tagged-writing row: `PageBuilder::tagged` takes the caller's own name for a
/// type, and until `DocumentBuilder::map_role` there was no `/RoleMap` to say
/// what it meant, so a custom tag at level A was a file the writer would emit
/// and its own validator would refuse. It still is when the caller maps
/// nothing — the refusal is visible rather than silent — and the third twin
/// below is the same document with the mapping stated, which nothing
/// reports.
#[test]
fn a_level_a_document_tagged_with_a_type_nobody_defines_is_reported_by_its_own_validator() {
    let mut profile = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::A));
    profile.language = Some("en-GB".to_string());

    let mut builder = DocumentBuilder::archival(profile.clone());
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"Chapitre", |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
    });
    let bytes = builder.finish_archival().expect("the writer emits it");
    expecting(
        "a level A page tagged Chapitre",
        &bytes,
        &[Expected::PdfA(FindingKind::StructureTypeNotStandard {
            declared: "Chapitre".to_string(),
            mapped: "Chapitre".to_string(),
        })],
    );

    // The twin, one token away: the same document tagged `/P`, which is a
    // standard type, is reported by nothing.
    let mut builder = DocumentBuilder::archival(profile.clone());
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
    });
    authored(
        "a level A page tagged P",
        builder.finish_archival().expect("satisfiable"),
    );

    // The third: `Chapitre` again, with the `/RoleMap` saying it is a `/Sect`
    // (14.7.3). Level A's rule reads the type after the role map, and finds
    // nothing to report.
    let mut builder = DocumentBuilder::archival(profile);
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    assert!(builder.map_role(b"Chapitre", b"Sect"));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"Chapitre", |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
    });
    authored(
        "a level A page tagged Chapitre, role-mapped to Sect",
        builder.finish_archival().expect("satisfiable"),
    );
}

/// A level the part does not define, and a part 1-to-3 profile with none, are
/// both refused before any bytes are written.
#[test]
fn a_level_the_part_does_not_define_is_refused() {
    let builder = DocumentBuilder::archival(rgb_profile(ArchivalPart::One, Some(ArchivalLevel::U)));
    assert_eq!(
        builder.finish_archival(),
        Err(ArchivalRefusal::LevelNotInPart)
    );

    let builder = DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, None));
    assert_eq!(
        builder.finish_archival(),
        Err(ArchivalRefusal::LevelMissing)
    );

    // The near-miss: part 4 is the one part where no level is correct.
    let builder = DocumentBuilder::archival(rgb_profile(ArchivalPart::Four, None));
    authored(
        "part 4 with no level",
        builder.finish_archival().expect("part 4 takes no level"),
    );
}

/// An output intent with no profile bytes is refused, which is the API half of
/// the licence decision: there is no default to fall back to.
#[test]
fn a_profile_with_no_destination_profile_is_refused() {
    let profile = ArchivalProfile {
        destination_profile: Vec::new(),
        ..rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B))
    };
    assert_eq!(
        DocumentBuilder::archival(profile).finish_archival(),
        Err(ArchivalRefusal::DestinationProfileMissing)
    );
}

// ---- one refusal test per forbidden feature -------------------------------

/// The standard 14 have no embedded program, and ISO 19005 has no exception
/// for them. Both ways of asking for one are refused.
///
/// The near-miss twin is the same call on a builder with no profile, which
/// must succeed — a refusal that fired everywhere would be a broken method
/// rather than a profile.
#[test]
fn an_unembedded_font_is_refused_at_the_call_that_asks_for_it() {
    let mut builder =
        DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(!builder.add_base_font(b"F1", b"Helvetica"));
    assert!(!builder.add_named_font(b"F2", b"Helvetica", 65, &["A"], &[500]));
    assert_eq!(
        builder.refusals(),
        &[
            ArchivalRefusal::UnembeddedFont {
                resource: b"F1".to_vec()
            },
            ArchivalRefusal::UnembeddedFont {
                resource: b"F2".to_vec()
            },
        ]
    );
    assert_eq!(builder.refusals()[0].clause(), "6.3.4");

    let mut plain = DocumentBuilder::new();
    assert!(plain.add_base_font(b"F1", b"Helvetica"));
    assert!(plain.add_named_font(b"F2", b"Helvetica", 65, &["A"], &[500]));
    assert!(plain.refusals().is_empty());
}

/// Part 1 admits no transparency, in any of the four ways a graphics state or
/// a form can introduce some.
///
/// The near-miss twin is the identical call under a part 2 profile, which
/// permits transparency — so the refusal is shown to be the part's and not the
/// method's.
#[test]
fn transparency_is_refused_under_part_one_and_written_under_part_two() {
    let states: [(&str, ExtGState<'_>); 3] = [
        (
            "ca",
            ExtGState {
                fill_alpha: Some(0.5),
                ..ExtGState::default()
            },
        ),
        (
            "CA",
            ExtGState {
                stroke_alpha: Some(0.25),
                ..ExtGState::default()
            },
        ),
        (
            "BM",
            ExtGState {
                blend_mode: Some(BlendMode::Multiply),
                ..ExtGState::default()
            },
        ),
    ];

    for (feature, state) in states {
        let mut one =
            DocumentBuilder::archival(rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B)));
        assert!(!one.add_ext_gstate(b"Gs", &state), "for {feature}");
        assert_eq!(
            one.refusals(),
            &[ArchivalRefusal::Transparency { feature }],
            "for {feature}"
        );
        assert_eq!(one.refusals()[0].clause(), "6.4");

        let mut two =
            DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
        assert!(two.add_ext_gstate(b"Gs", &state), "for {feature}");
        assert!(two.refusals().is_empty());
    }

    // The fourth way: a soft mask over a transparency group.
    let group = FormXObject {
        bbox: [0.0, 0.0, 10.0, 10.0],
        matrix: None,
        group: Some(TransparencyGroup {
            color_space: DeviceSpace::Rgb,
            isolated: true,
            knockout: false,
        }),
        content: b"0 0 10 10 re f",
    };
    let mut one = DocumentBuilder::archival(rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B)));
    assert!(!one.add_form(b"Fm", &group));
    assert_eq!(
        one.refusals(),
        &[ArchivalRefusal::Transparency { feature: "Group" }]
    );

    let mut two = DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(two.add_form(b"Fm", &group));
    assert!(two.add_ext_gstate(
        b"Gs",
        &ExtGState {
            soft_mask: Some(StateMask::Group {
                kind: MaskKind::Alpha,
                form: b"Fm",
                backdrop: None,
                transfer: None,
            }),
            ..ExtGState::default()
        }
    ));
    assert!(two.refusals().is_empty());

    // The fifth: an image with a soft mask of its own.
    let masked = ImageData::Compressed(CompressedImage {
        width: 1,
        height: 1,
        bits_per_component: 8,
        color_space: ImageColorSpace::DeviceRgb,
        filter: None,
        data: &[255, 0, 0],
        color_key_mask: None,
        soft_mask: Some(SoftMask {
            width: 1,
            height: 1,
            bits_per_component: 8,
            filter: None,
            data: &[128],
        }),
    });
    let mut one = DocumentBuilder::archival(rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B)));
    assert!(!one.add_image(b"Im", &masked));
    assert_eq!(
        one.refusals(),
        &[ArchivalRefusal::Transparency { feature: "SMask" }]
    );
    let mut two = DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(two.add_image(b"Im", &masked));
    assert!(two.refusals().is_empty());
}

/// A device colour the destination profile cannot reproduce is refused where
/// the caller asks for it, on the page and on an image alike.
///
/// The near-miss twin is the identical call under an RGB destination.
#[test]
fn a_device_colour_the_output_intent_does_not_admit_is_refused() {
    let cmyk = ArchivalProfile {
        destination_profile: cmyk_like(),
        destination_space: DeviceSpace::Cmyk,
        ..rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B))
    };

    let mut builder = DocumentBuilder::archival(cmyk.clone());
    builder.add_page(200.0, 200.0, |page| {
        assert!(!page.set_fill_rgb(1.0, 0.0, 0.0));
        assert!(!page.set_stroke_rgb(1.0, 0.0, 0.0));
        // Grey is admitted under any destination, which is the reading the
        // validator makes and the twin that keeps this rule from being "no
        // colour at all".
        page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.5);
    });
    assert_eq!(
        builder.refusals(),
        &[
            ArchivalRefusal::DeviceColour {
                space: DeviceSpace::Rgb
            },
            ArchivalRefusal::DeviceColour {
                space: DeviceSpace::Rgb
            },
        ]
    );
    assert_eq!(builder.refusals()[0].clause(), "6.2.3.3");

    // An image's samples are values in a colour space too.
    let mut images = DocumentBuilder::archival(cmyk);
    assert!(!images.add_image(
        b"Im",
        &tinker_pdf::ImageData::Rgb8 {
            width: 1,
            height: 1,
            data: &[0, 0, 0],
        }
    ));
    assert!(images.add_image(
        b"Im",
        &tinker_pdf::ImageData::Gray8 {
            width: 1,
            height: 1,
            data: &[0],
        }
    ));

    let mut rgb = DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    rgb.add_page(200.0, 200.0, |page| {
        assert!(page.set_fill_rgb(1.0, 0.0, 0.0));
    });
    assert!(rgb.refusals().is_empty());
}

/// ISO 19005-4 6.1.3 leaves a part 4 document one `/Info` entry, and the
/// builder refuses the rest.
///
/// The near-miss twins are `/ModDate` under part 4, which is admitted, and the
/// same entries under part 2, which are.
#[test]
fn an_info_entry_part_four_does_not_admit_is_refused() {
    let mut four = DocumentBuilder::archival(rgb_profile(ArchivalPart::Four, None));
    assert!(!four.set_info(b"Title", "Marmalade"));
    assert!(four.set_info(b"ModDate", "D:20240102030405Z"));
    assert_eq!(
        four.refusals(),
        &[ArchivalRefusal::InfoEntry {
            key: b"Title".to_vec()
        }]
    );
    assert_eq!(four.refusals()[0].clause(), "6.1.3");

    let mut two = DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(two.set_info(b"Title", "Marmalade"));
    assert!(two.refusals().is_empty());
}

/// A date the packet could not restate is refused rather than written, because
/// 6.7.3 requires the dictionary and the packet to agree and a date nobody can
/// parse has nothing to agree with.
#[test]
fn an_unparseable_date_is_refused_rather_than_left_to_disagree() {
    let mut builder =
        DocumentBuilder::archival(rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(!builder.set_info(b"CreationDate", "last Tuesday"));
    assert_eq!(
        builder.refusals(),
        &[ArchivalRefusal::InfoEntry {
            key: b"CreationDate".to_vec()
        }]
    );

    // The near-miss: a date that parses.
    assert!(builder.set_info(b"CreationDate", "D:20240102030405+01'00'"));
}

/// Every refusal names a clause, and no two name the same one by accident.
///
/// A refusal whose clause a caller cannot act on is a `false` with extra
/// syntax, which is what the milestone's "typed error saying why" is about.
#[test]
fn every_refusal_names_the_clause_it_refuses_under() {
    let refusals = [
        ArchivalRefusal::UnembeddedFont {
            resource: b"F1".to_vec(),
        },
        ArchivalRefusal::Transparency { feature: "ca" },
        ArchivalRefusal::DeviceColour {
            space: DeviceSpace::Rgb,
        },
        ArchivalRefusal::InfoEntry {
            key: b"Title".to_vec(),
        },
        ArchivalRefusal::LevelNotInPart,
        ArchivalRefusal::LevelMissing,
        ArchivalRefusal::UntaggedPage { page: 3 },
        ArchivalRefusal::LanguageMissing,
        ArchivalRefusal::DestinationProfileMissing,
        ArchivalRefusal::OptionalContent,
        ArchivalRefusal::SampleDepth { bits: 16 },
        ArchivalRefusal::ImageColour,
        ArchivalRefusal::UndescribedColorant {
            colorant: b"Spot".to_vec(),
        },
        ArchivalRefusal::InconsistentSeparation {
            colorant: b"Spot".to_vec(),
        },
    ];
    for refusal in &refusals {
        assert!(refusal.clause().starts_with("6."), "{refusal:?}");
        let text = refusal.to_string();
        assert!(text.starts_with(refusal.clause()), "{text}");
        assert!(
            text.len() > refusal.clause().len() + 20,
            "a refusal that says only its clause has not said why: {text}"
        );
    }
}

// ---- a document that is there already ---------------------------------------

/// What a caller draws, by the same calls on a builder with a profile and on one without.
type Drawn = fn(&mut DocumentBuilder);

/// A page with a square on it, painted grey, and whatever `operators` do before.
fn page_of(builder: &mut DocumentBuilder, operators: &[u8]) {
    builder.add_page(200.0, 200.0, |page| {
        page.raw(operators);
        page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5);
    });
}

/// The builder's refusals that its calls bring about, or that its end does.
fn refused_by_the_builder(mut builder: DocumentBuilder, draw: Drawn) -> Vec<ArchivalRefusal> {
    draw(&mut builder);
    let mut refusals = builder.refusals().to_vec();
    refusals.extend(builder.archival_refusal());
    refusals
}

/// `document` saved under `profile`, by `options`.
fn archived(
    document: &Document,
    options: &SaveOptions,
    profile: &ArchivalProfile,
) -> Result<Vec<u8>, NotArchival> {
    save_archival(&mut document.editor(), options, profile).map(|saved| saved.bytes)
}

/// The arm of a refusal, so that one that is added to them has no test until it is given one.
fn arm(refusal: &ArchivalRefusal) -> usize {
    match refusal {
        ArchivalRefusal::UnembeddedFont { .. } => 0,
        ArchivalRefusal::Transparency { .. } => 1,
        ArchivalRefusal::DeviceColour { .. } => 2,
        ArchivalRefusal::InfoEntry { .. } => 3,
        ArchivalRefusal::LevelNotInPart => 4,
        ArchivalRefusal::LevelMissing => 5,
        ArchivalRefusal::UntaggedPage { .. } => 6,
        ArchivalRefusal::LanguageMissing => 7,
        ArchivalRefusal::DestinationProfileMissing => 8,
        ArchivalRefusal::OptionalContent => 9,
        ArchivalRefusal::LayerConfigurationName { .. } => 10,
        ArchivalRefusal::LayerOrder { .. } => 11,
        ArchivalRefusal::UndescribedColorant { .. } => 12,
        ArchivalRefusal::InconsistentSeparation { .. } => 13,
        ArchivalRefusal::AssociatedFile => 14,
        ArchivalRefusal::SampleDepth { .. } => 15,
        ArchivalRefusal::ImageColour => 16,
        // What no builder meets, which the tests after this one have.
        ArchivalRefusal::Encrypted => 17,
        ArchivalRefusal::LaterVersion { .. } => 18,
        ArchivalRefusal::UnreadableMetadata => 19,
    }
}

/// How many of them a builder makes.
const OF_THE_BUILDER: usize = 17;

/// **Whatever the builder refuses, a save of a document that has it refuses under the same
/// clause**: the same calls are made on a builder with the profile, which refuses, and on one
/// without, whose document is then saved under the profile. No kind of refusal is without its
/// twin but the one that a document cannot be made to have by those calls, which is beside.
#[test]
fn every_refusal_of_the_builder_has_a_twin_on_a_document_that_is_there() {
    let two = || rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let one = || rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B));
    let four = || rgb_profile(ArchivalPart::Four, None);
    let cmyk = || ArchivalProfile {
        destination_profile: cmyk_like(),
        destination_space: DeviceSpace::Cmyk,
        ..two()
    };
    let accessible = || ArchivalProfile {
        language: Some("en-GB".to_string()),
        ..rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::A))
    };
    let twins: Vec<(&str, ArchivalProfile, Drawn)> = vec![
        ("a font of the standard 14", two(), |builder| {
            builder.add_base_font(b"F1", b"Helvetica");
            page_of(builder, b"BT /F1 12 Tf 20 100 Td (ABC) Tj ET ");
        }),
        ("a named font", one(), |builder| {
            builder.add_named_font(b"F2", b"Helvetica", 65, &["A"], &[500]);
            page_of(builder, b"BT /F2 12 Tf 20 100 Td (A) Tj ET ");
        }),
        ("a constant alpha", one(), |builder| {
            let state = ExtGState {
                fill_alpha: Some(0.5),
                ..ExtGState::default()
            };
            builder.add_ext_gstate(b"Gs", &state);
            page_of(builder, b"/Gs gs ");
        }),
        ("a stroke's alpha", one(), |builder| {
            let state = ExtGState {
                stroke_alpha: Some(0.25),
                ..ExtGState::default()
            };
            builder.add_ext_gstate(b"Gs", &state);
            page_of(builder, b"/Gs gs ");
        }),
        ("a blend mode", one(), |builder| {
            let state = ExtGState {
                blend_mode: Some(BlendMode::Multiply),
                ..ExtGState::default()
            };
            builder.add_ext_gstate(b"Gs", &state);
            page_of(builder, b"/Gs gs ");
        }),
        ("a transparency group", one(), |builder| {
            let group = FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: Some(TransparencyGroup {
                    color_space: DeviceSpace::Rgb,
                    isolated: true,
                    knockout: false,
                }),
                content: b"0 0 10 10 re f",
            };
            builder.add_form(b"Fm", &group);
            page_of(builder, b"/Fm Do ");
        }),
        ("an image's soft mask", one(), |builder| {
            let masked = ImageData::Compressed(CompressedImage {
                width: 1,
                height: 1,
                bits_per_component: 8,
                color_space: ImageColorSpace::DeviceRgb,
                filter: None,
                data: &[255, 0, 0],
                color_key_mask: None,
                soft_mask: Some(SoftMask {
                    width: 1,
                    height: 1,
                    bits_per_component: 8,
                    filter: None,
                    data: &[128],
                }),
            });
            builder.add_image(b"Im", &masked);
            page_of(builder, b"q 10 0 0 10 0 0 cm /Im Do Q ");
        }),
        ("a colour of another device", cmyk(), |builder| {
            builder.add_page(200.0, 200.0, |page| {
                page.set_fill_rgb(1.0, 0.0, 0.0);
                page.raw(b"0 0 10 10 re f");
            });
        }),
        ("an image of another device", cmyk(), |builder| {
            let image = ImageData::Rgb8 {
                width: 1,
                height: 1,
                data: &[0, 0, 0],
            };
            builder.add_image(b"Im", &image);
            page_of(builder, b"q 10 0 0 10 0 0 cm /Im Do Q ");
        }),
        ("a title", four(), |builder| {
            builder.set_info(b"Title", "Marmalade");
            page_of(builder, b"");
        }),
        ("a date that is none", two(), |builder| {
            builder.set_info(b"CreationDate", "last Tuesday");
            page_of(builder, b"");
        }),
        (
            "a level that the part has not",
            rgb_profile(ArchivalPart::One, Some(ArchivalLevel::U)),
            |builder| page_of(builder, b""),
        ),
        (
            "no level",
            rgb_profile(ArchivalPart::Two, None),
            |builder| page_of(builder, b""),
        ),
        (
            "no destination profile",
            ArchivalProfile {
                destination_profile: Vec::new(),
                ..two()
            },
            |builder| page_of(builder, b""),
        ),
        ("a page of no structure", accessible(), |builder| {
            builder.add_page(200.0, 200.0, |page| {
                page.tagged(b"P", |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
            });
            page_of(builder, b"");
        }),
        (
            "no language",
            ArchivalProfile {
                language: None,
                ..accessible()
            },
            |builder| {
                builder.add_page(200.0, 200.0, |page| {
                    page.tagged(b"P", |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
                });
            },
        ),
        ("a layer", one(), |builder| {
            builder.add_layer("A", true);
            page_of(builder, b"");
        }),
        ("a name of two ways to show the layers", two(), |builder| {
            let layer = builder.add_layer("A", true).expect("a layer");
            let mut other = NewLayerConfiguration::new("Default");
            other.off = vec![layer];
            builder.add_layer_configuration(&other);
            page_of(builder, b"");
        }),
        ("an order without a layer", two(), |builder| {
            let layer = builder.add_layer("A", true).expect("a layer");
            builder.add_layer("B", true);
            builder.set_layer_order(&[LayerEntry::Layer(layer, Vec::new())]);
            page_of(builder, b"");
        }),
        ("a spot colour nothing describes", two(), |builder| {
            let ramp = Function::Calculator {
                domain: vec![[0.0, 1.0], [0.0, 1.0]],
                range: vec![[0.0, 1.0]; 3],
                program: vec![CalculatorOp::Operator("dup")],
            };
            let inks: [&[u8]; 2] = [b"Cyan", b"Gold"];
            builder.add_device_n_color_space(b"CS", &inks, DeviceSpace::Rgb, &ramp, None);
            page_of(builder, b"/CS cs 1 1 scn 0 0 10 10 re f 0 g ");
        }),
        ("an ink of two colours", two(), |builder| {
            let ramp = |c1: [f64; 3]| Function::Exponential {
                domain: [0.0, 1.0],
                c0: vec![1.0, 1.0, 1.0],
                c1: c1.to_vec(),
                n: 1.0,
            };
            let (red, blue) = (ramp([1.0, 0.0, 0.0]), ramp([0.0, 0.0, 1.0]));
            builder.add_separation_color_space(b"C1", b"Ink", DeviceSpace::Rgb, &red);
            builder.add_separation_color_space(b"C2", b"Ink", DeviceSpace::Rgb, &blue);
            let paints = b"/C1 cs 1 scn 0 0 9 9 re f /C2 cs 1 scn 9 0 9 9 re f 0 g ";
            page_of(builder, paints);
        }),
        ("a file in the file", four(), |builder| {
            let file = NewAssociatedFile::new(
                "data.csv",
                "text/csv",
                FileRelationship::Data,
                b"a,b\n".to_vec(),
            );
            builder.associate_file(file);
            page_of(builder, b"");
        }),
        ("an image of sixteen bits a sample", one(), |builder| {
            let deep = ImageData::Compressed(CompressedImage {
                width: 1,
                height: 1,
                bits_per_component: 16,
                color_space: ImageColorSpace::DeviceGray,
                filter: None,
                data: &[1, 2],
                color_key_mask: None,
                soft_mask: None,
            });
            builder.add_image(b"Im", &deep);
            page_of(builder, b"q 10 0 0 10 0 0 cm /Im Do Q ");
        }),
    ];

    let mut met = [false; OF_THE_BUILDER];
    for (what, profile, draw) in twins {
        let refused = refused_by_the_builder(DocumentBuilder::archival(profile.clone()), draw);
        assert!(!refused.is_empty(), "{what}: the builder refuses it");

        // Without a profile the document is made, of the version that has all of this.
        let version = if profile.part == ArchivalPart::Four {
            (2, 0)
        } else {
            (1, 7)
        };
        let mut builder = DocumentBuilder::with_version(version.0, version.1);
        draw(&mut builder);
        assert!(builder.refusals().is_empty(), "{what}");
        let document = authored(what, builder.finish());
        let not = archived(&document, &SaveOptions::default(), &profile);
        let not = not.err().unwrap_or_else(|| panic!("{what}: it is written"));
        for refusal in &refused {
            assert!(
                not.refusals.contains(refusal),
                "{what}: the builder says {refusal}, and the save {not}"
            );
            met[arm(refusal)] = true;
        }
    }
    let unmet: Vec<usize> = (0..OF_THE_BUILDER).filter(|arm| !met[*arm]).collect();
    // A picture of JPEG 2000 that has no samples a stream can say is not to be made by a call.
    let colour = arm(&ArchivalRefusal::ImageColour);
    assert_eq!(unmet, [colour], "each kind of refusal has its twin");
}

/// The fixture's page in a document of no profile, drawn on by `more`.
fn plain(more: impl FnOnce(&mut DocumentBuilder)) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    assert!(builder.set_info(b"Title", "Marmalade"));
    assert!(builder.set_info(b"CreationDate", "D:20240102030405+01'00'"));
    more(&mut builder);
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            assert!(page.set_fill_rgb(1.0, 0.0, 0.0));
            page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5);
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
    });
    authored("a document of no profile", builder.finish())
}

/// Every flavour there is.
const FLAVOURS: [(ArchivalPart, Option<ArchivalLevel>); 11] = [
    (ArchivalPart::One, Some(ArchivalLevel::A)),
    (ArchivalPart::One, Some(ArchivalLevel::B)),
    (ArchivalPart::Two, Some(ArchivalLevel::A)),
    (ArchivalPart::Two, Some(ArchivalLevel::B)),
    (ArchivalPart::Two, Some(ArchivalLevel::U)),
    (ArchivalPart::Three, Some(ArchivalLevel::A)),
    (ArchivalPart::Three, Some(ArchivalLevel::B)),
    (ArchivalPart::Three, Some(ArchivalLevel::U)),
    (ArchivalPart::Four, None),
    (ArchivalPart::Four, Some(ArchivalLevel::E)),
    (ArchivalPart::Four, Some(ArchivalLevel::F)),
];

/// The options of every kind of file a save writes, some of which a part has another word on.
fn ways() -> Vec<(&'static str, WriteOptions)> {
    let usual = WriteOptions::default;
    vec![
        ("as it is", usual()),
        (
            "in object streams, with Brotli",
            WriteOptions {
                compress: true,
                object_streams: true,
                keep_object_streams: true,
                coding: StreamCoding::Brotli(BrotliLevel::Ratio),
                ..usual()
            },
        ),
        (
            "laid out for its first page",
            WriteOptions {
                linearize: true,
                ..usual()
            },
        ),
        ("a line for each object", WriteOptions::normalised()),
        (
            "an update, its streams ended by the word alone",
            WriteOptions {
                mode: WriteMode::Incremental,
                newline_before_endstream: false,
                verbatim_metadata: true,
                version: (1, 3),
                ..usual()
            },
        ),
    ]
}

/// **A document that has nothing against it is written as each flavour**, by whatever options,
/// and the validator finds nothing against the file, which says that it is of the flavour and
/// what the document says of itself. A part goes before the options where they disagree.
#[test]
fn a_document_that_is_there_is_written_as_each_flavour() {
    let plain = plain(|_| {});
    let part_four = {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
        assert!(builder.set_info(b"ModDate", "D:20240102030405Z"));
        builder.add_page(200.0, 200.0, |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, "ABC");
        });
        authored("a document that says when it changed", builder.finish())
    };
    for (part, level) in FLAVOURS {
        let profile = ArchivalProfile {
            language: Some("en-GB".to_string()),
            ..rgb_profile(part, level)
        };
        // Part 4 leaves the information dictionary a date.
        let document = if part == ArchivalPart::Four {
            &part_four
        } else {
            &plain
        };
        for (how, write) in ways() {
            let options = SaveOptions {
                write,
                ..SaveOptions::default()
            };
            let label = format!("part {} level {level:?}, {how}", part.number());
            let bytes = archived(document, &options, &profile);
            let bytes = bytes.unwrap_or_else(|not| panic!("{label}: {not}"));
            let written = authored(&label, bytes.clone());
            let flavour = written.validate_pdfa().flavour.expect("a claim");
            let letter = level.map_or("", ArchivalLevel::letter);
            assert_eq!(
                flavour.to_string(),
                format!("PDF/A-{}{letter}", part.number())
            );
            let version: &[u8] = match part {
                // The document says that it is of 1.7.
                ArchivalPart::One | ArchivalPart::Two | ArchivalPart::Three => b"%PDF-1.7\n",
                ArchivalPart::Four => b"%PDF-2.0\n",
            };
            assert!(bytes.starts_with(version), "{label}");
            let has = |name: &str| find(&bytes, name.as_bytes()).is_some();
            assert!(!has("BrotliDecode"), "{label}");
            assert!(!(part == ArchivalPart::One && has("/ObjStm")), "{label}");
            let said = document.metadata();
            assert_eq!(written.metadata().title, said.title, "{label}");
            let text = |document: &Document| document.page(0).expect("a page").text().plain_text();
            assert_eq!(text(&written), text(document), "{label}");
            // Saved again it is what it is.
            let again = archived(&written, &options, &profile).expect("it is of the flavour");
            authored(&format!("{label}, again"), again);
        }
    }
}

/// **What no builder meets a save refuses too, each by its clause**: a file that is to be
/// encrypted, a document of a later version than the part's files are of, and one whose metadata
/// cannot be read. The editor is as it was then, whatever the save did before it knew.
#[test]
fn what_no_builder_meets_is_refused_by_its_clause() {
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let refused = |document: &Document, options: &WriteOptions, profile: &ArchivalProfile| {
        let options = SaveOptions {
            write: options.clone(),
            ..SaveOptions::default()
        };
        let mut editor = document.editor();
        let before = editor.save(&WriteOptions::default());
        let not = save_archival(&mut editor, &options, profile).expect_err("it is refused");
        assert!(
            editor.save(&WriteOptions::default()) == before,
            "it is as it was"
        );
        assert!(not.findings.is_empty(), "{not}");
        let said = not.to_string();
        for refusal in &not.refusals {
            assert!(said.contains(refusal.clause()), "{said}");
        }
        not.refusals
    };
    let document = plain(|_| {});
    let encryption = Encryption {
        user_password: String::new(),
        owner_password: "owner".to_string(),
        permissions: -4,
        entropy: [1; 48],
    };
    let legacy = LegacyEncryption::new(LegacyCipher::Aes128, encryption.clone());
    let sealed = WriteOptions {
        encryption: Some(encryption),
        ..WriteOptions::default()
    };
    let sealed_as_before = WriteOptions {
        legacy_encryption: Some(legacy.expect("both passwords are ASCII")),
        ..WriteOptions::default()
    };
    let encrypted = ArchivalRefusal::Encrypted;
    assert_eq!(encrypted.clause(), "6.1.3");
    for sealed in [sealed, sealed_as_before] {
        let found = refused(&document, &sealed, &two);
        assert_eq!(found.as_slice(), std::slice::from_ref(&encrypted));
    }

    let mut later = DocumentBuilder::with_version(2, 0);
    assert!(later.add_embedded_font(b"F1", b"Fixture", &face()));
    later.add_page(200.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 100.0, "ABC")
    });
    let later = authored("a document of PDF 2.0", later.finish());
    let usual = WriteOptions::default();
    for part in [ArchivalPart::One, ArchivalPart::Two, ArchivalPart::Three] {
        let profile = rgb_profile(part, Some(ArchivalLevel::B));
        let version = ArchivalRefusal::LaterVersion { version: (2, 0) };
        assert_eq!(version.clause(), "6.1.2");
        assert_eq!(refused(&later, &usual, &profile), [version]);
    }
    let four = rgb_profile(ArchivalPart::Four, None);
    let written = archived(&later, &SaveOptions::default(), &four).expect("part 4 is of 2.0");
    authored("a document of PDF 2.0 under part 4", written);

    let mut editor = document.editor();
    assert!(editor.set_xmp_metadata(b"<x:xmpmeta><rdf:RDF>").is_some());
    let unread = Document::open(editor.save(&usual)).expect("it opens");
    let unread = refused(&unread, &usual, &two);
    assert_eq!(unread, [ArchivalRefusal::UnreadableMetadata]);
    assert_eq!(unread[0].clause(), "6.7.2");
    // One that is there and that its filter does not undo is not read either, and is not gone.
    let mut editor = document.editor();
    assert!(editor.set_xmp_metadata(OWN.as_bytes()).is_some());
    let at = editor
        .catalog()
        .and_then(|catalog| catalog.get_ref(editor.intern(b"Metadata")));
    let mut dict = Dict::new();
    dict.insert(Name::FILTER, Object::Name(editor.intern(b"DCTDecode")));
    let data = b"no picture".to_vec();
    editor.put_stream(at.expect("its metadata"), StreamData { dict, data });
    let unread = Document::open(editor.save(&usual)).expect("it opens");
    let not = archived(&unread, &SaveOptions::default(), &two).expect_err("it is refused");
    assert_eq!(not.refusals, [ArchivalRefusal::UnreadableMetadata], "{not}");
}

/// **An image that stands in content itself is as deep as the part has them** (6.2.4), wherever
/// that content is: a page's, in one stream or in two that its parameters go across, a form's, a
/// tile's or a glyph's. Part 2 has it as it is.
#[test]
fn an_image_in_content_itself_is_as_deep_as_the_part_has_it() {
    let one = rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B));
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let image = |bits: u8| {
        let mut image = format!("q 9 0 0 9 0 0 cm BI /W 1 /H 1 /CS /G /BPC {bits} ID ");
        // Data that says it is deeper than it is.
        image.push_str(if bits == 16 { "ab" } else { "a" });
        image + " EI Q "
    };
    type Put = fn(&mut DocumentBuilder, &[u8]);
    let places: [(&str, Put); 3] = [
        ("a page's", |builder, image| page_of(builder, image)),
        ("a form's", |builder, image| {
            let form = FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: None,
                content: image,
            };
            assert!(builder.add_form(b"Fm", &form));
            page_of(builder, b"/Fm Do ");
        }),
        ("a tile's", |builder, image| {
            let tile = TilingPattern {
                bbox: [0.0, 0.0, 10.0, 10.0],
                x_step: 10.0,
                y_step: 10.0,
                matrix: None,
                tiling_type: TilingType::ConstantSpacing,
                content: image,
            };
            assert!(builder.add_tiling_pattern(b"P0", &tile));
            page_of(builder, b"/Pattern cs /P0 scn 0 0 50 50 re f 0 g ");
        }),
    ];
    for (whose, put) in places {
        for bits in [8, 16] {
            let mut builder = DocumentBuilder::new();
            put(&mut builder, image(bits).as_bytes());
            let document = authored(whose, builder.finish());
            let saved = archived(&document, &SaveOptions::default(), &one);
            let refusals = saved.err().map(|not| not.refusals).unwrap_or_default();
            let deep = (bits == 16).then_some(ArchivalRefusal::SampleDepth { bits });
            assert_eq!(refusals, Vec::from_iter(deep), "{whose} of {bits}");
            let saved = archived(&document, &SaveOptions::default(), &two);
            let saved = saved.unwrap_or_else(|not| panic!("{whose} of {bits}: {not}"));
            authored(&format!("{whose} of {bits} under part 2"), saved);
        }
    }

    // A page's content in two streams, the image's parameters in both (7.8.2).
    let mut builder = DocumentBuilder::new();
    page_of(&mut builder, b"");
    let document = authored("a page of one stream", builder.finish());
    let mut editor = document.editor();
    let page = editor.page_refs()[0];
    let halves = [
        &b"q 9 0 0 9 0 0 cm BI /W 1 /H 1 /CS /G"[..],
        b"/BPC 16 ID ab EI Q",
    ];
    let halves = halves.map(|half| {
        let at = editor.allocate();
        let data = half.to_vec();
        editor.put_stream(
            at,
            StreamData {
                dict: Dict::new(),
                data,
            },
        );
        Object::Ref(at)
    });
    let contents = Object::Array(halves.to_vec());
    let set = editor.set_entry(&format!("{page}/Contents"), contents);
    set.expect("the page has other content");
    let split = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    let not = archived(&split, &SaveOptions::default(), &one).expect_err("it is too deep");
    assert_eq!(
        not.refusals,
        [ArchivalRefusal::SampleDepth { bits: 16 }],
        "{not}"
    );
}

/// A packet that says more of a document than its information dictionary does, and some of it
/// otherwise: that it is another flavour of PDF/A, that it is a PDF/UA file, who may use it, what
/// it is a copy of, a property that it describes itself, and another title.
const OWN: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="uuid:1" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/"
     xmlns:pdfuaid="http://www.aiim.org/pdfua/ns/id/" pdfaid:part="1" pdfaid:conformance="B"
     pdfuaid:part="1"/>
  <rdf:Description rdf:about="uuid:1" xmlns:dc="http://purl.org/dc/elements/1.1/">
   <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Lime &amp; lemon</rdf:li></rdf:Alt></dc:title>
   <dc:rights><rdf:Alt><rdf:li xml:lang="x-default">Anyone&apos;s</rdf:li></rdf:Alt></dc:rights>
   <dc:creator><rdf:Seq><rdf:li>One</rdf:li><rdf:li>Two</rdf:li></rdf:Seq></dc:creator>
  </rdf:Description>
  <rdf:Description rdf:about="uuid:1" xmlns:m="http://ns.adobe.com/xap/1.0/mm/"
     xmlns:r="http://ns.adobe.com/xap/1.0/sType/ResourceRef#">
   <m:DocumentID>uuid:1</m:DocumentID>
   <m:DerivedFrom rdf:parseType="Resource"><r:documentID>uuid:0</r:documentID></m:DerivedFrom>
  </rdf:Description>
  <rdf:Description rdf:about="uuid:1" xmlns:own="https://example.org/own/">
   <own:shelf>7</own:shelf>
  </rdf:Description>
  <rdf:Description rdf:about="uuid:1"
     xmlns:pdfaExtension="http://www.aiim.org/pdfa/ns/extension/"
     xmlns:pdfaSchema="http://www.aiim.org/pdfa/ns/schema#"
     xmlns:pdfaProperty="http://www.aiim.org/pdfa/ns/property#">
   <pdfaExtension:schemas><rdf:Bag>
    <rdf:li rdf:parseType="Resource">
     <pdfaSchema:schema>PDF/UA identification</pdfaSchema:schema>
     <pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>
     <pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>
     <pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType="Resource">
      <pdfaProperty:name>part</pdfaProperty:name>
      <pdfaProperty:valueType>Integer</pdfaProperty:valueType>
      <pdfaProperty:category>internal</pdfaProperty:category>
      <pdfaProperty:description>The part of ISO 14289</pdfaProperty:description>
     </rdf:li></rdf:Seq></pdfaSchema:property>
    </rdf:li>
    <rdf:li rdf:parseType="Resource">
     <pdfaSchema:schema>Where it stands</pdfaSchema:schema>
     <pdfaSchema:namespaceURI>https://example.org/own/</pdfaSchema:namespaceURI>
     <pdfaSchema:prefix>own</pdfaSchema:prefix>
     <pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType="Resource">
      <pdfaProperty:name>shelf</pdfaProperty:name>
      <pdfaProperty:valueType>Integer</pdfaProperty:valueType>
      <pdfaProperty:category>external</pdfaProperty:category>
      <pdfaProperty:description>The shelf</pdfaProperty:description>
     </rdf:li></rdf:Seq></pdfaSchema:property>
    </rdf:li>
   </rdf:Bag></pdfaExtension:schemas>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

/// The fixture's document with `packet` for its metadata, and with what a PDF/UA file, which that
/// says it is, says beside: its language, and that it is shown by its title.
fn saying(packet: &str) -> Document {
    let mut editor = plain(|_| {}).editor();
    assert!(editor.set_xmp_metadata(packet.as_bytes()).is_some());
    assert!(editor.set_language(Some("en")));
    assert!(editor.set_viewer_preferences(&ViewerPreferences {
        display_doc_title: Some(true),
        ..ViewerPreferences::default()
    }));
    Document::open(editor.save(&WriteOptions::default())).expect("it opens")
}

/// **What the document's metadata says beside the claim stays**: the file claims what the
/// profile does and no more what the document did, has the title of the information dictionary,
/// and says all the rest, a property that the packet describes itself among it. One that nothing
/// describes stays too, and is what the save is refused for.
#[test]
fn what_the_metadata_says_beside_the_claim_stays() {
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let own = saying(OWN);
    let bytes = archived(&own, &SaveOptions::default(), &two);
    let bytes = bytes.unwrap_or_else(|not| panic!("{not}"));
    let written = authored("a document with metadata of its own", bytes);
    let flavour = written
        .validate_pdfa()
        .flavour
        .map(|flavour| flavour.to_string());
    assert_eq!(flavour.as_deref(), Some("PDF/A-2B"));
    assert_eq!(written.validate_pdfua().part, own.validate_pdfua().part);
    let packet = written.xmp_metadata().expect("a packet");
    let packet = String::from_utf8(packet).expect("UTF-8");
    for stays in [
        // The claim is as the builder has it, whose text a reader may look for.
        "xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n<pdfaid:part>2</pdfaid:part>\n\
         <pdfaid:conformance>B</pdfaid:conformance>\n",
        ">Marmalade<",
        ">Anyone's<",
        "<rdf:li>One</rdf:li><rdf:li>Two</rdf:li>",
        "<rdf:Description rdf:about=\"uuid:1\" xmlns:m=\"http://ns.adobe.com/xap/1.0/mm/\" \
         xmlns:r=\"http://ns.adobe.com/xap/1.0/sType/ResourceRef#\">\n\
         <m:DocumentID>uuid:1</m:DocumentID>\n",
        "<r:documentID>uuid:0</r:documentID>",
        "<own:shelf>7</own:shelf>",
        "Where it stands",
    ] {
        assert!(packet.contains(stays), "{stays} in\n{packet}");
    }
    for goes in ["lemon", "<pdfaid:part>1<", "pdfaid:part=\"1\""] {
        assert!(!packet.contains(goes), "{goes} in\n{packet}");
    }
    // Once more it says the same, to the letter.
    let again = archived(&written, &SaveOptions::default(), &two).expect("it is of the flavour");
    let again = Document::open(again).expect("it opens");
    let again = again.xmp_metadata().expect("a packet");
    assert_eq!(String::from_utf8(again).expect("UTF-8"), packet);

    let undescribed = OWN.replace(
        "https://example.org/own/</pdfaSchema",
        "https://example.org/</pdfaSchema",
    );
    let not = archived(&saying(&undescribed), &SaveOptions::default(), &two);
    let not = not.expect_err("a property that nothing describes");
    assert!(not.refusals.is_empty(), "{not}");
    let property = "{https://example.org/own/}shelf".to_string();
    let kinds: Vec<_> = not
        .findings
        .into_iter()
        .map(|finding| finding.kind)
        .collect();
    assert_eq!(kinds, [FindingKind::XmpPropertyUndescribed { property }]);
}

/// `data` behind `/LZWDecode` (7.4.4), of codes of nine bits: it is cleared before there would be
/// one of ten.
fn lzw(data: &[u8]) -> Vec<u8> {
    let codes = data.chunks(200).flat_map(|run| {
        let run = run.iter().map(|byte| u32::from(*byte));
        std::iter::once(256).chain(run)
    });
    let bits: Vec<bool> = codes
        .chain([257])
        .flat_map(|code| (0..9).rev().map(move |bit| code >> bit & 1 == 1))
        .collect();
    let byte = |bits: &[bool]| {
        let bits = bits.iter().copied().chain(std::iter::repeat(false)).take(8);
        bits.fold(0u8, |byte, bit| byte << 1 | u8::from(bit))
    };
    bits.chunks(8).map(byte).collect()
}

/// **A stream behind a filter that no part has is behind Flate**, whatever the save does with the
/// others: content that LZW coded, alone and behind digits, and that Brotli did. One that does
/// not undo whole stays as it came, and is what the save is refused for.
#[test]
fn a_stream_behind_a_filter_that_no_part_has_is_behind_flate() {
    const HEADER: &[u8] = b"%PDF-1.7\n";
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let content = b"0.5 g 10 10 50 50 re f\n".repeat(40);
    let coded = |filters: &str, data: Vec<u8>| {
        let document = plain(|_| {});
        let mut editor = document.editor();
        let page = editor.page_refs()[0];
        let page = editor.get(page).and_then(|page| page.as_dict().cloned());
        let key = editor.intern(b"Contents");
        let contents = page
            .and_then(|page| page.get_ref(key))
            .expect("its content");
        let names = filters
            .split(' ')
            .map(|name| Object::Name(editor.intern(name.as_bytes())));
        let mut dict = Dict::new();
        dict.insert(Name::FILTER, Object::Array(names.collect()));
        editor.put_stream(contents, StreamData { dict, data });
        let mut bytes = editor.save(&WriteOptions::default());
        // Brotli's is a filter that an extension of PDF 2.0 brings, which the save says (7.12).
        // Here a writer coded with it and said nothing.
        bytes[..HEADER.len()].copy_from_slice(HEADER);
        (Document::open(bytes).expect("it opens"), contents)
    };
    let digits = tinker_pdf_filters::ascii_hex_encode(&lzw(&content));
    let brotli = tinker_pdf_filters::brotli_compress(&content, BrotliLevel::Ratio);
    for (filters, data) in [
        ("LZWDecode", lzw(&content)),
        ("ASCIIHexDecode LZWDecode", digits),
        ("BrotliDecode", brotli),
    ] {
        let (document, at) = coded(filters, data);
        let bytes = archived(&document, &SaveOptions::default(), &two);
        let bytes = bytes.unwrap_or_else(|not| panic!("{filters}: {not}"));
        let written = authored(&format!("content behind {filters}"), bytes);
        let cos = written.cos();
        assert_eq!(
            cos.stream_decoded(at).expect("a stream"),
            content,
            "{filters}"
        );
        let stream = cos.get(at).expect("a stream");
        let filter = stream
            .as_dict()
            .and_then(|dict| dict.get_name(Name::FILTER));
        assert_eq!(filter, Some(cos.intern(b"FlateDecode")), "{filters}");
    }
    let mut broken = lzw(&content);
    broken.truncate(broken.len() / 2);
    let not = archived(&coded("LZWDecode", broken).0, &SaveOptions::default(), &two);
    let not = not.expect_err("it is broken off");
    let filter = "LZWDecode".to_string();
    let kinds: Vec<_> = not
        .findings
        .into_iter()
        .map(|finding| finding.kind)
        .collect();
    assert_eq!(kinds, [FindingKind::FilterForbidden { filter }]);

    // One that does say so is of PDF 2.0, as part 4 is, and declares what it then has no more.
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F1", b"Fixture", &face()));
    page_of(&mut builder, &content);
    let document = authored("a document of one page", builder.finish());
    let options = WriteOptions {
        compress: true,
        coding: StreamCoding::Brotli(BrotliLevel::Ratio),
        ..WriteOptions::default()
    };
    let bytes = document.editor().save(&options);
    assert!(bytes.starts_with(b"%PDF-2.0\n"));
    assert!(find(&bytes, b"/BrotliDecode").is_some());
    let four = rgb_profile(ArchivalPart::Four, None);
    let document = Document::open(bytes).expect("it opens");
    let bytes = archived(&document, &SaveOptions::default(), &four);
    let bytes = bytes.unwrap_or_else(|not| panic!("{not}"));
    assert!(find(&bytes, b"/BrotliDecode").is_none());
    authored("a document of an extension, under part 4", bytes);
}

/// **An output intent for another purpose stays where it is for the same device**, with the one
/// destination profile that a file has (6.2.2), and one of another device goes; the one that the
/// document had for PDF/A is the profile's.
#[test]
fn an_output_intent_for_another_purpose_stays_where_it_is_for_the_same_device() {
    let two = rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::B));
    let document = plain(|_| {});
    let mut editor = document.editor();
    let intent = |editor: &mut DocumentEditor, purpose: &str, data: Option<Vec<u8>>| {
        let mut dict = Dict::new();
        let name = |name: &str| Object::Name(editor.intern(name.as_bytes()));
        dict.insert(Name::TYPE, name("OutputIntent"));
        dict.insert(editor.intern(b"S"), name(purpose));
        let condition = Object::String(PdfString::literal(purpose.as_bytes().to_vec()));
        dict.insert(editor.intern(b"OutputConditionIdentifier"), condition);
        if let Some(data) = data {
            let mut profile = Dict::new();
            profile.insert(editor.intern(b"N"), Object::Int(3));
            let at = editor.allocate();
            editor.put_stream(
                at,
                StreamData {
                    dict: profile,
                    data,
                },
            );
            dict.insert(editor.intern(b"DestOutputProfile"), Object::Ref(at));
        }
        Object::Dict(dict)
    };
    let intents = [
        intent(&mut editor, "GTS_PDFA1", Some(cmyk_like())),
        intent(&mut editor, "GTS_PDFX", Some(srgb_like())),
        intent(&mut editor, "GTS_PDFE1", Some(cmyk_like())),
        intent(&mut editor, "GTS_Own", None),
    ];
    let key = editor.intern(b"OutputIntents");
    assert!(editor.update_catalog(|catalog| {
        catalog.insert(key, Object::Array(intents.to_vec()));
    }));
    let saying = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    let bytes = archived(&saying, &SaveOptions::default(), &two);
    let bytes = bytes.unwrap_or_else(|not| panic!("{not}"));
    let written = authored("a document with other intents", bytes);
    let cos = written.cos();
    let catalog = cos.catalog().expect("a catalog");
    let listed = cos.resolve_key(&catalog, cos.intern(b"OutputIntents"));
    let listed = listed.as_array().expect("a list");
    let said: Vec<(String, Option<ObjRef>)> = listed
        .iter()
        .map(|intent| {
            let intent = cos.resolve(intent);
            let intent = intent.as_dict().expect("a dictionary");
            let purpose = intent
                .get_name(cos.intern(b"S"))
                .and_then(|name| cos.name_bytes(name));
            let purpose = String::from_utf8(purpose.expect("a purpose").to_vec());
            let profile = intent.get_ref(cos.intern(b"DestOutputProfile"));
            (purpose.expect("ASCII"), profile)
        })
        .collect();
    let [(ours, Some(profile)), rest @ ..] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert_eq!(ours, "GTS_PDFA1");
    assert_eq!(
        cos.stream_decoded(*profile).expect("a profile"),
        srgb_like()
    );
    let own = ("GTS_Own".to_string(), None);
    assert_eq!(rest, [("GTS_PDFX".to_string(), Some(*profile)), own]);
    // What went is in the file no more, and what stays is in it once.
    let streams = cos.xref().iter().filter_map(|(num, _)| {
        let at = ObjRef::new(num, 0);
        cos.stream_decoded(at).ok()
    });
    let streams: Vec<Vec<u8>> = streams.collect();
    let held = |data: Vec<u8>| streams.iter().filter(|held| **held == data).count();
    assert_eq!((held(cmyk_like()), held(srgb_like())), (0, 1));
}

/// Three channels of eight bits, eight by eight, as a codestream of JPEG 2000 and what they are.
fn codestream() -> (Vec<u8>, Vec<u8>) {
    let samples: Vec<u8> = (0..8u8 * 8 * 3).collect();
    let source = JpxSource {
        width: 8,
        height: 8,
        components: 3,
        precision: 8,
        signed: false,
        colour: JpxColour::Unstated,
        stride: 24,
        data: &samples,
    };
    let options = JpxOptions {
        container: JpxContainer::Codestream,
        ..JpxOptions::default()
    };
    (jpx_encode(&source, &options).expect("it encodes"), samples)
}

/// **A JPEG 2000 image is its file where the part has that, and its samples where it has not**:
/// every part but the first has a JP2 file that says its colours once, none has a codestream by
/// itself, and what is written instead is every sample as it was. One with a colour key, which is
/// of the depth that the file was coded in, has no samples that say the same, and is refused.
#[test]
fn a_jpeg_2000_image_is_its_file_or_its_samples() {
    let (codestream, samples) = codestream();
    let file = jp2(&codestream, (8, 8), (3, 8), 16, Last::Colour);
    let pictured = |data: &[u8]| {
        let mut builder = DocumentBuilder::new();
        let image = ImageData::Compressed(CompressedImage {
            width: 8,
            height: 8,
            bits_per_component: 8,
            color_space: ImageColorSpace::DeviceRgb,
            filter: Some(ImageFilter::Jpx),
            data,
            color_key_mask: None,
            soft_mask: None,
        });
        assert!(builder.add_image(b"Im", &image));
        page_of(&mut builder, b"q 80 0 0 80 0 0 cm /Im Do Q ");
        authored("a picture of JPEG 2000", builder.finish())
    };
    for part in [
        ArchivalPart::One,
        ArchivalPart::Two,
        ArchivalPart::Three,
        ArchivalPart::Four,
    ] {
        let level = (part != ArchivalPart::Four).then_some(ArchivalLevel::B);
        let profile = rgb_profile(part, level);
        for (what, data) in [("a file", &file), ("a codestream", &codestream)] {
            let label = format!("{what} under part {}", part.number());
            let document = pictured(data);
            let bytes = archived(&document, &SaveOptions::default(), &profile);
            let bytes = bytes.unwrap_or_else(|not| panic!("{label}: {not}"));
            let written = authored(&label, bytes);
            let images = written.page(0).expect("a page").images();
            let at = images[0].reference.expect("an object of its own");
            let cos = written.cos();
            let stored = cos.stream_decoded(at).expect("its data");
            if part != ArchivalPart::One && what == "a file" {
                assert_eq!(&stored, data, "{label}");
            } else {
                assert_eq!(stored, samples, "{label}");
            }
        }
    }
    let one = rgb_profile(ArchivalPart::One, Some(ArchivalLevel::B));
    let pictured = pictured(&file);
    let image = pictured.page(0).expect("a page").images()[0].reference;
    let key = format!("{}/Mask", image.expect("an object of its own"));
    let mut editor = pictured.editor();
    let ranges = Object::Array([0, 1, 0, 1, 0, 1].map(Object::Int).to_vec());
    assert_eq!(editor.set_entry(&key, ranges), Ok(None));
    let keyed = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
    let not = archived(&keyed, &SaveOptions::default(), &one).expect_err("a colour key");
    assert_eq!(not.refusals, [ArchivalRefusal::ImageColour], "{not}");
    assert_eq!(not.refusals[0].clause(), "6.2.4");
}

/// **At level A a page needs no part in the structure where it shows nothing**, or nothing but
/// what it says is no part of the document (14.8.2.2); and one that is drawn on beside what is
/// tagged is refused, by where it is in the document.
#[test]
fn a_page_that_shows_nothing_of_the_document_needs_no_tag() {
    let profile = ArchivalProfile {
        language: None,
        ..rgb_profile(ArchivalPart::Two, Some(ArchivalLevel::A))
    };
    // Beside the page that is tagged, one with nothing on it and one of `operators`.
    let document = |operators: &[u8]| {
        plain(|builder| {
            builder.set_language("de");
            builder.add_page(100.0, 100.0, |_| {});
            builder.add_page(100.0, 100.0, |page| page.raw(operators));
        })
    };
    for blank in ["", "0 0 9 9 re n", "/Artifact BMC 0 0 9 9 re f EMC"] {
        let bytes = archived(
            &document(blank.as_bytes()),
            &SaveOptions::default(),
            &profile,
        );
        let bytes = bytes.unwrap_or_else(|not| panic!("{blank}: {not}"));
        // The language is the document's own, where the profile states none.
        let written = authored(&format!("a page of {blank}"), bytes);
        assert_eq!(written.language().as_deref(), Some("de"));
    }
    for loose in [
        "0 0 9 9 re f",
        "/Artifact BMC EMC 0 0 9 9 re f",
        "/P BMC 0 0 9 9 re f EMC",
    ] {
        let not = archived(
            &document(loose.as_bytes()),
            &SaveOptions::default(),
            &profile,
        );
        let not = not.expect_err("a page of no structure");
        assert_eq!(
            not.refusals,
            [ArchivalRefusal::UntaggedPage { page: 1 }],
            "{loose}"
        );
        assert_eq!(not.findings, [], "{loose}");
    }
}

/// **Every committed document is written as a flavour or refused with its clauses**, and one that
/// is written is held to it by the validator, whatever is in it: those that are books and fixed
/// documents too, which are PDFs once they are open.
#[test]
fn every_committed_document_is_written_or_refused_by_its_clauses() {
    let mut written = 0;
    for name in committed() {
        let source = Source::open(&name);
        for part in [ArchivalPart::One, ArchivalPart::Two, ArchivalPart::Four] {
            let level = (part != ArchivalPart::Four).then_some(ArchivalLevel::B);
            let profile = ArchivalProfile {
                destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
                ..rgb_profile(part, level)
            };
            let label = format!("{name} under part {}", part.number());
            match archived(&source.doc, &SaveOptions::default(), &profile) {
                Ok(bytes) => {
                    source.written(&label, bytes);
                    written += 1;
                }
                Err(not) => {
                    assert!(
                        !not.refusals.is_empty() || !not.findings.is_empty(),
                        "{label}"
                    );
                    for (at, line) in not.to_string().lines().enumerate() {
                        assert!(line.starts_with("6."), "{label}: {at}: {line}");
                    }
                }
            }
        }
    }
    // Those that are written are converted, their faces in them.
    let is_any = written > 0 || !cfg!(feature = "full");
    assert!(is_any, "some of them are what a part asks");
    println!("{written} written");
}
