//! ISO 32000-2's additions this engine reads and writes beyond the structure
//! namespaces (`tagged_writer.rs`, `tagged_pdf.rs`): page-level output
//! intents, associated files, and what 2.0 added to the developer extensions.
//!
//! The 2.0 text is not readable here (`docs/pdf20-deltas.md` says why), so
//! each test is held to what a reachable source states — the PDF Association's
//! approved errata, the Arlington model, its `pdf20examples` — and each
//! fixture written by hand is the shape such a source shows.

mod pdfa_support;
mod written_support;

use pdfa_support::{cmyk_like, srgb_like};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, Document, DocumentBuilder, NewOutputIntent,
    ObjRef, OutputIntent,
};
use tinker_pdf_cos::DeviceSpace;
use written_support::authored;

// ---- page-level output intents --------------------------------------------

/// An `eciRGB`-style intent, as the PDF Association's example writes its
/// page-level one.
fn eci(profile: Vec<u8>) -> NewOutputIntent {
    NewOutputIntent::new(b"GTS_PDFX", "eciRGB")
        .registry("http://www.color.org")
        .info("European Color Initiative RGB")
        .condition("eciRGB v2")
        .profile(profile, DeviceSpace::Rgb)
}

/// Written on the pages that ask, read back from each page as written, with
/// the catalog's left as it was — empty, in a document with no archival
/// profile — and one profile stream shared by every page that names it.
#[test]
fn a_page_level_output_intent_is_written_and_read_back() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let profile = srgb_like();
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.output_intent(eci(profile.clone())));
        assert!(page.output_intent(
            NewOutputIntent::new(b"ISO_PDFE1", "Custom").profile(cmyk_like(), DeviceSpace::Cmyk)
        ));
        page.text(b"F1", 12.0, 20.0, 150.0, "first");
    });
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.output_intent(eci(profile.clone())));
    });
    builder.add_page(200.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 150.0, "the catalog's");
    });
    let doc = authored(
        "a page level output intent is written and read back",
        builder.finish(),
    );

    assert!(doc.output_intents().is_empty(), "the catalog states none");
    let first = doc.page(0).expect("page 1").output_intents();
    assert_eq!(first.len(), 2, "both, in the order given");
    let eci_read = &first[0];
    assert_eq!(eci_read.subtype.as_deref(), Some("GTS_PDFX"));
    assert_eq!(
        eci_read.output_condition_identifier.as_deref(),
        Some("eciRGB")
    );
    assert_eq!(
        eci_read.registry_name.as_deref(),
        Some("http://www.color.org")
    );
    assert_eq!(
        eci_read.info.as_deref(),
        Some("European Color Initiative RGB")
    );
    assert_eq!(eci_read.output_condition.as_deref(), Some("eciRGB v2"));
    assert_eq!(eci_read.components, Some(3));
    let profile_ref = eci_read.destination_profile.expect("a profile stream");
    assert_eq!(
        doc.cos().stream_decoded(profile_ref).expect("decodes"),
        profile,
        "the profile's bytes, as given"
    );
    assert_eq!(first[1].subtype.as_deref(), Some("ISO_PDFE1"));
    assert_eq!(first[1].components, Some(4));
    assert_ne!(first[1].destination_profile, Some(profile_ref));

    let second = doc.page(1).expect("page 2").output_intents();
    assert_eq!(second.len(), 1);
    assert_eq!(
        second[0].destination_profile,
        Some(profile_ref),
        "one stream for one profile, however many pages name it"
    );
    assert!(doc.page(2).expect("page 3").output_intents().is_empty());
}

/// What `PageBuilder::output_intent` refuses, each for the reason its
/// documentation gives.
#[test]
fn a_page_level_output_intent_is_refused_where_it_cannot_be_written() {
    // Before 2.0 a page has no such entry.
    let mut old = DocumentBuilder::new();
    old.add_page(100.0, 100.0, |page| {
        assert!(!page.output_intent(eci(srgb_like())));
    });
    let doc = authored(
        "a page level output intent is refused where it cannot be written, before PDF 2.0",
        old.finish(),
    );
    assert!(doc.page(0).expect("a page").output_intents().is_empty());

    // An archival profile writes the catalog's intent and judges every
    // device colour against it — part 4 is on 2.0 and is refused all the same.
    let mut archival = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Four,
        level: Some(ArchivalLevel::F),
        destination_profile: srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    archival.add_page(100.0, 100.0, |page| {
        assert!(!page.output_intent(eci(srgb_like())));
    });

    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(100.0, 100.0, |page| {
        assert!(
            !page.output_intent(NewOutputIntent::new(b"", "Custom")),
            "no /S"
        );
        assert!(
            !page.output_intent(NewOutputIntent::new(b"GTS_PDFX", "")),
            "no /OutputConditionIdentifier"
        );
        assert!(
            !page.output_intent(eci(Vec::new())),
            "a profile with no bytes"
        );
        assert!(
            page.output_intent(NewOutputIntent::new(b"GTS_PDFX", "Custom")),
            "no profile is fine"
        );
    });
    let doc = authored(
        "a page level output intent is refused where it cannot be written",
        builder.finish(),
    );
    let read = doc.page(0).expect("a page").output_intents();
    assert_eq!(read.len(), 1, "only the one accepted");
    assert_eq!(read[0].destination_profile, None);
    assert_eq!(read[0].components, None);
}

/// The reader on a file shaped like the PDF Association's PDF 2.0 example:
/// a catalog intent, a page overriding it with its own, a page with none —
/// and, beside the example's shape, what a reader has to tolerate: an entry
/// that is not a dictionary, an intent with no `/S`, and an intent on a
/// `/Pages` node, which the Arlington model does not make inheritable.
#[test]
fn page_level_intents_are_read_from_the_page_alone_beside_the_catalogs() {
    let profile = "0123456789";
    let bytes = format!(
        "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R\n\
   /OutputIntents [ << /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 9 0 R\n\
      /Info (Adobe RGB \\(1998\\)) /OutputConditionIdentifier (Adobe RGB \\(1998\\))\n\
      /RegistryName (http://www.color.org) >> ] >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2\n\
   /OutputIntents [ << /S /GTS_PDFX /OutputConditionIdentifier (inherited?) >> ] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 396]\n\
   /OutputIntents [ << /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 10 0 R\n\
      /Info (European Color Initiative RGB) /OutputConditionIdentifier (eciRGB)\n\
      /RegistryName (http://www.color.org) >>\n\
      42\n\
      << /OutputConditionIdentifier (no subtype) /DestOutputProfile << /N 3 >> >> ] >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 396] >>\nendobj\n\
9 0 obj\n<< /N 3 /Length {len} >>\nstream\n{profile}\nendstream\nendobj\n\
10 0 obj\n<< /N 3 /Length {len} >>\nstream\n{profile}\nendstream\nendobj\n\
trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n",
        len = profile.len()
    );
    let doc = Document::open(bytes.into_bytes()).expect("opens");

    let catalog = doc.output_intents();
    assert_eq!(catalog.len(), 1);
    assert_eq!(
        catalog[0].output_condition_identifier.as_deref(),
        Some("Adobe RGB (1998)")
    );
    assert_eq!(catalog[0].destination_profile, Some(ObjRef::new(9, 0)));

    let first = doc.page(0).expect("page 1").output_intents();
    let expected_first = OutputIntentView {
        subtype: Some("GTS_PDFX"),
        identifier: Some("eciRGB"),
        profile: Some(ObjRef::new(10, 0)),
        components: Some(3),
    };
    assert_eq!(first.len(), 2, "the integer is skipped, the rest read");
    assert_eq!(OutputIntentView::of(&first[0]), expected_first);
    assert_eq!(
        OutputIntentView::of(&first[1]),
        OutputIntentView {
            subtype: None,
            identifier: Some("no subtype"),
            profile: None,
            components: None,
        },
        "no /S is said, not defaulted; a direct profile names no stream"
    );
    assert!(
        doc.page(1).expect("page 2").output_intents().is_empty(),
        "nothing inherited from /Pages, and the catalog's is not copied in"
    );
}

/// The fields a test compares, borrowed.
#[derive(Debug, PartialEq)]
struct OutputIntentView<'a> {
    subtype: Option<&'a str>,
    identifier: Option<&'a str>,
    profile: Option<ObjRef>,
    components: Option<u32>,
}

impl<'a> OutputIntentView<'a> {
    fn of(intent: &'a OutputIntent) -> Self {
        OutputIntentView {
            subtype: intent.subtype.as_deref(),
            identifier: intent.output_condition_identifier.as_deref(),
            profile: intent.destination_profile,
            components: intent.components,
        }
    }
}

/// The PDF/A writer's catalog intent reads back through the same reader, and
/// the archival handling around it is untouched: no page of an archival
/// document has an intent of its own.
#[test]
fn an_archival_documents_catalog_intent_reads_back() {
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    builder.add_page(100.0, 100.0, |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
    let doc = authored(
        "an archival documents catalog intent reads back",
        builder.finish_archival().expect("written"),
    );
    let intents = doc.output_intents();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].subtype.as_deref(), Some("GTS_PDFA1"));
    assert_eq!(
        intents[0].output_condition_identifier.as_deref(),
        Some("Custom")
    );
    assert_eq!(intents[0].components, Some(3));
    assert!(doc.page(0).expect("a page").output_intents().is_empty());
}

// ---- associated files ------------------------------------------------------

use tinker_pdf::{
    ArchivalRefusal, AssociatedFile, FileRelationship, NewAssociatedFile, StructElement, Tag,
};

/// An RGB part `part` profile, as `pdfa_writer.rs` builds one.
fn archival(part: ArchivalPart, level: Option<ArchivalLevel>) -> ArchivalProfile {
    ArchivalProfile {
        part,
        level,
        destination_profile: srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    }
}

/// Every element in the tree, depth-first.
fn elements(doc: &Document) -> Vec<StructElement> {
    doc.structure()
        .expect("a tree")
        .elements()
        .into_iter()
        .cloned()
        .collect()
}

/// The fields a test compares, borrowed.
#[derive(Debug, PartialEq)]
struct FileView<'a> {
    filename: Option<&'a str>,
    description: Option<&'a str>,
    relationship: Option<FileRelationship>,
    relationship_name: Option<&'a str>,
    mime_type: Option<&'a str>,
    size: Option<i64>,
}

impl<'a> FileView<'a> {
    fn of(file: &'a AssociatedFile) -> Self {
        FileView {
            filename: file.filename.as_deref(),
            description: file.description.as_deref(),
            relationship: file.relationship,
            relationship_name: file.relationship_name.as_deref(),
            mime_type: file.mime_type.as_deref(),
            size: file.size,
        }
    }
}

/// Written on the catalog, a page and a structure element, and read back from
/// each as given: the filename (a non-ASCII one through `/UF`), the
/// description, the relationship, the MIME type and the bytes — and an
/// element holding nothing but an associated file is kept, since the file is
/// something it says.
#[test]
fn associated_files_are_written_on_the_catalog_a_page_and_an_element_and_read_back() {
    let csv = b"a,b\n1,2\n".to_vec();
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.associate_file(
        NewAssociatedFile::new(
            "donn\u{e9}es.csv",
            "text/csv",
            FileRelationship::Data,
            csv.clone()
        )
        .description("The table's data")
    ));
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.associate_file(NewAssociatedFile::new(
            "page.svg",
            "image/svg+xml",
            FileRelationship::Source,
            b"<svg/>".to_vec(),
        )));
        let table = Tag::new(b"Table").associated_file(NewAssociatedFile::new(
            "table.xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            FileRelationship::Alternative,
            b"PK".to_vec(),
        ));
        page.tagged_with(&table, |page| {
            page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "1 2"));
        });
        let formula = Tag::new(b"Formula").associated_file(NewAssociatedFile::new(
            "formula.mml",
            "application/mathml+xml",
            FileRelationship::Source,
            b"<math/>".to_vec(),
        ));
        page.tagged_with(&formula, |_| {});
    });
    let doc = authored(
        "associated files are written on the catalog a page and an element and read back",
        builder.finish(),
    );

    let catalog = doc.associated_files();
    assert_eq!(catalog.len(), 1);
    assert_eq!(
        FileView::of(&catalog[0]),
        FileView {
            filename: Some("donn\u{e9}es.csv"),
            description: Some("The table's data"),
            relationship: Some(FileRelationship::Data),
            relationship_name: Some("Data"),
            mime_type: Some("text/csv"),
            size: Some(csv.len() as i64),
        }
    );
    let stream = catalog[0].stream.expect("embedded");
    assert_eq!(doc.cos().stream_decoded(stream).expect("decodes"), csv);
    assert!(
        catalog[0].specification.is_some(),
        "an indirect specification"
    );

    let page = doc.page(0).expect("a page").associated_files();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].filename.as_deref(), Some("page.svg"));
    assert_eq!(page[0].relationship, Some(FileRelationship::Source));
    assert_eq!(page[0].mime_type.as_deref(), Some("image/svg+xml"));

    let tree = elements(&doc);
    let table = tree
        .iter()
        .find(|element| element.standard_type == "Table")
        .expect("the table");
    assert_eq!(table.associated_files.len(), 1);
    assert_eq!(
        table.associated_files[0].relationship,
        Some(FileRelationship::Alternative)
    );
    let formula = tree
        .iter()
        .find(|element| element.standard_type == "Formula")
        .expect("an element holding only a file is kept");
    assert_eq!(
        formula.associated_files[0].filename.as_deref(),
        Some("formula.mml")
    );
    assert!(
        tree.iter()
            .filter(|element| element.standard_type == "P")
            .all(|element| element.associated_files.is_empty()),
        "a file is the element's own, not its kids'"
    );
}

/// Each relationship is written as the name it reads back as.
#[test]
fn every_relationship_reads_back_as_itself() {
    for relationship in FileRelationship::ALL {
        assert_eq!(
            FileRelationship::from_name(relationship.name()),
            Some(relationship)
        );
    }
    assert_eq!(FileRelationship::from_name(b"C2PA_Manifest"), None);
}

/// What the writer refuses: a file it cannot write well, and a document that
/// may not carry one.
#[test]
fn an_associated_file_is_refused_where_it_cannot_be_written() {
    let file = |name: &str, mime: &str, relationship| {
        NewAssociatedFile::new(name, mime, relationship, b"x".to_vec())
    };
    for (bad, why) in [
        (file("", "text/csv", FileRelationship::Data), "no filename"),
        (file("a", "text", FileRelationship::Data), "no subtype"),
        (file("a", "/csv", FileRelationship::Data), "no type"),
        (
            file("a", "text/csv; charset=utf-8", FileRelationship::Data),
            "parameters",
        ),
        (
            file("a", "text/c#v", FileRelationship::Data),
            "a number sign",
        ),
        (
            file("a", "text/csv/x", FileRelationship::Data),
            "two solidi",
        ),
        (
            file("a", "text/csv", FileRelationship::EncryptedPayload),
            "an encrypted payload needs /EP",
        ),
    ] {
        assert!(!bad.is_writable(), "{why}");
        let mut builder = DocumentBuilder::with_version(2, 0);
        assert!(!builder.associate_file(bad), "{why}");
    }
    assert!(file(
        "a.bin",
        "application/octet-stream",
        FileRelationship::Unspecified
    )
    .is_writable());

    // Before 2.0, with no ISO 19005-3 profile: nowhere, and an element's file
    // is dropped where its element is still written.
    let mut old = DocumentBuilder::new();
    assert!(!old.associate_file(file("a.csv", "text/csv", FileRelationship::Data)));
    old.add_base_font(b"F1", b"Helvetica");
    old.add_page(100.0, 100.0, |page| {
        assert!(!page.associate_file(file("a.csv", "text/csv", FileRelationship::Data)));
        let tag = Tag::new(b"P").associated_file(file("a.csv", "text/csv", FileRelationship::Data));
        page.tagged_with(&tag, |page| page.text(b"F1", 12.0, 20.0, 50.0, "x"));
    });
    assert!(
        old.refusals().is_empty(),
        "no profile, so nothing to refuse under"
    );
    let bytes = old.finish();
    assert!(!bytes.windows(14).any(|window| window == b"AFRelationship"));
    let doc = authored(
        "an associated file is refused where it cannot be written, before PDF 2.0",
        bytes,
    );
    assert_eq!(
        elements(&doc).len(),
        2,
        "the /P is written, without its file"
    );

    // Under part 2, each refusal is recorded.
    let mut part2 = DocumentBuilder::archival(archival(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(!part2.associate_file(file("a.csv", "text/csv", FileRelationship::Data)));
    part2.add_page(100.0, 100.0, |page| {
        assert!(!page.associate_file(file("a.csv", "text/csv", FileRelationship::Data)));
        let tag =
            Tag::new(b"Figure").associated_file(file("a.csv", "text/csv", FileRelationship::Data));
        page.tagged_with(&tag, |page| page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0));
    });
    assert_eq!(
        part2.refusals(),
        &[
            ArchivalRefusal::AssociatedFile,
            ArchivalRefusal::AssociatedFile,
            ArchivalRefusal::AssociatedFile
        ]
    );
}

/// ISO 19005-3 carried associated files on 1.7 before 2.0 did, and a part 3
/// document carrying one validates with no finding — the repository's own
/// part 3 rules ask for `/AFRelationship`, and it is there.
#[test]
fn a_part_3_document_carries_an_associated_file_and_validates() {
    let mut builder =
        DocumentBuilder::archival(archival(ArchivalPart::Three, Some(ArchivalLevel::B)));
    assert!(builder.associate_file(NewAssociatedFile::new(
        "invoice.xml",
        "text/xml",
        FileRelationship::Alternative,
        b"<invoice/>".to_vec(),
    )));
    builder.add_page(100.0, 100.0, |page| {
        assert!(page.set_fill_rgb(1.0, 0.0, 0.0));
        page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5);
    });
    assert!(builder.refusals().is_empty(), "{:?}", builder.refusals());
    let doc = authored(
        "a part 3 document carries an associated file and validates",
        builder.finish_archival().expect("written"),
    );
    assert_eq!(doc.pdf_version(), "PDF 1.7", "part 3 is on 1.7");
    assert_eq!(doc.associated_files().len(), 1);
    let verdict = doc.validate_pdfa();
    assert!(verdict.coverage.is_complete());
    assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
}

/// The reader on what another producer may write: an entry that is not a
/// dictionary, a specification with no `/AFRelationship`, a relationship an
/// extension defines, a file outside the document, and an `/AF` on a `/Pages`
/// node — which the Arlington model does not make inheritable.
#[test]
fn associated_files_another_producer_wrote_are_read_as_written() {
    let bytes = "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R\n\
   /AF [ 10 0 R 7\n\
         << /Type /Filespec /F (bare.txt) /EF << /F 12 0 R >> >>\n\
         << /Type /Filespec /UF (c2pa.json) /AFRelationship /C2PA_Manifest >> ] >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 /AF [10 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
10 0 obj\n<< /Type /Filespec /F (http://example.com/x.csv) /FS /URL\n\
   /AFRelationship /Supplement >>\nendobj\n\
12 0 obj\n<< /Type /EmbeddedFile /Length 2 >>\nstream\nhi\nendstream\nendobj\n\
trailer\n<< /Size 13 /Root 1 0 R >>\n%%EOF\n";
    let doc = Document::open(bytes.as_bytes().to_vec()).expect("opens");
    let files = doc.associated_files();
    assert_eq!(files.len(), 3, "the integer is skipped");

    assert_eq!(files[0].specification, Some(ObjRef::new(10, 0)));
    assert_eq!(files[0].relationship, Some(FileRelationship::Supplement));
    assert_eq!(files[0].stream, None, "a file outside the document");

    assert_eq!(
        FileView::of(&files[1]),
        FileView {
            filename: Some("bare.txt"),
            description: None,
            relationship: None,
            relationship_name: None,
            mime_type: None,
            size: None,
        },
        "nothing defaulted: no relationship, no /Subtype, no /Params"
    );
    assert_eq!(files[1].stream, Some(ObjRef::new(12, 0)));
    assert_eq!(files[1].specification, None, "a direct specification");

    assert_eq!(files[2].relationship, None);
    assert_eq!(files[2].relationship_name.as_deref(), Some("C2PA_Manifest"));

    assert!(
        doc.page(0).expect("a page").associated_files().is_empty(),
        "nothing inherited from /Pages"
    );
}

/// An element opened on one page and closed on the next is one element, and
/// its file is written once rather than once per half.
#[test]
fn an_element_carried_over_a_page_break_holds_its_file_once() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let tag = Tag::new(b"P").associated_file(NewAssociatedFile::new(
        "p.txt",
        "text/plain",
        FileRelationship::Source,
        b"p".to_vec(),
    ));
    let mut first = builder.begin_page(100.0, 100.0);
    assert!(first.open_tag(&tag));
    first.text(b"F1", 12.0, 20.0, 50.0, "first half");
    builder.push_page(first);
    let mut second = builder.begin_page(100.0, 100.0);
    second.text(b"F1", 12.0, 20.0, 50.0, "second half");
    assert!(second.close_tag());
    builder.push_page(second);
    let doc = authored(
        "an element carried over a page break holds its file once",
        builder.finish(),
    );
    let paragraphs: Vec<StructElement> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "P")
        .collect();
    assert_eq!(paragraphs.len(), 1, "one element");
    assert_eq!(paragraphs[0].associated_files.len(), 1, "one file");
}

/// Two halves of one keyed element that state different files: the first
/// half's statement stands, as for every other property of a merged element.
#[test]
fn keyed_halves_keep_the_first_halfs_files() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let half = |name: &str| {
        Tag::new(b"P")
            .keyed(7, 0)
            .associated_file(NewAssociatedFile::new(
                name,
                "text/plain",
                FileRelationship::Source,
                name.as_bytes().to_vec(),
            ))
    };
    builder.add_page(100.0, 100.0, |page| {
        page.tagged_with(&half("first.txt"), |page| {
            page.text(b"F1", 12.0, 20.0, 50.0, "first half");
        });
    });
    builder.add_page(100.0, 100.0, |page| {
        page.tagged_with(&half("second.txt"), |page| {
            page.text(b"F1", 12.0, 20.0, 50.0, "second half");
        });
    });
    let doc = authored("keyed halves keep the first halfs files", builder.finish());
    let paragraphs: Vec<StructElement> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "P")
        .collect();
    assert_eq!(paragraphs.len(), 1, "one element");
    let names: Vec<Option<&str>> = paragraphs[0]
        .associated_files
        .iter()
        .map(|file| file.filename.as_deref())
        .collect();
    assert_eq!(names, [Some("first.txt")]);
}

// ---- what the two listings copy --------------------------------------------

use tinker_pdf::{MAX_ASSOCIATED_FILE_BYTES, MAX_OUTPUT_INTENT_BYTES};

/// A 2.0 file whose catalog and only page both name, under `key`, the array
/// at object 5: `entries` references to `shared` at object 6, beside a string
/// of `string` bytes at object 7 for `shared` to name.
fn shared_entries(key: &str, entries: usize, shared: &str, string: usize) -> Vec<u8> {
    format!(
        "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /{key} 5 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /{key} 5 0 R >>\nendobj\n\
5 0 obj\n[{}]\nendobj\n\
6 0 obj\n{shared}\nendobj\n\
7 0 obj\n({})\nendobj\n\
trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n",
        "6 0 R ".repeat(entries),
        "a".repeat(string),
    )
    .into_bytes()
}

/// **One shared string, copied once per entry, is an amplification**, and
/// `MAX_ASSOCIATED_FILE_BYTES` is what bounds it: 4 096 entries naming one
/// file specification whose `/Desc` is 64 KiB ask for 256 MiB from a file of
/// 90 KB. The listing copies within the budget, marks every entry it cut,
/// and still lists every entry — with the references and the relationship,
/// which are not copies.
#[test]
fn an_associated_file_listing_spends_one_budget_and_says_what_it_cut() {
    let entries = 4_096;
    let string = 64 << 10;
    let bytes = shared_entries(
        "AF",
        entries,
        "<< /Type /Filespec /F (x) /Desc 7 0 R /AFRelationship /Data >>",
        string,
    );
    assert!(bytes.len() < 100_000, "a file of {} bytes", bytes.len());
    let doc = Document::open(bytes).expect("opens");
    let page = doc.page(0).expect("a page");
    for files in [doc.associated_files(), page.associated_files()] {
        assert_eq!(files.len(), entries, "every entry is listed");
        let held: usize = files
            .iter()
            .map(|file| {
                file.description.as_ref().map_or(0, String::len)
                    + file.filename.as_ref().map_or(0, String::len)
                    + file.relationship_name.as_ref().map_or(0, String::len)
            })
            .sum();
        assert!(held <= MAX_ASSOCIATED_FILE_BYTES, "{held} bytes held");
        // A whole entry costs its `/F`, its `/Desc` and its relationship's
        // name.
        let whole = MAX_ASSOCIATED_FILE_BYTES / (1 + string + "Data".len());
        let complete = files.iter().take_while(|file| !file.incomplete).count();
        assert_eq!(complete, whole, "every entry the budget paid for is whole");
        let cut = files.get(whole..).unwrap_or_default();
        assert!(
            cut.iter().all(|file| file.incomplete),
            "and every one after it says it was cut"
        );
        assert!(cut
            .iter()
            .all(|file| file.description.is_none() && file.specification.is_some()));
        assert!(
            files
                .iter()
                .all(|file| file.relationship == Some(FileRelationship::Data)),
            "the relationship is read from the name in place"
        );
    }
}

/// The same for output intents: 4 096 entries naming one intent whose
/// `/Info` is 64 KiB, within `MAX_OUTPUT_INTENT_BYTES`.
#[test]
fn an_output_intent_listing_spends_one_budget_and_says_what_it_cut() {
    let entries = 4_096;
    let string = 64 << 10;
    let bytes = shared_entries(
        "OutputIntents",
        entries,
        "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (x) /Info 7 0 R >>",
        string,
    );
    let doc = Document::open(bytes).expect("opens");
    let page = doc.page(0).expect("a page");
    for intents in [doc.output_intents(), page.output_intents()] {
        assert_eq!(intents.len(), entries, "every entry is listed");
        let held: usize = intents
            .iter()
            .map(|intent| {
                intent.info.as_ref().map_or(0, String::len)
                    + intent.subtype.as_ref().map_or(0, String::len)
                    + intent
                        .output_condition_identifier
                        .as_ref()
                        .map_or(0, String::len)
            })
            .sum();
        assert!(held <= MAX_OUTPUT_INTENT_BYTES, "{held} bytes held");
        // A whole entry costs its `/S`, its identifier and its `/Info`.
        let whole = MAX_OUTPUT_INTENT_BYTES / ("GTS_PDFX".len() + 1 + string);
        let complete = intents
            .iter()
            .take_while(|intent| !intent.incomplete)
            .count();
        assert_eq!(complete, whole, "every entry the budget paid for is whole");
        let cut = intents.get(whole..).unwrap_or_default();
        assert!(cut
            .iter()
            .all(|intent| intent.incomplete && intent.info.is_none()));
    }
}

// ---- the holders and the marked content the 2.0 rows left -----------------

use tinker_pdf::{FormXObject, Target};

/// The reference `/Resources /XObject` gives `name` on the first page.
fn form_ref(doc: &Document, name: &[u8]) -> ObjRef {
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let pages = cos.resolve_key(&catalog, cos.intern(b"Pages"));
    let kids = cos.resolve_key(pages.as_dict().expect("a page tree"), cos.intern(b"Kids"));
    let page = cos.resolve(&kids.as_array().expect("kids")[0]);
    let resources = cos.resolve_key(page.as_dict().expect("a page"), cos.intern(b"Resources"));
    let xobjects = cos.resolve_key(
        resources.as_dict().expect("resources"),
        cos.intern(b"XObject"),
    );
    xobjects
        .as_dict()
        .expect("an /XObject dictionary")
        .get_ref(cos.intern(name))
        .expect("the form")
}

fn names(files: &[AssociatedFile]) -> Vec<Option<&str>> {
    files.iter().map(|file| file.filename.as_deref()).collect()
}

/// Written on a link annotation, a form XObject and the structure tree root —
/// three of the holders the Arlington model lists (`AnnotLink`,
/// `XObjectFormType1`, `StructTreeRoot`) — and read back from each as given,
/// beside the catalog's, which none of them disturbs.
#[test]
fn associated_files_are_written_on_an_annotation_a_form_and_the_structure_root_and_read_back() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.add_form_with_files(
        b"Fm1",
        &FormXObject {
            bbox: [0.0, 0.0, 50.0, 50.0],
            matrix: None,
            group: None,
            content: b"0 0 50 50 re f",
        },
        &[
            NewAssociatedFile::new(
                "chart.csv",
                "text/csv",
                FileRelationship::Data,
                b"x,y\n1,2\n".to_vec()
            ),
            NewAssociatedFile::new(
                "chart.svg",
                "image/svg+xml",
                FileRelationship::Source,
                b"<svg/>".to_vec()
            ),
        ],
    ));
    assert!(builder.associate_file_with_structure(
        NewAssociatedFile::new(
            "structure.xml",
            "application/xml",
            FileRelationship::Supplement,
            b"<s/>".to_vec(),
        )
        .description("The source's structure")
    ));
    assert!(builder.associate_file(NewAssociatedFile::new(
        "document.txt",
        "text/plain",
        FileRelationship::Unspecified,
        b"d".to_vec(),
    )));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "Linked"));
        assert!(page.form(b"Fm1"));
        assert!(page.link(
            10.0,
            10.0,
            60.0,
            30.0,
            &Target::Uri("https://example.org/".into())
        ));
        assert!(page.link(
            70.0,
            10.0,
            120.0,
            30.0,
            &Target::Uri("https://example.com/".into())
        ));
        assert!(page.associate_file_with_link(
            1,
            NewAssociatedFile::new(
                "target.html",
                "text/html",
                FileRelationship::Alternative,
                b"<p/>".to_vec(),
            ),
        ));
        assert!(
            !page.associate_file_with_link(
                2,
                NewAssociatedFile::new("x.txt", "text/plain", FileRelationship::Data, vec![]),
            ),
            "a link this page does not have"
        );
    });
    let doc = authored(
        "associated files are written on an annotation a form and the structure root and read back",
        builder.finish(),
    );

    let page = doc.page(0).expect("a page");
    let annotations = page.annotation_associated_files();
    assert_eq!(annotations.len(), page.annotation_list().annotations.len());
    assert_eq!(annotations.len(), 2);
    assert!(annotations[0].is_empty(), "the first link has none");
    assert_eq!(names(&annotations[1]), [Some("target.html")]);
    assert_eq!(
        annotations[1][0].relationship,
        Some(FileRelationship::Alternative)
    );
    let link = page.annotation_list().annotations[1]
        .reference
        .expect("an indirect annotation");
    assert_eq!(
        doc.associated_files_of(link),
        annotations[1],
        "by reference too"
    );

    let form = doc.associated_files_of(form_ref(&doc, b"Fm1"));
    assert_eq!(names(&form), [Some("chart.csv"), Some("chart.svg")]);
    assert_eq!(form[1].mime_type.as_deref(), Some("image/svg+xml"));
    let stream = form[0].stream.expect("embedded");
    assert_eq!(
        doc.cos().stream_decoded(stream).expect("decodes"),
        b"x,y\n1,2\n"
    );

    let root = doc.structure_associated_files();
    assert_eq!(root.len(), 1);
    assert_eq!(
        FileView::of(&root[0]),
        FileView {
            filename: Some("structure.xml"),
            description: Some("The source's structure"),
            relationship: Some(FileRelationship::Supplement),
            relationship_name: Some("Supplement"),
            mime_type: Some("application/xml"),
            size: Some(4),
        }
    );
    assert_eq!(names(&doc.associated_files()), [Some("document.txt")]);
    assert!(page.associated_files().is_empty(), "the page holds none");
}

/// ISO 32000-2 14.13.5 as the approved errata amend it: `/AF /AFn BDC … EMC`,
/// the property list a named resource whose `/MCAF` lists the files (Table
/// 409a). Read back as one sequence with its files in order; the drawing
/// inside it is still the page's text; and one inside a structure element
/// splits the element's sequence around itself, leaving the tree whole.
#[test]
fn a_marked_content_sequence_is_associated_through_its_named_property_list() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.with_associated_files(
            vec![
                NewAssociatedFile::new(
                    "formula.mml",
                    "application/mathml+xml",
                    FileRelationship::Source,
                    b"<math/>".to_vec(),
                ),
                NewAssociatedFile::new(
                    "formula.tex",
                    "application/x-tex",
                    FileRelationship::Alternative,
                    b"E=mc^2".to_vec(),
                ),
            ],
            |page| page.text(b"F1", 12.0, 20.0, 150.0, "E = mc2"),
        ));
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 120.0, "Before");
            assert!(page.with_associated_files(
                vec![NewAssociatedFile::new(
                    "inner.csv",
                    "text/csv",
                    FileRelationship::Data,
                    b"1".to_vec(),
                )],
                |page| page.text(b"F1", 12.0, 20.0, 100.0, "Inside"),
            ));
            page.text(b"F1", 12.0, 20.0, 80.0, "After");
        });
        assert!(
            page.with_associated_files(
                vec![NewAssociatedFile::new(
                    "empty.txt",
                    "text/plain",
                    FileRelationship::Data,
                    b"e".to_vec(),
                )],
                |_| {},
            ),
            "accepted, and writes nothing"
        );
    });
    let bytes = builder.finish();
    assert!(
        !bytes.windows(9).any(|w| w == b"empty.txt"),
        "an empty sequence's files are not written"
    );
    let doc = authored(
        "a marked content sequence is associated through its named property list",
        bytes,
    );

    let page = doc.page(0).expect("a page");
    let listed = page.marked_content_associated_files();
    assert_eq!(listed.dropped, 0);
    assert_eq!(listed.sequences.len(), 2);
    let first = &listed.sequences[0];
    assert_eq!(first.property, b"AF0");
    assert_eq!(first.form, None, "the page's own content");
    assert!(!first.incomplete);
    assert_eq!(
        names(&first.files),
        [Some("formula.mml"), Some("formula.tex")]
    );
    assert_eq!(
        first.files[1].relationship,
        Some(FileRelationship::Alternative)
    );
    let stream = first.files[0].stream.expect("embedded");
    assert_eq!(
        doc.cos().stream_decoded(stream).expect("decodes"),
        b"<math/>"
    );
    assert_eq!(names(&listed.sequences[1].files), [Some("inner.csv")]);

    let text = page.text().plain_text();
    for word in ["E = mc2", "Before", "Inside", "After"] {
        assert!(text.contains(word), "{word:?} in {text:?}");
    }
    let paragraph = elements(&doc)
        .into_iter()
        .find(|element| element.standard_type == "P")
        .expect("the paragraph");
    assert_eq!(
        paragraph.kids.len(),
        3,
        "its sequence split around the associated one: before, inside, after"
    );
}

/// A sequence opened inside another is its own: each names its own property
/// list, so each is listed with the files it was given, and the inner one's
/// file is not written as an orphan beside the outer one's. The name is
/// taken when the sequence opens, before what it draws can open another; a
/// sequence that drew nothing keeps its name unused rather than handing it
/// to the next.
#[test]
fn a_sequence_nested_in_another_keeps_its_own_files() {
    let file = |name: &str| {
        NewAssociatedFile::new(
            name,
            "text/plain",
            FileRelationship::Data,
            name.as_bytes().to_vec(),
        )
    };
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.with_associated_files(vec![file("outer.txt")], |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "Outer");
            assert!(page.with_associated_files(vec![file("inner.txt")], |page| {
                page.text(b"F1", 12.0, 20.0, 120.0, "Inner");
                assert!(page.with_associated_files(vec![file("unused.txt")], |_| {}));
            }));
        }));
        assert!(page.with_associated_files(vec![file("after.txt")], |page| {
            page.text(b"F1", 12.0, 20.0, 90.0, "After");
        }));
    });
    let bytes = builder.finish();
    assert!(
        !bytes.windows(10).any(|w| w == b"unused.txt"),
        "an empty sequence's files are not written"
    );
    let doc = authored("a sequence nested in another keeps its own files", bytes);

    let listed = doc
        .page(0)
        .expect("a page")
        .marked_content_associated_files();
    let seen: Vec<(&[u8], Vec<Option<&str>>)> = listed
        .sequences
        .iter()
        .map(|sequence| (&sequence.property[..], names(&sequence.files)))
        .collect();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[0].1, [Some("outer.txt")]);
    assert_eq!(seen[1].1, [Some("inner.txt")], "the inner sequence's own");
    assert_eq!(seen[2].1, [Some("after.txt")]);
    let mut properties: Vec<&[u8]> = seen.iter().map(|(property, _)| *property).collect();
    properties.sort_unstable();
    properties.dedup();
    assert_eq!(properties.len(), 3, "three names: {seen:?}");

    // Every embedded file is one a sequence names: none written as an orphan.
    let cos = doc.cos();
    let named: Vec<ObjRef> = listed
        .sequences
        .iter()
        .flat_map(|sequence| sequence.files.iter().filter_map(|file| file.stream))
        .collect();
    let embedded = (1..=cos.max_object_number())
        .filter(|&num| {
            cos.get(ObjRef::new(num, 0)).ok().is_some_and(|object| {
                object.as_stream().is_some_and(|stream| {
                    stream.dict.get_name(cos.intern(b"Type")) == Some(cos.intern(b"EmbeddedFile"))
                })
            })
        })
        .count();
    assert_eq!(embedded, named.len(), "no embedded file is an orphan");
}

/// The reader on what another producer may write, held to the clause's last
/// paragraph: only the `/AF` tag with a **named** list carrying `/MCAF`
/// connects. An inline list, a named list without `/MCAF`, `/MCAF` under
/// another tag and an `/AF` point (`DP`) connect nothing; a sequence inside a
/// form is found through the form's own resources, once per drawing; and an
/// entry that is not a dictionary is skipped as in every `/AF` array.
#[test]
fn only_the_af_tag_with_a_named_mcaf_list_connects_a_sequence() {
    let page_content = "/AF /MF1 BDC 0 0 1 1 re f EMC\n\
/AF << /MCAF [ << /Type /Filespec /F (inline.txt) /AFRelationship /Data >> ] >> BDC EMC\n\
/AF /Plain BDC EMC\n\
/Span /MF1 BDC EMC\n\
/AF /MF1 DP\n\
/Fm1 Do /Fm1 Do\n";
    let form_content = "/AF /MF1 BDC 0 0 1 1 re f EMC";
    let bytes = format!(
        "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R\n\
   /Resources << /XObject << /Fm1 5 0 R >>\n\
   /Properties << /MF1 << /MCAF [ 10 0 R 7 ] >> /Plain << /Lang (en) >> >> >> >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length {}\n\
   /Resources << /Properties << /MF1 6 0 R >> >> >>\nstream\n{}\nendstream\nendobj\n\
6 0 obj\n<< /MCAF [ << /Type /Filespec /F (in-form.txt) /AFRelationship /Supplement >> ] >>\nendobj\n\
10 0 obj\n<< /Type /Filespec /F (page.txt) /UF (page.txt) /AFRelationship /Data >>\nendobj\n\
trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n",
        page_content.len(),
        page_content,
        form_content.len(),
        form_content,
    );
    let doc = Document::open(bytes.into_bytes()).expect("opens");
    let listed = doc
        .page(0)
        .expect("a page")
        .marked_content_associated_files();
    let seen: Vec<(Option<ObjRef>, Vec<Option<&str>>)> = listed
        .sequences
        .iter()
        .map(|sequence| (sequence.form, names(&sequence.files)))
        .collect();
    assert_eq!(
        seen,
        [
            (None, vec![Some("page.txt")]),
            (Some(ObjRef::new(5, 0)), vec![Some("in-form.txt")]),
            (Some(ObjRef::new(5, 0)), vec![Some("in-form.txt")]),
        ]
    );
    assert!(listed.sequences.iter().all(|s| s.property == b"MF1"));
    assert_eq!(listed.dropped, 0);
}

/// Where the 2.0 holders cannot be written they are refused as the catalog's
/// are: before 2.0 with no part 3 profile, and under part 2 with the refusal
/// recorded — and a sequence refused its files still draws what it was
/// given, outside any `/AF` sequence, as an element refused its file is
/// still written.
#[test]
fn the_new_holders_are_refused_where_an_associated_file_cannot_be_written() {
    let file =
        || NewAssociatedFile::new("a.csv", "text/csv", FileRelationship::Data, b"1".to_vec());
    let form = FormXObject {
        bbox: [0.0, 0.0, 10.0, 10.0],
        matrix: None,
        group: None,
        content: b"0 0 1 1 re f",
    };

    let mut old = DocumentBuilder::new();
    old.add_base_font(b"F1", b"Helvetica");
    assert!(
        !old.add_form_with_files(b"Fm1", &form, &[file()]),
        "the form is not registered"
    );
    assert!(
        old.add_form_with_files(b"Fm2", &form, &[]),
        "no files is add_form"
    );
    assert!(!old.associate_file_with_structure(file()));
    old.add_page(100.0, 100.0, |page| {
        assert!(!page.form(b"Fm1"), "never registered");
        assert!(page.link(
            1.0,
            1.0,
            5.0,
            5.0,
            &Target::Uri("https://example.org/".into())
        ));
        assert!(!page.associate_file_with_link(0, file()));
        assert!(!page.with_associated_files(vec![file()], |page| {
            page.text(b"F1", 12.0, 10.0, 50.0, "still drawn");
        }));
    });
    let bytes = old.finish();
    assert!(!bytes.windows(14).any(|w| w == b"AFRelationship"));
    assert!(!bytes.windows(4).any(|w| w == b"MCAF"));
    let doc = authored(
        "the new holders are refused where an associated file cannot be written, before PDF 2.0",
        bytes,
    );
    let page = doc.page(0).expect("a page");
    assert!(page.text().plain_text().contains("still drawn"));
    assert!(page.marked_content_associated_files().sequences.is_empty());

    // In a 2.0 document: a file the writer refuses refuses the call.
    let mut new = DocumentBuilder::with_version(2, 0);
    let bad = || NewAssociatedFile::new("a", "text", FileRelationship::Data, vec![]);
    assert!(!new.add_form_with_files(b"Fm1", &form, &[file(), bad()]));
    assert!(!new.associate_file_with_structure(bad()));
    new.add_page(100.0, 100.0, |page| {
        assert!(
            !page.with_associated_files(Vec::new(), |_| {}),
            "one or more files"
        );
        assert!(!page.with_associated_files(vec![file(), bad()], |_| {}));
    });

    let mut part2 = DocumentBuilder::archival(archival(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(!part2.add_form_with_files(b"Fm1", &form, &[file()]));
    assert!(!part2.associate_file_with_structure(file()));
    part2.add_page(100.0, 100.0, |page| {
        assert!(page.link(
            1.0,
            1.0,
            5.0,
            5.0,
            &Target::Uri("https://example.org/".into())
        ));
        assert!(!page.associate_file_with_link(0, file()));
        assert!(!page.with_associated_files(vec![file()], |page| {
            page.fill_rect(1.0, 1.0, 2.0, 2.0, 0.0);
        }));
    });
    assert_eq!(
        part2.refusals(),
        &vec![ArchivalRefusal::AssociatedFile; 4][..]
    );
}

/// One page's annotation listing spends one budget, each file charged for
/// its record: 4 096 annotations naming one array of 4 096 entries ask for
/// sixteen million records from a file of under 200 KB, and the listing stops
/// within [`MAX_ASSOCIATED_FILE_BYTES`] — so does the marked-content listing
/// over 4 096 sequences naming the same array.
#[test]
fn the_annotation_and_marked_content_listings_spend_one_budget() {
    let annotations = 4_096;
    let entries = 4_096;
    let content = "/AF /MF1 BDC EMC\n".repeat(annotations);
    let bytes = format!(
        "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots 4 0 R /Contents 8 0 R\n\
   /Resources << /Properties << /MF1 << /MCAF 5 0 R >> >> >> >>\nendobj\n\
4 0 obj\n[{}]\nendobj\n\
5 0 obj\n[{}]\nendobj\n\
6 0 obj\n<< /Type /Filespec /F (x) /AFRelationship /Data >>\nendobj\n\
7 0 obj\n<< /Type /Annot /Subtype /Square /Rect [0 0 1 1] /AF 5 0 R >>\nendobj\n\
8 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
        "7 0 R ".repeat(annotations),
        "6 0 R ".repeat(entries),
        content.len(),
        content,
    );
    assert!(bytes.len() < 200_000, "a file of {} bytes", bytes.len());
    let doc = Document::open(bytes.into_bytes()).expect("opens");
    let page = doc.page(0).expect("a page");
    let record = std::mem::size_of::<AssociatedFile>();

    let listed = page.annotation_associated_files();
    assert_eq!(listed.len(), annotations, "one list per annotation");
    let records: usize = listed.iter().map(Vec::len).sum();
    assert!(
        records * record <= MAX_ASSOCIATED_FILE_BYTES,
        "{records} records"
    );
    assert_eq!(
        listed[0].len(),
        entries,
        "the first annotation is read whole"
    );
    assert!(
        listed.last().is_some_and(Vec::is_empty),
        "the last is not read at all"
    );

    let marked = page.marked_content_associated_files();
    let records: usize = marked.sequences.iter().map(|s| s.files.len()).sum();
    assert!(
        records * record <= MAX_ASSOCIATED_FILE_BYTES,
        "{records} records"
    );
    assert_eq!(marked.sequences[0].files.len(), entries);
    assert!(
        marked.sequences.iter().any(|s| s.incomplete),
        "one is cut short"
    );
    assert!(marked.dropped > 0, "and the rest are counted, not listed");
    assert_eq!(marked.sequences.len() + marked.dropped, annotations);
}

// ---- developer extensions (7.12) -------------------------------------------

use tinker_pdf::{DeveloperExtension, DocumentEditor, WriteOptions};

/// ISO's own technical specifications under their one prefix, as the PDF
/// Association's object model lists them: the number for a level, the ISO
/// catalogue's page and the year of publication.
fn hashes() -> DeveloperExtension {
    DeveloperExtension::new("ISO_", (2, 0), 32_001)
        .with_revision(":2022")
        .with_url("https://www.iso.org/standard/45874.html")
}

fn curves() -> DeveloperExtension {
    DeveloperExtension::new("ISO_", (2, 0), 32_002)
        .with_revision(":2022")
        .with_url("https://www.iso.org/standard/45875.html")
}

/// The one `/Extensions` value of `bytes`, as written.
fn extensions_written(bytes: &[u8]) -> String {
    let key = b"/Extensions <<";
    let at: Vec<usize> = (0..bytes.len().saturating_sub(key.len()))
        .filter(|at| bytes[*at..].starts_with(key))
        .collect();
    assert_eq!(at.len(), 1, "one /Extensions in the file");
    let rest = &bytes[at[0]..];
    let end = rest
        .windows(7)
        .position(|window| window == b"\nendobj")
        .expect("the catalog ends");
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

/// Every shape an entry takes reads back as the declaration that wrote it: a
/// 1.7 prefix with a version and a level, two prefixes side by side, a 2.0
/// extension with its documentation, and one prefix holding several — PDF
/// 2.0's array.
#[test]
fn each_shape_of_extension_entry_is_written_and_read_back() {
    // 7.12.4's EXAMPLE 3: two developers, one extension each.
    let adbe = DeveloperExtension::new("ADBE", (1, 7), 3);
    let glgr = DeveloperExtension::new("GLGR", (1, 7), 1_002);
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |_| {});
    assert!(builder.declare_extension(&adbe));
    assert!(builder.declare_extension(&glgr));
    let bytes = builder.finish();
    assert_eq!(
        extensions_written(&bytes),
        "/Extensions <</ADBE <</BaseVersion /1.7/ExtensionLevel 3>>\
         /GLGR <</BaseVersion /1.7/ExtensionLevel 1002>>>>>>"
    );
    let doc = authored("two developers' extensions of PDF 1.7", bytes);
    assert_eq!(doc.extensions(), [adbe.clone(), glgr.clone()]);

    // One extension of 2.0: the prefix's value is its dictionary, typed and
    // documented, as the errata of ISO/TS 32007's 4.8 print one.
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(100.0, 100.0, |_| {});
    assert!(builder.declare_extension(&hashes()));
    let bytes = builder.finish();
    assert_eq!(
        extensions_written(&bytes),
        "/Extensions <</ISO_ <</Type /DeveloperExtensions/BaseVersion /2.0\
         /ExtensionLevel 32001/ExtensionRevision (:2022)\
         /URL (https://www.iso.org/standard/45874.html)>>>>>>"
    );
    let doc = authored("one ISO extension of PDF 2.0", bytes);
    assert_eq!(doc.extensions(), [hashes()]);

    // Two under one prefix: the array form, each entry a direct dictionary,
    // beside another developer's extension of the earlier version.
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(100.0, 100.0, |_| {});
    for extension in [&hashes(), &adbe, &curves()] {
        assert!(builder.declare_extension(extension));
    }
    assert!(
        builder.declare_extension(&DeveloperExtension::new("ISO_", (2, 0), 32_001)),
        "declared already, whatever documentation it is asked with"
    );
    let bytes = builder.finish();
    let written = extensions_written(&bytes);
    assert!(
        written.starts_with("/Extensions <</ISO_ [<</Type /DeveloperExtensions"),
        "{written}"
    );
    assert!(!written.contains(" R"), "no reference: {written}");
    let doc = authored("two ISO extensions beside one of PDF 1.7", bytes);
    assert_eq!(doc.extensions(), [hashes(), curves(), adbe]);
}

/// What a builder will not declare, and what it writes then: nothing.
#[test]
fn an_extension_the_document_cannot_declare_is_refused() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |_| {});
    assert!(
        !builder.declare_extension(&hashes()),
        "7.12.3: a base version later than the document's"
    );
    assert!(!builder.declare_extension(&DeveloperExtension::new("", (1, 7), 1)));
    assert!(
        !builder.declare_extension(&DeveloperExtension::new("Type", (1, 7), 1)),
        "the dictionary's own key is no prefix"
    );
    let mut unstated = DeveloperExtension::new("ADBE", (1, 7), 3);
    unstated.level = None;
    assert!(
        !builder.declare_extension(&unstated),
        "Table 50 requires it"
    );
    let mut unstated = DeveloperExtension::new("ADBE", (1, 7), 3);
    unstated.base_version = None;
    assert!(!builder.declare_extension(&unstated), "and requires it");
    let bytes = builder.finish();
    assert!(!bytes.windows(10).any(|window| window == b"Extensions"));
    assert!(authored("no extension declared", bytes)
        .extensions()
        .is_empty());

    // Below 2.0 a prefix has one dictionary: the first declared stands. And
    // `/URL` and `/ExtensionRevision` are 2.0's entries.
    let third = DeveloperExtension::new("ADBE", (1, 7), 3)
        .with_url("https://example.com/adbe-3")
        .with_revision("3");
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |_| {});
    assert!(builder.declare_extension(&third));
    assert!(!builder.declare_extension(&DeveloperExtension::new("ADBE", (1, 7), 8)));
    assert!(builder.declare_extension(&third), "and is declared still");
    let doc = authored("one level of a PDF 1.7 prefix", builder.finish());
    assert_eq!(
        doc.extensions(),
        [DeveloperExtension::new("ADBE", (1, 7), 3)]
    );
}

/// The reader over what another producer may write: an `/Extensions` and a
/// prefix's array that are objects of their own, one dictionary named twice,
/// a version that is no version, entries of other types — and what 7.12.1
/// puts out of the clause, a reference inside a developer extensions
/// dictionary, read as absent.
#[test]
fn extensions_another_producer_wrote_are_read_as_written() {
    let bytes = "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions 4 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
4 0 obj\n<< /Type /Extensions /ISO_ 5 0 R\n\
   /ADBE << /BaseVersion /1.7.1 /ExtensionLevel (3) >>\n\
   /NONE 12 /LIST [ 7 << /BaseVersion /2.0 >> [ << >> ] ]\n\
   /FULL << /BaseVersion /2.0 /ExtensionLevel 1 /URL 7 0 R\n\
            /ExtensionRevision <FEFF00E90032> >> >>\nendobj\n\
5 0 obj\n[ 6 0 R 6 0 R << /BaseVersion /2.0 /ExtensionLevel 32002 >> ]\nendobj\n\
6 0 obj\n<< /Type /DeveloperExtensions /BaseVersion /2.0\n\
   /ExtensionLevel 32001 >>\nendobj\n\
7 0 obj\n(https://example.com/)\nendobj\n\
trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n";
    let doc = Document::open(bytes.as_bytes().to_vec()).expect("opens");
    let mut adbe = DeveloperExtension::new("ADBE", (1, 7), 3);
    adbe.base_version = None;
    adbe.level = None;
    let mut list = DeveloperExtension::new("LIST", (2, 0), 0);
    list.level = None;
    assert_eq!(
        doc.extensions(),
        [
            DeveloperExtension::new("ISO_", (2, 0), 32_001),
            DeveloperExtension::new("ISO_", (2, 0), 32_002),
            adbe,
            list,
            DeveloperExtension::new("FULL", (2, 0), 1).with_revision("\u{e9}2"),
        ],
        "one dictionary named twice is one declaration"
    );

    // And the editor extends it where it stands, every entry it writes a
    // direct one.
    let mut editor: DocumentEditor = doc.editor();
    assert!(editor.declare_extension(&hashes()), "declared already");
    assert!(editor.save(&WriteOptions::default()).len() > 1);
    let asked = DeveloperExtension::new("ISO_", (2, 0), 32_004);
    let mut editor = doc.editor();
    assert!(editor.declare_extension(&asked));
    let edited = Document::open(editor.save(&WriteOptions::default())).expect("reopens");
    let declared = edited.extensions();
    assert_eq!(declared.len(), 6, "{declared:?}");
    assert!(declared.contains(&asked));
    let cos = edited.cos();
    let catalog = cos.catalog().expect("a catalog");
    let prefixes = cos.resolve_key(&catalog, cos.intern(b"Extensions"));
    let iso = prefixes
        .as_dict()
        .and_then(|dict| dict.get_array(cos.intern(b"ISO_")))
        .expect("the prefix's array, in the dictionary");
    assert_eq!(iso.len(), 3, "the entry named twice is written once");
    assert!(iso.iter().all(|entry| entry.as_dict().is_some()), "{iso:?}");
}

// ---- a document that is there ----------------------------------------------

use tinker_pdf::write::{self, NotArchival};
use tinker_pdf::{
    annotate, Annotation, AnnotationKind, AssociateError, Detached, EmbeddedFile, FileHolder,
    FileSpec, ImageData, NewField, NewFieldKind, Object, Rect, SaveOptions, WriteMode,
};
use written_support::rewritten;

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

fn named(name: &str) -> NewAssociatedFile {
    let file = NewAssociatedFile::new(
        name,
        "text/plain",
        FileRelationship::Supplement,
        name.as_bytes().to_vec(),
    );
    file.description("What it is of")
}

/// One grey sample.
fn grey() -> ImageData<'static> {
    ImageData::Gray8 {
        width: 1,
        height: 1,
        data: &[128],
    }
}

/// A tagged page that draws a form and an image and has a link, in a document of version `major`.
fn furnished(mut builder: DocumentBuilder) -> Document {
    builder.set_language("en");
    let form = FormXObject {
        bbox: [0.0, 0.0, 9.0, 9.0],
        matrix: None,
        group: None,
        content: b"0 0 9 9 re f",
    };
    assert!(builder.add_form(b"Fm1", &form));
    assert!(builder.add_image(b"Im1", &grey()));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| assert!(page.form(b"Fm1")));
        page.tagged_with(&Tag::new(b"Figure").alt("Grey"), |page| {
            page.image(b"Im1", 50.0, 50.0, 20.0, 20.0);
        });
        let target = Target::Uri("https://example.org/".into());
        assert!(page.link(10.0, 10.0, 60.0, 30.0, &target));
    });
    authored("a furnished page", builder.finish())
}

/// The files of `holder`, by the reader that is for it.
fn files_of(doc: &Document, holder: &FileHolder) -> Vec<AssociatedFile> {
    match holder {
        FileHolder::Document => doc.associated_files(),
        FileHolder::Structure => doc.structure_associated_files(),
        FileHolder::Page(page) => doc.page(*page).expect("a page").associated_files(),
        FileHolder::Object(object) => doc.associated_files_of(*object),
        other => panic!("{other:?}"),
    }
}

/// Every holder there is but a document part, in a document that is there: files are put beside
/// what it has, read back from the saved increment and from a rewrite, and taken away one after
/// the other, their bytes going with them.
#[test]
fn an_existing_document_is_given_files_and_loses_them() {
    let doc = furnished(DocumentBuilder::with_version(2, 0));
    let bytes = doc.cos().bytes().to_vec();
    let link = doc.page(0).expect("a page").annotation_list().annotations[0].reference;
    let element = elements(&doc)[0].reference.expect("an object");
    let holders = [
        FileHolder::Document,
        FileHolder::Structure,
        FileHolder::Page(0),
        FileHolder::Object(link.expect("an object")),
        FileHolder::Object(element),
        FileHolder::Object(form_ref(&doc, b"Fm1")),
        FileHolder::Object(form_ref(&doc, b"Im1")),
    ];
    let name = |at: usize, which: &str| format!("{at}{which}.txt");

    let mut editor = doc.editor();
    for (at, holder) in holders.iter().enumerate() {
        for which in ["a", "b"] {
            let file = named(&name(at, which));
            let specification = editor.associate_file(holder, &file).expect("a holder");
            assert!(editor.get(specification).is_some());
        }
    }
    let whole = WriteOptions {
        original_numbers: true,
        ..WriteOptions::default()
    };
    for options in [incremental(), whole] {
        let given = rewritten("a document given files", &bytes, editor.save(&options));
        for (at, holder) in holders.iter().enumerate() {
            let files = files_of(&given, holder);
            let expected = [name(at, "a"), name(at, "b")];
            let found: Vec<&str> = files
                .iter()
                .filter_map(|file| file.filename.as_deref())
                .collect();
            assert_eq!(found, expected, "{holder:?}");
            let first = &files[0];
            assert_eq!(first.relationship, Some(FileRelationship::Supplement));
            assert_eq!(first.description.as_deref(), Some("What it is of"));
            assert_eq!(first.mime_type.as_deref(), Some("text/plain"));
            let data = given.embedded_file_data(first.stream.expect("embedded"));
            assert_eq!(data.expect("it reads").data, expected[0].as_bytes());
        }
        // The page is what it was: a form and an image that have files draw what they did.
        let page = |doc: &Document| doc.page(0).expect("a page").render(&Default::default());
        assert_eq!(page(&given).data, page(&doc).data);
    }

    let given = rewritten(
        "a document given files",
        &bytes,
        editor.save(&incremental()),
    );
    let had = given.cos().bytes().to_vec();
    let mut editor = given.editor();
    for holder in &holders {
        assert_eq!(
            editor.remove_associated_file(holder, 2),
            Err(AssociateError::NoSuchFile(2))
        );
        assert_eq!(
            editor.remove_associated_file(holder, 0),
            Ok(Detached::Deleted)
        );
    }
    let fewer = rewritten("a file less for each", &had, editor.save(&incremental()));
    for (at, holder) in holders.iter().enumerate() {
        let files = files_of(&fewer, holder);
        assert_eq!(names(&files), [Some(name(at, "b").as_str())]);
        let gone = files_of(&given, holder)[0].clone();
        for object in [gone.specification, gone.stream] {
            let object = fewer.cos().get(object.expect("an object"));
            assert!(object.is_ok_and(|object| object.is_null()), "{holder:?}");
        }
    }
    for holder in &holders {
        assert_eq!(
            editor.remove_associated_file(holder, 0),
            Ok(Detached::Deleted)
        );
        assert_eq!(
            editor.remove_associated_file(holder, 0),
            Err(AssociateError::NoSuchFile(0))
        );
    }
    let none = rewritten("no files", &had, editor.save(&incremental()));
    for holder in &holders {
        assert!(files_of(&none, holder).is_empty());
    }
    let catalog = none.cos().catalog().expect("a catalog");
    assert!(
        !catalog.contains_key(none.cos().intern(b"AF")),
        "nor an empty list"
    );
}

/// A list that two holders share, and a file that both have, stay as they are for the one that
/// nothing is done to.
#[test]
fn what_two_holders_share_is_left_to_the_other() {
    let doc = furnished(DocumentBuilder::with_version(2, 0));
    let bytes = doc.cos().bytes().to_vec();
    let mut editor = doc.editor();
    let (page, form) = (
        FileHolder::Page(0),
        FileHolder::Object(form_ref(&doc, b"Fm1")),
    );
    let shared = editor
        .associate_file(&page, &named("shared.txt"))
        .expect("a page");
    let list = editor.allocate();
    editor.put(list, Object::Array(vec![Object::Ref(shared)]));
    let own = editor.page_refs()[0];
    for holder in [own, form_ref(&doc, b"Fm1")] {
        let mut dict = editor
            .get(holder)
            .expect("it")
            .as_dict()
            .expect("it")
            .clone();
        dict.insert(editor.intern(b"AF"), Object::Ref(list));
        assert!(editor.put_dict_stated(holder, dict));
    }
    editor
        .associate_file(&form, &named("own.txt"))
        .expect("a form");
    assert_eq!(
        editor.remove_associated_file(&form, 0),
        Ok(Detached::HeldElsewhere)
    );
    let saved = rewritten(
        "a list that was shared",
        &bytes,
        editor.save(&incremental()),
    );
    assert_eq!(names(&files_of(&saved, &page)), [Some("shared.txt")]);
    assert_eq!(names(&files_of(&saved, &form)), [Some("own.txt")]);
}

/// Where a document cannot have a file, what has none and what is no file, each refused by name
/// and with nothing changed.
#[test]
fn a_file_is_refused_where_the_document_cannot_have_it() {
    #[track_caller]
    fn refused(doc: &Document, holder: FileHolder, file: &NewAssociatedFile, why: AssociateError) {
        let mut editor: DocumentEditor = doc.editor();
        editor.keep_journal();
        let untouched = editor.save(&incremental());
        assert_eq!(editor.associate_file(&holder, file), Err(why));
        assert!(editor.save(&incremental()) == untouched);
        assert_eq!(editor.undo(), None);
    }
    let file = named("a.txt");
    let old = furnished(DocumentBuilder::with_version(1, 7));
    let why = AssociateError::Version((1, 7));
    refused(&old, FileHolder::Document, &file, why.clone());
    // Before 2.0 it is PDF/A-3 that has them, and no part before it.
    let part = |part, level| {
        let mut builder = DocumentBuilder::archival(archival(part, level));
        builder.add_page(100.0, 100.0, |_| {});
        authored("an archival page", builder.finish())
    };
    let two = part(ArchivalPart::Two, Some(ArchivalLevel::B));
    refused(&two, FileHolder::Document, &file, why);
    let three = part(ArchivalPart::Three, Some(ArchivalLevel::B));
    let mut editor = three.editor();
    editor
        .associate_file(&FileHolder::Document, &file)
        .expect("part 3 has files");
    let saved = rewritten(
        "a part 3 document",
        three.cos().bytes(),
        editor.save(&incremental()),
    );
    assert_eq!(names(&saved.associated_files()), [Some("a.txt")]);
    assert_eq!(saved.validate_pdfa().findings, []);

    // Part 4 is of 2.0, and has one where it lists its files and is of level F: what is written
    // under the profile is refused where it is not.
    let four = part(ArchivalPart::Four, Some(ArchivalLevel::F));
    let mut editor = four.editor();
    editor
        .associate_file(&FileHolder::Document, &file)
        .expect("a document of 2.0");
    let profile = archival(ArchivalPart::Four, Some(ArchivalLevel::F));
    let saved = write::save_archival(&mut editor, &SaveOptions::default(), &profile);
    match saved {
        Err(NotArchival { refusals, .. }) => {
            assert!(
                refusals.contains(&ArchivalRefusal::AssociatedFile),
                "{refusals:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    let own = EmbeddedFile {
        name: "a.txt".to_owned(),
        filename: "a.txt".to_owned(),
        mime_type: Some("text/plain".to_owned()),
        data: b"a.txt".to_vec(),
        ..EmbeddedFile::default()
    };
    editor.attach_file(&own).expect("one of the document's own");
    // 6.9 has each say what it is to the document.
    let data = Object::Name(editor.intern(b"Data"));
    let said = editor.set_entry("/Root/Names/EmbeddedFiles/Names/1/AFRelationship", data);
    assert!(said.is_ok(), "{said:?}");
    let saved = write::save_archival(&mut editor, &SaveOptions::default(), &profile);
    let saved = saved.expect("a document that lists its files has room for one");
    let saved = Document::open(saved.bytes).expect("it opens");
    assert_eq!(names(&saved.associated_files()), [Some("a.txt")]);

    let doc = furnished(DocumentBuilder::with_version(2, 0));
    let mut untagged = DocumentBuilder::with_version(2, 0);
    untagged.add_base_font(b"F1", b"Helvetica");
    untagged.add_page(100.0, 100.0, |page| page.text(b"F1", 9.0, 9.0, 9.0, "text"));
    let untagged = authored("an untagged page", untagged.finish());
    let fonts = untagged.fonts();
    let font = FileHolder::Object(fonts[0].reference.expect("an object"));
    let nothing = FileHolder::Object(ObjRef::new(999, 0));
    for (doc, holder) in [
        (&doc, FileHolder::Page(1)),
        (&doc, nothing),
        (&untagged, FileHolder::Structure),
        (&untagged, font),
    ] {
        refused(doc, holder, &file, AssociateError::NoSuchHolder(holder));
    }
    let mut unwritable = named("a.txt");
    unwritable.mime_type = "text; charset=utf-8".to_owned();
    for file in [&unwritable, &named("")] {
        refused(&doc, FileHolder::Page(0), file, AssociateError::Unwritable);
    }
}

/// Every type of annotation that the editor makes, each given a file of its own and read back
/// with it by the page's reader; and the ones that the builder makes, which are links.
#[test]
fn every_annotation_the_editor_makes_and_an_image_carry_files() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    let files = [named("sheet.txt"), named("notes.txt")];
    assert!(builder.add_image_with_files(b"Im1", &grey(), &files));
    assert!(builder.add_image(b"Im2", &grey()));
    builder.add_page(200.0, 200.0, |page| {
        page.image(b"Im1", 150.0, 150.0, 20.0, 20.0);
        page.image(b"Im2", 175.0, 150.0, 20.0, 20.0);
    });
    let doc = authored("an image with files", builder.finish());
    let read = doc.associated_files_of(form_ref(&doc, b"Im1"));
    assert_eq!(names(&read), [Some("sheet.txt"), Some("notes.txt")]);
    let data = doc.embedded_file_data(read[1].stream.expect("embedded"));
    assert_eq!(data.expect("it reads").data, b"notes.txt");
    assert!(doc.associated_files_of(form_ref(&doc, b"Im2")).is_empty());

    let rect = (20.0, 20.0, 60.0, 40.0);
    let quads = [[20.0, 40.0, 60.0, 40.0, 20.0, 20.0, 60.0, 20.0]];
    let points = [(20.0, 20.0), (60.0, 20.0), (40.0, 40.0)];
    let mut editor = doc.editor();
    let sound = editor.allocate();
    let mut dict = tinker_pdf::Dict::new();
    dict.insert(editor.intern(b"R"), Object::Int(8000));
    let data = vec![0; 4];
    editor.put_stream(sound, tinker_pdf::StreamData { dict, data });
    let attached = editor.embed_file(&tinker_pdf::EmbeddedFile {
        mime_type: Some("text/plain".to_owned()),
        data: b"pinned".to_vec(),
        ..Default::default()
    });
    let attached = FileSpec {
        name: Some("pinned.txt".to_owned()),
        description: None,
        embedded: Some(attached.expect("a file")),
    };
    let mut made = vec![
        Annotation::text(rect, "A note"),
        Annotation::free_text(rect, "Text", "/Helv 9 Tf 0 g"),
        Annotation::line(points[0], points[1]),
        Annotation::square(rect),
        Annotation::circle(rect),
        Annotation::polygon(&points),
        Annotation::polyline(&points),
        Annotation::highlight(&quads),
        Annotation::underline(&quads),
        Annotation::squiggly(&quads),
        Annotation::strike_out(&quads),
        Annotation::caret(rect),
        Annotation::stamp(rect, "Approved"),
        Annotation::ink(&[points.to_vec()]),
        Annotation::file_attachment(rect, attached),
        Annotation::sound(rect, sound),
        Annotation::redact(&quads),
        Annotation::projection(rect),
    ];
    let mut kinds: Vec<AnnotationKind> = made.iter().map(|of| of.kind.clone()).collect();
    let mut added: Vec<ObjRef> = Vec::new();
    for annotation in made.drain(..) {
        let one = annotate::add(&mut editor, 0, &annotation);
        added.push(one.unwrap_or_else(|why| panic!("{:?}: {why}", annotation.kind)));
    }
    let window = Annotation::popup_window(added[0], (100.0, 100.0, 180.0, 140.0));
    added.push(annotate::add(&mut editor, 0, &window).expect("a window"));
    let target = Target::Uri("https://example.org/".into());
    let link = annotate::add_link(&mut editor, 0, &Annotation::link(rect), &target);
    added.push(link.expect("a link"));
    let field = NewFieldKind::Text {
        page: 0,
        rect: Rect {
            x0: 20.0,
            y0: 60.0,
            x1: 60.0,
            y1: 80.0,
        },
        value: None,
        max_len: None,
    };
    added.push(
        editor
            .add_field(&NewField::new("name", field))
            .expect("a field"),
    );
    kinds.extend([
        AnnotationKind::Popup,
        AnnotationKind::Link,
        AnnotationKind::Widget,
    ]);
    for (at, annotation) in added.iter().enumerate() {
        let file = named(&format!("{at}.txt"));
        let holder = FileHolder::Object(*annotation);
        editor
            .associate_file(&holder, &file)
            .expect("an annotation");
    }

    let bytes = doc.cos().bytes();
    let saved = rewritten("a file for each", bytes, editor.save(&incremental()));
    let page = saved.page(0).expect("a page");
    let listed = page.annotation_list().annotations;
    let files = page.annotation_associated_files();
    assert_eq!(listed.len(), added.len());
    for (at, (annotation, files)) in listed.iter().zip(&files).enumerate() {
        assert_eq!(annotation.kind, kinds[at]);
        assert_eq!(
            names(files),
            [Some(format!("{at}.txt").as_str())],
            "{:?}",
            annotation.kind
        );
        assert_eq!(annotation.associated_files.len(), 1);
    }
}

/// An image that has a file the document cannot have is not registered, as a form is not.
#[test]
fn an_image_is_refused_with_a_file_it_cannot_have() {
    let mut old = DocumentBuilder::new();
    assert!(!old.add_image_with_files(b"Im1", &grey(), &[named("a.txt")]));
    assert!(
        old.add_image_with_files(b"Im1", &grey(), &[]),
        "no file is no matter"
    );
    let mut two = DocumentBuilder::archival(archival(ArchivalPart::Two, Some(ArchivalLevel::B)));
    assert!(!two.add_image_with_files(b"Im1", &grey(), &[named("a.txt")]));
    assert!(two.refusals().contains(&ArchivalRefusal::AssociatedFile));
    let mut builder = DocumentBuilder::with_version(2, 0);
    assert!(!builder.add_image_with_files(b"Im1", &grey(), &[named("")]));
    let none = ImageData::Gray8 {
        width: 2,
        height: 2,
        data: &[0],
    };
    assert!(!builder.add_image_with_files(b"Im1", &none, &[named("a.txt")]));
}

// ---- what an output intent says of inks -------------------------------------

use tinker_pdf::{DotGain, MixingHints, ProfileReference, Solidity};

fn solidity(colorant: &str, solidity: f64) -> Solidity {
    let colorant = colorant.to_owned();
    Solidity { colorant, solidity }
}

fn gain(colorant: &str, curve: &[f64]) -> DotGain {
    DotGain {
        colorant: colorant.to_owned(),
        curve: curve.to_vec(),
    }
}

/// A profile for a press with a fifth ink, which is not in the document.
fn elsewhere() -> ProfileReference {
    let inks = ["Cyan", "Magenta", "Yellow", "Black", "Gold leaf"];
    ProfileReference {
        checksum: Some((0..16).collect()),
        colorants: inks.map(str::to_owned).to_vec(),
        icc_version: Some(b"4.4.0".to_vec()),
        colour_space: Some(b"5CLR".to_vec()),
        name: Some("Coated, 5 inks \u{2014} \u{91d1}".to_owned()),
        urls: vec!["https://example.org/coated%20gold.icc".to_owned()],
    }
}

/// A 2.0 file of `objects`, the first of which is its catalog.
fn object_file(objects: &[String]) -> Vec<u8> {
    let numbered = objects.iter().enumerate();
    let spelled = numbered.map(|(at, object)| format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    let spelled: String = spelled.collect();
    format!("%PDF-2.0\n{spelled}trailer\n<< /Root 1 0 R >>\n%%EOF\n").into_bytes()
}

/// How that press lays its inks, and how much two of them grow.
fn mixed() -> MixingHints {
    MixingHints {
        solidities: vec![solidity("Gold leaf", 0.875), solidity("Default", 0.0)],
        printing_order: vec!["Black".to_owned(), "Gold leaf".to_owned()],
        dot_gains: vec![
            gain("Gold leaf", &[0.0, 0.2, 0.6, 1.0]),
            gain("Default", &[0.0, 1.0]),
        ],
    }
}

/// What PDF 2.0 adds to an output intent, written on two pages and read back from both: the
/// profile that is elsewhere, the hints with their curves, and the files that measure two inks,
/// each of which is written once.
#[test]
fn what_an_output_intent_says_of_inks_and_of_a_profile_elsewhere_reads_back() {
    let measured = |ink: &str| format!("<cc:CxF>{ink}</cc:CxF>").into_bytes();
    let intent = NewOutputIntent::new(b"GTS_PDFX", "Custom")
        .by_reference(elsewhere())
        .mixing(mixed())
        .spectrum("Gold leaf", measured("gold"))
        .spectrum("Black", measured("black"));
    let mut builder = DocumentBuilder::with_version(2, 0);
    for _ in 0..2 {
        builder.add_page(200.0, 200.0, |page| {
            assert!(page.output_intent(intent.clone()));
        });
    }
    builder.add_page(200.0, 200.0, |page| {
        assert!(page.output_intent(NewOutputIntent::new(b"GTS_PDFX", "Plain")));
    });
    let doc = authored("what an output intent says of inks", builder.finish());

    let of_page = |at: u32| doc.page(at).expect("a page").output_intents().remove(0);
    let (first, second) = (of_page(0), of_page(1));
    assert_eq!(first.profile_reference, Some(elsewhere()));
    assert_eq!(second.profile_reference, Some(elsewhere()));
    assert!(!first.incomplete);

    let hints = first.mixing_hints.expect("hints");
    assert_eq!(hints.solidities, mixed().solidities);
    assert_eq!(hints.printing_order, mixed().printing_order);
    assert_eq!(hints.dot_gains.len(), 2);
    for (read, given) in hints.dot_gains.iter().zip(&mixed().dot_gains) {
        assert_eq!(read.colorant, given.colorant);
        assert_eq!(read.curve.len(), given.curve.len());
        for (read, given) in read.curve.iter().zip(&given.curve) {
            // Sixteen bits a value.
            assert!(
                (read - given).abs() <= 0.5 / 65_535.0 + 1e-12,
                "{read} for {given}"
            );
        }
    }

    let spectra = &first.spectral_data;
    assert_eq!(spectra, &second.spectral_data, "each file is written once");
    let inks: Vec<&str> = spectra.iter().map(|ink| ink.colorant.as_str()).collect();
    assert_eq!(inks, ["Gold leaf", "Black"]);
    let file = doc.cos().stream_decoded(spectra[0].stream);
    assert_eq!(file.expect("it decodes"), measured("gold"));

    let plain = of_page(2);
    assert_eq!(plain.profile_reference, None);
    assert_eq!(plain.mixing_hints, None);
    assert!(plain.spectral_data.is_empty());
}

/// One that another producer wrote, in every shape there is: the hints of an intent whose gains
/// are of each type of function, each at the tints of eight bits, or at its own where it is a
/// table of them; and a reference whose addresses are of several kinds, of which a URL
/// specification is one (erratum 482).
#[test]
fn an_output_intent_another_producer_wrote_is_read_as_written() {
    let intent = "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Custom) \
        /DestOutputProfileRef << /CheckSum <000102> /ProfileCS (CMYK) /ColorantTable [/Cyan 7 \
        (Magenta) /Key#20ink] /URLs [<< /FS /URL /F (https://example.org/a.icc) >> (b.icc) \
        << /Type /Filespec /F (c.icc) >> 7 << /FS /URL /F 9 0 R >>] >> \
        /MixingHints << /Solidities << /Gold 0.5 /Silver (none) /Default 1 >> \
        /PrintingOrder [/Gold /Silver] /DotGain << /Square 5 0 R /Turned 6 0 R /Table 7 0 R \
        /Half 8 0 R /Direct << /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] \
        /Functions [<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.75] /N 1 >> << \
        /FunctionType 2 /Domain [0 1] /C0 [0.75] /C1 [1] /N 1 >>] >> /None 3 0 R /Absent 99 0 R \
        >> >> \
        /SpectralData << /Gold 10 0 R /Silver (none) >> >>";
    let stream = |dict: &str, data: &str| {
        let length = data.len();
        format!("<< {dict} /Length {length} >>\nstream\n{data}\nendstream")
    };
    let objects = [
        format!("<< /Type /Catalog /Pages 2 0 R /OutputIntents [{intent}] >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>".to_owned(),
        "null".to_owned(),
        "<< /FunctionType 2 /Domain [0 1] /N 2 >>".to_owned(),
        // From its last sample to its first.
        stream(
            "/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [2] /BitsPerSample 8 /Encode [1 0] \
             /Filter /ASCIIHexDecode",
            "FF00>",
        ),
        stream(
            "/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [3] /BitsPerSample 8 \
             /Filter /ASCIIHexDecode",
            "0033FF>",
        ),
        stream("/FunctionType 4 /Domain [0 1] /Range [0 1]", "{ 2 div }"),
        "(https://example.org/d.icc)".to_owned(),
        stream("", "spectrum"),
    ];
    let doc = Document::open(object_file(&objects)).expect("it opens");
    let intent = doc.output_intents().remove(0);
    let profile = intent.profile_reference.expect("a reference");
    assert_eq!(profile.checksum.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(profile.colour_space.as_deref(), Some(&b"CMYK"[..]));
    assert_eq!((profile.icc_version, profile.name), (None, None));
    assert_eq!(profile.colorants, ["Cyan", "Key ink"]);
    let addresses = ["https://example.org/a.icc", "https://example.org/d.icc"];
    assert_eq!(profile.urls, addresses);

    let hints = intent.mixing_hints.expect("hints");
    let solidities = [solidity("Gold", 0.5), solidity("Default", 1.0)];
    assert_eq!(hints.solidities, solidities);
    assert_eq!(hints.printing_order, ["Gold", "Silver"]);
    let value = |ink: &str, tint: f64| match ink {
        "Square" => tint * tint,
        "Turned" => tint,
        "Half" => tint / 2.0,
        "Direct" if tint < 0.5 => 1.5 * tint,
        "Direct" => 0.5 + 0.5 * tint,
        other => panic!("{other}"),
    };
    let inks: Vec<&str> = hints
        .dot_gains
        .iter()
        .map(|gain| gain.colorant.as_str())
        .collect();
    assert_eq!(
        inks,
        ["Square", "Turned", "Table", "Half", "Direct", "None"]
    );
    for DotGain { colorant, curve } in &hints.dot_gains {
        match colorant.as_str() {
            "Table" => assert_eq!(curve.len(), 3, "its own samples"),
            "None" => assert!(curve.is_empty(), "no function"),
            ink => {
                assert_eq!(curve.len(), 256, "{ink}");
                for (at, given) in curve.iter().enumerate() {
                    let expected = value(ink, at as f64 / 255.0);
                    assert!((given - expected).abs() < 1e-9, "{ink} at {at}: {given}");
                }
            }
        }
    }
    let table = &hints.dot_gains[2].curve;
    for (given, expected) in table.iter().zip([0.0, 0.2, 1.0]) {
        assert!((given - expected).abs() < 1e-9, "{table:?}");
    }
    assert_eq!(intent.spectral_data.len(), 1);
    assert_eq!(intent.spectral_data[0].colorant, "Gold");
    let file = doc.cos().stream_decoded(intent.spectral_data[0].stream);
    assert_eq!(file.expect("it decodes"), b"spectrum");
    assert!(!intent.incomplete);
}

/// What says nothing that can be written is refused with the intent it is of.
#[test]
fn an_output_intent_is_refused_for_what_it_says_of_inks() {
    let mut nowhere = elsewhere();
    nowhere.urls.push(String::new());
    let mut unordered = mixed();
    unordered.printing_order.clear();
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_page(100.0, 100.0, |page| {
        let intent = || NewOutputIntent::new(b"GTS_PDFX", "Custom");
        for refused in [
            intent().by_reference(ProfileReference::default()),
            intent().by_reference(nowhere.clone()),
            intent().mixing(MixingHints::default()),
            intent().mixing(unordered.clone()),
            intent().spectrum("", b"data".to_vec()),
            intent().spectrum("Gold", Vec::new()),
            intent()
                .spectrum("Gold", b"one".to_vec())
                .spectrum("Gold", b"two".to_vec()),
        ] {
            assert!(!page.output_intent(refused.clone()), "{refused:?}");
        }
    });
    let doc = authored("an output intent refused for its inks", builder.finish());
    assert!(doc.page(0).expect("a page").output_intents().is_empty());
}

/// 4 096 entries naming one intent whose hints have a curve for each of 64 inks, within
/// `MAX_OUTPUT_INTENT_BYTES`: what is worked out for them is paid for as what is copied is.
#[test]
fn what_an_intent_says_of_inks_is_of_the_listings_budget() {
    let gains: String = (0..64).map(|ink| format!("/Ink{ink} 5 0 R ")).collect();
    let intent = format!(
        "<< /S /GTS_PDFX /OutputConditionIdentifier (x) /MixingHints << /DotGain << {gains} >> >> >>"
    );
    let entries = 4_096;
    let objects = [
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [{}] >>",
            "4 0 R ".repeat(entries)
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>".to_owned(),
        intent,
        "<< /FunctionType 2 /Domain [0 1] /N 1 >>".to_owned(),
    ];
    let doc = Document::open(object_file(&objects)).expect("it opens");
    let intents = doc.output_intents();
    assert_eq!(intents.len(), entries, "every entry is listed");
    let whole = intents
        .iter()
        .take_while(|intent| !intent.incomplete)
        .count();
    let values = |intent: &OutputIntent| -> usize {
        let gains = intent
            .mixing_hints
            .iter()
            .flat_map(|hints| &hints.dot_gains);
        gains.map(|gain| gain.curve.len()).sum()
    };
    assert!((1..entries).contains(&whole), "{whole} are whole");
    assert!(intents[..whole]
        .iter()
        .all(|intent| values(intent) == 64 * 256));
    let held: usize = intents.iter().map(values).sum();
    assert!(
        held * size_of::<f64>() <= MAX_OUTPUT_INTENT_BYTES,
        "{held} values"
    );
    assert!(intents[whole + 1..]
        .iter()
        .all(|intent| intent.incomplete && values(intent) == 0));
}
