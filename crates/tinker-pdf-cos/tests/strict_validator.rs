//! The strict validator's rules, each fired by an injected defect.
//!
//! Ruling 13 retires the subprocess oracles, and the roadmap's order is fixed:
//! nothing is deleted before the first-party check replacing it exists **and
//! has been injection-counted**. This file is the counting.
//!
//! Every rule here appears twice: once as a document this engine wrote, which
//! the validate-on-save helper holds as authored, every verdict empty, and once
//! as the same document with one defect put back into it, which `expecting`
//! holds to exactly the defects it writes — the rule's own among them, each a
//! typed `DefectKind` with its fields, as often as it occurs. A rule that fires
//! on the twin as well is not a rule, and a rule that fires on nothing is not
//! one either.
//!
//! The helper reads the catalog and `/Info` for a profile claim before the
//! validator runs, so a repair met in either is the reading's, `repaired`, and
//! not the one an object's entry would report.
//!
//! # Where the injections aim
//!
//! Byte patches keep their own length wherever they can, so the file's offsets
//! do not move and the defect under test is the only thing that changed. Where
//! that is impossible — a table with no free head, an entry of nineteen bytes —
//! the file is hand-built here rather than written by this crate's writer,
//! because the point of those rules is that the writer cannot produce them.
//!
//! # The two the tolerant reader cannot see
//!
//! Two injections below open at [`LadderLevel::Trust`] with no warning at all,
//! and no other test in this repository notices them:
//!
//! - an entry whose offset points a few bytes *before* its object, which the
//!   reader accepts because its header lookup lexes forward;
//! - an entry whose generation the table invented, which the reader silently
//!   normalises to the one the header spells.
//!
//! Both were found by running the injections, not by reading the code.

mod removed_support;
mod surface_support;
mod written_support;

use std::sync::Arc;

use surface_support::whole_surface_document;
use tinker_pdf_cos::dest::DestKind;
use tinker_pdf_cos::{
    CosDocument, DefectKind, Dict, DocumentBuilder, DocumentEditor, Encryption, LadderLevel, Name,
    ObjRef, Object, OutlineEntry, PdfString, Target, WarningKind, WriteMode, WriteOptions,
};
use written_support::{Expected, Key, Locked};

// ---- the documents under test ----------------------------------------------

/// A small document with one font shared by every page.
fn document(pages: usize) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.set_info(b"Title", "strict");
    for index in 0..pages {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {index}"));
        });
    }
    builder.finish()
}

/// The same document saved through one of the writer's layouts.
fn saved(options: &WriteOptions) -> Vec<u8> {
    let doc = Arc::new(CosDocument::open(document(3)).expect("it opens"));
    DocumentEditor::new(doc).save(options)
}

fn rewritten() -> Vec<u8> {
    saved(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        ..WriteOptions::default()
    })
}

/// The object-stream layout, left uncompressed so the container's own prologue
/// is legible to an injection.
fn packed() -> Vec<u8> {
    saved(&WriteOptions {
        mode: WriteMode::Rewrite,
        compress: false,
        object_streams: true,
        ..WriteOptions::default()
    })
}

/// The two halves of the trailer's `/ID`.
fn identifier(doc: &CosDocument) -> (Vec<u8>, Vec<u8>) {
    let id = doc
        .trailer()
        .get_array(tinker_pdf_cos::Name::ID)
        .expect("every file this engine writes carries one");
    let part = |index: usize| -> Vec<u8> {
        id.get(index)
            .and_then(tinker_pdf_cos::Object::as_string)
            .map(|s| s.bytes.clone())
            .expect("two strings")
    };
    (part(0), part(1))
}

/// The same document, sealed with the deterministic entropy gap 19 uses.
fn encrypted() -> Vec<u8> {
    let mut entropy = [0u8; 48];
    for (index, byte) in entropy.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(11);
    }
    let doc = Arc::new(CosDocument::open(document(3)).expect("it opens"));
    DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        encryption: Some(Encryption {
            user_password: "open-me".to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy,
        }),
        ..WriteOptions::default()
    })
}

// ---- byte surgery -----------------------------------------------------------

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&at| &hay[at..at + needle.len()] == needle)
}

/// Replaces one occurrence with something exactly as long, so every offset in
/// the file still means what it meant.
fn patch(bytes: &[u8], needle: &[u8], with: &[u8]) -> Vec<u8> {
    assert_eq!(
        needle.len(),
        with.len(),
        "an injection may not move offsets"
    );
    let at = find(bytes, needle)
        .unwrap_or_else(|| panic!("no {:?} in the fixture", String::from_utf8_lossy(needle)));
    let mut out = bytes.to_vec();
    out[at..at + with.len()].copy_from_slice(with);
    out
}

/// Replaces the bytes at a known position, rather than at the first place a
/// needle happens to match: `/Size 10`'s digits also occur inside the table,
/// and patching those instead produced a rescued file and a passing test that
/// was measuring nothing.
fn patch_at(bytes: &[u8], at: usize, with: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[at..at + with.len()].copy_from_slice(with);
    out
}

/// The run of digits beginning at `at`.
fn digits_at(bytes: &[u8], at: usize) -> Vec<u8> {
    bytes[at..]
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect()
}

/// Where the first classic entry of the table begins, and the table's own
/// offset. Entries are twenty bytes each from there (7.5.4).
fn first_entry(bytes: &[u8]) -> usize {
    let table = find(bytes, b"xref\n").expect("a classic table");
    find(
        &bytes[table + 5..],
        b"
",
    )
    .expect("a subsection header")
        + table
        + 6
}

/// Rewrites the ten-digit offset field of the entry for object `num`.
fn entry_offset(bytes: &[u8], num: u32, offset: u64) -> Vec<u8> {
    let at = first_entry(bytes) + (num as usize) * 20;
    let mut out = bytes.to_vec();
    out[at..at + 10].copy_from_slice(format!("{offset:010}").as_bytes());
    out
}

/// Patches the first occurrence of `needle` **after** `anchor`.
///
/// `/Count` appears in a page tree and in an outline, `/Dest` in a link and in
/// an outline item: a needle alone would hit whichever comes first in the file,
/// which is not the structure the test is about.
fn patch_after(bytes: &[u8], anchor: &[u8], needle: &[u8], with: &[u8]) -> Vec<u8> {
    assert_eq!(
        needle.len(),
        with.len(),
        "an injection may not move offsets"
    );
    let from = find(bytes, anchor).expect("the anchor is in the fixture");
    let at = from + find(&bytes[from..], needle).expect("the needle follows it");
    patch_at(bytes, at, with)
}

/// A document with two links and a two-branch outline, one open and one closed.
///
/// The same shape the deleted qpdf oracle used, for the same reason: `/Prev`,
/// `/Count`'s sign and a link's target are the structures a reader that walks
/// forward and normalises as it goes cannot check.
fn navigation() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for _ in 0..3 {
        builder.add_page(200.0, 300.0, |_| {});
    }
    builder.add_page(200.0, 300.0, |page| {
        assert!(page.link(
            10.0,
            20.0,
            90.0,
            40.0,
            &Target::Page {
                index: 2,
                view: DestKind::Fit,
            }
        ));
        assert!(page.link(
            10.0,
            50.0,
            90.0,
            70.0,
            &Target::Uri("https://example.org/".to_string())
        ));
    });
    assert!(builder.set_outline(vec![
        OutlineEntry {
            title: "Open".to_string(),
            target: None,
            open: true,
            children: vec![OutlineEntry {
                title: "Leaf".to_string(),
                target: Some(Target::Page {
                    index: 1,
                    view: DestKind::Fit,
                }),
                open: true,
                children: Vec::new(),
                ..OutlineEntry::default()
            }],
            ..OutlineEntry::default()
        },
        OutlineEntry {
            title: "Closed".to_string(),
            target: None,
            open: false,
            children: vec![OutlineEntry {
                title: "Hidden".to_string(),
                target: Some(Target::Page {
                    index: 2,
                    view: DestKind::Fit,
                }),
                open: true,
                children: Vec::new(),
                ..OutlineEntry::default()
            }],
            ..OutlineEntry::default()
        },
    ]));
    builder.finish()
}

// ---- the clean twins --------------------------------------------------------

/// Every layout the writer can produce, validated with nothing wrong.
///
/// This is the assertion the rest of the file rests on: an injection that is
/// refused proves nothing unless the same document without it is accepted.
#[test]
fn every_layout_this_writer_produces_validates_clean() {
    written_support::authored(
        "every layout this writer produces validates clean, clean 1",
        document(3),
    );
    written_support::authored(
        "every layout this writer produces validates clean, clean 2",
        rewritten(),
    );
    written_support::authored(
        "every layout this writer produces validates clean, clean 3",
        packed(),
    );
    written_support::authored(
        "every layout this writer produces validates clean, clean 4",
        saved(&WriteOptions {
            mode: WriteMode::Rewrite,
            compress: true,
            object_streams: true,
            ..WriteOptions::default()
        }),
    );
    written_support::authored(
        "every layout this writer produces validates clean, clean 5",
        saved(&WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            object_streams: false,
            ..WriteOptions::default()
        }),
    );
}

/// An incremental update is two revisions chained by `/Prev`, and both of them
/// are held to the same rules.
#[test]
fn an_incremental_update_validates_clean() {
    let original = document(3);
    let doc = Arc::new(CosDocument::open(original).expect("it opens"));
    let updated = DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    written_support::authored("an incremental update validates clean", updated);
}

// ---- the file frame ---------------------------------------------------------

#[test]
fn a_file_that_does_not_begin_with_the_header_is_refused() {
    written_support::expecting(
        "a file that does not begin with the header is refused",
        patch(&rewritten(), b"%PDF-", b"%PDX-"),
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::HeaderMissing)),
            Expected::Defect(DefectKind::HeaderMissing),
        ],
    );
}

#[test]
fn a_header_that_states_no_version_is_refused() {
    written_support::expecting(
        "a header that states no version is refused",
        patch(&rewritten(), b"%PDF-1", b"%PDF-x"),
        &[Expected::Defect(DefectKind::HeaderVersionUnreadable)],
    );
}

/// 7.5.2's binary comment is what stops transfer software treating the file as
/// text and rewriting its line endings, which moves every offset in it.
#[test]
fn a_file_with_no_binary_comment_is_refused() {
    written_support::expecting(
        "a file with no binary comment is refused",
        patch(&rewritten(), &[b'%', 0xE2, 0xE3, 0xCF, 0xD3], b"%pdfx"),
        &[Expected::Defect(DefectKind::BinaryCommentMissing)],
    );
}

#[test]
fn a_file_that_does_not_end_at_eof_is_refused() {
    written_support::expecting(
        "a file that does not end at eof is refused",
        patch(&rewritten(), b"%%EOF", b"%%EOG"),
        &[Expected::Defect(DefectKind::EofMissing)],
    );
}

#[test]
fn bytes_appended_after_eof_are_refused() {
    let mut bytes = rewritten();
    bytes.extend_from_slice(b"junk");
    written_support::expecting(
        "bytes appended after eof are refused",
        bytes,
        &[Expected::Defect(DefectKind::BytesAfterEof { count: 5 })],
    );
}

#[test]
fn a_file_with_no_startxref_is_refused() {
    written_support::expecting(
        "a file with no startxref is refused",
        patch(&rewritten(), b"startxref", b"startxrXf"),
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefMissing)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefMissing),
        ],
    );
}

#[test]
fn a_startxref_that_names_no_section_is_refused() {
    let bytes = rewritten();
    let at = find(&bytes, b"startxref\n").expect("a startxref");
    let digits: Vec<u8> = bytes[at + 10..]
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect();
    let moved = format!("{:0width$}", 7, width = digits.len());
    written_support::expecting(
        "a startxref that names no section is refused",
        patch(&bytes, &digits, moved.as_bytes()),
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefUnusable)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefNotASection),
        ],
    );
}

// ---- the entries ------------------------------------------------------------

/// **The reader cannot see this one.** An offset that points at the binary
/// comment six bytes before object 1 opens at Trust with no warning, because
/// the reader's header lookup lexes forward from wherever it lands.
#[test]
fn an_offset_that_points_just_before_its_object_is_refused() {
    let bytes = entry_offset(&rewritten(), 1, 9);
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!(
        doc.ladder_level(),
        LadderLevel::Trust,
        "the tolerant reader is untroubled by it"
    );
    assert!(doc.warnings().is_empty(), "and says nothing");

    written_support::expecting(
        "an offset that points just before its object is refused",
        bytes,
        &[Expected::Defect(DefectKind::ObjectHeaderAbsent)],
    );
}

/// **Nor this one.** The table says generation 1, the header says 0, and the
/// reader stores the header's — so the file this engine hands back is not the
/// file it was given, and nothing reports the difference.
#[test]
fn a_generation_the_table_invented_is_refused() {
    let bytes = rewritten();
    let at = first_entry(&bytes) + 20;
    let mut damaged = bytes.clone();
    damaged[at + 11..at + 16].copy_from_slice(b"00001");

    let doc = CosDocument::open(damaged.clone()).expect("it opens");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);
    assert!(doc.warnings().is_empty());

    written_support::expecting(
        "a generation the table invented is refused",
        damaged,
        &[Expected::Defect(DefectKind::ObjectHeaderMismatch {
            found: ObjRef { num: 1, gen: 0 },
        })],
    );
}

#[test]
fn an_offset_that_points_at_no_object_at_all_is_refused() {
    let bytes = rewritten();
    let past = bytes.len() as u64 - 4;
    written_support::expecting(
        "an offset that points at no object at all is refused",
        entry_offset(&bytes, 2, past),
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Patch)),
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjectHeaderMismatch)),
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjectRepaired)),
            Expected::Defect(DefectKind::ObjectHeaderAbsent),
        ],
    );
}

/// The ladder is itself a rule: a file that only opened because the tables
/// were thrown away is not one this engine may claim to have written.
#[test]
fn a_document_that_needed_the_ladder_is_refused() {
    let bytes = patch(&rewritten(), b"startxref", b"startxrXf");
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!(doc.ladder_level(), LadderLevel::Rescan);
    written_support::expecting(
        "a document that needed the ladder is refused",
        bytes,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefMissing)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefMissing),
        ],
    );
}

/// 7.3.10: `endobj` closes an object, and the reader repairs its absence.
/// The object left open is the page tree's root: the catalog and `/Info` are
/// read for a profile claim before the validator runs, and an object read
/// then is repaired by that reading, `repaired`, not at its entry.
#[test]
fn an_object_that_is_never_closed_is_refused() {
    written_support::expecting(
        "an object that is never closed is refused",
        patch(&rewritten(), b"/Count 3>>\nendobj", b"/Count 3>>\nendobX"),
        &[Expected::Defect(DefectKind::ObjectRepaired(
            WarningKind::MissingEndobj,
        ))],
    );
}

// ---- the trailer ------------------------------------------------------------

#[test]
fn a_trailer_with_no_size_is_refused() {
    written_support::expecting(
        "a trailer with no size is refused",
        patch(&rewritten(), b"/Size", b"/Siza"),
        &[Expected::Defect(DefectKind::TrailerSizeMissing)],
    );
}

#[test]
fn a_size_that_does_not_cover_every_object_is_refused() {
    let bytes = rewritten();
    let at = find(&bytes, b"/Size ").expect("a /Size") + 6;
    let smaller = format!("{:0width$}", 4, width = digits_at(&bytes, at).len());
    let damaged = patch_at(&bytes, at, smaller.as_bytes());
    written_support::expecting(
        "a size that does not cover every object is refused",
        damaged,
        &[
            Expected::Defect(DefectKind::SizeTooSmall {
                declared: 4,
                highest: 10,
            }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
            Expected::Defect(DefectKind::EntryPastSize { declared: 4 }),
        ],
    );
}

#[test]
fn a_trailer_whose_root_is_not_a_catalog_is_refused() {
    // The catalog's own `/Type`, changed to something no reader recognises.
    written_support::expecting(
        "a trailer whose root is not a catalog is refused",
        patch(&rewritten(), b"/Type /Catalog", b"/Type /Catalop"),
        &[Expected::Defect(DefectKind::RootNotACatalog)],
    );
}

/// A file no `startxref` leads into has no section, so no trailer of its own
/// for Table 15, and the ladder refuses it. What the object its root names
/// says about itself is the document's whatever the file's structure
/// (7.7.2), so the root the document reads, through the trailer the repair
/// scanner found, is held to being a catalog all the same: refused when its
/// `/Type` is not `/Catalog`, and not when it is.
#[test]
fn a_root_that_is_not_a_catalog_is_refused_with_no_section_to_name_it() {
    let unsectioned = patch(&rewritten(), b"startxref", b"startxrXf");
    let damaged = patch(&unsectioned, b"/Type /Catalog", b"/Type /Catalop");
    let doc = CosDocument::open(damaged.clone()).expect("it opens");
    assert_eq!(doc.ladder_level(), LadderLevel::Rescan);
    written_support::expecting(
        "a root that is not a catalog is refused with no section to name it",
        damaged,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefMissing)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefMissing),
            Expected::Defect(DefectKind::RootNotACatalog),
        ],
    );
    // A catalog with no section to name it is still a catalog.
    written_support::expecting(
        "a root that is not a catalog, the catalog undamaged with no section",
        unsectioned,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefMissing)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefMissing),
        ],
    );
}

/// Encryption moves every length in the file and the hint tables measure the
/// ciphertext, so the sealed linearized layout is held to the same rules.
#[test]
fn an_encrypted_linearized_file_validates_clean() {
    let mut entropy = [0u8; 48];
    for (index, byte) in entropy.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(11);
    }
    let doc = Arc::new(CosDocument::open(document(6)).expect("it opens"));
    let sealed = DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        object_streams: false,
        encryption: Some(Encryption {
            user_password: "open-me".to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy,
        }),
        ..WriteOptions::default()
    });

    let doc = CosDocument::open(sealed.clone()).expect("it opens");
    assert!(
        doc.authenticate("open-me").is_ok(),
        "it really is encrypted"
    );
    written_support::authored(
        "an encrypted linearized file",
        Locked {
            bytes: sealed,
            key: Key::Password("open-me"),
        },
    );
}

/// 7.5.5 Table 15 requires `/ID` whenever `/Encrypt` is present. Until this
/// engine wrote one, an outside reader was the only thing that said so.
#[test]
fn an_encrypted_file_with_no_id_is_refused() {
    let sealed = encrypted();

    // The writer's own output, first: it carries the identifier now, and the
    // rule below would pass for the wrong reason if it did not.
    let doc = CosDocument::open(sealed.clone()).expect("it opens");
    assert!(
        doc.authenticate("open-me").is_ok(),
        "it really is encrypted"
    );
    written_support::authored(
        "an encrypted file, as written",
        Locked {
            bytes: sealed.clone(),
            key: Key::Password("open-me"),
        },
    );

    // And with the identifier taken back out of the trailer, by a name change
    // that leaves every offset where it was.
    let damaged = patch(&sealed, b"/ID [", b"/IE [");
    written_support::expecting(
        "an encrypted file with no id",
        Locked {
            bytes: damaged,
            key: Key::Password("open-me"),
        },
        &[Expected::Defect(DefectKind::EncryptWithoutId)],
    );
}

/// 14.4: the first string is the document's permanent identifier and the
/// second changes with each revision.
#[test]
fn an_id_that_is_not_two_strings_is_refused() {
    let bytes = rewritten();
    // `/ID [<..> <..>]` with the second string's opening delimiter turned into
    // part of the first, which leaves one string where Table 15 wants two.
    let at = find(&bytes, b"/ID [").expect("an /ID") + 5;
    let end = bytes[at..]
        .iter()
        .position(|b| *b == b']')
        .expect("the array ends")
        + at;
    let mut damaged = bytes.clone();
    for byte in &mut damaged[at..end] {
        if *byte == b'>' || *byte == b'<' {
            *byte = b'0';
        }
    }
    written_support::expecting(
        "an id that is not two strings is refused",
        damaged,
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::MalformedNumberPrefix)),
            Expected::Defect(DefectKind::IdMalformed),
        ],
    );
}

/// The identifier is a property of the document, so the half 14.4 calls
/// permanent survives being saved again and the half it calls the revision's
/// does not.
#[test]
fn a_rewrite_keeps_the_permanent_identifier_and_moves_the_other() {
    let first = rewritten();
    let doc = CosDocument::open(first.clone()).expect("it opens");
    let before = identifier(&doc);

    let mut editor = DocumentEditor::new(Arc::new(doc));
    assert!(editor.delete_page(2), "the document is not the one it was");
    let second = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        ..WriteOptions::default()
    });
    let second = CosDocument::open(second).expect("it opens");
    removed_support::none_is_left("a page deleted", &second);
    let after = identifier(&second);

    assert_eq!(before.0, after.0, "the permanent half is the document's");
    assert_ne!(before.1, after.1, "the other half is the revision's");
    assert_eq!(before.0.len(), 16, "sixteen bytes, as everybody writes");
}

/// Two saves of the same document produce the same identifier, on every
/// target: it is a hash of the document rather than of the moment (ruling 4).
#[test]
fn the_identifier_is_a_function_of_the_document() {
    let once = identifier(&CosDocument::open(rewritten()).expect("it opens"));
    let again = identifier(&CosDocument::open(rewritten()).expect("it opens"));
    assert_eq!(once, again);

    // A different document, a different identifier — or the hash is not
    // reading the document at all.
    let doc = Arc::new(CosDocument::open(document(4)).expect("it opens"));
    let other = DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        ..WriteOptions::default()
    });
    let other = identifier(&CosDocument::open(other).expect("it opens"));
    assert_ne!(once.0, other.0);
}

/// An encrypted file's identifier is not a hash of its plaintext.
///
/// It would otherwise be a confirmation oracle: anybody holding a candidate
/// document could hash it and check the `/ID` in the clear, with no password.
/// The caller's entropy goes into the hash for exactly this reason, so the
/// same document sealed with different entropy is a different identifier.
#[test]
fn an_encrypted_identifier_is_not_the_plaintexts() {
    let plain = identifier(&CosDocument::open(rewritten()).expect("it opens"));
    let sealed = identifier(&CosDocument::open(encrypted()).expect("it opens"));
    assert_ne!(plain.0, sealed.0, "the entropy is in the hash");
}

// ---- streams ----------------------------------------------------------------

#[test]
fn a_stream_with_no_length_at_all_is_refused() {
    written_support::expecting(
        "a stream with no length at all is refused",
        patch(&rewritten(), b"/Length", b"/Lengtj"),
        &[
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::StreamLengthMissing)),
            Expected::Defect(DefectKind::StreamLengthUnresolved),
        ],
    );
}

#[test]
fn a_length_that_stops_short_of_endstream_is_refused() {
    let bytes = rewritten();
    let at = find(&bytes, b"/Length ").expect("a /Length") + 8;
    let digits = digits_at(&bytes, at);
    assert!(
        digits.len() >= 2,
        "the fixture's first stream is long enough"
    );
    let shorter = format!("{:0width$}", 1, width = digits.len());
    written_support::expecting(
        "a length that stops short of endstream is refused",
        patch_at(&bytes, at, shorter.as_bytes()),
        &[
            Expected::Defect(DefectKind::StreamLengthNotExact {
                declared: 1,
                actual: Some(38),
            }),
            Expected::Defect(DefectKind::RepairedWhileReading(
                WarningKind::StreamLengthRecovered {
                    declared: Some(1),
                    actual: 37,
                },
            )),
        ],
    );
}

/// A catalog, its page tree, a page and the two streams the page draws, with a
/// classic table for them or with none. Object 4 is stored as ASCIIHex with
/// bytes that are not hex, which decodes with a repair (7.4.2), and object 5's
/// `/DecodeParms` give its rows no columns, which describes no stream, so its
/// chain refuses it (7.4.4.4). Hand-built, because this crate's writer always
/// writes a table.
fn damaged_streams(table: bool) -> Vec<u8> {
    let hex: &[u8] = b"30 20 30 20 6d zz>";
    let deflated = tinker_pdf_filters::zlib_compress(b"0 0 m 10 10 l S");
    let mut four = format!(
        "<< /Filter /ASCIIHexDecode /Length {} >>\nstream\n",
        hex.len()
    )
    .into_bytes();
    four.extend_from_slice(hex);
    four.extend_from_slice(b"\nendstream");
    let mut five = format!(
        "<< /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 0 >> /Length {} >>\n\
         stream\n",
        deflated.len()
    )
    .into_bytes();
    five.extend_from_slice(&deflated);
    five.extend_from_slice(b"\nendstream");
    let bodies: [Vec<u8>; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents [4 0 R 5 0 R] >>".to_vec(),
        four,
        five,
    ];

    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n");
    out.extend_from_slice(&[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n']);
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    if table {
        let at = out.len();
        out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").as_bytes(),
        );
    } else {
        out.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
    }
    out
}

/// 7.4: a stream the walk of the sections does not reach is decoded all the
/// same, through the reader's own table. With a table the walk reaches both of
/// [`damaged_streams`]'s, and the verdict holds the hex stream's repair and
/// the other's refusal. With none, the reader finds them by scanning and the
/// verdict holds the same two, where it once decoded no stream at all, so a
/// rewrite that copies them through is held to an input that read them. And
/// an entry that names another object's header leaves its object to the
/// reader, which found it where it is, and its stream is decoded too.
#[test]
fn a_stream_no_section_reaches_is_decoded_too() {
    let repaired = DefectKind::RepairedWhileReading(WarningKind::Filter(
        tinker_pdf_filters::Warning::NonHexByte,
    ));
    fn holds(items: &[written_support::held::Item], kind: DefectKind, object: u32) -> bool {
        let exact = format!("{kind:?}");
        items
            .iter()
            .any(|item| item.exact == exact && item.object == Some(object))
    }
    let params = DefectKind::RepairedWhileReading(WarningKind::FilterParamsBad);

    let listed = damaged_streams(true);
    written_support::expecting(
        "a stream no section reaches, its section listed",
        &listed,
        &[
            Expected::Defect(DefectKind::StreamDoesNotDecode),
            Expected::Defect(repaired),
            Expected::Defect(params),
        ],
    );
    let listed = written_support::items("a stream no section reaches, its section listed", listed);
    assert!(holds(&listed, repaired, 4), "{listed:?}");
    assert!(
        holds(&listed, DefectKind::StreamDoesNotDecode, 5),
        "{listed:?}"
    );

    let scanned = damaged_streams(false);
    written_support::expecting(
        "a stream no section reaches, found by the scan",
        &scanned,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefMissing)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::StartxrefMissing),
            Expected::Defect(DefectKind::StreamDoesNotDecode),
            Expected::Defect(repaired),
            Expected::Defect(params),
        ],
    );
    let scanned = written_support::items("a stream no section reaches, found by the scan", scanned);
    assert!(holds(&scanned, repaired, 4), "{scanned:?}");
    assert!(
        holds(&scanned, DefectKind::StreamDoesNotDecode, 5),
        "{scanned:?}"
    );

    // Object 4's entry moved to object 3's header: the walk reads object 3
    // there, and the reader, which found object 4 by its own header, decodes
    // it.
    let tabled = damaged_streams(true);
    let three = find(&tabled, b"3 0 obj").expect("object 3") as u64;
    let moved = entry_offset(&tabled, 4, three);
    written_support::expecting(
        "a stream no section reaches, its entry moved",
        &moved,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Patch)),
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjectHeaderMismatch)),
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjectRepaired)),
            Expected::Defect(DefectKind::ObjectHeaderMismatch {
                found: ObjRef::new(3, 0),
            }),
            Expected::Defect(DefectKind::StreamDoesNotDecode),
            Expected::Defect(params),
            Expected::Defect(repaired),
        ],
    );
    let moved = written_support::items("a stream no section reaches, its entry moved", moved);
    assert!(
        holds(
            &moved,
            DefectKind::ObjectHeaderMismatch {
                found: ObjRef::new(3, 0)
            },
            4
        ),
        "{moved:?}"
    );
    assert!(holds(&moved, repaired, 4), "{moved:?}");

    // A document whose sections reach every object reads as before.
    written_support::authored("a stream no section reaches is decoded too", rewritten());
}

// ---- object streams ---------------------------------------------------------

/// 7.5.7: the prologue pairs an object number with where its value begins, and
/// the reader recovers from a pair that disagrees by searching the container
/// for the number it wanted.
#[test]
fn a_container_that_carries_the_wrong_object_number_is_refused() {
    let bytes = packed();
    let at = find(&bytes, b"/Type /ObjStm").expect("a container");
    let data = find(&bytes[at..], b"stream\n").expect("its data") + at + 7;
    // The first pair's object number, rewritten to one the container does not
    // hold. Same width, so nothing moves.
    let digits = digits_at(&bytes, data);
    let other = format!("{:0width$}", 9, width = digits.len());
    written_support::expecting(
        "a container that carries the wrong object number is refused",
        patch_at(&bytes, data, other.as_bytes()),
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjStmIndexMismatch)),
            Expected::Defect(DefectKind::RootNotACatalog),
            Expected::Defect(DefectKind::ObjStmNumberMismatch {
                container: 11,
                found: 9,
            }),
        ],
    );
}

/// The container's `/N`, lowered so the last entries it really holds are past
/// the end it declares.
#[test]
fn a_container_that_understates_its_count_is_refused() {
    let bytes = packed();
    let at = find(&bytes, b"/Type /ObjStm").expect("a container");
    let n_at = find(&bytes[at..], b"/N ").expect("its /N") + at + 3;
    let fewer = format!("{:0width$}", 1, width = digits_at(&bytes, n_at).len());
    written_support::expecting(
        "a container that understates its count is refused",
        patch_at(&bytes, n_at, fewer.as_bytes()),
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::ObjStmIndexMismatch)),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 1,
            }),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 2,
            }),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 3,
            }),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 4,
            }),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 5,
            }),
            Expected::Defect(DefectKind::ObjStmIndexOutOfRange {
                container: 11,
                index: 6,
            }),
            Expected::Defect(DefectKind::PageNodeUntyped),
        ],
    );
}

// ---- cross-reference streams ------------------------------------------------

/// 7.5.8.3 defines three entry types. A fourth is a file no reader can walk,
/// and the entries after it are anybody's guess.
#[test]
fn an_entry_type_that_does_not_exist_is_refused() {
    let bytes = packed();
    let at = find(&bytes, b"/Type /XRef").expect("a cross-reference stream");
    let data = find(&bytes[at..], b"stream\n").expect("its data") + at + 7;
    // The first row's type field. `/W [1 4 2]`, so one byte, and the first row
    // is object zero's free entry.
    written_support::expecting(
        "an entry type that does not exist is refused",
        patch_at(&bytes, data, &[9]),
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefStreamUnknownType)),
            Expected::Defect(DefectKind::XrefStreamTypeUnknown { kind: 9 }),
            Expected::Defect(DefectKind::FreeHeadMissing),
        ],
    );
}

#[test]
fn a_cross_reference_stream_whose_widths_are_wrong_is_refused() {
    let bytes = packed();
    written_support::expecting(
        "a cross reference stream whose widths are wrong is refused",
        patch(&bytes, b"/W [1 4 2]", b"/W [1 4 3]"),
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefStreamUnknownType)),
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefStreamTruncated)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::XrefStreamRowsWrong {
                declared: 13,
                actual: 11,
            }),
            Expected::Defect(DefectKind::XrefStreamTypeUnknown { kind: 11 }),
            Expected::Defect(DefectKind::XrefStreamTypeUnknown { kind: 5 }),
            Expected::Defect(DefectKind::ObjectHeaderMismatch {
                found: ObjRef { num: 8, gen: 0 },
            }),
            Expected::Defect(DefectKind::ObjectHeaderAbsent),
        ],
    );
}

#[test]
fn a_cross_reference_stream_with_no_widths_is_refused() {
    let bytes = packed();
    written_support::expecting(
        "a cross reference stream with no widths is refused",
        patch(&bytes, b"/W [1 4 2]", b"/Q [1 4 2]"),
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::StartxrefUnusable)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::XrefStreamWidthsBad),
            Expected::Defect(DefectKind::FreeHeadMissing),
        ],
    );
}

// ---- tables this writer cannot produce --------------------------------------

/// Three objects and a header, with the table left to the caller.
///
/// Hand-built because every rule below is one the writer will not break, and a
/// rule with no fixture is a rule with no evidence.
fn hand_built(table: impl Fn(&[(u32, u64)]) -> String, trailer: &str) -> Vec<u8> {
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
    ];
    hand_built_of(&bodies, table, trailer)
}

/// [`hand_built`] of other objects, numbered from one.
fn hand_built_of(
    bodies: &[&str],
    table: impl Fn(&[(u32, u64)]) -> String,
    trailer: &str,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n");
    out.extend_from_slice(&[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n']);

    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        let num = index as u32 + 1;
        offsets.push((num, out.len() as u64));
        out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    let table_at = out.len();
    out.extend_from_slice(table(&offsets).as_bytes());
    out.extend_from_slice(trailer.as_bytes());
    out.extend_from_slice(format!("startxref\n{table_at}\n%%EOF\n").as_bytes());
    out
}

/// The table a conforming writer would produce for those objects.
fn correct_table(offsets: &[(u32, u64)]) -> String {
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for (_, offset) in offsets {
        table.push_str(&format!("{offset:010} 00000 n \n"));
    }
    table
}

const TRAILER: &str = "trailer\n<< /Size 4 /Root 1 0 R >>\n";

/// The hand-built file is itself clean, or nothing below means anything.
#[test]
fn the_hand_built_fixture_validates_clean() {
    written_support::authored(
        "the hand built fixture validates clean",
        hand_built(correct_table, TRAILER),
    );
}

/// 7.5.4: entries are exactly twenty bytes. The reader resynchronises on the
/// grammar instead, so a nineteen-byte entry opens fine and is never reported.
#[test]
fn an_entry_of_the_wrong_length_is_refused() {
    let bytes = hand_built(
        |offsets| {
            let mut table = String::from("xref\n0 4\n0000000000 65535 f \n");
            for (index, (_, offset)) in offsets.iter().enumerate() {
                if index == 1 {
                    // Nineteen bytes: the trailing space is gone.
                    table.push_str(&format!("{offset:010} 00000 n\n"));
                } else {
                    table.push_str(&format!("{offset:010} 00000 n \n"));
                }
            }
            table
        },
        TRAILER,
    );
    written_support::expecting(
        "an entry of the wrong length is refused",
        bytes,
        &[
            Expected::Defect(DefectKind::EntryNotTwentyBytes),
            Expected::Defect(DefectKind::EntryNotTwentyBytes),
            Expected::Defect(DefectKind::TableTrailerMissing),
            Expected::Defect(DefectKind::TrailerRootMissing),
            Expected::Defect(DefectKind::TrailerSizeMissing),
        ],
    );
}

#[test]
fn a_subsection_header_that_is_not_two_numbers_is_refused() {
    let bytes = hand_built(
        |offsets| {
            let mut table = String::from("xref\n0 four\n0000000000 65535 f \n");
            for (_, offset) in offsets {
                table.push_str(&format!("{offset:010} 00000 n \n"));
            }
            table
        },
        TRAILER,
    );
    written_support::expecting(
        "a subsection header that is not two numbers is refused",
        bytes,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefSubsectionMalformed)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::TrailerSynthesized)),
            Expected::Defect(DefectKind::SubsectionMalformed),
            Expected::Defect(DefectKind::TrailerRootMissing),
            Expected::Defect(DefectKind::TrailerSizeMissing),
            Expected::Defect(DefectKind::FreeHeadMissing),
        ],
    );
}

#[test]
fn a_table_that_is_not_followed_by_a_trailer_is_refused() {
    let bytes = hand_built(correct_table, "<< /Size 4 /Root 1 0 R >>\n");
    written_support::expecting(
        "a table that is not followed by a trailer is refused",
        bytes,
        &[
            Expected::Defect(DefectKind::OpenedLenient(LadderLevel::Rescan)),
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefSubsectionMalformed)),
            Expected::Defect(DefectKind::Repaired(WarningKind::DocumentRescanned)),
            Expected::Defect(DefectKind::Repaired(WarningKind::RootSynthesized)),
            Expected::Defect(DefectKind::TableTrailerMissing),
            Expected::Defect(DefectKind::TrailerRootMissing),
            Expected::Defect(DefectKind::TrailerSizeMissing),
        ],
    );
}

/// 7.5.4: object zero heads the free list at generation 65535. A table that
/// starts at object one has no free head at all, and nothing in an ordinary
/// read ever looks.
#[test]
fn a_table_with_no_free_head_is_refused() {
    let bytes = hand_built(
        |offsets| {
            let mut table = String::from("xref\n1 3\n");
            for (_, offset) in offsets {
                table.push_str(&format!("{offset:010} 00000 n \n"));
            }
            table
        },
        TRAILER,
    );
    written_support::expecting(
        "a table with no free head is refused",
        bytes,
        &[Expected::Defect(DefectKind::FreeHeadMissing)],
    );
}

#[test]
fn a_free_head_at_the_wrong_generation_is_refused() {
    let bytes = hand_built(
        |offsets| {
            let mut table = String::from("xref\n0 4\n0000000000 65530 f \n");
            for (_, offset) in offsets {
                table.push_str(&format!("{offset:010} 00000 n \n"));
            }
            table
        },
        TRAILER,
    );
    written_support::expecting(
        "a free head at the wrong generation is refused",
        bytes,
        &[Expected::Defect(DefectKind::FreeHeadGeneration {
            gen: 65530,
        })],
    );
}

/// 7.5.4: the free list is a chain through free entries. One that points at a
/// live object is a file where deleting an object hands a reader a live one.
#[test]
fn a_free_list_that_points_at_a_live_object_is_refused() {
    let bytes = hand_built(
        |offsets| {
            let mut table = String::from("xref\n0 4\n0000000002 65535 f \n");
            for (_, offset) in offsets {
                table.push_str(&format!("{offset:010} 00000 n \n"));
            }
            table
        },
        TRAILER,
    );
    written_support::expecting(
        "a free list that points at a live object is refused",
        bytes,
        &[Expected::Defect(DefectKind::FreeNextNotFree { next: 2 })],
    );
}

/// 7.3.10: a reference names an object by its generation as well as its number, and one
/// at another generation is a reference to nothing. A reader that goes by the number
/// alone, as this one does, reads what no other sees. One to a number that no object has
/// is a reference to null, which a file may hold.
#[test]
fn a_reference_at_another_generation_is_refused() {
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Next 9 0 R /B [[2 7 R]] >>";
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R /Beside 3 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        page,
    ];
    let to = |num, gen| DefectKind::ReferenceGenerationWrong {
        to: ObjRef { num, gen },
        held: 0,
    };
    for (trailer, more) in [
        (TRAILER, None),
        ("trailer\n<< /Size 4 /Root 1 3 R >>\n", Some(to(1, 3))),
    ] {
        let bytes = hand_built_of(&bodies, correct_table, trailer);
        let doc = CosDocument::open(bytes.clone()).expect("it opens");
        assert_eq!(doc.ladder_level(), LadderLevel::Trust);
        assert!(doc.warnings().is_empty());
        let expected: Vec<Expected> = more
            .into_iter()
            .chain([to(2, 7)])
            .map(Expected::Defect)
            .collect();
        written_support::expecting("a reference at another generation", bytes, &expected);
    }

    // And in an object of a container.
    let bytes = packed();
    let content = b"/Contents ";
    let at = find(&bytes, content).expect("a page's content") + content.len();
    let digits = digits_at(&bytes, at);
    let num = String::from_utf8_lossy(&digits).parse().expect("a number");
    written_support::expecting(
        "a reference at another generation, in a container",
        patch_at(&bytes, at + digits.len() + 1, b"4"),
        &[Expected::Defect(to(num, 4))],
    );
}

#[test]
fn a_prev_that_names_no_section_is_refused() {
    let bytes = hand_built(
        correct_table,
        "trailer\n<< /Size 4 /Root 1 0 R /Prev 7 >>\n",
    );
    written_support::expecting(
        "a prev that names no section is refused",
        bytes,
        &[
            Expected::Defect(DefectKind::Repaired(WarningKind::XrefUnreadable)),
            Expected::Defect(DefectKind::SectionUnreadable),
        ],
    );
}

// ---- what the document says (7.7.3, 12.3.3, 12.5) ---------------------------

/// The navigation fixture is itself clean, or nothing below means anything.
#[test]
fn a_document_with_links_and_an_outline_validates_clean() {
    written_support::authored(
        "a document with links and an outline validates clean",
        navigation(),
    );
}

/// 7.7.3.2: the reader walks the page tree downwards and never asks a page
/// what is above it, so a tree with no `/Parent` anywhere paginates, renders
/// and round-trips.
#[test]
fn a_page_that_does_not_name_its_parent_is_refused() {
    let bytes = navigation();
    written_support::expecting(
        "a page that does not name its parent is refused",
        patch_after(&bytes, b"/Type /Page", b"/Parent", b"/Parenu"),
        &[Expected::Defect(DefectKind::PageParentWrong {
            found: None,
        })],
    );
}

#[test]
fn a_count_that_is_not_the_leaves_below_it_is_refused() {
    let bytes = navigation();
    let at = find(&bytes, b"/Type /Pages").expect("a page tree node");
    let count = at + find(&bytes[at..], b"/Count ").expect("its /Count") + 7;
    let wider = format!("{:0width$}", 9, width = digits_at(&bytes, count).len());
    written_support::expecting(
        "a count that is not the leaves below it is refused",
        patch_at(&bytes, count, wider.as_bytes()),
        &[Expected::Defect(DefectKind::PageCountWrong {
            declared: 9,
            actual: 4,
        })],
    );
}

#[test]
fn a_page_tree_node_with_no_kids_is_refused() {
    written_support::expecting(
        "a page tree node with no kids is refused",
        patch(&navigation(), b"/Kids", b"/Kidz"),
        &[Expected::Defect(DefectKind::KidsMalformed)],
    );
}

/// 7.3.10: a node's list of kids and its count may each be an object of its
/// own, and a tree written so is held to what one that writes them out is. A
/// list that two nodes name has its kids under both, which is no tree.
#[test]
fn a_page_tree_is_judged_wherever_its_lists_stand() {
    let tree = |bodies: &[&str]| {
        let trailer = format!("trailer\n<< /Size {} /Root 1 0 R >>\n", bodies.len() + 1);
        hand_built_of(bodies, correct_table, &trailer)
    };
    let mut bodies = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids 4 0 R /Count 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
        "[3 0 R]",
        "1",
    ];
    written_support::authored("a page tree whose lists stand apart", tree(&bodies));
    bodies[4] = "2";
    written_support::expecting(
        "a count that stands apart and is not the leaves below its node",
        tree(&bodies),
        &[Expected::Defect(DefectKind::PageCountWrong {
            declared: 2,
            actual: 1,
        })],
    );
    bodies[3] = "/None";
    written_support::expecting(
        "a reference to no list of kids",
        tree(&bodies),
        &[Expected::Defect(DefectKind::KidsMalformed)],
    );
    written_support::expecting(
        "one list of kids under two nodes",
        tree(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Pages /Parent 2 0 R /Kids 6 0 R /Count 1 >>",
            "<< /Type /Pages /Parent 2 0 R /Kids 6 0 R /Count 1 >>",
            "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 200 100] >>",
            "[5 0 R]",
        ]),
        &[
            Expected::Defect(DefectKind::PageTreeCycle),
            Expected::Defect(DefectKind::PageCountWrong {
                declared: 2,
                actual: 1,
            }),
        ],
    );
}

#[test]
fn a_page_with_no_media_box_anywhere_is_refused() {
    written_support::expecting(
        "a page with no media box anywhere is refused",
        patch(&navigation(), b"/MediaBox", b"/MediaBoy"),
        &[Expected::Defect(DefectKind::MediaBoxAbsent)],
    );
}

#[test]
fn a_media_box_that_encloses_nothing_is_refused() {
    written_support::expecting(
        "a media box that encloses nothing is refused",
        patch(&navigation(), b"[0 0 200 300]", b"[0 0 000 300]"),
        &[Expected::Defect(DefectKind::MediaBoxDegenerate)],
    );
}

/// 7.3.10: a corner of that box may be an object of its own, and is held to the rule by
/// what it is.
#[test]
fn a_page_may_state_its_size_by_an_object_of_its_own() {
    let sized = |wide: Object| {
        let doc = CosDocument::open(navigation()).expect("it opens");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        let corner = editor.allocate();
        editor.put(corner, wide);
        let corners = [
            Object::Int(0),
            Object::Int(0),
            Object::Ref(corner),
            Object::Int(300),
        ];
        dict.insert(Name::MEDIA_BOX, Object::Array(corners.to_vec()));
        editor.put(page, Object::Dict(dict));
        editor.save(&WriteOptions::default())
    };
    written_support::authored("a width that is an object", sized(Object::Int(200)));
    for wide in [Object::Int(0), Object::Bool(true)] {
        written_support::expecting(
            "a width that is an object, and nothing",
            sized(wide),
            &[Expected::Defect(DefectKind::MediaBoxDegenerate)],
        );
    }
}

/// 12.5.2: the corners are stated lower-left then upper-right. This engine's
/// own reader normalises a reversed pair on the way out, which is exactly why
/// nothing else here notices one.
#[test]
fn a_link_rectangle_written_backwards_is_refused() {
    let bytes = navigation();
    written_support::expecting(
        "a link rectangle written backwards is refused",
        patch_after(&bytes, b"/Link", b"[10 20 90 40]", b"[90 20 10 40]"),
        &[Expected::Defect(DefectKind::AnnotRectUnordered)],
    );
}

/// 7.3.10: what an annotation is and where may be objects of their own, a corner of its
/// rectangle among them. Each is held to its rule by what it is, and none is a fault for
/// where it is.
#[test]
fn an_annotation_may_say_what_it_is_by_objects_of_their_own() {
    let described = |left: i64| {
        let doc = CosDocument::open(navigation()).expect("it opens");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let page = editor.page_refs()[3];
        let page = editor.get(page).expect("the page with the links");
        let annots = page
            .as_dict()
            .and_then(|page| page.get_array(editor.intern(b"Annots")));
        let link = annots.and_then(|annots| annots[0].as_objref());
        let link = link.expect("a link that is an object");
        let Some(Object::Dict(mut dict)) = editor.get(link) else {
            panic!("the link is a dictionary");
        };
        let mut apart = |value: Object| {
            let object = editor.allocate();
            editor.put(object, value);
            Object::Ref(object)
        };
        let left = apart(Object::Int(left));
        let corners = vec![left, Object::Int(20), Object::Int(90), Object::Int(40)];
        let rect = apart(Object::Array(corners));
        let subtype = dict.get(Name::SUBTYPE).expect("a subtype").clone();
        let subtype = apart(subtype);
        dict.insert(Name::SUBTYPE, subtype);
        dict.insert(editor.intern(b"Rect"), rect);
        editor.put(link, Object::Dict(dict));
        editor.save(&WriteOptions::default())
    };
    written_support::authored("entries that are objects of their own", described(10));
    written_support::expecting(
        "a corner that is an object of its own, on the wrong side",
        described(100),
        &[Expected::Defect(DefectKind::AnnotRectUnordered)],
    );
}

#[test]
fn an_annotation_with_no_subtype_is_refused() {
    let bytes = navigation();
    written_support::expecting(
        "an annotation with no subtype is refused",
        patch_after(&bytes, b"/Annots", b"/Subtype", b"/Subtypf"),
        &[Expected::Defect(DefectKind::AnnotSubtypeMissing)],
    );
}

#[test]
fn a_link_that_names_nothing_to_go_to_is_refused() {
    let bytes = navigation();
    written_support::expecting(
        "a link that names nothing to go to is refused",
        patch_after(&bytes, b"/Link", b"/Dest", b"/Desu"),
        &[Expected::Defect(DefectKind::LinkWithoutTarget)],
    );
}

/// **The fault only the outside reader ever caught.** 12.3.3's siblings link
/// both ways; this reader walks `/Next` forward, which is enough to build the
/// tree, so deleting every `/Prev` survived every round trip in this
/// repository. A viewer walking up from a selected entry is what notices.
#[test]
fn an_outline_that_does_not_link_backwards_is_refused() {
    let bytes = navigation();
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    let before = tinker_pdf_cos::outline(&doc).len();

    let damaged = patch_after(&bytes, b"/Title", b"/Prev", b"/Preu");
    let doc = CosDocument::open(damaged.clone()).expect("it opens");
    assert_eq!(
        tinker_pdf_cos::outline(&doc).len(),
        before,
        "the reader builds the same outline either way"
    );
    assert!(doc.warnings().is_empty(), "and says nothing");

    written_support::expecting(
        "an outline that does not link backwards is refused",
        damaged,
        &[Expected::Defect(DefectKind::OutlinePrevWrong)],
    );
}

/// 12.3.3 Table 152: an open item states how many items it exposes and a
/// closed one states the negative of that. The reader takes only the sign.
#[test]
fn an_outline_count_of_the_wrong_size_is_refused() {
    let bytes = navigation();
    let at = find(&bytes, b"/Type /Outlines").expect("an outline root");
    let count = at + find(&bytes[at..], b"/Count ").expect("its /Count") + 7;
    let wrong = format!("{:0width$}", 9, width = digits_at(&bytes, count).len());
    written_support::expecting(
        "an outline count of the wrong size is refused",
        patch_at(&bytes, count, wrong.as_bytes()),
        &[Expected::Defect(DefectKind::OutlineCountWrong {
            declared: 9,
            actual: 3,
        })],
    );
}

#[test]
fn an_outline_item_with_no_title_is_refused() {
    written_support::expecting(
        "an outline item with no title is refused",
        patch(&navigation(), b"/Title", b"/Titlf"),
        &[Expected::Defect(DefectKind::OutlineTitleMissing)],
    );
}

/// The chain's ends are stated as well as walked, and a `/Next` that stops
/// early leaves `/Last` naming an item the chain never reaches.
#[test]
fn an_outline_whose_ends_are_not_its_chain_is_refused() {
    let bytes = navigation();
    written_support::expecting(
        "an outline whose ends are not its chain is refused",
        patch_after(&bytes, b"/Title", b"/Next", b"/Nexu"),
        &[
            Expected::Defect(DefectKind::OutlineCountWrong {
                declared: 3,
                actual: 2,
            }),
            Expected::Defect(DefectKind::OutlineEndsWrong),
        ],
    );
}

/// A `/Next` that names something which is not an outline item at all.
#[test]
fn an_outline_next_that_names_nothing_is_refused() {
    let bytes = navigation();
    let at = find(&bytes, b"/Next ").expect("a forward link") + 6;
    let absent = format!("{:0width$}", 0, width = digits_at(&bytes, at).len());
    written_support::expecting(
        "an outline next that names nothing is refused",
        patch_at(&bytes, at, absent.as_bytes()),
        &[
            Expected::Defect(DefectKind::OutlineNextWrong),
            Expected::Defect(DefectKind::OutlineCountWrong {
                declared: 3,
                actual: 2,
            }),
            Expected::Defect(DefectKind::OutlineEndsWrong),
        ],
    );
}

// ---- the writer's whole surface ---------------------------------------------

/// The document that uses every construct this writer can emit.
///
/// Its dictionaries are the ones the deleted oracle read back through
/// `--show-object`, and they were read *there* because this engine's own
/// reader supplies a default for most of them: `/Extend`, `/Domain`, `/XStep`
/// and `/Encode` all have a reader-side fallback, so a shading written with the
/// wrong key names round-trips through this crate and is an empty dictionary to
/// anybody else.
#[test]
fn the_writers_whole_surface_validates_clean() {
    written_support::authored(
        "the writers whole surface validates clean",
        whole_surface_document(),
    );
}

#[test]
fn an_alpha_outside_its_range_is_refused() {
    written_support::expecting(
        "an alpha outside its range is refused",
        patch(&whole_surface_document(), b"/ca 0.5", b"/ca 1.5"),
        &[Expected::Defect(DefectKind::ExtGStateMalformed {
            entry: "/ca",
        })],
    );
}

#[test]
fn a_blend_mode_that_is_not_one_of_the_sixteen_is_refused() {
    written_support::expecting(
        "a blend mode that is not one of the sixteen is refused",
        patch(
            &whole_surface_document(),
            b"/BM /Multiply",
            b"/BM /Multiplx",
        ),
        &[Expected::Defect(DefectKind::ExtGStateMalformed {
            entry: "/BM",
        })],
    );
}

#[test]
fn a_soft_mask_of_no_known_kind_is_refused() {
    written_support::expecting(
        "a soft mask of no known kind is refused",
        patch(
            &whole_surface_document(),
            b"/S /Luminosity",
            b"/S /Luminositx",
        ),
        &[Expected::Defect(DefectKind::ExtGStateMalformed {
            entry: "/SMask /S",
        })],
    );
}

/// 11.6.6: a group that does not say it is a transparency group is one a
/// reader composites as ordinary content.
#[test]
fn a_group_that_is_not_a_transparency_group_is_refused() {
    written_support::expecting(
        "a group that is not a transparency group is refused",
        patch(
            &whole_surface_document(),
            b"/S /Transparency",
            b"/S /Transparencx",
        ),
        &[
            Expected::Defect(DefectKind::GroupMalformed { entry: "/S" }),
            Expected::Defect(DefectKind::GroupMalformed { entry: "/S" }),
        ],
    );
}

/// 8.7.4.5.3: an axial shading is four numbers and a radial one is six, and
/// the arity is the whole difference between them.
#[test]
fn a_shading_with_the_wrong_number_of_coordinates_is_refused() {
    written_support::expecting(
        "a shading with the wrong number of coordinates is refused",
        patch(
            &whole_surface_document(),
            b"/Coords [0 0 300 0]",
            b"/Coords [0 0 300  ]",
        ),
        &[Expected::Defect(DefectKind::ShadingMalformed {
            entry: "/Coords",
        })],
    );
}

/// 7.10.4: k sub-functions want k-1 bounds. The reader defaults a missing
/// `/Bounds` and draws a gradient either way.
#[test]
fn a_stitching_function_with_the_wrong_bounds_is_refused() {
    written_support::expecting(
        "a stitching function with the wrong bounds is refused",
        patch(
            &whole_surface_document(),
            b"/Bounds [0.35]",
            b"/Bounds [    ]",
        ),
        &[Expected::Defect(DefectKind::FunctionMalformed {
            entry: "/Bounds",
        })],
    );
}

/// 7.10.3: `/C0` and `/C1` are one colour each, in the same space.
#[test]
fn an_exponential_function_whose_ends_disagree_is_refused() {
    written_support::expecting(
        "an exponential function whose ends disagree is refused",
        patch(&whole_surface_document(), b"/C0 [1 0 0]", b"/C0 [1 0  ]"),
        &[Expected::Defect(DefectKind::FunctionMalformed {
            entry: "/C0 and /C1",
        })],
    );
}

/// 8.7.3.1: a zero step paints one cell forever. The reader falls back to the
/// cell's own size, so it draws a pattern either way.
#[test]
fn a_tiling_pattern_that_never_repeats_is_refused() {
    written_support::expecting(
        "a tiling pattern that never repeats is refused",
        patch(&whole_surface_document(), b"/XStep 12", b"/XStep 00"),
        &[Expected::Defect(DefectKind::PatternMalformed {
            entry: "/XStep",
        })],
    );
}

/// 9.7.1: a Type0 font has exactly one descendant, and the metrics live in it.
#[test]
fn a_composite_font_with_no_descendant_is_refused() {
    written_support::expecting(
        "a composite font with no descendant is refused",
        patch(
            &whole_surface_document(),
            b"/DescendantFonts",
            b"/DescendantFonty",
        ),
        &[Expected::Defect(DefectKind::FontMalformed {
            entry: "/DescendantFonts",
        })],
    );
}

/// 9.7.4.3: `/W` is `c [w1 w2 ...]` or `first last w`, and nothing else.
#[test]
fn a_width_array_of_the_wrong_shape_is_refused() {
    written_support::expecting(
        "a width array of the wrong shape is refused",
        patch(&whole_surface_document(), b"/W [1 [700", b"/W [1 (700"),
        &[
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::UnterminatedString)),
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::UnterminatedArray)),
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::UnterminatedDict)),
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::MissingEndobj)),
            Expected::Defect(DefectKind::FontMalformed { entry: "/W" }),
        ],
    );
}

/// 9.10.3: a `/ToUnicode` that is not a CMap maps nothing, and extraction
/// hands back the codes instead of the characters without saying so.
#[test]
fn a_to_unicode_that_is_not_a_cmap_is_refused() {
    written_support::expecting(
        "a to unicode that is not a cmap is refused",
        patch(&whole_surface_document(), b"begincmap", b"beginXmap"),
        &[Expected::Defect(DefectKind::FontMalformed {
            entry: "/ToUnicode",
        })],
    );
}

/// One page showing `A` in the font `font`, whose one glyph procedure, if it
/// has one, is object 5. Hand-built, because this engine's builder writes no
/// Type 3 font.
fn font_page(font: &str) -> Vec<u8> {
    let glyph = "1000 0 d0 0 0 1000 1000 re f";
    let content = "BT /F1 10 Tf 10 10 Td (A) Tj ET";
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>"
            .to_string(),
        font.to_string(),
        format!("<< /Length {} >>\nstream\n{glyph}\nendstream", glyph.len()),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let table = out.len();
    let size = bodies.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").as_bytes(),
    );
    out
}

/// 9.6.2: a simple font names the face it wants, and one with no `/BaseFont`
/// is refused — but not a Type 3 font, whose glyphs are its own content
/// streams and whose dictionary has no `/BaseFont` to state (Table 110).
#[test]
fn a_type_3_font_names_no_face_and_any_other_simple_font_must() {
    written_support::authored(
        "a type 3 font names no face and any other simple font must, clean 1",
        font_page(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /sq 5 0 R >> \
         /Encoding << /Type /Encoding /Differences [65 /sq] >> \
         /FirstChar 65 /LastChar 65 /Widths [1000] /Resources << >> >>",
        ),
    );
    written_support::expecting(
        "a type 3 font names no face and any other simple font must: the damage",
        font_page("<< /Type /Font /Subtype /Type1 >>"),
        &[Expected::Defect(DefectKind::FontMalformed {
            entry: "/BaseFont",
        })],
    );
    written_support::authored(
        "a type 3 font names no face and any other simple font must, clean 3",
        font_page("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
    );
}

/// 8.10.1: a form states the box its content is clipped to.
#[test]
fn a_form_with_no_bounding_box_is_refused() {
    written_support::expecting(
        "a form with no bounding box is refused",
        patch(
            &whole_surface_document(),
            b"/BBox [0 0 150 200]",
            b"/BBox [0 0 150    ]",
        ),
        &[Expected::Defect(DefectKind::XObjectMalformed {
            entry: "/BBox",
        })],
    );
}

/// 7.3.10: a corner of that box may be an object of its own, and is held to the rule by
/// what it is.
#[test]
fn a_form_may_state_its_box_by_an_object_of_its_own() {
    let boxed = |wide: Object| {
        let doc = CosDocument::open(whole_surface_document()).expect("it opens");
        let (form, mut dict) = (1..=doc.max_object_number())
            .find_map(|num| {
                let object = doc.get(ObjRef::new(num, 0)).ok()?;
                let dict = &object.as_stream()?.dict;
                let is_form = dict.get_name(Name::SUBTYPE) == Some(doc.intern(b"Form"));
                is_form.then(|| (ObjRef::new(num, 0), dict.clone()))
            })
            .expect("a form");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let corner = editor.allocate();
        editor.put(corner, wide);
        let corners = [
            Object::Int(0),
            Object::Int(0),
            Object::Ref(corner),
            Object::Int(200),
        ];
        dict.insert(editor.intern(b"BBox"), Object::Array(corners.to_vec()));
        assert!(editor.put_dict_stated(form, dict));
        editor.save(&WriteOptions::default())
    };
    written_support::authored("a corner that is an object", boxed(Object::Int(150)));
    written_support::expecting(
        "a corner that is an object, and no number",
        boxed(Object::Bool(true)),
        &[Expected::Defect(DefectKind::XObjectMalformed {
            entry: "/BBox",
        })],
    );
}

/// 7.8.3: a name a content stream will use, resolving to nothing. Object zero
/// is always free, so naming it is naming the null object (7.3.10).
#[test]
fn a_resource_name_that_resolves_to_nothing_is_refused() {
    let bytes = whole_surface_document();
    let at = find(&bytes, b"/Font <</C0 ").expect("the font resource") + 12;
    let digits = digits_at(&bytes, at);
    let zero = format!("{:0width$}", 0, width = digits.len());
    written_support::expecting(
        "a resource name that resolves to nothing is refused",
        patch_at(&bytes, at, zero.as_bytes()),
        &[Expected::Defect(DefectKind::ResourceUnresolved)],
    );
}

// ---- Annex F, whose tables nothing had ever read ----------------------------

/// The six-page linearized layout.
fn linearized() -> Vec<u8> {
    saved(&WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        object_streams: false,
        ..WriteOptions::default()
    })
}

/// A document with a real part 8: page one uses one font, the rest use another
/// it never touches, so that font is shared between pages two onward and
/// belongs nowhere else (F.3.8).
fn shared_resource() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 12.0, 10.0, 50.0, "page 0");
    });
    builder.add_base_font(b"F1", b"Courier");
    for index in 1..6 {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F1", 12.0, 10.0, 50.0, &format!("page {index}"));
        });
    }
    let doc = Arc::new(CosDocument::open(builder.finish()).expect("it opens"));
    DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        object_streams: false,
        ..WriteOptions::default()
    })
}

/// Rewrites one of the parameter dictionary's fixed-width integers.
///
/// F.3.3 writes every one of them to the same width so the dictionary's own
/// length is known before the layout is: an injection can therefore change a
/// value without moving a byte, which is exactly what these rules need.
fn parameter(bytes: &[u8], key: &[u8], value: u64) -> Vec<u8> {
    let at = find(bytes, key).expect("the parameter dictionary") + key.len();
    let width = digits_at(bytes, at).len();
    assert!(width > 0, "the value is written as digits");
    patch_at(bytes, at, format!("{value:0width$}").as_bytes())
}

/// Where the primary hint stream's data begins.
///
/// Reached through `/H`'s first element, which is where F.3.3 says the stream
/// is. Searching for `2 0 obj` instead was a substring search that also
/// matches inside `12 0 obj`, and it only ever found the right object because
/// the hint stream happened to be numbered 2 and to sit near the front of the
/// file: with the head group numbered after the tail it finds a content stream
/// in the tail, and every injection below would patch that instead.
fn hint_data(bytes: &[u8]) -> usize {
    let at = find(bytes, b"/H [ ").expect("the parameter dictionary states /H") + 5;
    let offset = digits_at(bytes, at)
        .iter()
        .fold(0usize, |acc, b| acc * 10 + usize::from(b - b'0'));
    // Annex F reserves no object numbers, so the header there is `N G obj`
    // for whatever N the layout produced.
    let object = offset + find(&bytes[offset..], b" obj\n").expect("an object header at /H") + 5;
    object + find(&bytes[object..], b"stream\n").expect("its data") + 7
}

/// Rewrites one thirty-two bit field of a hint table.
fn hint_field(bytes: &[u8], at: usize, value: u32) -> Vec<u8> {
    patch_at(bytes, hint_data(bytes) + at, &value.to_be_bytes())
}

#[test]
fn both_linearized_layouts_validate_clean() {
    written_support::authored(
        "both linearized layouts validate clean, clean 1",
        linearized(),
    );
    written_support::authored(
        "both linearized layouts validate clean, clean 2",
        shared_resource(),
    );
}

#[test]
fn a_declared_file_length_that_is_not_the_files_is_refused() {
    written_support::expecting(
        "a declared file length that is not the files is refused",
        parameter(&linearized(), b"/L ", 99),
        &[Expected::Defect(DefectKind::LinearizedParameterWrong {
            entry: "/L",
        })],
    );
}

/// Table F.1 item 3: `/O` is the first page's own object number.
///
/// The injected value is derived from the file rather than written as a
/// literal. A literal 9 refused on the old numbering by luck — 9 was some
/// other object — and would have gone on refusing for the wrong reason the day
/// the fixture gained one. `FIELD_WIDTH` is ten digits, so any value is a
/// zero-cost patch and no offset moves.
#[test]
fn a_first_page_object_that_is_not_the_first_pages_is_refused() {
    let bytes = linearized();
    let at = find(&bytes, b"/O ").expect("the parameter dictionary states /O") + 3;
    let real: u64 = digits_at(&bytes, at)
        .iter()
        .fold(0u64, |acc, b| acc * 10 + u64::from(b - b'0'));
    for wrong in [0, real + 1] {
        assert_ne!(wrong, real, "the injected value is not the right one");
        written_support::expecting(
            "a first page object that is not the first pages is refused",
            parameter(&bytes, b"/O ", wrong),
            &[Expected::Defect(DefectKind::LinearizedParameterWrong {
                entry: "/O",
            })],
        );
    }
}

#[test]
fn a_page_count_the_tree_does_not_agree_with_is_refused() {
    written_support::expecting(
        "a page count the tree does not agree with is refused",
        parameter(&linearized(), b"/N ", 5),
        &[Expected::Defect(DefectKind::LinearizedParameterWrong {
            entry: "/N",
        })],
    );
}

/// Table F.1 item 6: `/T` names the first *entry* of the main table, not the
/// `xref` keyword above it — a distinction worth a rule, because a reader
/// seeking there lands one line early and reads the subsection header as an
/// entry.
#[test]
fn a_main_table_offset_that_names_the_wrong_byte_is_refused() {
    written_support::expecting(
        "a main table offset that names the wrong byte is refused",
        parameter(&linearized(), b"/T ", 7),
        &[Expected::Defect(DefectKind::LinearizedParameterWrong {
            entry: "/T",
        })],
    );
}

/// Table F.1 item 5: `/E` is the end of the first page's section, so a value
/// before the first page's own objects end is one that cuts them off.
#[test]
fn a_first_page_end_before_the_first_page_is_refused() {
    written_support::expecting(
        "a first page end before the first page is refused",
        parameter(&linearized(), b"/E ", 1),
        &[Expected::Defect(DefectKind::LinearizedParameterWrong {
            entry: "/E",
        })],
    );
}

#[test]
fn a_hint_stream_that_is_not_where_h_says_is_refused() {
    written_support::expecting(
        "a hint stream that is not where h says is refused",
        parameter(&linearized(), b"/H [ ", 9),
        &[Expected::Defect(DefectKind::LinearizedParameterWrong {
            entry: "/H",
        })],
    );
}

/// Table F.3 item 2 held an object *number* until an outside reader said
/// otherwise, and nothing in this repository could tell: the number and the
/// offset are both small integers in a small file.
#[test]
fn a_first_page_offset_that_is_not_the_first_pages_is_refused() {
    let bytes = linearized();
    written_support::expecting(
        "a first page offset that is not the first pages is refused",
        hint_field(&bytes, 4, 12),
        &[Expected::Defect(DefectKind::HintValueWrong {
            entry: "first page offset",
        })],
    );
}

/// Table F.3 item 1: every page's object count is stated as a delta from this,
/// so moving it moves all of them at once.
#[test]
fn page_object_counts_that_are_not_the_runs_are_refused() {
    let bytes = linearized();
    written_support::expecting(
        "page object counts that are not the runs are refused",
        hint_field(&bytes, 0, 7),
        &[
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page's own objects, which no table carries",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page's own objects, which no table carries",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page's own objects, which no table carries",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page's own objects, which no table carries",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page object count",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "first page's shared entry count",
            }),
        ],
    );
}

/// Item 4, the least page length, for the same reason.
#[test]
fn page_lengths_that_are_not_the_bytes_are_refused() {
    let bytes = linearized();
    written_support::expecting(
        "page lengths that are not the bytes are refused",
        hint_field(&bytes, 10, 4096),
        &[
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "page length",
            }),
        ],
    );
}

/// Table F.6 item 1: a shared entry's group length is the span of the object
/// it describes.
#[test]
fn a_shared_group_length_that_is_not_the_objects_is_refused() {
    let bytes = shared_resource();
    let shared_at = {
        let at = find(&bytes, b"/S ").expect("the hint stream states where") + 3;
        digits_at(&bytes, at)
            .iter()
            .fold(0usize, |acc, b| acc * 10 + usize::from(b - b'0'))
    };
    // Table F.5 item 6: the least group length, which every entry is a delta
    // from. Four thirty-two bit items, then a sixteen bit one, so it begins at
    // byte eighteen of the table -- and patching byte twenty instead lands
    // half in it and half in the width that follows, which decodes as a
    // hundred-bit field and fails the whole read rather than one rule.
    written_support::expecting(
        "a shared group length that is not the objects is refused",
        hint_field(&bytes, shared_at + 18, 4096),
        &[
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "shared group length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "shared group length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "shared group length",
            }),
            Expected::Defect(DefectKind::HintValueWrong {
                entry: "shared group length",
            }),
        ],
    );
}

/// F.4.2: part 8's first object and its offset are both zero when there is no
/// part 8, and a file that claims one has a shared table nobody can walk.
#[test]
fn a_part_eight_that_is_not_there_is_refused() {
    let bytes = linearized();
    let shared_at = {
        let at = find(&bytes, b"/S ").expect("the hint stream states where") + 3;
        digits_at(&bytes, at)
            .iter()
            .fold(0usize, |acc, b| acc * 10 + usize::from(b - b'0'))
    };
    written_support::expecting(
        "a part eight that is not there is refused",
        hint_field(&bytes, shared_at, 6),
        &[Expected::Defect(DefectKind::HintValueWrong {
            entry: "part 8, which is not there",
        })],
    );
}

/// The shared table is addressed by the stream's own `/S`, so a reader that
/// trusted its own arithmetic instead would never notice the two disagreeing.
#[test]
fn a_hint_stream_that_cannot_be_walked_is_refused() {
    let bytes = linearized();
    let at = find(&bytes, b"/S ").expect("the hint stream states where") + 3;
    let width = digits_at(&bytes, at).len();
    let past = format!("{:0width$}", 999, width = width);
    written_support::expecting(
        "a hint stream that cannot be walked is refused",
        patch_at(&bytes, at, past.as_bytes()),
        &[
            Expected::Defect(DefectKind::ObjectRepaired(
                WarningKind::MalformedNumberPrefix,
            )),
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::DictKeyNotName)),
            Expected::Defect(DefectKind::ObjectRepaired(WarningKind::StreamLengthMissing)),
            Expected::Defect(DefectKind::StreamLengthUnresolved),
            Expected::Defect(DefectKind::HintStreamUnreadable),
            Expected::Defect(DefectKind::RepairedWhileReading(
                WarningKind::StreamLengthRecovered {
                    declared: None,
                    actual: 70,
                },
            )),
        ],
    );
}

/// And an ordinary file is held to none of it, which is what says these rules
/// are about linearization rather than about every file that happens to pass.
#[test]
fn an_ordinary_layout_is_not_held_to_annex_f() {
    let bytes = rewritten();
    assert!(
        find(&bytes, b"/Linearized").is_none(),
        "the ordinary layout claims nothing"
    );
    written_support::authored("an ordinary layout is not held to annex f", bytes);
}

/// A document whose lowest object number is not one still gets a free head.
///
/// The writer merges object zero into a subsection that starts at one, so a
/// set numbered from two produced a table with no free head at all — which is
/// a table several readers refuse outright, and which this engine's own reader
/// never looks at. Seventy-two rewrites of corpus files had one before the
/// strict pass over the corpus found it.
#[test]
fn a_table_whose_objects_start_above_one_still_heads_its_free_list() {
    use tinker_pdf_cos::write::{rewrite, ObjectSet};
    use tinker_pdf_cos::{Name, NameTable, Object};

    let names = NameTable::new();
    let mut objects = ObjectSet::new();
    let mut catalog = tinker_pdf_cos::Dict::new();
    catalog.insert(Name::TYPE, Object::Name(names.intern(b"Catalog")));
    catalog.insert(Name::PAGES, Object::Ref(tinker_pdf_cos::ObjRef::new(3, 0)));
    objects.insert(2, Object::Dict(catalog));

    let mut pages = tinker_pdf_cos::Dict::new();
    pages.insert(Name::TYPE, Object::Name(Name::PAGES));
    pages.insert(Name::COUNT, Object::Int(1));
    pages.insert(
        Name::KIDS,
        Object::Array(vec![Object::Ref(tinker_pdf_cos::ObjRef::new(4, 0))]),
    );
    objects.insert(3, Object::Dict(pages));

    let mut page = tinker_pdf_cos::Dict::new();
    page.insert(Name::TYPE, Object::Name(names.intern(b"Page")));
    page.insert(Name::PARENT, Object::Ref(tinker_pdf_cos::ObjRef::new(3, 0)));
    page.insert(
        Name::MEDIA_BOX,
        Object::Array(vec![
            Object::Int(0),
            Object::Int(0),
            Object::Int(200),
            Object::Int(100),
        ]),
    );
    objects.insert(4, Object::Dict(page));

    let mut trailer = tinker_pdf_cos::Dict::new();
    trailer.insert(Name::ROOT, Object::Ref(tinker_pdf_cos::ObjRef::new(2, 0)));

    let bytes = rewrite(&objects, &trailer, &WriteOptions::default(), &names);
    written_support::authored(
        "a table whose objects start above one still heads its free list",
        bytes,
    );
}

/// A rewrite of a linearized file does not claim to be linearized.
///
/// F.3.3's parameter dictionary describes *that* file's layout: where the
/// hint stream is, where the first page's section ends, where the main table
/// starts. An ordinary rewrite has none of those, and carrying the dictionary
/// through — which every rewrite of a linearized source did — makes the new
/// file claim a fast-web-view layout it does not have. The pass over the
/// corpus is what found it.
#[test]
fn a_rewrite_of_a_linearized_file_makes_no_claim_about_annex_f() {
    let linearized = linearized();
    assert!(
        find(&linearized, b"/Linearized").is_some(),
        "the source claims it"
    );

    let doc = Arc::new(CosDocument::open(linearized).expect("it opens"));
    let plain = DocumentEditor::new(doc).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        ..WriteOptions::default()
    });
    assert!(
        find(&plain, b"/Linearized").is_none(),
        "and the rewrite does not"
    );
    written_support::authored(
        "a rewrite of a linearized file makes no claim about annex f",
        plain,
    );
}

/// **An incremental save of an encrypted document decrypts.**
///
/// The roadmap's exit criterion for the combination, and it was a real defect
/// rather than a missing feature: the incremental writer took no cipher and
/// passed `None` to `write_entry`, so it appended **plaintext** under a trailer
/// that still carried `/Encrypt`. Nothing failed, nothing warned, and every
/// conforming reader would AES-decrypt those clear bytes into garbage. No test
/// anywhere combined `WriteMode::Incremental` with an encrypted document, which
/// is why it survived.
///
/// The three assertions are the three things that were wrong: the original
/// bytes survive (that is what an incremental save *is*), the appended object
/// comes back through the reader's own decryption, and the file still validates
/// strictly.
#[test]
fn an_incremental_save_of_an_encrypted_document_decrypts() {
    let sealed = encrypted();
    let doc = Arc::new(CosDocument::open(sealed.clone()).expect("it opens"));
    assert!(
        doc.authenticate("open-me").is_ok(),
        "it really is encrypted"
    );

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let marker = b"the appended string";
    let added = editor.allocate();
    let mut dict = Dict::new();
    dict.insert(
        doc.intern(b"Marker"),
        Object::String(PdfString::literal(marker.to_vec())),
    );
    editor.put(added, Object::Dict(dict));

    let updated = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });

    assert!(
        updated.starts_with(&sealed),
        "an incremental save must leave the original bytes untouched"
    );

    let reopened = CosDocument::open(updated.clone()).expect("the update opens");
    assert!(
        reopened.authenticate("open-me").is_ok(),
        "the update must still be the same encrypted document"
    );

    let back = reopened
        .get(added)
        .expect("the appended object did not come back");
    let Object::Dict(back) = back.as_ref() else {
        panic!("the appended object came back as {back:?}");
    };
    let Some(Object::String(text)) = back.get(reopened.intern(b"Marker")).cloned() else {
        panic!("the appended string did not come back");
    };
    assert_eq!(
        text.bytes, marker,
        "the string did not survive the round trip through the file's own key"
    );

    written_support::authored(
        "an incremental save of an encrypted document decrypts",
        Locked {
            bytes: updated,
            key: Key::Password("open-me"),
        },
    );
}

/// The injection for the rule above: the same save with the cipher taken away
/// leaves the marker readable in the file's bytes.
///
/// This is what the defect looked like from outside, and it is the assertion
/// that would have caught it. It reads the *bytes*, not the object model,
/// because the engine's own reader decrypts on the way out and would show the
/// marker either way — which is exactly why nothing noticed.
#[test]
fn an_encrypted_incremental_save_leaves_no_plaintext_in_the_file() {
    let sealed = encrypted();
    let doc = Arc::new(CosDocument::open(sealed).expect("it opens"));
    assert!(doc.authenticate("open-me").is_ok());

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let marker: &[u8] = b"plaintext-marker-that-must-not-appear";
    let slot = editor.allocate();
    let mut dict = Dict::new();
    dict.insert(
        doc.intern(b"Marker"),
        Object::String(PdfString::literal(marker.to_vec())),
    );
    editor.put(slot, Object::Dict(dict));

    let updated = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });

    assert!(
        !updated.windows(marker.len()).any(|w| w == marker),
        "the appended string is sitting in the clear inside an encrypted file"
    );
}

/// The roadmap's exit criterion, in its own words: **fill a form in an
/// encrypted file, save incrementally, and the saved file decrypts and passes
/// the strict validator.**
///
/// Kept as its own test rather than folded into the one above because the two
/// prove different things. That one proves the writer seals what it appends;
/// this one proves the whole path a caller actually takes — authenticate, fill,
/// save without disturbing a byte of the original — comes out the other side as
/// a document, not just as ciphertext.
#[test]
fn a_form_filled_in_an_encrypted_file_saves_incrementally_and_validates() {
    const FORM: &[u8] = b"%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R]
   /NeedAppearances true /DA (/Helv 0 Tf 0 g)
   /DR << /Font << /Helv 5 0 R >> >> >> >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [10 0 R] >>
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
10 0 obj
<< /FT /Tx /T (name) /Rect [10 150 190 170] /Subtype /Widget /Type /Annot >>
endobj
trailer
<< /Size 11 /Root 1 0 R >>
%%EOF
";

    let mut entropy = [0u8; 48];
    for (index, byte) in entropy.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(11);
    }
    let plain = Arc::new(CosDocument::open(FORM.to_vec()).expect("the form opens"));
    let sealed = DocumentEditor::new(plain).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        encryption: Some(Encryption {
            user_password: "open-me".to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy,
        }),
        ..WriteOptions::default()
    });

    let doc = Arc::new(CosDocument::open(sealed.clone()).expect("the sealed form opens"));
    assert!(
        doc.authenticate("open-me").is_ok(),
        "it really is encrypted"
    );

    let value = "Ada Lovelace";
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    assert!(
        editor.set_field_value("name", value),
        "the field was not filled"
    );
    let updated = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });

    assert!(
        updated.starts_with(&sealed),
        "an incremental save must leave the original bytes untouched"
    );
    assert!(
        !updated.windows(value.len()).any(|w| w == value.as_bytes()),
        "the filled value is sitting in the clear inside an encrypted file"
    );

    let reopened = CosDocument::open(updated.clone()).expect("the update opens");
    assert!(
        reopened.authenticate("open-me").is_ok(),
        "the update must still be the same encrypted document"
    );
    written_support::authored(
        "a form filled in an encrypted file saves incrementally and validates",
        Locked {
            bytes: updated,
            key: Key::Password("open-me"),
        },
    );
}

// ---- how far the walks go -----------------------------------------------------

/// The defects of a hand-built document of `objects`, numbered from one, the
/// first of them its catalog: each with the object that it names.
fn defects_of(objects: &[String]) -> Vec<(DefectKind, Option<u32>)> {
    let bodies: Vec<&str> = objects.iter().map(String::as_str).collect();
    let trailer = format!("trailer\n<< /Size {} /Root 1 0 R >>\n", bodies.len() + 1);
    let doc = CosDocument::open(hand_built_of(&bodies, correct_table, &trailer));
    let doc = doc.expect("it opens");
    assert_eq!(doc.ladder_level(), LadderLevel::Trust);
    let defects = tinker_pdf_cos::validate(&doc).into_iter();
    let defects = defects.map(|defect| (defect.kind, defect.object.map(|object| object.num)));
    defects.collect()
}

/// How many are within each other: a few, as many as a walk goes into at once,
/// one and two more, and more than a thread's stack has room for.
const DEPTHS: [u32; 5] = [3, 64, 65, 66, 5_000];

/// **The page tree is held to the rules however deep it is**: nothing is found
/// in a sound one, whose pages are all counted, and what is wrong with the page
/// below all its nodes, and with the first of them, is.
#[test]
fn a_page_tree_is_walked_to_its_leaves_however_deep() {
    for depth in DEPTHS {
        let tree = |page: &str, count: i64| {
            let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
            for level in 0..depth {
                let (node, count) = (level + 2, if level == 0 { count } else { 1 });
                let parent = match level {
                    0 => String::new(),
                    _ => format!("/Parent {} 0 R", node - 1),
                };
                let kid = node + 1;
                objects.push(format!(
                    "<< /Type /Pages {parent} /Kids [{kid} 0 R] /Count {count} >>"
                ));
            }
            let parent = depth + 1;
            objects.push(format!("<< /Type /Page /Parent {parent} 0 R {page} >>"));
            defects_of(&objects)
        };
        let page = Some(depth + 2);
        assert_eq!(tree("/MediaBox [0 0 9 9]", 1), [], "{depth}");
        assert_eq!(tree("", 1), [(DefectKind::MediaBoxAbsent, page)], "{depth}");
        let wrong = DefectKind::PageCountWrong {
            declared: 2,
            actual: 1,
        };
        assert_eq!(
            tree("/MediaBox [0 0 9 9]", 2),
            [(wrong, Some(2))],
            "{depth}"
        );
    }
}

/// So is the outline, whose items may each have others below them.
#[test]
fn an_outline_is_walked_to_its_last_item_however_deep() {
    for depth in DEPTHS {
        let outline = |last: &str| {
            let mut objects = vec![
                "<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_string(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_string(),
                "<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>".to_string(),
            ];
            for level in 1..depth {
                let (parent, own) = (level + 3, level + 5);
                // A closed item, of one below it.
                objects.push(format!(
                    "<< /Title (one) /Parent {parent} 0 R /First {own} 0 R /Last {own} 0 R \
                     /Count -1 >>"
                ));
            }
            objects.push(format!("<< {last} /Parent {} 0 R >>", depth + 3));
            defects_of(&objects)
        };
        assert_eq!(outline("/Title (the last)"), [], "{depth}");
        let missing = (DefectKind::OutlineTitleMissing, Some(depth + 4));
        assert_eq!(outline(""), [missing], "{depth}");
    }
}

/// A one-page document whose page has `resources`, and `objects` from the fourth
/// on.
fn with_resources(resources: &str, objects: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut all = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << {resources} >> >>"),
    ];
    all.extend(objects);
    all
}

/// **Forms are gone into however deep they are within each other**, and one that
/// is met too deep to be gone into there is gone into all the same.
#[test]
fn forms_within_forms_are_held_to_the_rules_however_deep() {
    let form = |entries: &str| {
        format!("<< /Type /XObject /Subtype /Form {entries} /Length 0 >>\nstream\n\nendstream")
    };
    for depth in DEPTHS {
        let nested = |last: &str| {
            let outer = (1..depth).map(|level| {
                let own = level + 4;
                form(&format!(
                    "/BBox [0 0 9 9] /Resources << /XObject << /X {own} 0 R >> >>"
                ))
            });
            let objects = outer.chain([form(last)]);
            defects_of(&with_resources("/XObject << /X 4 0 R >>", objects))
        };
        assert_eq!(nested("/BBox [0 0 9 9]"), [], "{depth}");
        let missing = DefectKind::XObjectMalformed { entry: "/BBox" };
        assert_eq!(nested(""), [(missing, Some(depth + 3))], "{depth}");
    }
}

/// **A function is held to the rules once**, whatever is made of it and however
/// often: stitching functions (7.10.4) that are each made of the next one twice
/// are a file of a few kilobytes, and by way of them there are more to the last
/// than there is time for. One may be made of itself.
#[test]
fn a_function_is_held_to_the_rules_once_whatever_is_made_of_it() {
    let shading = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 9 9] \
                   /Function 5 0 R >>";
    let made_of = |own: u32| {
        format!(
            "<< /FunctionType 3 /Domain [0 1] /Functions [{own} 0 R {own} 0 R] /Bounds [0.5] \
             /Encode [0 1 0 1] >>"
        )
    };
    let resources = "/Shading << /S 4 0 R >>";
    for depth in DEPTHS {
        let stitched = |c1: &str| {
            let last = format!("<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 {c1} /N 1 >>");
            let functions = (1..depth).map(|level| made_of(level + 5)).chain([last]);
            let objects = [shading.to_string()].into_iter().chain(functions);
            defects_of(&with_resources(resources, objects))
        };
        assert_eq!(stitched("[1]"), [], "{depth}");
        let kind = DefectKind::FunctionMalformed {
            entry: "/C0 and /C1",
        };
        assert_eq!(stitched("[1 1]"), [(kind, Some(4))], "{depth}");
    }
    let of_itself = [shading.to_string(), made_of(5)];
    assert_eq!(defects_of(&with_resources(resources, of_itself)), []);
}
