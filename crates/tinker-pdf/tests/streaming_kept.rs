//! What a document keeps between two calls is what it was made of whole
//! (`docs/design/streaming-open.md`, *The store*): the answers it gives while a part of
//! its file has not come are for those calls alone, and once the part is there it answers
//! as it does over the whole file.
//!
//! The document here has each thing that something is kept of in a part of the file of its
//! own ([`a_file_of_parts`]). What the engine has to say of a document of everything is
//! held to the same in `values_apart.rs`.

mod arriving_support;
mod icc_support;
mod outline_support;
mod render_support;
mod written_support;

use std::fmt::Debug;

use arriving_support::without_each_part;
use icc_support::cmyk_proof_profile;
use outline_support::{glyph, stripped, SANS, TEXT};
use render_support::{raw_pdf, raw_stream};
use tinker_pdf::page_objects::Reader;
use tinker_pdf::{
    Bitmap, CacheLimits, CommandStream, DefectKind, DisplayList, Document, FontMetrics,
    IntentProof, OpenOptions, Page, ProofDisplay, RenderOptions, SvgOptions, TextOptions,
    VectorOptions,
};
use written_support::Expected;

/// A stream that nothing refers to, longer than what is asked of a source at once: what
/// stands on either side of it does not come together.
fn between() -> Vec<u8> {
    raw_stream("", &[b' '; 5000])
}

/// A page of a line and a half of text, a picture, a form and a square, whose font says
/// nothing of what its glyphs are, with a structure tree that claims its lines and an
/// output intent. The picture, the form's content, the font's program, the intent's
/// profile, the page's content and the structure tree are each in a part of their own.
fn a_file_of_parts() -> Vec<u8> {
    let codes = |text: &str| {
        let codes = text.chars().map(|c| format!("{:04X}", glyph(c)));
        codes.collect::<String>()
    };
    let content = format!(
        "/P << /MCID 0 >> BDC BT /F0 10 Tf 10 180 Td <{}> Tj ET EMC\n\
         /P << /MCID 1 >> BDC BT /F0 10 Tf 10 160 Td <{}> Tj ET EMC\n\
         0 0.5 0.8 rg 10 90 50 50 re f\n\
         q 60 0 0 60 70 80 cm /Im Do Q\n/Fm Do\n",
        codes(TEXT),
        codes("Sphinx"),
    );
    let mut form = vec![b' '; 5000];
    form.extend_from_slice(b"\n1 0 0 rg 140 80 40 60 re f\n");
    let picture: Vec<u8> = (0..96 * 96u32).map(|at| (at % 251) as u8).collect();
    let program = stripped(TEXT);
    let program = raw_stream(&format!("/Length1 {}", program.len()), &program);
    let objects: [&[u8]; 22] = [
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> \
          /StructTreeRoot 18 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX \
          /OutputConditionIdentifier (parts) /DestOutputProfile 16 0 R >>] >>",
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /StructParents 0 \
          /Contents 5 0 R /Resources << /Font << /F0 6 0 R >> \
          /XObject << /Im 12 0 R /Fm 14 0 R >> >> >>",
        &between(),
        &raw_stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /AAAAAA+Unsaid /Encoding /Identity-H \
          /DescendantFonts [7 0 R] >>",
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /AAAAAA+Unsaid /CIDToGIDMap /Identity \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
          /FontDescriptor 8 0 R /DW 500 >>",
        b"<< /Type /FontDescriptor /FontName /AAAAAA+Unsaid /Flags 32 \
          /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -200 \
          /CapHeight 700 /StemV 80 /FontFile2 10 0 R >>",
        &between(),
        &program,
        &between(),
        &raw_stream(
            "/Type /XObject /Subtype /Image /Width 96 /Height 96 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray",
            &picture,
        ),
        &between(),
        &raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 300 200] /Resources << >>",
            &form,
        ),
        &between(),
        &raw_stream("/N 4", &cmyk_proof_profile()),
        &between(),
        b"<< /Type /StructTreeRoot /K [19 0 R] /ParentTree 21 0 R /ParentTreeNextKey 1 >>",
        b"<< /Type /StructElem /S /Document /P 18 0 R /K [20 0 R] >>",
        b"<< /Type /StructElem /S /P /P 19 0 R /Pg 3 0 R /K [0 1] >>",
        b"<< /Nums [0 [20 0 R 20 0 R]] >>",
        &between(),
    ];
    let bytes = raw_pdf(&objects.map(<[u8]>::to_vec));
    let bare = [Expected::Defect(DefectKind::BinaryCommentMissing)];
    written_support::expecting("a file of parts", bytes.as_slice(), &bare);
    bytes
}

/// `value` as text.
fn told(value: &impl Debug) -> String {
    format!("{value:?}")
}

/// What `drawn` shows, and what it warns of.
fn shown(drawn: &Bitmap) -> String {
    let mut at = 0xcbf2_9ce4_8422_2325_u64;
    for byte in &drawn.data {
        at = (at ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{at:016x} {:?}", drawn.warnings)
}

/// A render through the profile of the document's output intent.
fn proofed() -> RenderOptions {
    RenderOptions {
        proof_intent: Some(IntentProof {
            subtype: None,
            display: ProofDisplay::Relative,
        }),
        ..RenderOptions::default()
    }
}

/// What is asked of a document's page, by name: of the page, of a list recorded from it
/// and of a reader of its objects, any of which a caller may have had for a while.
fn answers(page: &Page, list: &DisplayList, reader: &Reader) -> Vec<(&'static str, String)> {
    let plain = RenderOptions::default();
    let matching = TextOptions {
        match_outlines: true,
        ..TextOptions::default()
    };
    let stream = CommandStream::parse(&list.command_stream()).expect("it parses");
    let objects = reader.page(page.index()).expect("the page");
    vec![
        ("a render", shown(&page.render(&plain))),
        ("a proof", shown(&page.render(&proofed()))),
        ("its text", told(&page.text_with(&matching))),
        ("a list's render", shown(&list.render(&plain))),
        ("a list's proof", shown(&list.render(&proofed()))),
        ("its analysis", told(&list.analysis(&plain))),
        (
            "its paths",
            told(&list.vector_data(&VectorOptions::default())),
        ),
        ("its drawing", told(&list.to_svg(&SvgOptions::default()))),
        ("its command stream", shown(&stream.render(&plain))),
        ("its paragraphs", told(&objects.paragraphs())),
    ]
}

/// The names of the answers of `one` that are not those of `other`.
fn differing(
    one: &[(&'static str, String)],
    other: &[(&'static str, String)],
) -> Vec<&'static str> {
    let pairs = one.iter().zip(other);
    let differ = pairs.filter(|((_, one), (_, other))| one != other);
    differ.map(|((name, _), _)| *name).collect()
}

/// **What is kept is kept of what was whole.** A page, a display list recorded of it and a
/// reader of its objects are asked everything while a part of the file has not come, and
/// again once it has: they then answer as over the whole file, those that were made before
/// it came as well as those that are made after, whether the document has a cache or none.
/// Each of the answers was another before, of one part or another. Only a page that was
/// itself read short is what it was read as: the document is asked for it again.
#[test]
fn what_is_kept_is_kept_of_what_was_whole() {
    let bytes = a_file_of_parts();
    let known = |document: Document| {
        let face = FontMetrics::from_bytes(SANS.to_vec()).expect("it is measured");
        document.with_known_faces(vec![face])
    };
    for cache in [None, Some(CacheLimits::new(64 << 20))] {
        let mut options = OpenOptions::default();
        options.cache_limits = cache;
        let whole = known(Document::open_with(bytes.clone(), &options).expect("it opens"));
        let of = |document: &Document| {
            let page = document.page(0).expect("a page");
            let list = page.display_list();
            let reader = Reader::new(&document.editor()).expect("it reads back");
            answers(&page, &list, &reader)
        };
        let every = of(&whole);
        let text = &every[2].1;
        assert!(
            text.contains("quartz"),
            "it is read by its outlines: {text}"
        );

        let mut short: Vec<&str> = Vec::new();
        let mut held = 0;
        let opened = without_each_part(&bytes, &options, |document, source| {
            let document = known(document.clone());
            let Some(page) = document.page(0) else {
                source.come();
                assert_eq!(differing(&of(&document), &every), [""; 0]);
                return;
            };
            let is_whole = !source.has_missed();
            let list = page.display_list();
            let reader = Reader::new(&document.editor()).expect("it reads back");
            for name in differing(&answers(&page, &list, &reader), &every) {
                if !short.contains(&name) {
                    short.push(name);
                }
            }
            source.come();
            let without = &source.lacks;
            if is_whole {
                held += 1;
                let differ = differing(&answers(&page, &list, &reader), &every);
                assert_eq!(differ, [""; 0], "of what was made without {without:?}");
                assert_eq!(list.is_retained(), !source.has_missed(), "{without:?}");
            }
            let differ = differing(&of(&document), &every);
            assert_eq!(differ, [""; 0], "once {without:?} had come");
            let again = document.page(0).expect("a page").display_list();
            assert!(again.is_retained(), "{without:?}");
        });
        assert!(opened >= 8 && held >= 6, "{opened} opened, {held} held");
        assert_eq!(short.len(), every.len(), "only {short:?} were ever short");
    }
}
